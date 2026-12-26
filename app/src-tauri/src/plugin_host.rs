//! Plugin host: the connection table of the running Stream Deck plugins, the state cache they write
//! to, and the helpers that move state to the screens.
//!
//! The host's model **is** the Stream Deck contract. A plugin registers over the WebSocket
//! (`plugin_runtime.rs`, one session per plugin); this module holds what the rest of the app needs
//! from it: which plugins are connected (a channel of [`Cmd`]s the runtime turns into
//! `willAppear` / `keyDown` / `dialRotate` / `deviceEvent`), the placed contexts of each plugin
//! (`Context`), and the in-memory state every `setTitle` / `setImage` / `setState` /
//! `setFeedback` / `showAlert` lands in (`StateCache`). There are no frames, no acks and no
//! timeouts of the host's own: like on a Stream Deck, a key press is an event, not a request.

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use log::{info, warn};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::broadcast;

use crate::plugins::PluginManager;

/// Broadcast channel carrying backend→UI events as JSON `{ "event", "payload" }`
/// for the LAN control gateway.
pub type ControlBus = Arc<broadcast::Sender<String>>;

/// What the host tells a connected plugin's runtime to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Cmd {
    /// The placed contexts changed (every action placed in a profile, on screen or not).
    Sync(Vec<Context>),
    /// The contexts some client shows now, of every plugin: `willAppear` for those that came on
    /// screen, `willDisappear` for those that left the last one. Which client, and how many, is
    /// never told to a plugin.
    Visible(Arc<HashSet<String>>),
    /// A press on a context. `trigger` is `press` (down then up), `down`, `up`, `left` or `right`
    /// (`ticks` is how far a dial turned): `keyDown`/`keyUp` for a key, `dialDown`/`dialUp`/
    /// `dialRotate` for a dial.
    Press { instance_id: String, trigger: String, ticks: i64 },
    /// What a plugin device's deck shows (`deviceEvent`, the devices extension).
    Device(serde_json::Value),
    /// Close the connection.
    Shutdown,
}

fn is_gateway_event(event: &str) -> bool {
    nervedeck_link_protocol::events::spec(event).is_some_and(|e| e.bus)
}

/// Emit a Tauri event to all webviews and, if it is a gateway event, fan it
/// out to connected control-gateway clients via the ControlBus.
pub fn bus_emit<S: serde::Serialize>(app: &AppHandle, event: &str, payload: S) {
    let _ = app.emit(event, &payload);
    if !is_gateway_event(event) {
        return;
    }
    if let Some(bus) = app.try_state::<ControlBus>() {
        if let Ok(json) = serde_json::to_string(&serde_json::json!({
            "event":   event,
            "payload": payload,
        })) {
            let _ = bus.send(json);
        }
    }
}

/// Show a notification in the config window (`plugin-notice`). `action` is an
/// optional button the UI renders, e.g. `"run_setup"`.
pub fn notify(app: &AppHandle, level: &str, plugin: &str, message: String, action: Option<&str>) {
    let _ = app.emit(
        "plugin-notice",
        serde_json::json!({ "level": level, "plugin": plugin, "message": message, "action": action }),
    );
}

/// Publish a host event to the Control API clients that subscribed to it.
pub fn emit_plugin_event<P: Serialize>(app: &AppHandle, event: &str, payload: P) {
    let Ok(payload) = serde_json::to_value(payload) else { return };
    // Control API clients subscribe to the same host events.
    if let Some(api) = app.try_state::<Arc<crate::control_api::ControlApi>>() {
        api.publish(event, &payload);
    }
}

/// The companion hub's way to the plugins. The hub is kept for the extension that will let a
/// Stream Deck plugin take companions; until then no plugin accepts one and nothing is sent.
pub struct HubSide(pub AppHandle);

impl crate::companion_hub::PluginSide for HubSide {
    fn accepts(&self, _plugin: &str) -> bool {
        false
    }
    fn event(&self, _plugin: &str, event: &str, _payload: serde_json::Value) {
        if event == nervedeck_protocol::events::COMPANION_CONNECTED || event == nervedeck_protocol::events::COMPANION_DISCONNECTED {
            crate::companion_state::changed(&self.0);
        }
    }
}

