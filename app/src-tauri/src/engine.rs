//! Overlay launcher + key forwarder.
//!
//! One pre-warmed transparent window (label `overlay`). On a trigger it is
//! re-bounded to the work area of the monitor under the cursor and told which
//! profile to show and where the cursor is; the page owns the menu from there
//! with ordinary pointer events. With `overlay.stealFocus` off the window never takes focus, so the
//! app underneath keeps it and sendkeys/paste land there; keys pressed while the
//! overlay is open are forwarded from the input hooks as `overlay-key` instead.
//! With `overlay.stealFocus` (always, or only over full-screen apps; see `steals_focus`) it takes
//! focus like Kando, and hands it back before an item runs, so keystrokes and window actions still hit that app. A game that
//! captures the mouse only lets go of it when it loses focus, so the overlay needs this over one.

use crossbeam_channel::Receiver;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use nervedeck_input::{InputBackend, InputEvent};

pub const OVERLAY_LABEL: &str = "overlay";
const VK_ESCAPE: u32 = 0x1B;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TriggerMode {
    Hold,
    Toggle,
}

/// Runtime overlay state: the armed keybinds and what is open.
#[derive(Default)]
pub struct OverlayControl {
    /// hotkey id → (profile id, or None for the global keybind; mode).
    hotkeys: Mutex<HashMap<u16, (Option<String>, TriggerMode)>>,
    /// The hotkey id that opened the overlay, while it is open (0 = no keybind).
    open: Mutex<Option<u16>>,
    /// The page has booted (or handled the last open) and can take `overlay-open`.
    ready: AtomicBool,
    /// While a focus-stealing overlay (`overlay.stealFocus`) is open: who it took focus
    /// from. Windows: the raw HWND; macOS: the app's pid; Linux: unused (0), the
    /// window manager remembers.
    focus_return: Mutex<Option<isize>>,
    /// The window the overlay last opened over (not one of ours), so a press can wait for focus
    /// to be back on it before acting.
    opened_over: Mutex<Option<nervedeck_os::window::Window>>,
    /// `overlay.hideOnFocusOut`, read at open.
    close_on_blur: AtomicBool,
    /// Opens since the overlay window was last built (see [`spawn_overlay_recycler`]).
    opens_since_build: AtomicU32,
    /// When the overlay last closed.
    closed_at: Mutex<Option<std::time::Instant>>,
}

impl OverlayControl {
    pub fn set_hotkeys(&self, map: HashMap<u16, (Option<String>, TriggerMode)>) {
        *self.hotkeys.lock().unwrap() = map;
    }
    fn hotkey(&self, id: u16) -> Option<(Option<String>, TriggerMode)> {
        self.hotkeys.lock().unwrap().get(&id).cloned()
    }
    fn opened_by(&self) -> Option<u16> {
        *self.open.lock().unwrap()
    }
    pub fn mark_ready(&self) {
        self.ready.store(true, Ordering::SeqCst);
    }
    /// The overlay is on screen.
    pub fn is_open(&self) -> bool {
        self.open.lock().unwrap().is_some()
    }
}

fn overlay_emit<S: serde::Serialize>(app: &AppHandle, event: &str, payload: S) {
    let _ = app.emit_to(tauri::EventTarget::labeled(OVERLAY_LABEL), event, &payload);
}

fn set_forward_keys(app: &AppHandle, on: bool) {
    if let Some(backend) = app.try_state::<Arc<nervedeck_input::PlatformInputBackend>>() {
        backend.set_forward_keys(on);
    }
}

/// Tell the input backend which keys `profile_id`'s items use, so pressing one runs the
/// item instead of also typing into the app underneath (`overlay.numberKeys`, default on).
fn set_overlay_keys(app: &AppHandle, profile: Option<&serde_json::Value>) {
    let Some(backend) = app.try_state::<Arc<nervedeck_input::PlatformInputBackend>>() else { return };
    let number_keys = nervedeck_core::config::settings_json()["overlay"]["numberKeys"] != false;
    let keys = profile.map(|p| nervedeck_core::overlay::overlay_keys(p, number_keys)).unwrap_or_default();
    backend.set_overlay_keys(keys);
}

