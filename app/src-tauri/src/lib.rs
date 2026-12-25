//! NerveDeck — Tauri v2 backend.
//!
//! The backend does a handful of narrow jobs:
//!   1. Action executor   — `execute_slice` runs one or more actions from a
//!      named slice; the backend resolves the action from the profile store and
//!      handles both native (built-in fast path) and external (WebSocket) dispatch.
//!   2. File writer        — `save_settings` / `save_profiles` write raw text.
//!   3. File reader        — `get_settings` / `get_profiles` return raw text.
//!   4. Overlay launcher   — the engine thread shows the overlay on the trigger.
//!   5. Plugin host         — spawns/persists plugins, forwards invokes over the
//!      websocket, and holds an in-memory (never on disk) runtime-state cache
//!      that plugins own and report into.
//!
//! Profiles JSON is now also held in memory (ProfileStore) so `execute_slice`
//! can look up any slice without the UI having to compile or route actions.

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
#[allow(dead_code)] // the switch from the engine to this is a commit of its own
mod on_demand;
mod terms;
mod volume_watch;
mod engine;
mod icon_assets;
mod cmd_icon_packs;
mod phone_push;
mod icon_extract;
#[cfg(target_os = "linux")]
mod overlay_socket;
#[cfg(target_os = "linux")]
mod linux_window;

/// Linux: `nervedeck-app --overlay…` hands its command to the running app and
/// exits (see `overlay_socket`). Called first in `main`.
#[cfg(target_os = "linux")]
pub fn forward_overlay_command() -> Option<i32> {
    overlay_socket::forward_from_args()
}

/// `nervedeck-app mcp`: serve MCP on stdio (mcp.rs). `None` for a normal launch.
pub fn mcp_server() -> Option<i32> {
    mcp::run_from_args()
}
mod mcp;
#[cfg(target_os = "macos")]
mod macos_window;
mod native_compiler;
#[cfg(target_os = "windows")]
mod win_startup;
mod updates;
mod plugins;
mod noise_link;
mod mdns;
mod reach;
mod wake;
mod web_clients;
mod plugin_host;
mod cmd_actions;
mod cmd_config;
mod cmd_overlay;
mod cmd_icons;
mod cmd_plugins;
mod cmd_profiles;
mod cmd_system;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nervedeck_core::{config, execute, get_system_volume};
use nervedeck_input::InputBackend;
use tauri::{
    http::{header::CONTENT_TYPE, Request, Response, StatusCode},
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager,
};

use crate::plugins::{safe_join_plugin_path, PluginManager};
use crate::web_clients::{ApprovalOutcome, WebClients};
use crate::plugin_host::{ControlBus, Context, PluginHost, StateCache};
pub(crate) use crate::cmd_actions::*;
pub(crate) use crate::cmd_system::*;

use nervedeck_input::PlatformInputBackend;

/// Monotonic counter for websocket invoke `request_id`s (correlates an invoke
/// with its `ack`). No `uuid` dependency needed — a per-process counter is
/// unique for the app's lifetime, which is all correlation requires.
static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_request_id() -> String {
    REQUEST_SEQ.fetch_add(1, Ordering::Relaxed).to_string()
}

// ── Threads and async runtimes ──────────────────────────────────────────────

/// Worker threads of Tauri's shared runtime. Tokio's default is one per CPU thread, and
/// the backend's async work (IPC replies, downloads) is light; the blocking commands hand
/// their worker over (see [`blocking`]), so a few are enough.
const TAURI_WORKERS: usize = 4;
/// Worker threads of each local server's runtime (LAN gateway, companion hub, control API).
const SERVICE_WORKERS: usize = 2;

/// Give Tauri a small runtime instead of its default one-worker-per-CPU (32 threads on a
/// 32-thread CPU, idle almost always). Must run before anything touches
/// `tauri::async_runtime`.
fn install_async_runtime() {
    let workers = std::thread::available_parallelism().map_or(TAURI_WORKERS, |n| n.get().min(TAURI_WORKERS));
    match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .thread_name("nervedeck-async")
        .enable_all()
        .build()
    {
        Ok(rt) => {
            // Lives as long as the process, as Tauri's own default runtime would.
            let rt: &'static tokio::runtime::Runtime = Box::leak(Box::new(rt));
            tauri::async_runtime::set(rt.handle().clone());
        }
        Err(e) => log::warn!("Could not build the async runtime, using Tauri's default: {e}"),
    }
}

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