/// One placed action (a Stream Deck *context*) a plugin should know about: the host's id for it
/// (what the plugin calls the context), the catalog action it runs and the settings it was given.
#[derive(Debug, Clone, PartialEq)]
pub struct Context {
    pub id: String,
    pub action_id: String,
    pub settings: serde_json::Value,
    /// The title the user gave it and whether it is shown (`titleParametersDidChange`).
    pub title: String,
    pub show_title: bool,
    /// A step of a multi-action.
    pub multi: bool,
}

/// How long a press waits for a just-spawned plugin to register before the plugin is reported offline.
pub const REGISTER_GRACE: Duration = Duration::from_secs(3);
/// `log.txt` rotates to `log.1.txt` past this size (two files kept).
const LOG_ROTATE_BYTES: u64 = 1 << 20;

/// Runtime state for one instance — owned by the plugin, held only in memory. The type lives
/// with the one resolver that reads it (`nervedeck_core::deck_view`).
pub use nervedeck_core::deck_view::{Flash, SliceRuntime};

/// The in-memory runtime-state cache: instance_id → state+error. Never on disk.
pub type StateCache = Mutex<HashMap<String, SliceRuntime>>;

/// A plugin that has registered. `gen` identifies the process so a dying predecessor can never
/// tear down its successor.
struct Conn {
    gen: u64,
    tx: Sender<Cmd>,
}

/// A press held until its plugin has registered (see `PluginHost::send_press`).
struct QueuedPress {
    request_id: String,
    cmd: Cmd,
}

/// Connected plugins + per-plugin context lists + presses waiting for a starting plugin.
#[derive(Default)]
pub struct PluginHost {
    /// plugin id → its registered connection.
    conns: Mutex<HashMap<String, Conn>>,
    /// plugin id → its current context list. Survives restarts so the list is re-sent when a new
    /// process registers.
    instances: Mutex<HashMap<String, Vec<Context>>>,
    /// plugin id → presses sent before it had registered, flushed in order once it has.
    queued: Mutex<HashMap<String, Vec<QueuedPress>>>,
    /// plugin id → its running process id.
    pids: Mutex<HashMap<String, u32>>,
    /// The contexts on screen somewhere ([`Cmd::Visible`]).
    visible: Mutex<Arc<HashSet<String>>>,
}

impl PluginHost {
    /// The process of plugin `plugin`, while it runs.
    pub fn pid(&self, plugin: &str) -> Option<u32> {
        self.pids.lock().unwrap().get(plugin).copied()
    }