/// Payload for `overlay-open`. Positions are logical px relative to the window,
/// which covers the monitor's work area.
#[derive(Debug, Clone, serde::Serialize)]
pub struct OverlayOpenPayload {
    pub profile_id: String,
    /// Opened by a hold-mode keybind: its release arrives as `overlay-trigger-up`.
    pub hold: bool,
    pub cursor_x: f64,
    pub cursor_y: f64,
    pub width: f64,
    pub height: f64,
    pub scale_factor: f64,
    /// Modifiers (Windows VKs) down as the overlay opens, usually the keybind's. The page
    /// can't learn them from pointer events alone: a focus change drops them for a moment.
    pub held_modifiers: Vec<u32>,
    /// The profile tree and what each of its items shows now (`nervedeck_core::deck_view`), so
    /// the page can draw without asking first (None: the page fetches the profile itself, and
    /// fails visibly).
    pub profile: Option<Arc<serde_json::Value>>,
    /// `deck_view` output with each `icon` already the processed image (`icon_assets`), drawn in
    /// the theme's icon ink (`icon_assets::theme_ink`).
    pub views: serde_json::Value,
}

// ── Engine entry point ────────────────────────────────────────────────────────

pub fn run(input_rx: Receiver<InputEvent>, app: AppHandle) {
    std::thread::Builder::new()
        .name("nervedeck-engine".into())
        .spawn(move || engine_loop(input_rx, app))
        .expect("failed to spawn engine thread");
}

fn engine_loop(input_rx: Receiver<InputEvent>, app: AppHandle) {
    log::debug!("Engine (launcher) thread started");
    for event in input_rx {
        let ctrl = app.state::<OverlayControl>();
        match event {
            InputEvent::TriggerDown(id) => {
                let Some((profile_id, mode)) = ctrl.hotkey(id) else { continue };
                log::debug!("Overlay keybind {id} pressed");
                match ctrl.opened_by() {
                    Some(open) if open == id => {
                        if mode == TriggerMode::Toggle {
                            close_overlay(&app);
                        }
                    }
                    _ => open_overlay(&app, profile_id, id, mode),
                }
            }
            InputEvent::TriggerUp(id) => {
                let hold = matches!(ctrl.hotkey(id), Some((_, TriggerMode::Hold)));
                if hold && ctrl.opened_by() == Some(id) {
                    // The page selects the hovered item or closes (Kando's hold mode).
                    overlay_emit(&app, "overlay-trigger-up", ());
                }
            }
            InputEvent::Key { vk, down } => {
                if ctrl.opened_by().is_none() {
                    continue;
                }
                // Esc always closes, even if the page stopped responding.
                if vk == VK_ESCAPE && down {
                    close_overlay(&app);
                } else {
                    overlay_emit(&app, "overlay-key", serde_json::json!({ "key": vk, "down": down }));
                }
            }
        }
    }
}

// ── Window ──────────────────────────────────────────────────────────────────

/// Create the overlay window if missing. `prewarm` shows it off-screen briefly
/// so WebView2 finishes booting before the first real open.
pub fn ensure_overlay_window(app: &AppHandle, prewarm: bool) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
        return Some(win);
    }
    let builder = WebviewWindowBuilder::new(app, OVERLAY_LABEL, WebviewUrl::App("overlay.html".into()));
    // macOS: the window is turned into a non-activating panel below, which
    // can sit above full-screen apps and never steals focus.
    // accept_first_mouse: the panel is never key, so every click is a "first"
    // click, which a WKWebView would otherwise swallow.
    #[cfg(target_os = "macos")]
    let builder = builder.visible_on_all_workspaces(true).accept_first_mouse(true);
    // WebView2 throttles and suspends hidden/occluded/idle pages, which stalls the
    // always-alive overlay. Keep its timers and renderer running. Setting browser
    // args replaces Tauri's defaults, so they are repeated here.
    // WebView2 needs one data folder per distinct set of browser args; sharing the
    // config window's folder fails with 0x8007139F ("failed to create webview").
    #[cfg(target_os = "windows")]
    let builder = match app.path().app_local_data_dir() {
        Ok(dir) => builder.data_directory(dir.join("overlay-webview")),
        Err(_) => builder,
    };
    #[cfg(target_os = "windows")]
    let builder = builder.additional_browser_args(
        "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion          --disable-background-timer-throttling --disable-backgrounding-occluded-windows          --disable-renderer-backgrounding",
    );
    let win = builder
        .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
        .transparent(true)
        .decorations(false)
        .always_on_top(true)
        .skip_taskbar(true)
        // Never activate: the app underneath must keep focus so sendkeys/paste land there.
        // focused(false) makes every show() use SW_SHOWNOACTIVATE; focusable(false) adds WS_EX_NOACTIVATE.
        .focused(false)
        .focusable(false)
        .visible(false)
        .resizable(false)
        .shadow(false)
        .inner_size(400.0, 400.0)
        .position(-20000.0, -20000.0)
        .build()
        .ok()?;

    disable_show_animation(&win);
    #[cfg(target_os = "macos")]
    crate::macos_window::make_overlay_panel(&win);
    #[cfg(target_os = "linux")]
    crate::linux_window::make_overlay_window(&win);
    let app2 = app.clone();
    win.on_window_event(move |ev| {
        if let tauri::WindowEvent::Focused(false) = ev {
            on_focus_lost(&app2);
        }
    });
    let _ = win.set_ignore_cursor_events(true);
    if prewarm {
        show_overlay_window(&win);
        let win2 = win.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(800));
            park_overlay_window(&win2);
        });
    }
    Some(win)
}

