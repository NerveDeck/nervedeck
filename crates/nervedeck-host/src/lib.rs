//! NerveDeck's engine: everything that runs without a window. The window is a process of its own (`window.rs`);
//! the program around the two is `app/src-tauri`.
//!
//! The backend does a handful of narrow jobs:
//!   1. Action executor   — runs what a press of a key holds, native (built-in fast path) or a plugin's.
//!   2. Requests           — answers the window (`requests.rs`): profiles, settings, plugins, phones, icons.
//!   3. Menus              — a shortcut opens a menu that a plugin draws (`menu.rs`).
//!   4. Plugin host         — spawns/persists plugins, forwards invokes over the
//!      websocket, and holds an in-memory (never on disk) runtime-state cache
//!      that plugins own and report into.
//!
//! The profiles are held in memory (ProfileDoc), so a press looks nothing up on the disk.

mod host;
mod requests;
mod runtime;
mod appearance;
mod app_log;
mod companion_hub;
mod companion_state;
mod control_api;
mod plugin_runtime;
mod control_gateway;
mod signals;
mod deck_views;
mod device_backgrounds;
mod file_cache;
mod plugin_devices;
mod on_demand;
mod menu;
mod terms;
mod volume_watch;
mod icon_assets;
mod cmd_icon_packs;
mod phone_push;
mod icon_extract;
#[cfg(target_os = "linux")]
mod instance;
#[cfg(target_os = "linux")]
mod program;
#[cfg(target_os = "linux")]
mod tray;

/// Linux: `nervedeck-app --overlay…` hands its command to the running app and
/// exits (see `instance`). Called first in `main`.
#[cfg(target_os = "linux")]
pub fn forward_overlay_command() -> Option<i32> {
    instance::forward_from_args()
}
#[cfg(target_os = "linux")]
pub use program::run;

/// `nervedeck-app mcp`: serve MCP on stdio (mcp.rs). `None` for a normal launch.
pub fn mcp_server(version: &str) -> Option<i32> {
    mcp::run_from_args(version)
}
mod mcp;
mod native_compiler;
#[cfg(target_os = "windows")]
mod win_startup;
mod updates;
mod plugins;
mod noise_link;
mod mdns;
mod reach;
mod wake;
mod window;
mod web_clients;
mod plugin_host;
mod cmd_actions;
mod cmd_config;
mod cmd_icons;
mod cmd_plugins;
mod cmd_profiles;
mod cmd_system;

pub use host::{Host, Shell};
pub use runtime::handle as runtime;
pub use updates::on_exit;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nervedeck_core::{config, execute, get_system_volume};

use crate::web_clients::ApprovalOutcome;
use crate::plugin_host::Context;
pub(crate) use crate::cmd_actions::*;
pub(crate) use crate::cmd_system::*;

/// Monotonic counter for websocket invoke `request_id`s (correlates an invoke
/// with its `ack`). No `uuid` dependency needed — a per-process counter is
/// unique for the app's lifetime, which is all correlation requires.
static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_request_id() -> String {
    REQUEST_SEQ.fetch_add(1, Ordering::Relaxed).to_string()
}

// ── Threads and async runtimes ──────────────────────────────────────────────

/// Worker threads of each local server's runtime (LAN gateway, companion hub, control API).
const SERVICE_WORKERS: usize = 2;

/// A runtime for one local server, on its own threads so a slow client can't stall the UI's
/// IPC (and the other way round). `None` (logged) when the OS refuses the threads.
pub(crate) fn service_runtime(name: &str) -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(SERVICE_WORKERS)
        .thread_name(name)
        .enable_all()
        .build()
        .map_err(|e| log::error!("{name}: could not start its runtime: {e}"))
        .ok()
}

/// Run blocking work (a wait on a plugin, a workflow's delays) inside an async task.
/// `block_in_place` hands the worker's other tasks to another thread first, so the
/// small runtime never runs out of workers. Elsewhere (a plain thread, a single-threaded
/// runtime) `f` just runs.
pub fn blocking<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

/// The one HTTP client (TLS setup and root certificates built once, not per request).
/// Requests set their own timeouts. Idle connections aren't pooled: callers run on different
/// runtimes (Tauri's, the local servers', a download's own), and a pooled connection belongs
/// to the runtime that opened it.
pub(crate) fn http() -> &'static reqwest::Client {
    static CLIENT: std::sync::LazyLock<reqwest::Client> = std::sync::LazyLock::new(|| {
        reqwest::Client::builder().pool_max_idle_per_host(0).build().unwrap_or_else(|e| {
            log::warn!("HTTP client setup failed, using the defaults: {e}");
            reqwest::Client::new()
        })
    });
    &CLIENT
}

/// glibc gives each busy thread its own malloc arena (up to 8 per CPU thread) and keeps
/// what they free, which shows up as resident memory that never goes down. Two arenas are
/// plenty for this process. (Child processes keep the default.)
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn limit_malloc_arenas() {
    // SAFETY: called first in `run`, before other threads allocate.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
}

