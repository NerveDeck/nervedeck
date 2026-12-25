//! macOS input backend. Same model as the Windows backend:
//!
//! - **OS input** — one active Quartz event tap (CGEventTap) on its own
//!   CFRunLoop thread sees key, modifier (FlagsChanged) and mouse-button
//!   events. They feed the shared trigger matcher; returning NULL from the
//!   callback swallows an event (fired trigger, forwarded keys while the overlay
//!   is open, keys typed while recording a binding). The pointer is never
//!   captured.
//! - **HID** — hidapi (IOKit, shared/non-exclusive open) reads vendor
//!   collections (`hid.rs`).
//!
//! macOS keycodes are translated to Windows virtual-key codes so trigger ids
//! (`k:<vk>`) and the overlay's key handling are identical on every OS.
//!
//! Needs **Accessibility** (active tap). Without it tap creation fails; the
//! thread keeps retrying, so granting the permission while NerveDeck runs takes
//! effect without a restart. In `npm run dev` the permission belongs to the
//! terminal that launched the app.

use crate::matcher::{Matcher, Verdict};
use crate::shared::Shared;
use crate::{CapturedBinding, InputBackend, InputEvent, InputPermissions, MouseButton};
use anyhow::{Context, Result};
use nervedeck_core::action::INJECTED_INPUT_TAG;
use crossbeam_channel::Sender;
use log::{info, warn};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

// ── CoreGraphics / CoreFoundation FFI ────────────────────────────────────────

type CFTypeRef = *const c_void;
type CFMachPortRef = *mut c_void;
type CFRunLoopRef = *mut c_void;
type CGEventRef = *mut c_void;
type CGEventTapCallBack = unsafe extern "C" fn(*mut c_void, u32, CGEventRef, *mut c_void) -> CGEventRef;

