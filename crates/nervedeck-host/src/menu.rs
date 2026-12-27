//! Opening the menus plugins draw (devices on demand): the shortcuts that do it, the window a menu is
//! opened over, and what is chosen in one. The opening itself, from the shortcut to the last released
//! key, is `on_demand.rs`; the devices are `plugin_devices.rs`.
//!
//! - **What is armed**: each device's own shortcut, which opens the profile whose rule matches (else the
//!   device's default), and the shortcut of every profile it may show. Nothing else watches the keyboard:
//!   without a menu to open, the hooks are off.
//! - **What is chosen** runs in the window the menu was opened over, one after the other: the plugin gives
//!   the focus back, and the action waits until it has arrived.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nervedeck_core::deck_view::Deck;
use nervedeck_input::{CapturedBinding, InputBackend, InputEvent, PlatformInputBackend};
use nervedeck_os::window::{Window, WindowId};
use nervedeck_protocol::device::on_demand as wire;
use serde_json::Value;
use crate::host::Host;

use crate::on_demand::{Side, Opening, Sessions, Trigger, ANSWER};
use crate::plugin_devices::{self, DeviceRecord};

/// Openings without a shortcut of ours: a compositor's keybinding (`instance.rs`) and the control API.
/// They always mean the same, whatever shortcuts there are.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const FROM_COMMAND: u16 = u16::MAX;
const FROM_API: u16 = u16::MAX - 1;
/// How long a choice waits for the window it runs in to be in front again.
const FOCUS_BACK: Duration = Duration::from_millis(300);
/// The same where the window in front can't be read.
const FOCUS_UNKNOWN: Duration = Duration::from_millis(80);

const NOT_READY: &str = "NerveDeck isn't set up yet";

/// The window a menu was opened over.
#[derive(Clone)]
pub struct Over {
    /// The app's, for the profile rules: the one behind when a window of ours was in front.
    pub app: Option<Window>,
    /// The one that was in front, whose focus comes back.
    front: Option<WindowId>,
}

impl Over {
    fn now(app: &Host) -> Over {
        let front = nervedeck_os::window::foreground();
        let ours = app.window.pid();
        let app = front.clone().filter(|w| Some(w.pid) != ours).or_else(nervedeck_os::window::target);
        Over { app, front: front.map(|w| w.id) }
    }
}

/// The app as an opening needs it.
struct AppSide {
    app: Host,
    input: Arc<PlatformInputBackend>,
}

impl Side for AppSide {
    type Window = Over;

    fn keys(&self, on: bool) {
        self.input.set_forward_keys(on);
    }

    fn held_modifiers(&self) -> Vec<u32> {
        self.input.held_modifiers()
    }

    fn send(&self, device: &str, event: &str, payload: Value) {
        if event == wire::SUMMON {
            if let Some(plugin) = plugin_devices::owner(&self.app, device) {
                self.app.plugin_host.allow_foreground(&plugin);
            }
        }
        plugin_devices::send_event(&self.app, device, event, payload, Vec::new());
    }

    fn later(&self, deadline: u64) {
        let app = self.app.clone();
        spawn("menu-answer", move || {
            std::thread::sleep(ANSWER);
            if let Some(menu) = menu(&app) {
                menu.sessions.overdue(deadline);
            }
        });
    }

    fn restart(&self, device: &str) {
        let Some(plugin) = plugin_devices::owner(&self.app, device) else { return };
        log::warn!("The menu of '{plugin}' does not answer: restarting the plugin");
        let app = self.app.clone();
        spawn("menu-restart", move || {
            if let Err(e) = app.plugins.restart_plugin(&plugin) {
                log::warn!("'{plugin}' did not start again: {e}");
            }
        });
    }

    fn shown(&self, device: &str, profile: Option<&str>) {
        use nervedeck_protocol::events::{OVERLAY_CLOSED, OVERLAY_OPENED};
        match profile {
            Some(id) => {
                log::debug!("Menu '{device}' opened on '{id}'");
                crate::plugin_host::emit_plugin_event(&self.app, OVERLAY_OPENED, nervedeck_protocol::OverlayOpened { profile_id: id.to_owned() });
            }
            None => {
                crate::deck_views::close(&self.app, device);
                crate::plugin_host::emit_plugin_event(&self.app, OVERLAY_CLOSED, serde_json::json!({}));
            }
        }
    }
}

/// A shortcut that opens a menu.
#[derive(Debug, Clone, PartialEq)]
struct Armed {
    device: String,
    /// The profile it opens; None: the one whose rule matches.
    profile: Option<String>,
    inputs: Vec<String>,
    /// Open for as long as it is held.
    hold: bool,
}