pub fn reload_overlay_window(app: &AppHandle) {
    close_overlay(app);
    let ctrl = app.state::<OverlayControl>();
    ctrl.ready.store(false, Ordering::SeqCst);
    ctrl.opens_since_build.store(0, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
        #[cfg(target_os = "linux")]
        crate::linux_window::destroy_webview_window(&win);
        #[cfg(not(target_os = "linux"))]
        let _ = win.destroy();
    }
    // The destroy lands on the main thread later (on Linux after the web
    // process is ended), and until then `ensure_overlay_window` would return the
    // dying window. Wait for it off the main thread, which may be the caller.
    let app = app.clone();
    std::thread::spawn(move || {
        for _ in 0..100 {
            if app.get_webview_window(OVERLAY_LABEL).is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = ensure_overlay_window(&app, true);
    });
}

/// Linux only: WebKitGTK's allocator keeps what each open frees (the menu is
/// rebuilt per open) and only returns it under memory pressure, which it puts
/// at a third of a RAM-derived threshold it never reaches here. The overlay's web
/// process grew from ~150 MB to ~250 MB over 180 opens. WebView2 and WKWebView
/// don't grow like this, and a rebuilt WebView2 overlay risks the blank-host
/// problem (`park_overlay_window`), so they keep theirs.
const RECYCLE_OVERLAY: bool = cfg!(target_os = "linux");
const RECYCLE_AFTER_OPENS: u32 = 40;
const RECYCLE_AFTER_IDLE: std::time::Duration = std::time::Duration::from_secs(120);

/// Rebuild the overlay window (a fresh web process, the old one ended) once it has
/// been opened [`RECYCLE_AFTER_OPENS`] times and then left closed for
/// [`RECYCLE_AFTER_IDLE`]. The rebuild prewarms like the startup one, so the
/// next open is as fast as ever.
pub fn spawn_overlay_recycler(app: &AppHandle) {
    if !RECYCLE_OVERLAY {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        let ctrl = app.state::<OverlayControl>();
        let opens = ctrl.opens_since_build.load(Ordering::SeqCst);
        let idle = ctrl.closed_at.lock().unwrap().is_some_and(|t| t.elapsed() >= RECYCLE_AFTER_IDLE);
        if opens >= RECYCLE_AFTER_OPENS && idle && ctrl.opened_by().is_none() {
            log::debug!("Recycling the overlay window after {opens} opens");
            reload_overlay_window(&app);
        }
    });
}