/// Run blocking work (a file dialog, a wait on a plugin, a workflow's delays) from a command
/// Tauri runs as a task: `#[tauri::command(async)]` on a plain `fn` runs it on a runtime
/// worker. `block_in_place` hands that worker's other tasks to another thread first, so the
/// small runtime never runs out of workers. Elsewhere (a plain thread, a single-threaded
/// runtime) `f` just runs.
pub(crate) fn blocking<T>(f: impl FnOnce() -> T) -> T {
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
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        log::error!("PANIC: {info}\n{}", std::backtrace::Backtrace::force_capture());
        log::logger().flush();
    }));
}

fn init_logging() {
    // Debug is allowed here and gated at runtime by Developer mode (app_log::set_debug).
    let default_filter = "warn,nervedeck_app_lib=debug,nervedeck_core=debug,nervedeck_input=debug,nervedeck_events=debug,nervedeck_icons=debug,ui=debug";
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
                    env!("CARGO_PKG_VERSION"),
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

/// In-memory copy of the deck profiles document — populated at startup and refreshed on
/// every `save_profiles`. The backend reads slices from this store at dispatch
/// time so the UI only needs to send `(menu_id, slice_id)`.
pub type ProfileStore = Arc<ProfileDoc>;

/// The deck profiles document as one shared snapshot. A reader takes the `Arc` (a pointer copy) and
/// reads it as long as it likes, however many saves happen meanwhile; a save replaces the `Arc`, never
/// edits the document in place. So an intent, a state push or a connect no longer copy the whole deck.
#[derive(Default)]
pub struct ProfileDoc {
    current: Mutex<Arc<serde_json::Value>>,
}

impl ProfileDoc {
    /// The document now.
    pub fn snapshot(&self) -> Arc<serde_json::Value> {
        Arc::clone(&self.current.lock().unwrap())
    }

    /// Make `doc` the document; the one it replaces.
    pub fn replace(&self, doc: serde_json::Value) -> Arc<serde_json::Value> {
        std::mem::replace(&mut *self.current.lock().unwrap(), Arc::new(doc))
    }
}

/// In-memory overlay state, separate from the deck's `ProfileStore`: the index
/// (loaded at startup) plus every profile tree loaded since (on open or edit).
#[derive(Default)]
pub struct OverlayStore {
    pub index: Mutex<serde_json::Value>,
    pub profiles: Mutex<HashMap<String, Arc<serde_json::Value>>>,
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16)? as u8;
                let lo = (bytes[i + 2] as char).to_digit(16)? as u8;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn guess_content_type(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
    {
        Some(ext) => match ext.as_str() {
            "html" | "htm" => "text/html; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "json" => "application/json; charset=utf-8",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "ico" => "image/x-icon",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        },
        None => "application/octet-stream",
    }
}

fn text_response(status: StatusCode, body: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(body.as_bytes().to_vec())
        .unwrap()
}

fn handle_plugin_asset_request(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(raw_path) = request.uri().path().strip_prefix('/') else {
        return text_response(StatusCode::BAD_REQUEST, "missing plugin asset path");
    };
    let Some(decoded_path) = percent_decode(raw_path) else {
        return text_response(StatusCode::BAD_REQUEST, "invalid percent-encoding");
    };
    let mut parts = decoded_path.splitn(2, '/');
    let Some(plugin_id) = parts.next().filter(|s| !s.is_empty()) else {
        return text_response(StatusCode::BAD_REQUEST, "missing plugin id");
    };
    let Some(relative_path) = parts.next().filter(|s| !s.is_empty()) else {
        return text_response(StatusCode::BAD_REQUEST, "missing plugin-relative path");
    };

    let mgr = app.state::<Arc<PluginManager>>();
    let Some((_, plugin_dir)) = mgr.lookup(plugin_id) else {
        return text_response(StatusCode::NOT_FOUND, "plugin not found");
    };
    let Some(asset_path) = safe_join_plugin_path(&plugin_dir, relative_path) else {
        return text_response(StatusCode::BAD_REQUEST, "invalid plugin asset path");
    };
    file_response(&asset_path)
}

fn file_response(path: &std::path::Path) -> Response<Vec<u8>> {
    if !path.is_file() {
        return text_response(StatusCode::NOT_FOUND, "asset not found");
    }
    match std::fs::read(path) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, guess_content_type(path))
            .body(bytes)
            .unwrap(),
        Err(e) => text_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to read asset: {e}"),
        ),
    }
}