    /// Windows: let plugin `plugin`'s process bring a window to the front during the press that
    /// follows (Focus App, Switch to Window). Windows refuses `SetForegroundWindow` to a process
    /// that isn't in the foreground; NerveDeck just handled the user's press, so it may pass the
    /// right on. Elsewhere a no-op.
    pub fn allow_foreground(&self, plugin: &str) {
        #[cfg(target_os = "windows")]
        if let Some(pid) = self.pid(plugin) {
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid) };
        }
        #[cfg(not(target_os = "windows"))]
        let _ = plugin;
    }

    /// Send a command to a registered plugin. False if it isn't connected.
    pub fn send(&self, plugin: &str, cmd: Cmd) -> bool {
        self.conns.lock().unwrap().get(plugin).is_some_and(|c| c.tx.send(cmd).is_ok())
    }

    #[cfg(test)]
    fn is_ready(&self, plugin: &str) -> bool {
        self.conns.lock().unwrap().contains_key(plugin)
    }

    /// Send a press. If the plugin hasn't registered yet (just spawned) it is queued and sent in
    /// order on registration, and this returns false: the caller should `expire_queued` it after
    /// `REGISTER_GRACE` and report the plugin offline if it is still queued.
    pub fn send_press(&self, plugin: &str, cmd: Cmd, request_id: String) -> bool {
        // Check + queue under the `conns` lock so a concurrent registration can't flush the
        // queue between the two and strand this press.
        let guard = self.conns.lock().unwrap();
        if guard.get(plugin).is_some_and(|c| c.tx.send(cmd.clone()).is_ok()) {
            return true;
        }
        self.queued.lock().unwrap().entry(plugin.to_string()).or_default().push(QueuedPress { request_id, cmd });
        false
    }

    /// Send every press queued for `plugin` through its fresh connection (`conns` lock held).
    fn flush_queued(&self, plugin: &str, tx: &Sender<Cmd>) {
        for q in self.queued.lock().unwrap().remove(plugin).unwrap_or_default() {
            let _ = tx.send(q.cmd);
        }
    }

    /// Drop a still-queued press. True if it never reached the plugin.
    pub fn expire_queued(&self, plugin: &str, request_id: &str) -> bool {
        let mut queued = self.queued.lock().unwrap();
        let Some(list) = queued.get_mut(plugin) else { return false };
        let before = list.len();
        list.retain(|q| q.request_id != request_id);
        before != list.len()
    }

    /// Cache a plugin's context list. Returns false if it is unchanged.
    pub fn set_instances(&self, plugin: &str, mut instances: Vec<Context>) -> bool {
        instances.sort_by(|a, b| a.id.cmp(&b.id));
        let mut cache = self.instances.lock().unwrap();
        if cache.get(plugin) == Some(&instances) {
            return false;
        }
        cache.insert(plugin.to_string(), instances);
        drop(cache);
        wake_reaper(); // an idle plugin may have gained or lost its instances
        true
    }

    /// The cached context list for a plugin (clone; empty if none).
    pub fn instances_for(&self, plugin: &str) -> Vec<Context> {
        self.instances.lock().unwrap().get(plugin).cloned().unwrap_or_default()
    }

    /// Plugin `plugin`'s process `gen` registered: record the connection, send its contexts, then
    /// flush the presses that arrived while it was starting.
    pub fn on_ready(&self, plugin: &str, gen: u64, tx: &Sender<Cmd>) {
        let mut conns = self.conns.lock().unwrap();
        conns.insert(plugin.to_string(), Conn { gen, tx: tx.clone() });
        let _ = tx.send(Cmd::Sync(self.instances_for(plugin)));
        let _ = tx.send(Cmd::Visible(Arc::clone(&self.visible.lock().unwrap())));
        self.flush_queued(plugin, tx);
    }

    /// What is on screen changed: tell every connected plugin.
    pub fn set_visible(&self, visible: HashSet<String>) {
        let conns = self.conns.lock().unwrap();
        let mut held = self.visible.lock().unwrap();
        if **held == visible {
            return;
        }
        *held = Arc::new(visible);
        for c in conns.values() {
            let _ = c.tx.send(Cmd::Visible(Arc::clone(&held)));
        }
    }

    /// Process `gen` of `plugin` went away. Returns false (and does nothing) if a newer process
    /// already took over the connection.
    pub fn on_disconnect(&self, plugin: &str, gen: u64) -> bool {
        let mut conns = self.conns.lock().unwrap();
        match conns.get(plugin) {
            Some(c) if c.gen != gen => return false,
            Some(_) => {
                conns.remove(plugin);
            }
            None => {}
        }
        true
    }
}

// ── Shared cache mutation + emit ────────────────────────────────────────────

/// `slice-state` event payload: a full snapshot of one instance's cache entry.
#[derive(Clone, Serialize)]
pub struct SliceStatePayload {
    pub instance_id: String,
    pub state: Option<String>,
    pub error: Option<String>,
    pub label: Option<String>,
    pub icon: Option<Arc<str>>,
}

/// Mutate one instance's cache entry, then emit the resulting `slice-state`.
/// Every state/error write goes through here.
fn mutate_and_emit(app: &AppHandle, instance_id: &str, f: impl FnOnce(&mut SliceRuntime)) {
    let payload = if let Some(cache) = app.try_state::<StateCache>() {
        let mut guard = cache.lock().unwrap();
        let entry = guard.entry(instance_id.to_string()).or_default();
        f(entry);
        SliceStatePayload {
            instance_id: instance_id.to_string(),
            state: entry.state.clone(),
            error: entry.error.clone(),
            label: entry.label.clone(),
            icon: entry.icon.clone(),
        }
    } else {
        SliceStatePayload {
            instance_id: instance_id.to_string(),
            state: None,
            error: None,
            label: None,
            icon: None,
        }
    };
    bus_emit(app, "slice-state", payload);
    crate::deck_views::on_state(app, instance_id);
}

/// What a plugin did to one of its contexts (`setTitle`, `setImage`, `setState`, `setFeedback`,
/// `showAlert`), as the host applies it to the state the screens draw.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// `None` drops the pushed title: the item shows its own again.
    Title(Option<String>),
    /// `None` drops the pushed image.
    Image(Option<String>),
    State(usize),
    /// A dial's feedback value, 0–100.
    Level(f64),
    /// A dial's feedback text, where it has no bar.
    Value(String),
    /// `showOk` / `showAlert`.
    Flash(Flash),
}