fn wait_for_ready(ctrl: &OverlayControl) -> bool {
    for _ in 0..80 {
        if ctrl.ready.load(Ordering::SeqCst) {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    ctrl.ready.load(Ordering::SeqCst)
}

// ── Open / close ────────────────────────────────────────────────────────────

/// Bumped on every open so a watchdog only judges the open that spawned it.
static OPEN_GEN: AtomicU64 = AtomicU64::new(0);

/// Open `profile_id`, or for the global keybind (None) the profile whose
/// auto-open rule matches the foreground window, else the default profile.
fn open_overlay(app: &AppHandle, profile_id: Option<String>, hotkey_id: u16, mode: TriggerMode) {
    // One read of the window in front, before the overlay takes focus. When it's one of ours (the
    // config window), the profile follows the app behind it.
    let fg = nervedeck_os::window::foreground();
    let over = fg.clone().filter(|w| w.pid != std::process::id()).or_else(nervedeck_os::window::target);
    let profile_id = profile_id.or_else(|| {
        let index = app.state::<crate::OverlayStore>().index.lock().unwrap().clone();
        // Screen-area conditions: the pointer as a fraction of its display's work area.
        let geo = overlay_geometry(app);
        let pointer = (geo.width > 0.0 && geo.height > 0.0).then(|| (geo.cursor.0 / geo.width, geo.cursor.1 / geo.height));
        // Signal conditions: the app in front is `over`; every other signal is what its source
        // last reported (sources push, nothing is read here), so this is an in-memory match.
        let signals = crate::signals::snapshot_for_overlay(app, over.as_ref());
        let fg = nervedeck_core::auto_open::Context { signals: Some(&signals), pointer };
        nervedeck_core::overlay::pick_overlay_profile(&index, &fg)
    });
    let Some(profile_id) = profile_id else {
        log::debug!("Overlay keybind pressed but there is no profile to open");
        return;
    };

    log::debug!("Overlay opens profile '{profile_id}'");
    let ctrl = app.state::<OverlayControl>();
    // A page that can't draw would leave an invisible window eating clicks —
    // rebuild it instead and skip this open.
    let Some(win) = ensure_overlay_window(app, false) else {
        log::warn!("Overlay window could not be created");
        return;
    };
    if !wait_for_ready(&ctrl) {
        log::warn!("Overlay window not ready; reloading it");
        reload_overlay_window(app);
        return;
    }
    // This open's generation, taken before `ready` is consumed: a watchdog left over from the
    // previous open must never see this open's not-yet-acked page as its own and reload it
    // (that reload then broke this open as well).
    let gen = OPEN_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    // Consumed here; the page re-acks via overlay_ready once it handled the open.
    ctrl.ready.store(false, Ordering::SeqCst);
    *ctrl.opened_over.lock().unwrap() = over;

    // Linux: focus is taken before the overlay is placed. A game that had captured the
    // mouse puts the pointer somewhere else as it lets go (CS2: ~300 px from where it
    // was locked), and the overlay must open where the pointer ends up, not where it was.
    #[cfg(target_os = "linux")]
    if take_focus(app, &ctrl, &win, fg.as_ref()) {
        crate::linux_window::wait_for_focus(app);
    }
    let geo = overlay_geometry(app);
    // Size first, then position: on macOS a resize keeps the window's bottom-left corner, so
    // growing the 400pt window after placing it pushed its top edge off the top of the screen
    // (only the first open; later ones were already full size).
    let _ = win.set_size(geo.size);
    let _ = win.set_position(geo.position);
    // Still click-through: the page turns cursor events on (`overlay_ready`) once the menu is
    // drawn, so a click in the moment before lands on the app instead of an empty window.
    show_overlay_window(&win);
    // Before keys are forwarded: the hook would swallow the Alt tap set_focus may inject.
    #[cfg(not(target_os = "linux"))]
    take_focus(app, &ctrl, &win, fg.as_ref());

    // Forwarding starts before the held modifiers are read for `overlay-open`, so the
    // release of every modifier the page is told about reaches it.
    let profile = crate::cmd_overlay::get_overlay_profile(profile_id.clone(), app.clone())
        .map_err(|e| log::warn!("overlay profile '{profile_id}': {e}"))
        .ok();
    set_overlay_keys(app, profile.as_deref());
    set_forward_keys(app, true);
    // The overlay is a client of the one processed profile set: it points at the profile it opens
    // and is sent the views again when they change (`overlay-views`).
    let views = match &profile {
        Some(_) => crate::deck_views::overlay_open(app, "overlay", &profile_id, None).unwrap_or_else(|_| serde_json::json!({})),
        None => serde_json::json!({}),
    };

    // Open before the page hears of it: its `overlay_ready` turns cursor events on only while open.
    *ctrl.open.lock().unwrap() = Some(hotkey_id);
    // Lets the first-run trigger test (config window) see that the overlay opened.
    let _ = app.emit_to("main", "overlay-opened", ());
    overlay_emit(
        app,
        "overlay-open",
        OverlayOpenPayload {
            profile_id: profile_id.clone(),
            hold: mode == TriggerMode::Hold,
            cursor_x: geo.cursor.0,
            cursor_y: geo.cursor.1,
            width: geo.width,
            height: geo.height,
            scale_factor: geo.scale,
            held_modifiers: app
                .try_state::<Arc<nervedeck_input::PlatformInputBackend>>()
                .map(|b| b.held_modifiers())
                .unwrap_or_default(),
            profile,
            views,
        },
    );
    ctrl.opens_since_build.fetch_add(1, Ordering::SeqCst);
    crate::plugin_host::emit_plugin_event(
        app,
        nervedeck_protocol::events::OVERLAY_OPENED,
        nervedeck_protocol::OverlayOpened { profile_id: profile_id.clone() },
    );
    log::debug!("Overlay '{profile_id}' opened at ({:.0},{:.0})", geo.cursor.0, geo.cursor.1);

    #[cfg(target_os = "macos")]
    spawn_pointer_feed(app, gen, geo.origin);
    let app2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let ctrl = app2.state::<OverlayControl>();
        if OPEN_GEN.load(Ordering::SeqCst) == gen && !ctrl.ready.load(Ordering::SeqCst) {
            log::warn!("Overlay never acknowledged overlay-open; reloading");
            reload_overlay_window(&app2);
        }
    });
}