/// `panic = "abort"` plus a windowless exe would otherwise lose the reason.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        log::error!("PANIC: {info}\n{}", std::backtrace::Backtrace::force_capture());
        log::logger().flush();
    }));
}

pub fn init_logging(version: &str) {
    // Debug is allowed here and gated at runtime by Developer mode (app_log::set_debug).
    let default_filter = "warn,nervedeck_app_lib=debug,nervedeck_host=debug,nervedeck_core=debug,nervedeck_input=debug,nervedeck_events=debug,nervedeck_icons=debug,nervedeck_ui=debug,ui=debug,gpui::text_system=error";
    let env_override = std::env::var_os("RUST_LOG").is_some();
    let env = env_logger::Env::default().default_filter_or(default_filter);
    let mut builder = env_logger::Builder::from_env(env);
    builder.format_timestamp_secs();
    // Developer mode is read before the first record, so startup debug lines are kept too.
    app_log::apply_settings(&config::settings_json());

    match config::logs_dir() {
        Ok(dir) => {
            builder.target(env_logger::Target::Pipe(Box::new(app_log::DailyFile::new(dir))));
            if app_log::install(builder, env_override).is_ok() {
                log::info!(
                    "NerveDeck {} starting on {} {} (debug logging {})",
                    version,
                    std::env::consts::OS,
                    std::env::consts::ARCH,
                    if app_log::debug_on() { "on" } else { "off" },
                );
            }
        }
        Err(error) => {
            eprintln!("NerveDeck: failed to initialize file logging: {error}");
            let _ = app_log::install(builder, env_override);
        }
    }
}

// ── Shared state ────────────────────────────────────────────────────────────

/// In-memory copy of the deck profiles document — populated at startup and refreshed by
/// every edit.
///
/// The deck profiles document as one shared snapshot. A reader takes the `Arc` (a pointer copy) and
/// reads it as long as it likes, however many saves happen meanwhile; a save replaces the `Arc`, never
/// edits the document in place. So an intent, a state push or a connect no longer copy the whole deck.
#[derive(Default)]
pub struct ProfileDoc {
    current: Mutex<Arc<serde_json::Value>>,
    editing: Mutex<()>,
}

impl ProfileDoc {
    /// The document now.
    pub fn snapshot(&self) -> Arc<serde_json::Value> {
        Arc::clone(&self.current.lock().unwrap())
    }

    /// Change a copy of the document and make it the document; the one it replaces. One edit at a time,
    /// so none is lost, while readers never wait.
    pub fn edit(&self, edit: impl FnOnce(&mut serde_json::Value) -> Result<(), String>) -> Result<Arc<serde_json::Value>, String> {
        let _one = self.editing.lock().unwrap();
        // The one deep copy.
        let mut doc = (*self.snapshot()).clone();
        edit(&mut doc)?;
        Ok(self.replace(doc))
    }

    /// Make `doc` the document; the one it replaces.
    pub fn replace(&self, doc: serde_json::Value) -> Arc<serde_json::Value> {
        std::mem::replace(&mut *self.current.lock().unwrap(), Arc::new(doc))
    }
}

/// Until 0.6 the radial overlay had profiles of its own: they become rings next to the other profiles,
/// once. What can't be moved never stops the app; it is tried again on the next start.
fn move_old_overlay() {
    let moved = config::config_dir().and_then(|dir| nervedeck_core::overlay_move::run(&dir, plugin_devices::keep_moved));
    match moved {
        Ok(Some(moved)) => {
            log::info!("Moved {} overlay profiles to the Radial Menu", moved.profiles.len());
            for line in &moved.left_out {
                log::warn!("Not moved: {line}");
            }
        }
        Ok(None) => {}
        Err(e) => log::error!("The overlay's profiles were not moved: {e:#}"),
    }
}

/// Everything that acts on the user's behalf: plugin processes, the LAN
/// gateway, global input and the menus. Started once, and only after the
/// terms are accepted (see `terms.rs`).
static SERVICES_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `start_services` ran: plugins, the gateways and the control API may act for the user.
pub(crate) fn services_started() -> bool {
    SERVICES_STARTED.load(Ordering::SeqCst)
}

pub(crate) fn start_services(app: &Host) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        SERVICES_STARTED.store(true, Ordering::SeqCst);
        push_plugin_instances_from_profiles(app);
        plugin_host::start_reaper(app.clone());
        // ── Companion hub (loopback only; see companion_hub.rs) ─────────
        if let Ok(dir) = config::config_dir() {
            let side = Arc::new(plugin_host::HubSide(app.clone()));
            if let Some(hub) = companion_hub::start(side, &dir, &app.version) {
                let _ = app.hub.set(hub);
            }
            // ── External control API (off unless controlApi.enabled) ─────
            let settings = config::settings_json();
            let backend = Arc::new(control_api::AppBackend(app.clone()));
            if let Some(api) = control_api::start(backend, &dir, &app.version, &settings) {
                let _ = app.control_api.set(api);
            }
        }
        // ── Control gateway (LAN, for the phone app; off when Settings turns it off) ──
        control_gateway::set_running(app, control_gateway::enabled_in(&config::settings_json()));

        menu::start(app);
    });
}