#[repr(C)]
#[derive(Clone, Copy)]
struct CGPoint {
    x: f64,
    y: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(
        tap: u32,
        place: u32,
        options: u32,
        events_of_interest: u64,
        callback: CGEventTapCallBack,
        user_info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetIntegerValueField(event: CGEventRef, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventGetFlags(event: CGEventRef) -> u64;
    fn CGEventCreate(source: *const c_void) -> CGEventRef;
    fn CGEventGetLocation(event: CGEventRef) -> CGPoint;
    fn CGEventCreateMouseEvent(source: *const c_void, ty: u32, pos: CGPoint, button: u32) -> CGEventRef;
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: CFTypeRef) -> bool;
    static kAXTrustedCheckOptionPrompt: CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFMachPortCreateRunLoopSource(allocator: CFTypeRef, port: CFMachPortRef, order: isize) -> *mut c_void;
    fn CFMachPortInvalidate(port: CFMachPortRef);
    fn CFRunLoopGetCurrent() -> CFRunLoopRef;
    fn CFRunLoopAddSource(rl: CFRunLoopRef, source: *mut c_void, mode: CFTypeRef);
    fn CFRunLoopRun();
    fn CFRunLoopStop(rl: CFRunLoopRef);
    fn CFRelease(cf: CFTypeRef);
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFTypeRef;
    static kCFRunLoopCommonModes: CFTypeRef;
    static kCFBooleanTrue: CFTypeRef;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
}

const TAP_HID: u32 = 0;
const TAP_SESSION: u32 = 1;
const TAP_HEAD_INSERT: u32 = 0;
const TAP_OPTION_DEFAULT: u32 = 0;
const SOURCE_STATE_HID: i32 = 1;

const EV_LEFT_DOWN: u32 = 1;
const EV_LEFT_UP: u32 = 2;
const EV_RIGHT_DOWN: u32 = 3;
const EV_RIGHT_UP: u32 = 4;
const EV_MOUSE_MOVED: u32 = 5;
const EV_KEY_DOWN: u32 = 10;
const EV_KEY_UP: u32 = 11;
const EV_FLAGS_CHANGED: u32 = 12;
const EV_OTHER_DOWN: u32 = 25;
const EV_OTHER_UP: u32 = 26;
const EV_TAP_DISABLED_BY_TIMEOUT: u32 = 0xFFFF_FFFE;
const EV_TAP_DISABLED_BY_USER_INPUT: u32 = 0xFFFF_FFFF;

const FIELD_MOUSE_BUTTON_NUMBER: u32 = 3;
const FIELD_KEYCODE: u32 = 9;
/// kCGEventSourceUserData: NerveDeck stamps `INJECTED_INPUT_TAG` here on events
/// it posts, so its own input never counts as the user's.
pub const FIELD_SOURCE_USER_DATA: u32 = 42;

// ── Keycodes ────────────────────────────────────────────────────────────────

use nervedeck_core::macos::{keycode_to_vk, KEYS};

/// Device-dependent flag bit (NX_DEVICE*KEYMASK) telling whether this exact
/// modifier key is down, so left/right are judged independently.
fn modifier_device_bit(keycode: u16) -> Option<u64> {
    Some(match keycode {
        0x3B => 0x0000_0001, // left control
        0x38 => 0x0000_0002, // left shift
        0x3C => 0x0000_0004, // right shift
        0x37 => 0x0000_0008, // left command
        0x36 => 0x0000_0010, // right command
        0x3A => 0x0000_0020, // left option
        0x3D => 0x0000_0040, // right option
        0x3E => 0x0000_2000, // right control
        _ => return None,
    })
}

// ── Platform hooks used by the shared matcher ───────────────────────────────

/// Whether a key is physically held (stale-key pruning). Unmapped VKs count
/// as held so they're never pruned by mistake.
pub(crate) fn key_is_down(vk: u32) -> bool {
    let mut any = false;
    for (keycode, _, _) in KEYS.iter().filter(|(_, v, _)| *v == vk) {
        any = true;
        if unsafe { CGEventSourceKeyState(SOURCE_STATE_HID, *keycode) } {
            return true;
        }
    }
    !any
}

/// macOS has no release-opens-a-menu behaviour for Option/Command.
pub(crate) fn after_fire(_m: &Matcher) {}

// ── Permissions ─────────────────────────────────────────────────────────────

/// Granted when macOS says so, or when the thing the permission is for demonstrably
/// works. The preflight calls can disagree with System Settings on newer macOS
/// (the privacy panes were reorganised), but a live event tap or an open HID
/// device can't exist without the grant, so that is the ground truth.
pub fn input_permissions() -> InputPermissions {
    unsafe {
        InputPermissions {
            accessibility: AXIsProcessTrusted() || !TAP.load(Ordering::SeqCst).is_null(),
            input_monitoring: CGPreflightListenEventAccess() || crate::hid::open_device_count() > 0,
        }
    }
}

/// Show the system prompts for Accessibility (needed for the event tap and
/// key injection) and Input Monitoring (needed for HID devices). macOS only
/// shows each prompt once; afterwards the user has to use System Settings.
pub fn request_input_permissions() -> Result<(), String> {
    unsafe {
        let keys = [kAXTrustedCheckOptionPrompt];
        let values = [kCFBooleanTrue];
        let opts = CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            1,
            &kCFTypeDictionaryKeyCallBacks as *const c_void,
            &kCFTypeDictionaryValueCallBacks as *const c_void,
        );
        AXIsProcessTrustedWithOptions(opts);
        if !opts.is_null() {
            CFRelease(opts);
        }
        if !CGPreflightListenEventAccess() {
            CGRequestListenEventAccess();
        }
    }
    Ok(())
}

/// Open the System Settings privacy pane for `kind` ("accessibility" or
/// "input_monitoring").
pub fn open_permission_settings(kind: &str) {
    let pane = match kind {
        "input_monitoring" => "Privacy_ListenEvent",
        _ => "Privacy_Accessibility",
    };
    // The Settings app's own extension id (macOS 13+) first; the legacy
    // `com.apple.preference.security` id is redirected on newer systems and can land
    // on an unrelated pane (e.g. Data & Privacy). Fall back to it only if `open` fails.
    let urls = [
        format!("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?{pane}"),
        format!("x-apple.systempreferences:com.apple.preference.security?{pane}"),
        "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension".to_string(),
    ];
    for url in urls {
        match std::process::Command::new("open").arg(&url).status() {
            Ok(st) if st.success() => return,
            Ok(_) => continue,
            Err(e) => {
                warn!("failed to open System Settings: {e}");
                return;
            }
        }
    }
}

// ── Backend ─────────────────────────────────────────────────────────────────

/// The tap callback is a plain function, so it reaches the state through here.
static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
/// The live tap, so the callback can re-enable it after a timeout.
static TAP: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