/// macOS: WebKit sends no mouse-moved events to a window that isn't key, and
/// the overlay panel never is, so the page never sees `pointermove` and hover
/// highlighting can't follow the cursor. While this open lasts, poll the
/// cursor and push window-relative positions to the page as `overlay-pointer`.
#[cfg(target_os = "macos")]
fn spawn_pointer_feed(app: &AppHandle, gen: u64, origin: (f64, f64)) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut last = None;
        while OPEN_GEN.load(Ordering::SeqCst) == gen
            && app.state::<OverlayControl>().open.lock().unwrap().is_some()
        {
            if let Some((x, y)) = nervedeck_input::cursor_location() {
                let rel = (x - origin.0, y - origin.1);
                if last != Some(rel) {
                    last = Some(rel);
                    overlay_emit(&app, "overlay-pointer", serde_json::json!({ "x": rel.0, "y": rel.1 }));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
    });
}

/// Hotkey id for overlays opened by an outside command (`nervedeck-app --overlay`).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub const EXTERNAL_HOTKEY: u16 = u16::MAX;

/// An overlay command from outside the input backend (a compositor keybinding):
/// `toggle`, `down` / `up` (hold mode) or `close`. `profile_id: None` picks
/// by auto-open rule, as the global keybind does.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn external_trigger(app: &AppHandle, verb: &str, profile_id: Option<String>) {
    // The engine only runs once the services are up (terms + license).
    if app.try_state::<Arc<nervedeck_input::PlatformInputBackend>>().is_none() {
        log::debug!("Overlay command {verb:?} ignored: NerveDeck isn't set up yet");
        return;
    }
    let ctrl = app.state::<OverlayControl>();
    log::debug!("Overlay command {verb:?}");
    match verb {
        "toggle" => match ctrl.opened_by() {
            Some(_) => close_overlay(app),
            None => open_overlay(app, profile_id, EXTERNAL_HOTKEY, TriggerMode::Toggle),
        },
        "down" => {
            if ctrl.opened_by().is_none() {
                open_overlay(app, profile_id, EXTERNAL_HOTKEY, TriggerMode::Hold);
            }
        }
        "up" => {
            if ctrl.opened_by() == Some(EXTERNAL_HOTKEY) {
                overlay_emit(app, "overlay-trigger-up", ());
            }
        }
        "close" => close_overlay(app),
        other => log::warn!("unknown overlay command {other:?}"),
    }
}

/// The hotkey id a plugin's `open_overlay` opens with (no key to release).
const PLUGIN_HOTKEY: u16 = u16::MAX - 1;