/// How long `showOk` / `showAlert` stays on screen.
const FLASH_FOR: Duration = Duration::from_millis(1500);

/// Show `flash` on `instance_id`, then take it away. A newer one restarts the time.
fn flash(app: &AppHandle, instance_id: &str, flash: Flash) {
    static LATEST: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    LATEST.lock().unwrap().get_or_insert_default().insert(instance_id.to_owned(), n);
    mutate_and_emit(app, instance_id, move |r| r.flash = Some(flash));
    let (app, id) = (app.clone(), instance_id.to_owned());
    spawn_named("plugin-flash".into(), SMALL_STACK, move || {
        std::thread::sleep(FLASH_FOR);
        let latest = LATEST.lock().unwrap().as_ref().and_then(|m| m.get(&id).copied());
        if latest == Some(n) {
            mutate_and_emit(&app, &id, |r| r.flash = None);
        }
    });
}

/// Apply a plugin's `effect` on `instance_id` to the state cache and tell the screens.
pub fn apply(app: &AppHandle, instance_id: &str, effect: Effect) {
    match effect {
        Effect::Title(t) => mutate_and_emit(app, instance_id, move |r| r.label = t),
        Effect::Image(i) => mutate_and_emit(app, instance_id, move |r| r.icon = i.map(Into::into)),
        Effect::State(n) => mutate_and_emit(app, instance_id, move |r| {
            r.state = Some(n.to_string());
            r.error = None;
        }),
        Effect::Level(pct) => mutate_and_emit(app, instance_id, move |r| {
            r.state = Some(format!("{pct:.0}"));
            r.error = None;
        }),
        Effect::Value(text) => mutate_and_emit(app, instance_id, move |r| {
            r.state = Some(text);
            r.error = None;
        }),
        Effect::Flash(f) => flash(app, instance_id, f),
    }
}

/// The plugin went away: drop the label/icon it pushed so its tiles fall back
/// to their configured look instead of freezing on stale live content.
fn clear_overrides(app: &AppHandle, instances: &[Context]) {
    let Some(cache) = app.try_state::<StateCache>() else { return };
    let stale: Vec<String> = {
        let guard = cache.lock().unwrap();
        instances
            .iter()
            .filter(|d| guard.get(&d.id).is_some_and(|r| r.label.is_some() || r.icon.is_some())) 
            .map(|d| d.id.clone())
            .collect()
    };
    for id in stale {
        mutate_and_emit(app, &id, |r| {
            r.label = None;
            r.icon = None;
        });
    }
}

/// Forget the runtime state of instances no profile places any more (deleted items,
/// removed profiles), so the cache doesn't keep their pushed images for the app's lifetime.
/// A dynamic ring's children (`<item>::<child>`) live as long as their item.
pub fn prune_states(app: &AppHandle, placed: &HashSet<String>) {
    let Some(cache) = app.try_state::<StateCache>() else { return };
    let mut guard = cache.lock().unwrap();
    let before = guard.len();
    guard.retain(|id, _| placed.contains(id) || id.split_once("::").is_some_and(|(item, _)| placed.contains(item)));
    if guard.len() != before {
        log::debug!("Dropped the state of {} removed instance(s)", before - guard.len());
    }
}

/// A failure occurred for an instance: set `error` (leave `state`).
pub fn report_error(app: &AppHandle, instance_id: &str, message: String) {
    mutate_and_emit(app, instance_id, move |r| {
        r.error = Some(message);
    });
}

/// Clear an instance's error, leaving `state`.
pub fn clear_error(app: &AppHandle, instance_id: &str) {
    mutate_and_emit(app, instance_id, |r| {
        r.error = None;
    });
}

/// Set an instance's state and clear its error — for native actions with no
/// plugin of their own (the built-in volume slider).
pub fn set_state(app: &AppHandle, instance_id: &str, state: String) {
    mutate_and_emit(app, instance_id, move |r| {
        r.state = Some(state);
        r.error = None;
    });
}

/// Show `message` as the error on every placed instance of `plugin`.
pub fn report_error_on_all(app: &AppHandle, plugin: &str, message: &str) {
    let host = app.state::<Arc<PluginHost>>();
    for inst in host.instances_for(plugin) {
        report_error(app, &inst.id, message.to_string());
    }
}