/// A user overlay theme's files: `/<theme id>/<path>` under `overlay/themes`.
fn handle_overlay_theme_request(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let decoded = request.uri().path().strip_prefix('/').and_then(percent_decode);
    let Some((id, relative)) = decoded.as_deref().and_then(|p| p.split_once('/')) else {
        return text_response(StatusCode::BAD_REQUEST, "expected /<theme>/<path>");
    };
    if !nervedeck_core::overlay::is_valid_profile_id(id) {
        return text_response(StatusCode::BAD_REQUEST, "invalid theme id");
    }
    let Ok(dir) = nervedeck_core::overlay_themes::themes_dir() else {
        return text_response(StatusCode::INTERNAL_SERVER_ERROR, "no themes folder");
    };
    match safe_join_plugin_path(&dir.join(id).to_string_lossy(), relative) {
        Some(path) => file_response(&path),
        None => text_response(StatusCode::BAD_REQUEST, "invalid theme asset path"),
    }
}

// ── Config window ───────────────────────────────────────────────────────────

/// The config window's design size, which is also its minimum: sidebar, canvas, item settings and
/// right panel fit it without reflowing (LAYOUT in components/shell.jsx).
const MAIN_W: f64 = 1280.0;
const MAIN_H: f64 = 800.0;
/// A bigger window shows the same content larger, up to this zoom; past it, it shows more.
const MAIN_MAX_ZOOM: f64 = 1.5;

/// The page zoom for a window of `w` × `h` logical px. Below 1 only where the window can't have
/// its design size (a small screen, a tiling window manager).
fn main_zoom(w: f64, h: f64) -> f64 {
    (w / MAIN_W).min(h / MAIN_H).min(MAIN_MAX_ZOOM)
}

/// Zoom the config window's page to the window's size.
fn scale_to_window(win: &tauri::WebviewWindow) {
    let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) else { return };
    if size.width == 0 || size.height == 0 {
        return; // minimised
    }
    let size = size.to_logical::<f64>(scale);
    let _ = win.set_zoom(main_zoom(size.width, size.height));
}

/// The config window, created on first open. Closing it destroys the webview
/// (freeing its memory); only the backend, tray and overlay stay resident.
pub(crate) fn ensure_main_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window("main") {
        return Some(win);
    }
    let win = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title("NerveDeck")
        .inner_size(MAIN_W, MAIN_H)
        .min_inner_size(MAIN_W, MAIN_H)
        .resizable(true)
        .center()
        .visible(false)
        .disable_drag_drop_handler();
    // Window buttons always come from the OS. macOS: the traffic lights sit
    // over a transparent window with the Sidebar material behind the web
    // sidebar, matching tauri.macos.conf.json (which creates the first
    // instance). Windows/Linux: the system title bar.
    #[cfg(target_os = "macos")]
    let win = win
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(20.0, 22.0))
        .transparent(true)
        .effects(
            tauri::window::EffectsBuilder::new()
                .effect(tauri::window::Effect::Sidebar)
                .state(tauri::window::EffectState::FollowsWindowActiveState)
                .build(),
        );
    #[cfg(not(target_os = "macos"))]
    let win = win.decorations(true);
    let win = win
        .build()
        .map_err(|e| log::warn!("Failed to create config window: {e}"))
        .ok()?;
    fit_to_monitor(&win);
    scale_to_window(&win);
    let app_c = app.clone();
    let win_c = win.clone();
    win.on_window_event(move |ev| match ev {
        tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. } => scale_to_window(&win_c),
        tauri::WindowEvent::Destroyed => {
            deck_views::close_editors(&app_c);
            #[cfg(target_os = "macos")]
            macos_window::set_dock_visible(&app_c, false);
        }
        _ => {}
    });
    Some(win)
}