/// A plugin's `open_overlay` host call: open on `profile_id` (it must exist), or on the auto-open
/// pick. `Ok(true)` when it opened, `Ok(false)` when it was already open or there was nothing to
/// open.
pub fn plugin_open_overlay(app: &AppHandle, profile_id: Option<String>) -> Result<bool, String> {
    if app.try_state::<Arc<nervedeck_input::PlatformInputBackend>>().is_none() {
        return Err("NerveDeck isn't set up yet".into());
    }
    if let Some(id) = &profile_id {
        let index = app.state::<crate::OverlayStore>().index.lock().unwrap().clone();
        let known = index["profiles"].as_array().into_iter().flatten().any(|p| p["id"].as_str() == Some(id));
        if !known {
            return Err(format!("no overlay profile with id \"{id}\""));
        }
    }
    if overlay_is_open(app) {
        return Ok(false);
    }
    open_overlay(app, profile_id, PLUGIN_HOTKEY, TriggerMode::Toggle);
    Ok(overlay_is_open(app))
}

/// Whether the overlay is on screen (for the plugins' `app_state`).
pub fn overlay_is_open(app: &AppHandle) -> bool {
    app.try_state::<OverlayControl>().is_some_and(|c| c.open.lock().unwrap().is_some())
}

/// Hide the overlay and stop forwarding keys. Idempotent.
pub fn close_overlay(app: &AppHandle) {
    return_focus(app);
    let ctrl = app.state::<OverlayControl>();
    if ctrl.open.lock().unwrap().take().is_none() {
        return;
    }
    *ctrl.closed_at.lock().unwrap() = Some(std::time::Instant::now());
    set_forward_keys(app, false);
    crate::deck_views::overlay_close(app, "overlay");
    overlay_emit(app, "overlay-close", ());
    crate::plugin_host::emit_plugin_event(app, nervedeck_protocol::events::OVERLAY_CLOSED, serde_json::json!({}));
    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
        park_overlay_window(&win);
    }
}

// ── Focus stealing (opt-in) ─────────────────────────────────────────────────

/// `overlay.stealFocus`: when the overlay takes keyboard focus. `true` always, `false`
/// never, `"fullscreen"` only over a full-screen app or one holding the mouse.
/// Unset: always on Windows, full screen only on Linux, never on macOS (where the
/// overlay is otherwise a non-activating panel).
fn steals_focus(overlay: &serde_json::Value, fg: Option<&nervedeck_os::window::Window>) -> bool {
    match &overlay["stealFocus"] {
        serde_json::Value::Bool(on) => *on,
        serde_json::Value::String(mode) if mode == "fullscreen" => foreground_wants_focus_taken(fg),
        _ if cfg!(target_os = "windows") => true,
        _ if cfg!(target_os = "linux") => foreground_wants_focus_taken(fg),
        _ => false,
    }
}

/// The foreground app is full screen or has captured the mouse (a game): the
/// overlay can't be used over it without taking focus.
#[cfg(target_os = "windows")]
fn foreground_wants_focus_taken(fg: Option<&nervedeck_os::window::Window>) -> bool {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClipCursor, GetCursorInfo, GetSystemMetrics, CURSORINFO, CURSOR_SHOWING, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    };
    unsafe {
        // A hidden cursor, or one confined to less than the whole desktop.
        let mut ci: CURSORINFO = std::mem::zeroed();
        ci.cbSize = std::mem::size_of::<CURSORINFO>() as u32;
        if GetCursorInfo(&mut ci) != 0 && ci.flags & CURSOR_SHOWING == 0 {
            return true;
        }
        let mut clip: RECT = std::mem::zeroed();
        if GetClipCursor(&mut clip) != 0
            && ((clip.right - clip.left) < GetSystemMetrics(SM_CXVIRTUALSCREEN)
                || (clip.bottom - clip.top) < GetSystemMetrics(SM_CYVIRTUALSCREEN))
        {
            return true;
        }
    }
    // A window covering its whole monitor without a title bar (nervedeck-os decides).
    fg.is_some_and(|w| w.state.fullscreen)
}

/// Linux: the compositor's (or EWMH's) full-screen state; macOS: the window's own Space.
#[cfg(not(target_os = "windows"))]
fn foreground_wants_focus_taken(fg: Option<&nervedeck_os::window::Window>) -> bool {
    fg.is_some_and(|w| w.state.fullscreen)
}