// ── Process wiring ────────────────────────────────────────────────────────────

/// A freshly spawned plugin process: remember its pid and append its stdout and stderr (only
/// logs, the contract runs over the WebSocket) to the plugin's `log.txt`.
pub fn attach(app: &AppHandle, plugin: &str, gen: u64, child: &mut Child, data_dir: &Path) {
    app.state::<Arc<PluginHost>>().pids.lock().unwrap().insert(plugin.to_string(), child.id());
    let log_path = data_dir.join("log.txt");
    if let Some(stderr) = child.stderr.take() {
        let (path, app, id) = (log_path.clone(), app.clone(), plugin.to_string());
        spawn_named(format!("plugin-{plugin}-err"), SMALL_STACK, move || {
            pump_log(stderr, &path, |line| {
                if let Some(library) = missing_library(line) {
                    app.state::<Arc<PluginManager>>().on_missing_library(&id, gen, library);
                }
            })
        });
    }
    if let Some(stdout) = child.stdout.take() {
        spawn_named(format!("plugin-{plugin}-log"), SMALL_STACK, move || pump_log(stdout, &log_path, |_| {}));
    }
}

/// The plugin registered over the socket: it is connected from now on.
pub fn registered(app: &AppHandle, plugin: &str, gen: u64, tx: &Sender<Cmd>) {
    app.state::<Arc<PluginHost>>().on_ready(plugin, gen, tx);
    bus_emit(app, "plugin-connected", serde_json::json!({ "plugin": plugin }));
    crate::companion_state::plugin_started(app, plugin);
}

/// The plugin's connection ended (the socket closed, or it never registered): drop what it
/// pushed and let the manager restart it, with backoff, unless it was stopped on purpose.
pub fn connection_ended(app: &AppHandle, plugin: &str, gen: u64) {
    let host = app.state::<Arc<PluginHost>>();
    if host.on_disconnect(plugin, gen) {
        info!("Plugin '{plugin}' disconnected");
        clear_overrides(app, &host.instances_for(plugin));
        crate::signals::on_plugin_gone(app, plugin);
    }
    app.state::<Arc<PluginManager>>().on_exit(plugin, gen);
}

/// Stack for a plugin's log threads: they only move lines.
const SMALL_STACK: usize = 256 * 1024;
/// Stack for the housekeeping thread.
const READER_STACK: usize = 1024 * 1024;

fn spawn_named(name: String, stack: usize, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name).stack_size(stack).spawn(f) {
        warn!("failed to spawn plugin io thread: {e}");
    }
}

/// The library a program can't start without, from what Linux's loader writes about it.
fn missing_library(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once(": error while loading shared libraries: ")?;
    rest.split_once(": cannot open shared object file").map(|(library, _)| library)
}

/// Append a plugin's stderr to `log.txt`, rotating to `log.1.txt` at 1 MiB.
fn pump_log(stderr: impl Read, path: &Path, seen: impl Fn(&str)) {
    let rotated: PathBuf = path.with_file_name("log.1.txt");
    let open = || std::fs::OpenOptions::new().create(true).append(true).open(path);
    let Ok(mut file) = open() else { return };
    for line in BufReader::new(stderr).lines() {
        let Ok(line) = line else { break };
        if file.metadata().is_ok_and(|m| m.len() >= LOG_ROTATE_BYTES) {
            drop(file);
            let _ = std::fs::rename(path, &rotated);
            let Ok(f) = open() else { return };
            file = f;
        }
        let _ = writeln!(file, "{line}");
        seen(&line);
    }
}

/// Wake-up for the reaper thread: set when something it waits on may have changed.
static REAPER_WAKE: (Mutex<bool>, std::sync::Condvar) = (Mutex::new(false), std::sync::Condvar::new());

/// Tell the reaper to recompute what it is waiting for (a press went out, a plugin started,
/// instances changed, the developer option was toggled). Cheap; a spurious call is harmless.
pub fn wake_reaper() {
    *REAPER_WAKE.0.lock().unwrap() = true;
    REAPER_WAKE.1.notify_one();
}