pub struct MacInputBackend {
    shared: Arc<Shared>,
    running: Mutex<Option<Running>>,
}

/// The threads of one `start`.
struct Running {
    /// For the tap thread and the HID readers.
    quit: Arc<AtomicBool>,
    run_loop: Arc<AtomicPtr<c_void>>,
    threads: Vec<JoinHandle<()>>,
}

impl MacInputBackend {
    pub fn new(tx: Sender<InputEvent>) -> Self {
        Self {
            shared: Arc::new(Shared::new(tx)),
            running: Mutex::new(None),
        }
    }

    /// Record the next combo: every key, button or HID control pressed until
    /// all of them are released again. `None` on timeout; an empty binding
    /// when the user cancelled with a lone Esc.
    pub fn capture_binding(&self, timeout: Duration) -> Option<CapturedBinding> {
        self.shared.capture_binding(timeout)
    }

    /// End a running `capture_binding` now (reported as cancelled).
    pub fn cancel_capture(&self) {
        self.shared.cancel_capture()
    }
}

impl InputBackend for MacInputBackend {
    fn start(&self) -> Result<()> {
        let mut running = self.running.lock().unwrap();
        if running.is_some() {
            return Ok(());
        }
        if !Arc::ptr_eq(SHARED.get_or_init(|| Arc::clone(&self.shared)), &self.shared) {
            anyhow::bail!("only one input backend can run per process");
        }
        if !unsafe { AXIsProcessTrusted() } {
            warn!(
                "Accessibility permission not granted: overlay keybinds won't work until NerveDeck (or, \
                 in dev, the terminal running it) is enabled in System Settings → Privacy & \
                 Security → Accessibility"
            );
            let _ = request_input_permissions();
        }

        let quit = Arc::new(AtomicBool::new(false));
        let run_loop = Arc::new(AtomicPtr::new(std::ptr::null_mut()));
        let r = running.insert(Running { quit: Arc::clone(&quit), run_loop: Arc::clone(&run_loop), threads: Vec::new() });
        let (shared, hid_stop) = (Arc::clone(&self.shared), Arc::clone(&quit));
        r.threads.push(
            thread::Builder::new()
                .name("nervedeck-input-tap".into())
                .spawn(move || run_tap(quit, run_loop))
                .context("failed to spawn input tap thread")?,
        );

        r.threads.push(
            thread::Builder::new()
                .name("nervedeck-input-hid".into())
                .spawn(move || crate::hid::run_hid(shared, hid_stop))
                .context("failed to spawn HID thread")?,
        );
        Ok(())
    }

    fn stop(&self) {
        let mut running = self.running.lock().unwrap();
        let Some(r) = running.take() else { return };
        r.quit.store(true, Ordering::SeqCst);
        for t in r.threads {
            // Asked again until it ends: a stop that comes just before the loop runs is lost.
            while !t.is_finished() {
                let rl = r.run_loop.load(Ordering::SeqCst);
                if !rl.is_null() {
                    unsafe { CFRunLoopStop(rl) };
                }
                thread::sleep(Duration::from_millis(10));
            }
            let _ = t.join();
        }
        self.shared.stopped();
    }

    fn is_running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    fn set_triggers(&self, triggers: Vec<(u16, Vec<String>)>) {
        self.shared.set_triggers(triggers);
    }

    fn set_forward_keys(&self, on: bool) {
        self.shared.set_forwarding(on);
    }

    fn set_overlay_keys(&self, keys: Vec<u32>) {
        self.shared.set_overlay_keys(keys);
    }

    fn held_modifiers(&self) -> Vec<u32> {
        self.shared.held_modifiers()
    }
}

/// Current cursor position in global points, top-left origin (Quartz space,
/// same as Tauri's logical coordinates on macOS). Safe from any thread.
pub fn cursor_location() -> Option<(f64, f64)> {
    unsafe {
        let probe = CGEventCreate(std::ptr::null());
        if probe.is_null() {
            return None;
        }
        let p = CGEventGetLocation(probe);
        CFRelease(probe);
        Some((p.x, p.y))
    }
}