/// Activate the overlay window if `overlay.stealFocus` asks for it here, remembering
/// who had focus. True when focus was asked for.
fn take_focus(app: &AppHandle, ctrl: &OverlayControl, win: &tauri::WebviewWindow, fg: Option<&nervedeck_os::window::Window>) -> bool {
    let settings = nervedeck_core::config::settings_json();
    let overlay = &settings["overlay"];
    if !steals_focus(overlay, fg) {
        return false;
    }
    ctrl.close_on_blur.store(overlay["hideOnFocusOut"] != false, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    {
        let _ = app;
        let prev = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        *ctrl.focus_return.lock().unwrap() = Some(prev as isize);
        let _ = win.set_focusable(true);
        let _ = win.set_focus();
    }
    #[cfg(target_os = "linux")]
    {
        // Set first: the focus-out handler must see it once focus has arrived.
        *ctrl.focus_return.lock().unwrap() = Some(0);
        let at = win.outer_position().unwrap_or_default();
        if !crate::linux_window::take_focus(app, at.x, at.y) {
            *ctrl.focus_return.lock().unwrap() = None;
            return false;
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        let Some(front) = fg else { return false };
        *ctrl.focus_return.lock().unwrap() = Some(front.pid as isize);
        crate::macos_window::take_focus(win);
    }
    true
}

/// Hand focus back to the window the overlay took it from, so keystrokes and
/// foreground-window actions land there. False (and a no-op) unless the overlay
/// held focus.
pub fn return_focus(app: &AppHandle) -> bool {
    let Some(_prev) = app.state::<OverlayControl>().focus_return.lock().unwrap().take() else {
        return false;
    };
    #[cfg(target_os = "windows")]
    {
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(_prev as _) };
        if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
            let _ = win.set_focusable(false);
        }
    }
    #[cfg(target_os = "linux")]
    crate::linux_window::release_focus(app);
    #[cfg(target_os = "macos")]
    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
        crate::macos_window::release_focus(&win, _prev as i32);
    }
    true
}

/// After [`return_focus`]: wait until the window the overlay opened over is in front again
/// (at most ~300 ms), so keys and window actions land there. macOS and Linux hand focus back
/// asynchronously; where the window can't be read, a short fixed wait stands in.
pub fn wait_focus_returned(app: &AppHandle) {
    let over = app.state::<OverlayControl>().opened_over.lock().unwrap().clone();
    let Some(over) = over else {
        std::thread::sleep(std::time::Duration::from_millis(80));
        return;
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);
    while std::time::Instant::now() < deadline {
        if nervedeck_os::window::foreground().is_some_and(|w| w.id == over.id) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    log::debug!("Focus did not return to {:?} within 300 ms", over.app_id);
}

/// The user moved focus elsewhere (Alt+Tab, taskbar) while the overlay held it:
/// leave it there, and close if `overlay.hideOnFocusOut`.
pub(crate) fn on_focus_lost(app: &AppHandle) {
    let ctrl = app.state::<OverlayControl>();
    if ctrl.focus_return.lock().unwrap().take().is_none() {
        return; // we gave it away ourselves, or never had it
    }
    #[cfg(target_os = "windows")]
    if let Some(win) = app.get_webview_window(OVERLAY_LABEL) {
        let _ = win.set_focusable(false);
    }
    #[cfg(target_os = "linux")]
    crate::linux_window::release_focus(app);
    #[cfg(target_os = "macos")]
    crate::macos_window::stop_taking_key();
    if ctrl.close_on_blur.load(Ordering::SeqCst) {
        close_overlay(app);
    }
}

/// Take the overlay off screen. Windows: never `hide()` it. A hidden WebView2 host
/// can come back composited-but-blank (window "open", nothing drawn, keys
/// swallowed), most often after the prewarm hide at login. Instead leave it
/// shown as a 1x1 click-through transparent window, which keeps rendering.
fn park_overlay_window(win: &tauri::WebviewWindow) {
    let _ = win.set_ignore_cursor_events(true);
    #[cfg(target_os = "windows")]
    {
        let _ = win.set_size(tauri::PhysicalSize::new(1u32, 1u32));
        let _ = win.set_position(tauri::PhysicalPosition::new(0, 0));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = win.hide();
}

// ── Platform helpers ────────────────────────────────────────────────────────

/// DWM fades top-level windows in on every show, which reads as input lag on
/// the overlay. Turn the transition off for this window.
#[cfg(target_os = "windows")]
pub(crate) fn disable_show_animation(win: &tauri::WebviewWindow) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED};
    if let Ok(hwnd) = win.hwnd() {
        let off: i32 = 1;
        unsafe {
            DwmSetWindowAttribute(
                hwnd.0 as _,
                DWMWA_TRANSITIONS_FORCEDISABLED as u32,
                &off as *const i32 as *const _,
                std::mem::size_of::<i32>() as u32,
            )
        };
    }
}