/// Background housekeeping, event-driven: it sleeps until the next thing is due and wakes for
/// nothing else. With no idle plugin and no unpacked plugin watched in
/// developer mode, the thread blocks and costs nothing.
///   - unpacked plugins changed on disk: every 1 s, only while the developer option is on and
///     an unpacked plugin exists;
///   - plugins idle with no placed instances: when the earliest one's idle time is up.
pub fn start_reaper(app: AppHandle) {
    spawn_named("plugin-host-reaper".into(), READER_STACK, move || {
        const UNPACKED_EVERY: Duration = Duration::from_secs(1);
        let mut next_unpacked = Instant::now();
        loop {
            let host = app.state::<Arc<PluginHost>>();
            let mgr = app.state::<Arc<PluginManager>>();
            let watching = mgr.watching_unpacked();
            if watching && Instant::now() >= next_unpacked {
                mgr.check_unpacked();
                next_unpacked = Instant::now() + UNPACKED_EVERY;
            }
            let idle_due = mgr.next_idle_due(&host);
            if idle_due.is_some_and(|t| t <= Instant::now()) {
                mgr.stop_idle(&host);
            }
            let next = [watching.then_some(next_unpacked), idle_due]
                .into_iter()
                .flatten()
                .min();
            let mut woken = REAPER_WAKE.0.lock().unwrap();
            if !*woken {
                woken = match next {
                    Some(t) => {
                        let wait = t.saturating_duration_since(Instant::now());
                        REAPER_WAKE.1.wait_timeout_while(woken, wait, |w| !*w).unwrap().0
                    }
                    None => REAPER_WAKE.1.wait_while(woken, |w| !*w).unwrap(),
                };
            }
            *woken = false;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn press(id: &str) -> Cmd {
        Cmd::Press { instance_id: id.into(), trigger: "press".into(), ticks: 1 }
    }

    #[test]
    fn presses_before_registration_are_queued_then_flushed_after_the_context_list() {
        let host = PluginHost::default();
        assert!(!host.send_press("p", press("i1"), "r1".into()));
        assert!(!host.send_press("p", press("i2"), "r2".into()));
        assert!(!host.send_press("p", press("i3"), "r3".into()));
        assert!(host.expire_queued("p", "r3"), "an expired press never reaches the plugin");

        let (tx, rx) = mpsc::channel::<Cmd>();
        host.on_ready("p", 1, &tx);

        assert_eq!(rx.try_recv().unwrap(), Cmd::Sync(vec![]));
        assert_eq!(rx.try_recv().unwrap(), Cmd::Visible(Default::default()));
        assert_eq!(rx.try_recv().unwrap(), press("i1"));
        assert_eq!(rx.try_recv().unwrap(), press("i2"));
        assert!(rx.try_recv().is_err());
        assert!(!host.expire_queued("p", "r1"), "a flushed press is no longer queued");
        assert!(host.send_press("p", press("i4"), "r4".into()));
        assert_eq!(rx.try_recv().unwrap(), press("i4"));
    }

    #[test]
    fn the_loaders_message_names_the_missing_library() {
        let line = "/home/me/plugins/bin/radial-linux: error while loading shared libraries: libwebkit2gtk-4.1.so.0: cannot open shared object file: No such file or directory";
        assert_eq!(missing_library(line), Some("libwebkit2gtk-4.1.so.0"));
        assert_eq!(missing_library("ERROR connection lost"), None);
        assert_eq!(missing_library("x: error while loading shared libraries: liba.so: file too short"), None);
    }

    #[test]
    fn a_stale_process_cannot_tear_down_its_successor() {
        let host = PluginHost::default();
        let (tx, _rx) = mpsc::channel::<Cmd>();
        host.on_ready("p", 2, &tx);
        assert!(!host.on_disconnect("p", 1));
        assert!(host.is_ready("p"));
        assert!(host.on_disconnect("p", 2));
        assert!(!host.is_ready("p"));
    }

    #[test]
    fn the_context_list_is_cached_and_a_new_process_gets_it_first() {
        let host = PluginHost::default();
        let inst = |id: &str| Context { id: id.into(), action_id: "a".into(), settings: serde_json::json!({}), title: String::new(), show_title: true, multi: false };
        assert!(host.set_instances("p", vec![inst("b"), inst("a")]));
        assert!(!host.set_instances("p", vec![inst("a"), inst("b")]), "same list, in any order, is no change");
        let (tx, rx) = mpsc::channel::<Cmd>();
        host.on_ready("p", 1, &tx);
        match rx.try_recv().unwrap() {
            Cmd::Sync(list) => assert_eq!(list.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), ["a", "b"]),
            other => panic!("expected the context list first, got {other:?}"),
        }
    }
}