/// Move the pointer by a logical offset (the overlay's edge-clamp warp). Quartz
/// works in points, so no scaling. Posted as a tagged mouse-moved event so
/// the webview under the pointer sees the move.
pub fn warp_pointer(dx: f64, dy: f64, _scale: f64) {
    unsafe {
        let probe = CGEventCreate(std::ptr::null());
        if probe.is_null() {
            return;
        }
        let p = CGEventGetLocation(probe);
        CFRelease(probe);
        let target = CGPoint { x: p.x + dx, y: p.y + dy };
        let ev = CGEventCreateMouseEvent(std::ptr::null(), EV_MOUSE_MOVED, target, 0);
        if ev.is_null() {
            return;
        }
        CGEventSetIntegerValueField(ev, FIELD_SOURCE_USER_DATA, INJECTED_INPUT_TAG as i64);
        CGEventPost(TAP_HID, ev);
        CFRelease(ev);
    }
}

// ── Tap thread ──────────────────────────────────────────────────────────────

fn create_tap() -> CFMachPortRef {
    let mask = [
        EV_KEY_DOWN, EV_KEY_UP, EV_FLAGS_CHANGED,
        EV_LEFT_DOWN, EV_LEFT_UP, EV_RIGHT_DOWN, EV_RIGHT_UP, EV_OTHER_DOWN, EV_OTHER_UP,
    ]
    .iter()
    .fold(0u64, |m, t| m | (1u64 << t));
    for location in [TAP_SESSION, TAP_HID] {
        let tap = unsafe {
            CGEventTapCreate(location, TAP_HEAD_INSERT, TAP_OPTION_DEFAULT, mask, tap_callback, std::ptr::null_mut())
        };
        if !tap.is_null() {
            info!("CGEventTap created (location={location})");
            return tap;
        }
    }
    std::ptr::null_mut()
}