/// macOS: the overlay panel is created with no window animation.
#[cfg(not(target_os = "windows"))]
pub(crate) fn disable_show_animation(_win: &tauri::WebviewWindow) {}

/// Where the overlay window goes for this open: the work area of the monitor
/// under the cursor, plus the cursor in window-relative logical px.
struct OverlayGeometry {
    position: tauri::Position,
    size: tauri::Size,
    /// Cursor relative to the window, logical px.
    cursor: (f64, f64),
    /// Window size, logical px.
    width: f64,
    height: f64,
    scale: f64,
    /// Window's top-left in global logical px (macOS pointer feed).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    origin: (f64, f64),
}

/// Windows: Win32 work area in physical pixels — the same space as
/// GetCursorPos, avoiding Tauri's logical/physical monitor mix-ups.
#[cfg(target_os = "windows")]
fn overlay_geometry(_app: &AppHandle) -> OverlayGeometry {
    let (cx, cy) = cursor_pos(); // physical, virtual-screen space
    let (scale, wx, wy, ww, wh) = work_area_for_point(cx, cy);
    OverlayGeometry {
        position: tauri::PhysicalPosition::new(wx, wy).into(),
        size: tauri::PhysicalSize::new(ww as u32, wh as u32).into(),
        cursor: ((cx - wx) as f64 / scale, (cy - wy) as f64 / scale),
        width: ww as f64 / scale,
        height: wh as f64 / scale,
        scale,
        origin: (wx as f64 / scale, wy as f64 / scale),
    }
}

/// macOS: everything in points (top-left origin), which is what AppKit and
/// Tauri's logical units use, so mixed-DPI monitors need no conversion.
#[cfg(target_os = "macos")]
fn overlay_geometry(app: &AppHandle) -> OverlayGeometry {
    let (scale, (wx, wy, ww, wh), (cx, cy)) = crate::macos_window::work_area_under_cursor(app);
    OverlayGeometry {
        position: tauri::LogicalPosition::new(wx, wy).into(),
        size: tauri::LogicalSize::new(ww, wh).into(),
        cursor: (cx - wx, cy - wy),
        width: ww,
        height: wh,
        scale,
        origin: (wx, wy),
    }
}

/// Linux: physical pixels of the X screen (the overlay is an XWayland
/// override-redirect window; see `linux_window`).
#[cfg(target_os = "linux")]
fn overlay_geometry(app: &AppHandle) -> OverlayGeometry {
    let (scale, (wx, wy, ww, wh), (cx, cy)) = crate::linux_window::work_area_under_cursor(app);
    OverlayGeometry {
        position: tauri::PhysicalPosition::new(wx, wy).into(),
        size: tauri::PhysicalSize::new(ww as u32, wh as u32).into(),
        cursor: ((cx - wx) as f64 / scale, (cy - wy) as f64 / scale),
        width: ww as f64 / scale,
        height: wh as f64 / scale,
        scale,
        origin: (wx as f64 / scale, wy as f64 / scale),
    }
}

/// Show without activating NerveDeck (the app underneath keeps focus).
fn show_overlay_window(win: &tauri::WebviewWindow) {
    #[cfg(target_os = "macos")]
    crate::macos_window::show_overlay_panel(win);
    #[cfg(target_os = "linux")]
    crate::linux_window::show_overlay_window(win);
    #[cfg(target_os = "windows")]
    let _ = win.show();
}

/// Returns (scale, x, y, w, h) of the work area (monitor minus taskbar) of the
/// monitor containing (px, py), all in physical pixels.
#[cfg(target_os = "windows")]
fn work_area_for_point(px: i32, py: i32) -> (f64, i32, i32, i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

    unsafe {
        let pt = POINT { x: px, y: py };
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
        let scale = dpi_x as f64 / 96.0;

        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(hmon, &mut mi);
        let r = mi.rcWork;
        (scale, r.left, r.top, r.right - r.left, r.bottom - r.top)
    }
}

#[cfg(target_os = "windows")]
fn cursor_pos() -> (i32, i32) {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    (pt.x, pt.y)
}