/// On a screen too small for the design size (its work area), shrink the window and its minimum in
/// proportion, then re-center; the page zooms out to match.
fn fit_to_monitor(win: &tauri::WebviewWindow) {
    let Ok(Some(m)) = win.current_monitor() else { return };
    let area = m.work_area().size.to_logical::<f64>(m.scale_factor());
    if area.width <= 0.0 || area.height <= 0.0 {
        return;
    }
    // 95%: room for the system's title bar and borders.
    let k = main_zoom(area.width * 0.95, area.height * 0.95);
    if k >= 1.0 {
        return;
    }
    let size = tauri::LogicalSize::new(MAIN_W * k, MAIN_H * k);
    let _ = win.set_min_size(Some(size));
    let _ = win.set_size(size);
    let _ = win.center();
}

/// Show and focus the config window (on macOS the Dock icon comes with it).
pub(crate) fn show_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    macos_window::show_main_window(app);
    #[cfg(not(target_os = "macos"))]
    if let Some(win) = ensure_main_window(app) {
        let _ = win.unminimize();
        let _ = win.show();
        // Windows refuses to foreground a window from a background process
        // (the relaunch is handled here, not by the user's click); a brief
        // always-on-top toggle reliably raises it.
        let _ = win.set_always_on_top(true);
        let _ = win.set_always_on_top(false);
        let _ = win.set_focus();
        #[cfg(target_os = "linux")]
        linux_window::raise_main_window(app);
    }
}

/// Everything that acts on the user's behalf: plugin processes, the LAN
/// gateway, global input and the engine. Started once, and only after the
/// terms are accepted (see `terms.rs`).
static SERVICES_STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `start_services` ran: plugins, the gateways and the control API may act for the user.
pub(crate) fn services_started() -> bool {
    SERVICES_STARTED.load(Ordering::SeqCst)
}

pub(crate) fn start_services(app: &AppHandle) {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        SERVICES_STARTED.store(true, Ordering::SeqCst);
        push_plugin_instances_from_profiles(app);
        plugin_host::start_reaper(app.clone());
        // ── Companion hub (loopback only; see companion_hub.rs) ─────────
        if let Ok(dir) = config::config_dir() {
            let side = Arc::new(plugin_host::HubSide(app.clone()));
            if let Some(hub) = companion_hub::start(side, &dir, env!("CARGO_PKG_VERSION")) {
                app.manage(hub);
            }
            // ── External control API (off unless controlApi.enabled) ─────
            let settings = config::settings_json();
            let backend = Arc::new(control_api::AppBackend(app.clone()));
            if let Some(api) = control_api::start(backend, &dir, env!("CARGO_PKG_VERSION"), &settings) {
                app.manage(api);
            }
        }
        // ── Control gateway (LAN, for the phone app; off when Settings turns it off) ──
        control_gateway::set_running(app, control_gateway::enabled_in(&config::settings_json()));

        // Boot the native input backend + launcher engine.
        // Read the trigger from settings.json now so the backend is armed
        // correctly before any webview loads — this eliminates the "press
        // twice" race where TriggerUp closes the overlay immediately because
        // the mode was still Hold (the default) while JS hadn't yet called
        // arm_trigger.
        {
            // Unbounded so a release (TriggerUp/MouseButtonUp/…) is never dropped;
            // mouse moves are coalesced in the backend, so it can't grow.
            let (tx, rx) = crossbeam_channel::unbounded::<nervedeck_input::InputEvent>();
            let b = PlatformInputBackend::new(tx);
            // Non-fatal: the deck, actions and config window still work
            // without global input (e.g. a missing macOS permission).
            if let Err(e) = b.start() {
                log::error!("Input backend failed to start, overlay keybinds disabled: {e:#}");
            }
            app.manage(Arc::new(b));

            engine::run(rx, app.clone());
            #[cfg(target_os = "linux")]
            overlay_socket::start(app.clone());

            // Arm with real values from the saved profiles now that the backend
            // is registered in app state. This runs before any webview loads.
            cmd_overlay::arm_overlay_triggers(app);
            engine::ensure_overlay_window(app, true);
            engine::spawn_overlay_recycler(app);
        }


    });
}

// ── App entry point ───────────────────────────────────────────────────────────