fn run_tap(quit: Arc<AtomicBool>, run_loop: Arc<AtomicPtr<c_void>>) {
    let mut warned = false;
    let tap = loop {
        if quit.load(Ordering::SeqCst) {
            return;
        }
        let tap = create_tap();
        if !tap.is_null() {
            break tap;
        }
        if !warned {
            warn!("CGEventTapCreate failed (Accessibility permission missing?); retrying until granted");
            warned = true;
        }
        thread::sleep(Duration::from_secs(1));
    };
    TAP.store(tap, Ordering::SeqCst);

    unsafe {
        let source = CFMachPortCreateRunLoopSource(std::ptr::null(), tap, 0);
        let rl = CFRunLoopGetCurrent();
        CFRunLoopAddSource(rl, source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        run_loop.store(rl, Ordering::SeqCst);

        if !quit.load(Ordering::SeqCst) {
            CFRunLoopRun();
        }

        run_loop.store(std::ptr::null_mut(), Ordering::SeqCst);
        TAP.store(std::ptr::null_mut(), Ordering::SeqCst);
        CGEventTapEnable(tap, false);
        CFMachPortInvalidate(tap);
        CFRelease(source);
        CFRelease(tap);
    }
}

unsafe extern "C" fn tap_callback(_proxy: *mut c_void, ty: u32, event: CGEventRef, _user: *mut c_void) -> CGEventRef {
    if ty == EV_TAP_DISABLED_BY_TIMEOUT || ty == EV_TAP_DISABLED_BY_USER_INPUT {
        // macOS disables a tap it thinks is slow; turn it straight back on.
        let tap = TAP.load(Ordering::SeqCst);
        if !tap.is_null() {
            CGEventTapEnable(tap, true);
        }
        return event;
    }
    let Some(s) = SHARED.get() else { return event };
    // Our own injected input never counts as the user's.
    if CGEventGetIntegerValueField(event, FIELD_SOURCE_USER_DATA) == INJECTED_INPUT_TAG as i64 {
        return event;
    }
    let swallow = match ty {
        EV_KEY_DOWN | EV_KEY_UP => on_key(s, event, ty == EV_KEY_DOWN),
        EV_FLAGS_CHANGED => on_flags_changed(s, event),
        _ => match mouse_button(ty, CGEventGetIntegerValueField(event, FIELD_MOUSE_BUTTON_NUMBER)) {
            Some((button, down)) => s.match_mouse_button(button, down) != Verdict::Pass,
            None => false,
        },
    };
    if swallow {
        std::ptr::null_mut()
    } else {
        event
    }
}

fn keycode_of(event: CGEventRef) -> u16 {
    unsafe { CGEventGetIntegerValueField(event, FIELD_KEYCODE) as u16 }
}

/// Key down/up (auto-repeat arrives as more downs, as on Windows).
fn on_key(s: &Shared, event: CGEventRef, down: bool) -> bool {
    let Some((vk, label)) = keycode_to_vk(keycode_of(event)) else { return false };
    let flags = unsafe { CGEventGetFlags(event) };
    sync_modifiers(s, flags);
    let flag_down = move |v: u32| MODIFIER_FLAGS.iter().any(|(m, f)| *m == v && flags & f != 0);
    let matched = s.match_key_with(vk, down, || label.to_owned(), |v| flag_down(v) || key_is_down(v));
    let forwarded = s.forward_key(vk, down);
    forwarded || matched != Verdict::Pass
}

/// Modifier VK → device-independent event flag.
const MODIFIER_FLAGS: [(u32, u64); 4] = [
    (0x10, 0x0002_0000), // shift
    (0x11, 0x0004_0000), // control
    (0x12, 0x0008_0000), // option
    (0x5B, 0x0010_0000), // command
];

/// Modifier state also rides on every key event's flags. Input injected by
/// other software (System Events, remote desktop, VM viewers, Karabiner)
/// often sets those flags without sending FlagsChanged, so reconcile the
/// matcher's held modifiers with them before matching the key.
fn sync_modifiers(s: &Shared, flags: u64) {
    let held: Vec<String> = s.matcher.lock().unwrap().held.clone();
    for (vk, flag) in MODIFIER_FLAGS {
        let id = format!("k:{vk}");
        let is_held = held.contains(&id);
        let is_set = flags & flag != 0;
        if is_set != is_held {
            let label = KEYS.iter().find(|(_, v, _)| *v == vk).map(|k| k.2).unwrap_or("");
            s.match_key_with(vk, is_set, || label.to_owned(), |_| true);
        }
    }
}

/// A modifier went down or up. Which one, and in which direction, comes from
/// the keycode plus its device-dependent flag bit.
fn on_flags_changed(s: &Shared, event: CGEventRef) -> bool {
    let keycode = keycode_of(event);
    let (Some((vk, label)), Some(bit)) = (keycode_to_vk(keycode), modifier_device_bit(keycode)) else {
        return false; // Caps Lock, Fn: not trigger keys.
    };
    let down = unsafe { CGEventGetFlags(event) } & bit != 0;
    handle_key(s, vk, down, label)
}

fn handle_key(s: &Shared, vk: u32, down: bool, label: &'static str) -> bool {
    let matched = s.match_key(vk, down, || label.to_owned());
    // Both run: forwarding must see every key even when the matcher hid it.
    let forwarded = s.forward_key(vk, down);
    forwarded || matched != Verdict::Pass
}

fn mouse_button(ty: u32, number: i64) -> Option<(MouseButton, bool)> {
    let down = matches!(ty, EV_LEFT_DOWN | EV_RIGHT_DOWN | EV_OTHER_DOWN);
    let button = match ty {
        EV_LEFT_DOWN | EV_LEFT_UP => MouseButton::Left,
        EV_RIGHT_DOWN | EV_RIGHT_UP => MouseButton::Right,
        EV_OTHER_DOWN | EV_OTHER_UP => match number {
            2 => MouseButton::Middle,
            3 => MouseButton::X1,
            4 => MouseButton::X2,
            _ => return None,
        },
        _ => return None,
    };
    Some((button, down))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_have_device_bits() {
        for (keycode, vk, _) in KEYS {
            if matches!(vk, 0x10 | 0x11 | 0x12 | 0x5B) {
                assert!(modifier_device_bit(*keycode).is_some(), "keycode {keycode:#x}");
            }
        }
    }

    #[test]
    fn other_mouse_buttons_are_decoded() {
        assert_eq!(mouse_button(EV_OTHER_DOWN, 2), Some((MouseButton::Middle, true)));
        assert_eq!(mouse_button(EV_OTHER_UP, 3), Some((MouseButton::X1, false)));
        assert_eq!(mouse_button(EV_OTHER_DOWN, 4), Some((MouseButton::X2, true)));
        assert_eq!(mouse_button(EV_OTHER_DOWN, 7), None);
        assert_eq!(mouse_button(EV_LEFT_UP, 0), Some((MouseButton::Left, false)));
    }
}