// ── Start ───────────────────────────────────────────────────────────────────

/// First thing, before any window toolkit: the data folder, memory limits, the log.
pub fn first() {
    // A test folder that can't be used must not fall back to anything: stop before touching data.
    if let Err(e) = config::config_dir() {
        eprintln!("NerveDeck can't use its data folder: {e:#}");
        std::process::exit(2);
    }
    program_file();
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    limit_malloc_arenas();
}

/// This program's file as it was at the start: once a package update has replaced it, the system only knows it
/// as deleted. An AppImage's is the image, not its temporary mount.
pub(crate) fn program_file() -> &'static std::path::Path {
    static FILE: std::sync::LazyLock<std::path::PathBuf> = std::sync::LazyLock::new(|| {
        let image = if cfg!(target_os = "linux") { std::env::var_os("APPIMAGE") } else { None };
        image.map(Into::into).or_else(|| std::env::current_exe().ok()).unwrap_or_else(|| "nervedeck-app".into())
    });
    &FILE
}

/// Read the user's data and get everything ready that a window shows. Nothing acts for the user yet.
pub fn prepare(app: &Host) {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    std::thread::spawn(cmd_system::repair_autostart);

    // Seed the shipped defaults on first run (byte copy, no parsing).
    if let Err(e) = config::ensure_defaults() {
        log::warn!("Failed to seed default config: {e}");
    }

    app_log::attach(app.clone());
    appearance::start(app);
    app.plugins.init(app.clone());
    signals::init(app);

    // Before anything reads the profiles or the devices.
    move_old_overlay();

    // Load profiles into the in-memory store immediately (before any
    // webview loads) so execute_slice has data from the very first open.
    if let Ok(text) = config::read_profiles() {
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) {
            // Icons from the icon-pack era become Lucide names / custom files.
            if cmd_icons::migrate_icons_in(&mut v) {
                if let Err(e) = config::write_profiles(&v.to_string()) {
                    log::warn!("Failed to save migrated icons: {e}");
                }
            }
            app.profiles.replace(v);
        }
    }

    // Load the plugin catalog before the window renders, so `get_plugins`
    // is populated on first render, then start every plugin that has
    // placed instances (the rest start lazily on first use).
    app.plugins.reload();

    // Settings → "Don't let built-in actions read the selection or clipboard".
    nervedeck_core::placeholders::set_private(config::settings_json()["private_context"].as_bool().unwrap_or(false));
}

/// The window and the tray are there: act for the user, if they accepted the terms, and look for updates.
pub fn begin(app: &Host) {
    terms::refresh_services(app);
    updates::init(app);
}

#[cfg(test)]
mod profile_doc_tests {
    use super::*;
    use serde_json::json;

    /// A reader keeps the document it took, whatever is saved after.
    #[test]
    fn edits_from_several_threads_are_all_kept() {
        let store = ProfileDoc::default();
        store.replace(serde_json::json!(0));
        std::thread::scope(|threads| {
            for _ in 0..4 {
                threads.spawn(|| {
                    for _ in 0..500 {
                        store.edit(|doc| Ok(*doc = (doc.as_u64().unwrap() + 1).into())).unwrap();
                    }
                });
            }
        });
        assert_eq!(*store.snapshot(), 2000);
        assert!(store.edit(|doc| { *doc = 0.into(); Err("no".into()) }).is_err());
        assert_eq!(*store.snapshot(), 2000, "a refused edit changes nothing");
    }

    #[test]
    fn a_snapshot_is_not_changed_by_a_later_save() {
        let store = ProfileDoc::default();
        assert!(store.snapshot().is_null());
        store.replace(json!({ "deck_profiles": [{ "id": "a" }] }));
        let before = store.snapshot();
        let old = store.replace(json!({ "deck_profiles": [{ "id": "b" }] }));
        assert_eq!(before["deck_profiles"][0]["id"], "a");
        assert!(Arc::ptr_eq(&before, &old), "the one it replaces is the one readers hold");
        assert_eq!(store.snapshot()["deck_profiles"][0]["id"], "b");
    }

    /// Readers during saves see a whole document, never a mix of two: every profile of one
    /// document carries that document's number.
    #[test]
    fn readers_during_saves_see_one_whole_document() {
        let make = |n: u64| json!({ "n": n, "deck_profiles": (0..20).map(|i| json!({ "id": i, "n": n })).collect::<Vec<_>>() });
        let store = Arc::new(ProfileDoc::default());
        store.replace(make(0));
        let writer = {
            let store = store.clone();
            std::thread::spawn(move || {
                for n in 1..2000 {
                    store.replace(make(n));
                }
            })
        };
        while !writer.is_finished() {
            let doc = store.snapshot();
            let n = &doc["n"];
            assert!(doc["deck_profiles"].as_array().unwrap().iter().all(|p| &p["n"] == n), "one document");
        }
        writer.join().unwrap();
    }
}