/// Something chosen in a menu.
struct Choice {
    slice: Value,
    trigger: &'static str,
    value: Option<f64>,
    /// The window it waits for; None: the menu stays open (a dial).
    over: Option<Over>,
}

pub struct Menu {
    sessions: Sessions<AppSide>,
    input: Arc<PlatformInputBackend>,
    /// The shortcuts now; a shortcut's id is its place here.
    armed: Mutex<Vec<Armed>>,
    /// How many shortcuts are being recorded.
    recording: AtomicUsize,
    /// The one that is wanted; every other is over, or will be as soon as it begins.
    turn: AtomicU64,
    changed: Sender<()>,
    choices: Sender<Choice>,
}

fn menu(app: &Host) -> Option<Arc<Menu>> {
    app.menu.get().map(|m| Arc::clone(&m))
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    if let Err(e) = std::thread::Builder::new().name(name.into()).spawn(f) {
        log::error!("{name}: no thread: {e}");
    }
}

/// Called once, when the app may act for the user.
pub fn start(app: &Host) {
    // Unbounded, so a release is never dropped.
    let (events, from_input) = crossbeam_channel::unbounded();
    let (changed, on_change) = channel::<()>();
    let (choices, chosen) = channel::<Choice>();
    let input = Arc::new(PlatformInputBackend::new(events));
    let menu = Arc::new(Menu {
        sessions: Sessions::new(AppSide { app: app.clone(), input: Arc::clone(&input) }),
        input,
        armed: Mutex::default(),
        recording: AtomicUsize::new(0),
        turn: AtomicU64::new(0),
        changed,
        choices,
    });
    let _ = app.menu.set(Arc::clone(&menu));

    let (keys, handle) = (Arc::clone(&menu), app.clone());
    spawn("menu-keys", move || {
        for event in from_input {
            match event {
                InputEvent::TriggerDown(id) => {
                    let Some(a) = keys.armed.lock().unwrap().get(id as usize).cloned() else { continue };
                    keys.summon(&handle, Trigger { id, hold: a.hold }, &a.device, a.profile);
                }
                InputEvent::TriggerUp(id) => keys.sessions.release(id),
                InputEvent::Key { vk, down } => keys.sessions.key(vk, down),
            }
        }
    });
    let (shortcuts, handle) = (Arc::clone(&menu), app.clone());
    spawn("menu-shortcuts", move || {
        while on_change.recv().is_ok() {
            while on_change.try_recv().is_ok() {}
            shortcuts.apply(&handle);
        }
    });
    let handle = app.clone();
    spawn("menu-choices", move || {
        for c in chosen {
            if let Some(over) = &c.over {
                wait_in_front(over);
            }
            if let Err(e) = crate::cmd_actions::run_slice(&c.slice, c.trigger, c.value, &handle) {
                log::warn!("Menu: {e}");
            }
        }
    });
    update(app);
}