pub fn run() {
    // A test folder that can't be used must not fall back to anything: stop before touching data.
    if let Err(e) = config::config_dir() {
        eprintln!("NerveDeck can't use its data folder: {e:#}");
        std::process::exit(2);
    }
    // The id names the "already running" check and the web view's folder.
    let mut context = tauri::generate_context!();
    context.config_mut().identifier.push_str(&config::instance_suffix());
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    limit_malloc_arenas();
    #[cfg(target_os = "linux")]
    linux_window::prepare_environment();
    init_logging();
    install_panic_hook();
    install_async_runtime();

    // Runtime slice states live ONLY in memory — plugins own them and report
    // them on (re)connect, so an on-disk copy would just go stale. Start empty.
    let initial_states: StateCache = std::sync::Mutex::new(std::collections::HashMap::new());

    // Shared websocket plugin registry.
    let ws_state = Arc::new(PluginHost::default());
    // Plugin process manager (running children + loaded catalog).
    let plugin_mgr = Arc::new(PluginManager::default());
    // In-memory profile store — pre-loaded from disk at startup, refreshed on save.
    let profile_store: ProfileStore = Arc::new(ProfileDoc::default());
    // Control gateway event bus: every backend event is also broadcast here so
    // connected external WS clients receive the same events as the Tauri UI.
    let (bus_tx, _) = tokio::sync::broadcast::channel::<String>(256);
    let control_bus: ControlBus = Arc::new(bus_tx);
    let web_clients = Arc::new(WebClients::default());

    tauri::Builder::default()
        // tao's own Raw Input keyboard/mouse registration (for device events
        // we never use) stops our low-level keyboard hook from being called
        // while one of our windows is focused.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .on_window_event(|_window, _event| {
            // Linux: a closed window must also end its WebKit web process.
            #[cfg(target_os = "linux")]
            linux_window::on_window_event(_window, _event);
        })
        .register_uri_scheme_protocol("nervedeck-plugin", |ctx, request| {
            handle_plugin_asset_request(ctx.app_handle(), &request)
        })
        // Custom icons by URL, so the webviews load (and cache) them instead of base64 text.
        .register_uri_scheme_protocol("nervedeck-icon", |_ctx, request| {
            let decoded = request.uri().path().strip_prefix('/').and_then(percent_decode);
            // `/~/<id>.png`: a processed icon (icon_assets), content-addressed so it never changes.
            let processed = decoded.as_deref().and_then(|v| v.strip_prefix("~/")).map(|id| {
                icon_assets::png_for(id.trim_end_matches(".png")).map(|png| ((*png).clone(), "image/png")).ok_or(404u16)
            });
            let immutable = processed.is_some();
            let result = processed.unwrap_or_else(|| decoded.as_deref().ok_or(400u16).and_then(|v| cmd_icons::icon_response(v, request.uri().query())));
            let mut response = match result {
                Ok((bytes, mime)) => Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, mime)
                    // A processed icon's id is its content; a file icon can be replaced in place
                    // (an app icon re-extracted): revalidate.
                    .header(tauri::http::header::CACHE_CONTROL, if immutable { "public, max-age=31536000, immutable" } else { "no-cache" })
                    .body(bytes)
                    .unwrap_or_else(|_| text_response(StatusCode::INTERNAL_SERVER_ERROR, "response")),
                Err(code) => text_response(StatusCode::from_u16(code).unwrap_or(StatusCode::NOT_FOUND), "icon not found"),
            };
            // The overlay reads an icon's border pixels (iconBackdrop.js), so it must be CORS-readable.
            response
                .headers_mut()
                .insert(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, tauri::http::HeaderValue::from_static("*"));
            response
        })
        .register_uri_scheme_protocol("nervedeck-overlay-theme", |_ctx, request| {
            // The page (tauri.localhost, or localhost:3000 in dev) fetches theme.json from this
            // origin, so the read-only theme files must be CORS-readable.
            let mut response = handle_overlay_theme_request(&request);
            response
                .headers_mut()
                .insert(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, tauri::http::HeaderValue::from_static("*"));
            response
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A second instance tried to launch — bring the existing config window
            // to the front instead of opening a duplicate. A second login entry
            // (--autostart) must not pop the window.
            if args.iter().any(|a| a == "--autostart" || a.starts_with("--overlay")) {
                return;
            }
            show_main_window(app);
        }))
        .manage(engine::OverlayControl::default())
        .manage(initial_states)
        .manage(Arc::clone(&ws_state))
        .manage(Arc::clone(&plugin_mgr))
        .manage(Arc::new(companion_state::CompanionStates::default()))
        .manage(Arc::clone(&profile_store))
        .manage(Arc::clone(&control_bus))
        .manage(Arc::clone(&web_clients))
        .manage(Arc::new(deck_views::DeckViews::default()))
        .manage(Arc::new(plugin_devices::PluginDevices::default()))
        .manage(OverlayStore::default())
        .manage(GatewayState::default())
        .setup(move |app| {
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            std::thread::spawn(cmd_system::repair_autostart);

            // Seed the shipped defaults on first run (byte copy, no parsing).
            if let Err(e) = config::ensure_defaults() {
                log::warn!("Failed to seed default config: {e}");
            }

            app_log::attach(app.handle().clone());
            icon_assets::attach(app.handle().clone());
            plugin_mgr.init(app.handle().clone());
            signals::init(app.handle());

            match nervedeck_core::overlay::read_overlay_index() {
                Ok(index) => *app.state::<OverlayStore>().index.lock().unwrap() = index,
                Err(e) => log::warn!("Failed to read overlay index: {e:#}"),
            }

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
                    app.state::<ProfileStore>().replace(v);
                }
            }

            // Load the plugin catalog before the webviews render so `get_plugins`
            // is populated on first render, then start every plugin that has
            // placed instances (the rest start lazily on first use). The built-in
            // OS tools plugin is installed from the app's own copy first.
            plugin_mgr.reload();

            // When launched with --autostart (Windows login startup entry), or
            // when the user has enabled "Start minimized" in Settings, start in
            // tray-only mode — don't show the config window until the user
            // explicitly opens it from the tray.
            let settings = config::settings_json();
            let start_minimized = settings["start_minimized"].as_bool().unwrap_or(false);
            // Settings → "Don't let built-in actions read the selection or clipboard".
            nervedeck_core::placeholders::set_private(settings["private_context"].as_bool().unwrap_or(false));
            let started_by_login = std::env::args().any(|a| a == "--autostart");
            // Linux: without the AppIndicator library there's no tray to come back
            // from, so never start hidden (a relaunch shows the window too).
            #[cfg(target_os = "linux")]
            let has_tray = linux_window::tray_available();
            #[cfg(not(target_os = "linux"))]
            let has_tray = true;
            let start_hidden = has_tray && (started_by_login || start_minimized);
            // Hidden start: the config window isn't created until it's opened.
            if start_hidden {
                #[cfg(target_os = "macos")]
                macos_window::set_dock_visible(app.handle(), false);
            } else {
                show_main_window(app.handle());
            }

            // System-tray menu: Show Config | Quit
            let show_item = MenuItem::with_id(app, "show", "Show Config", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            if has_tray {
                TrayIconBuilder::new()
                    .icon(app.default_window_icon().unwrap().clone())
                    .menu(&menu)
                    // Left-click opens the config window; the menu is on right-click.
                    .show_menu_on_left_click(false)
                    .tooltip("NerveDeck")
                    .on_tray_icon_event(|tray, ev| {
                        // Left-click on tray icon → show config window
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = ev
                        {
                            show_main_window(tray.app_handle());
                        }
                    })
                    .on_menu_event(|app, ev| match ev.id.as_ref() {
                        "show" => show_main_window(app),
                        "quit" => app.exit(0),
                        _ => {}
                    })
                    .build(app)?;
            }

            terms::refresh_services(app.handle());
            updates::init(app.handle());

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            cmd_config::get_settings,
            cmd_config::get_profiles,
            cmd_config::save_settings,
            cmd_config::save_profiles,
            cmd_config::get_profile_types,
            cmd_config::get_deck_index,
            cmd_config::get_deck_profile,
            cmd_config::save_deck_profile,
            cmd_config::save_deck_index,
            cmd_config::delete_deck_profile,
            cmd_config::load_notifications,
            cmd_overlay::get_overlay_index,
            cmd_overlay::get_overlay_profile,
            cmd_overlay::save_overlay_profile,
            cmd_overlay::save_overlay_index,
            cmd_overlay::delete_overlay_profile,
            cmd_overlay::execute_overlay_item,
            cmd_overlay::list_overlay_themes,
            cmd_overlay::import_overlay_theme,
            cmd_profiles::export_profiles,
            cmd_profiles::import_profiles,
            cmd_overlay::delete_overlay_theme,
            cmd_overlay::fetch_overlay_theme_registry,
            cmd_overlay::install_overlay_theme,
            cmd_overlay::overlay_ready,
            cmd_overlay::overlay_close,
            cmd_overlay::overlay_warp_pointer,
            cmd_overlay::reload_overlay_window,
            cmd_overlay::open_overlay_devtools,
            cmd_config::save_notifications,
            cmd_actions::report_instance_error,
            cmd_actions::clear_error,
            cmd_actions::get_states,
            deck_views::overlay_view_open,
            deck_views::overlay_view_close,
            deck_views::deck_preview_open,
            deck_views::deck_preview_close,
            deck_views::deck_preview_art,
            icon_assets::resolve_icons,
            cmd_system::foreground_app_name,
            cmd_system::check_match_pattern,
            cmd_system::capture_binding,
            cmd_system::cancel_capture_binding,
            cmd_system::get_platform,
            cmd_system::get_input_permissions,
            cmd_system::request_input_permissions,
            cmd_system::open_permission_settings,
            cmd_plugins::get_plugins,
            cmd_plugins::list_plugins,
            cmd_plugins::install_plugin,
            cmd_plugins::pick_and_install_plugin,
            cmd_plugins::pick_and_load_unpacked,
            cmd_plugins::plugin_open_settings,
            cmd_plugins::plugin_settings_url,
            cmd_plugins::fetch_plugin_registry,
            cmd_plugins::fetch_registry_readme,
            cmd_plugins::install_registry_plugin,
            cmd_plugins::fetch_openaction_catalogue,
            cmd_plugins::install_openaction_plugin,
            cmd_plugins::remove_plugin,
            cmd_plugins::get_plugin_statuses,
            companion_state::get_plugin_companions,
            cmd_plugins::get_plugin_log,
            cmd_plugins::get_plugin_readme,
            cmd_plugins::restart_plugin_process,
            cmd_plugins::stop_plugin_process,
            signals::list_signals,
            signals::read_signal,
            cmd_icons::list_installed_apps,
            cmd_icons::get_icons_for_refs,
            cmd_icons::list_icons,
            cmd_icon_packs::list_icon_packs,
            cmd_icon_packs::install_icon_pack,
            cmd_icon_packs::remove_icon_pack,
            cmd_icons::pick_and_import_icon,
            cmd_icons::import_base64_icon,
            cmd_icons::import_url_icon,
            cmd_icons::pick_shortcut_file,
            cmd_icons::extract_app_icon,
            cmd_icons::fetch_url_favicon,
            cmd_icons::resolve_shortcut,
            cmd_system::get_autostart,
            cmd_system::get_mcp_setup,
            cmd_system::set_autostart,
            terms::get_terms_status,
            terms::start_after_terms,
            cmd_system::open_logs_folder,
            cmd_system::open_external,
            app_log::log_ui,
            app_log::read_app_log,
            app_log::save_app_log,
            cmd_system::get_diagnostics,
            cmd_system::get_gateway_info,
            cmd_system::list_web_clients,
            cmd_system::approve_web_client,
            cmd_system::deny_web_client,
            cmd_system::revoke_web_client,
            cmd_system::set_web_client_deck,
            cmd_system::list_plugin_devices,
            cmd_system::set_plugin_device_enabled,
            cmd_system::set_plugin_device_background,
            cmd_system::get_plugin_device_background,
            cmd_system::rename_plugin_device,
            cmd_system::set_plugin_device_deck,
            cmd_system::forget_plugin_device,
            cmd_system::rename_web_client,
            cmd_system::set_device_background,
            cmd_system::get_device_background,
            updates::get_update_status,
            updates::check_for_update,
            updates::apply_update,
            updates::move_to_applications,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|_app, _event| {
            // Closing the last window (the config window before the overlay exists)
            // must not quit: NerveDeck lives in the tray. Tray "Quit" passes a code.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = &_event {
                api.prevent_exit();
            }
            // A downloaded macOS update is applied on quit.
            if let tauri::RunEvent::Exit = _event {
                updates::on_exit(_app);
            }
            // Dock icon clicked while the config window is hidden.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main_window(_app);
            }
        });
}

#[cfg(test)]
mod profile_doc_tests {
    use super::*;
    use serde_json::json;

    /// A reader keeps the document it took, whatever is saved after.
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