/// The plugin gave the focus back before it sent the choice, but macOS and Linux hand it over in their
/// own time: keys sent now would go to the menu.
fn wait_in_front(over: &Over) {
    let Some(id) = &over.front else {
        std::thread::sleep(FOCUS_UNKNOWN);
        return;
    };
    let deadline = Instant::now() + FOCUS_BACK;
    while nervedeck_os::window::foreground().is_none_or(|w| w.id != *id) {
        if Instant::now() >= deadline {
            log::debug!("The window the menu was opened over is not in front again");
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The profiles `device` may show.
fn deck_of<'a>(device: &'a DeviceRecord, doc: &'a Value) -> Deck<'a> {
    Deck::of(doc, &device.profile_type, device.deck_profiles.as_deref(), device.deck_default.as_deref())
}

/// The profile the menu opens when no rule matches, whether it is there now or not.
pub fn default_profile(doc: &Value) -> Option<String> {
    let known = plugin_devices::load();
    let menu = known.iter().find(|r| r.profile_type == nervedeck_core::profile_types::RADIAL_TYPE)?;
    deck_of(menu, doc).default_id().map(str::to_owned)
}

/// The shortcuts that open one of `devices` on the profiles of `doc`. The same keys twice: the first has
/// them, and a device's own comes before its profiles'.
fn shortcuts(devices: &[DeviceRecord], doc: &Value) -> Vec<Armed> {
    let mut out: Vec<Armed> = Vec::new();
    let mut add = |device: &DeviceRecord, profile: Option<&str>, keybind: &Value| {
        let Some((inputs, hold)) = nervedeck_core::deck::shortcut(keybind) else { return };
        let taken = |a: &Armed| a.inputs.len() == inputs.len() && inputs.iter().all(|i| a.inputs.contains(i));
        if !out.iter().any(taken) {
            out.push(Armed { device: device.id.clone(), profile: profile.map(str::to_owned), inputs, hold });
        }
    };
    for d in devices {
        if let Some(own) = &d.keybind {
            add(d, None, own);
        }
        for p in deck_of(d, doc).profiles() {
            add(d, p["id"].as_str(), &p["keybind"]);
        }
    }
    out
}

impl Menu {
    /// Watch for the shortcuts there are now, and for nothing when there is no menu to open.
    fn apply(&self, app: &Host) {
        let devices = plugin_devices::on_demand_ready(app);
        let now = shortcuts(&devices, &app.profiles.snapshot());
        // Held until the hooks follow, so two calls can't leave them on an older state.
        let mut armed = self.armed.lock().unwrap();
        if *armed != now {
            log::debug!("Menu shortcuts: {now:?}");
            // A shortcut's id is its place, so the release of a held one would be another's. (A menu that was
            // opened without one stays: the shortcuts are armed a moment after its plugin has attached.)
            self.sessions.dismiss_opened_by(|id| id < FROM_API);
            self.input.set_triggers(now.iter().enumerate().map(|(id, a)| (id as u16, a.inputs.clone())).collect());
            *armed = now;
        }
        let watch = !devices.is_empty() || self.recording.load(Ordering::SeqCst) > 0;
        if !watch {
            self.input.stop();
        } else if !self.input.is_running() {
            // Not the end of the app: decks and actions work without it (a missing macOS permission).
            if let Err(e) = self.input.start() {
                log::error!("The keyboard can't be watched, so shortcuts don't open the menu: {e:#}");
            }
        }
    }

    fn summon(&self, app: &Host, trigger: Trigger, device: &str, profile: Option<String>) {
        let has_one = plugin_devices::record(device).is_some_and(|d| deck_of(&d, &app.profiles.snapshot()).default_id().is_some());
        if !has_one {
            log::info!("The shortcut was pressed, but '{device}' has no profile to open");
            return;
        }
        // Over an open menu, the window in front may be the menu's.
        let over = self.sessions.over().unwrap_or_else(|| Over::now(app));
        self.sessions.press(trigger, device, profile, over);
    }

    /// The device that opens `profile`, or any.
    fn device_for(&self, app: &Host, profile: Option<&str>) -> Result<String, String> {
        let devices = plugin_devices::on_demand_ready(app);
        if devices.is_empty() {
            return Err("there is no menu to open: install the Radial Menu from Plugins, or switch it on in Devices".into());
        }
        let doc = app.profiles.snapshot();
        devices
            .iter()
            .find(|d| profile.is_none_or(|id| deck_of(d, &doc).by_id(id).is_some()))
            .map(|d| d.id.clone())
            .ok_or_else(|| format!("no menu has a profile with id \"{}\"", profile.unwrap_or_default()))
    }
}

/// The menus, their shortcuts or the profiles they may show changed. Returns at once.
pub fn update(app: &Host) {
    if let Some(menu) = menu(app) {
        let _ = menu.changed.send(());
    }
}

/// A command from outside (a compositor's keybinding): `toggle`, `down` and `up` (held), or `close`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn external(app: &Host, verb: &str, profile: Option<String>) {
    let Some(menu) = menu(app) else {
        log::info!("Menu command {verb:?} ignored: {NOT_READY}");
        return;
    };
    let open = |hold: bool| match menu.device_for(app, profile.as_deref()) {
        Ok(device) => menu.summon(app, Trigger { id: FROM_COMMAND, hold }, &device, profile.clone()),
        Err(e) => log::warn!("Menu command {verb:?}: {e}"),
    };
    match verb {
        "toggle" if menu.sessions.is_active() => menu.sessions.dismiss(),
        "toggle" => open(false),
        "down" if menu.sessions.is_active() => {}
        "down" => open(true),
        "up" => menu.sessions.release(FROM_COMMAND),
        "close" => menu.sessions.dismiss(),
        other => log::warn!("unknown menu command {other:?}"),
    }
}

/// The control API's `open_overlay`: `profile` (it must be one a menu may show), or the one whose rule
/// matches. False when a menu is open already.
pub fn open(app: &Host, profile: Option<String>) -> Result<bool, String> {
    let menu = menu(app).ok_or(NOT_READY)?;
    let device = menu.device_for(app, profile.as_deref())?;
    if menu.sessions.is_active() {
        return Ok(false);
    }
    menu.summon(app, Trigger { id: FROM_API, hold: false }, &device, profile);
    Ok(menu.sessions.is_active())
}

/// Close whatever is open.
pub fn close(app: &Host) {
    if let Some(menu) = menu(app) {
        menu.sessions.dismiss();
    }
}

// ── What the plugin says ────────────────────────────────────────────────────

/// The plugin of `device` opens the view of `session`; [`view_made`] follows.
pub fn view_open(app: &Host, device: &str, session: u64) -> Result<Opening<Over>, String> {
    menu(app).ok_or(NOT_READY)?.sessions.open(device, session)
}

pub fn view_made(app: &Host, device: &str, session: u64, profile: &str) -> Result<(), String> {
    menu(app).ok_or(NOT_READY)?.sessions.opened(device, session, profile)
}

/// The plugin has closed `session`, or its view could not be made.
pub fn view_closed(app: &Host, device: &str, session: u64) {
    if let Some(menu) = menu(app) {
        menu.sessions.closed(device, session);
    }
}

pub fn is_open(app: &Host, device: &str) -> bool {
    menu(app).is_some_and(|m| m.sessions.is_open(device))
}

/// `device` was switched off: its plugin closes what is open.
pub fn switched_off(app: &Host, device: &str) {
    if let Some(menu) = menu(app) {
        menu.sessions.dismiss_device(device);
    }
}

/// `device` is gone, and with it what was open.
pub fn gone(app: &Host, device: &str) {
    if let Some(menu) = menu(app) {
        menu.sessions.gone(device);
    }
}

/// Run what was chosen on `device`, in its turn. Returns at once.
pub fn choose(app: &Host, device: &str, slice: Value, trigger: &'static str, value: Option<f64>) -> Result<(), String> {
    let menu = menu(app).ok_or(NOT_READY)?;
    // A dial is turned and pressed with the menu open.
    let closes = slice["kind"]["type"] != "dial";
    let over = menu.sessions.choose(device, closes)?;
    menu.choices.send(Choice { slice, trigger, value, over: closes.then_some(over) }).map_err(|e| e.to_string())
}

// ── Recording a shortcut ────────────────────────────────────────────────────

/// Record the next keys or buttons pressed together. Blocks for up to `timeout`; None when nothing was
/// pressed, no inputs when it was cancelled. `turn`: from [`next_recording`].
pub fn record(app: &Host, turn: u64, timeout: Duration) -> Result<Option<CapturedBinding>, String> {
    let menu = menu(app).ok_or(NOT_READY)?;
    menu.recording.fetch_add(1, Ordering::SeqCst);
    menu.apply(app);
    let running = menu.input.is_running();
    let pressed = running.then(|| menu.input.capture_binding(timeout, || menu.turn.load(Ordering::SeqCst) == turn)).flatten();
    menu.recording.fetch_sub(1, Ordering::SeqCst);
    update(app);
    if running { Ok(pressed) } else { Err("the keyboard can't be watched: allow it under Settings → Permissions".into()) }
}

/// End the recording there is, whether it listens already or is about to, and get the turn for the next one.
pub fn next_recording(app: &Host) -> u64 {
    let Some(menu) = menu(app) else { return 0 };
    let turn = menu.turn.fetch_add(1, Ordering::SeqCst) + 1;
    menu.input.cancel_capture();
    turn
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn device(id: &str, keybind: Option<Value>, profiles: Option<Vec<&str>>) -> DeviceRecord {
        serde_json::from_value(json!({
            "id": id, "plugin": "p", "device_id": id, "profile_type": "radial", "enabled": true, "keybind": keybind,
            "deck_profiles": profiles,
        }))
        .unwrap()
    }

    #[test]
    fn a_devices_shortcut_comes_first_and_the_same_keys_open_one_thing() {
        let doc = json!({ "deck_profiles": [
            { "id": "a", "type": "radial", "keybind": { "inputs": ["k:32", "k:17"], "mode": "hold" } },
            { "id": "b", "type": "radial", "keybind": { "inputs": ["k:113"], "mode": "hold" } },
            { "id": "c", "type": "radial" },
            { "id": "phone", "type": "grid", "keybind": { "inputs": ["k:114"] } },
        ] });
        let own = json!({ "inputs": ["k:17", "k:32"], "mode": "toggle" });
        let armed = shortcuts(&[device("menu", Some(own.clone()), None)], &doc);
        assert_eq!(armed, [
            Armed { device: "menu".into(), profile: None, inputs: vec!["k:17".into(), "k:32".into()], hold: false },
            Armed { device: "menu".into(), profile: Some("b".into()), inputs: vec!["k:113".into()], hold: true },
        ], "a's keys are the device's, c has none, and no menu shows a phone's profile");

        // Only what a device may show, and a second menu gets what is left.
        let armed = shortcuts(&[device("one", None, Some(vec!["a"])), device("two", Some(own), None)], &doc);
        let what: Vec<_> = armed.iter().map(|a| (a.device.as_str(), a.profile.as_deref())).collect();
        assert_eq!(what, [("one", Some("a")), ("two", Some("b"))]);
        assert!(shortcuts(&[], &doc).is_empty());
    }
}
