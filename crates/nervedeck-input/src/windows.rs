//! Windows input backend. Two independent sources, never overlapping:
//!
//! - **OS input** — one pair of low-level keyboard/mouse hooks. Keys and mouse
//!   buttons feed the spawn-trigger matcher; while the overlay is open the
//!   keyboard hook also forwards keys to it, swallowing only the ones it acts
//!   on (Esc, Enter, arrows). The mouse is never captured.
//! - **Hotkeys** — keyboard triggers that are a plain chord (modifiers + one
//!   key) are also registered with `RegisterHotKey`. UIPI keeps the hooks blind
//!   while an elevated window (Task Manager) has focus; system hotkeys still
//!   arrive. Normally the hook fires first and swallows the key, so the hotkey
//!   never sees it and nothing fires twice.
//! - **HID** — hidapi reads every vendor HID collection (`hid.rs`).
//!   Keyboards and mice belong to the OS input path; Windows doesn't let
//!   hidapi open them anyway.

use crate::matcher::{Matcher, Verdict};
use crate::shared::Shared;
use crate::{CapturedBinding, InputBackend, InputEvent, MouseButton};
use anyhow::{Context, Result};
use nervedeck_core::action::INJECTED_INPUT_TAG;
use crossbeam_channel::Sender;
use log::error;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, POINT, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, GetKeyNameTextW, MapVirtualKeyW, SendInput, INPUT, INPUT_KEYBOARD,
            KEYBDINPUT, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, RegisterHotKey, UnregisterHotKey,
            HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN,
        },
        WindowsAndMessaging::{
            CallNextHookEx, GetCursorPos, GetMessageW, PeekMessageW, PostThreadMessageW, SetCursorPos, PM_NOREMOVE, WM_HOTKEY,
            SetWindowsHookExW, UnhookWindowsHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED,
            MSG, MSLLHOOKSTRUCT, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_KEYDOWN, WM_KEYUP,
            WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_RBUTTONDOWN,
            WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
        },
    },
};

/// Posted to the hook thread to request teardown.
const WM_NERVEDECK_QUIT: u32 = 0x8001;
/// Posted to the hook thread when the triggers changed: re-register hotkeys.
const WM_NERVEDECK_HOTKEYS: u32 = 0x8002;

const XBUTTON1_ID: u16 = 1;
const XBUTTON2_ID: u16 = 2;

/// Unassigned VK tapped after a trigger fires with Alt/Win held, so releasing
/// that modifier doesn't open the Start menu or focus a menu bar.
const VK_MENU_MASK: u16 = 0xE8;

/// Whether a key is physically held (stale-key pruning).
pub(crate) fn key_is_down(vk: u32) -> bool {
    (unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000) != 0
}

/// Follow-up for a fired trigger: if Alt/Win is held, tap a masking key so
/// releasing it doesn't open the Start menu / menu bar (RegisterHotKey did
/// this internally).
pub(crate) fn after_fire(m: &Matcher) {
    if !m.held.iter().any(|h| h == "k:18" || h == "k:91") {
        return;
    }
    let key = |up: bool| {
        let mut inp: INPUT = unsafe { std::mem::zeroed() };
        inp.r#type = INPUT_KEYBOARD;
        inp.Anonymous.ki = KEYBDINPUT {
            wVk: VK_MENU_MASK,
            wScan: 0,
            dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
            time: 0,
            dwExtraInfo: INJECTED_INPUT_TAG,
        };
        inp
    };
    let inputs = [key(false), key(true)];
    unsafe { SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
}

// ── Backend ─────────────────────────────────────────────────────────────────

/// Hook procedures are plain functions, so they reach the state through here.
static SHARED: std::sync::OnceLock<Arc<Shared>> = std::sync::OnceLock::new();

pub struct WindowsInputBackend {
    shared: Arc<Shared>,
    running: Mutex<Option<Running>>,
}

/// The threads of one `start`.
struct Running {
    /// The hook thread's id (0: its hooks could not be installed, and it has ended).
    hook_thread: u32,
    hid_stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl WindowsInputBackend {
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

impl InputBackend for WindowsInputBackend {
    fn start(&self) -> Result<()> {
        let mut running = self.running.lock().unwrap();
        if running.is_some() {
            return Ok(());
        }
        if !Arc::ptr_eq(SHARED.get_or_init(|| Arc::clone(&self.shared)), &self.shared) {
            anyhow::bail!("only one input backend can run per process");
        }

        let (tid_tx, tid_rx) = crossbeam_channel::bounded::<u32>(1);
        let handle = thread::Builder::new()
            .name("nervedeck-input-hooks".into())
            .spawn(move || run_hooks(tid_tx))
            .context("failed to spawn input hook thread")?;
        let tid = tid_rx
            .recv_timeout(Duration::from_secs(2))
            .context("input hook thread did not start in time")?;
        let hid_stop = Arc::new(AtomicBool::new(false));
        let r = running.insert(Running { hook_thread: tid, hid_stop: Arc::clone(&hid_stop), threads: vec![handle] });

        let shared = Arc::clone(&self.shared);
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
        r.hid_stop.store(true, Ordering::SeqCst);
        if r.hook_thread != 0 {
            unsafe { PostThreadMessageW(r.hook_thread, WM_NERVEDECK_QUIT, 0, 0) };
        }
        for t in r.threads {
            let _ = t.join();
        }
        self.shared.stopped();
    }

    fn is_running(&self) -> bool {
        self.running.lock().unwrap().is_some()
    }

    fn set_triggers(&self, triggers: Vec<(u16, Vec<String>)>) {
        self.shared.set_triggers(triggers);
        // Hotkeys belong to the thread that registered them.
        if let Some(r) = self.running.lock().unwrap().as_ref().filter(|r| r.hook_thread != 0) {
            unsafe { PostThreadMessageW(r.hook_thread, WM_NERVEDECK_HOTKEYS, 0, 0) };
        }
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

/// Move the pointer by a logical offset (the overlay's edge-clamp warp). Windows
/// works in physical pixels, so the offset is scaled by the window's DPI.
pub fn warp_pointer(dx: f64, dy: f64, scale: f64) {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe {
        GetCursorPos(&mut pt);
        SetCursorPos(pt.x + (dx * scale).round() as i32, pt.y + (dy * scale).round() as i32);
    }
}

// ── OS input: low-level hooks ───────────────────────────────────────────────

fn run_hooks(tid_tx: Sender<u32>) {
    let mhook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), std::ptr::null_mut(), 0) };
    let khook = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), std::ptr::null_mut(), 0) };
    if mhook.is_null() || khook.is_null() {
        error!("failed to install low-level input hooks");
        for hook in [mhook, khook].into_iter().filter(|h| !h.is_null()) {
            unsafe { UnhookWindowsHookEx(hook) };
        }
        let _ = tid_tx.send(0);
        return;
    }
    // The queue has to exist before anyone is told where to post: a quit sent before it is lost.
    unsafe { PeekMessageW(&mut std::mem::zeroed::<MSG>(), std::ptr::null_mut(), 0, 0, PM_NOREMOVE) };
    let _ = tid_tx.send(unsafe { GetCurrentThreadId() });
    let mut hotkeys = register_hotkeys(&[]);

    // The hooks are called from inside GetMessageW; only our messages arrive.
    let mut msg = unsafe { std::mem::zeroed::<MSG>() };
    loop {
        let ret = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
        if ret == 0 || ret == -1 || msg.message == WM_NERVEDECK_QUIT {
            break;
        }
        match msg.message {
            WM_NERVEDECK_HOTKEYS => hotkeys = register_hotkeys(&hotkeys),
            WM_HOTKEY => {
                if let Some(s) = SHARED.get() {
                    s.matcher.lock().unwrap().fire_external(msg.wParam as u16, &s.sender);
                }
            }
            _ => {}
        }
    }
    register_hotkeys_from(&hotkeys, &[]);
    unsafe {
        UnhookWindowsHookEx(mhook);
        UnhookWindowsHookEx(khook);
    }
}

/// Replace the registered hotkeys (`old`) with the current triggers'; returns
/// the ids now registered. Hotkey id = trigger id.
fn register_hotkeys(old: &[u16]) -> Vec<u16> {
    let triggers = SHARED.get().map(|s| s.matcher.lock().unwrap().triggers.clone()).unwrap_or_default();
    register_hotkeys_from(old, &triggers)
}

fn register_hotkeys_from(old: &[u16], triggers: &[(u16, Vec<String>)]) -> Vec<u16> {
    for id in old {
        unsafe { UnregisterHotKey(std::ptr::null_mut(), *id as i32) };
    }
    triggers
        .iter()
        .filter_map(|(id, inputs)| {
            let (mods, vk) = hotkey_chord(inputs)?;
            // Fails when another app owns the chord; the hooks still cover it.
            let ok = unsafe { RegisterHotKey(std::ptr::null_mut(), *id as i32, mods | MOD_NOREPEAT, vk) } != 0;
            ok.then_some(*id)
        })
        .collect()
}

/// A trigger `RegisterHotKey` can express: keys only, exactly one non-modifier.
fn hotkey_chord(inputs: &[String]) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = 0;
    let mut key = None;
    for i in inputs {
        let vk: u32 = i.strip_prefix("k:")?.parse().ok()?;
        match vk {
            0x10 => mods |= MOD_SHIFT,
            0x11 => mods |= MOD_CONTROL,
            0x12 => mods |= MOD_ALT,
            0x5B => mods |= MOD_WIN,
            _ if key.is_some() => return None,
            _ => key = Some(vk),
        }
    }
    Some((mods, key?))
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        if let Some(s) = SHARED.get() {
            if on_mouse(s, wparam as u32, &*(lparam as *const MSLLHOOKSTRUCT)) {
                return 1;
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Handle one mouse event; true swallows it (only a fired trigger button).
fn on_mouse(s: &Shared, msg: u32, ms: &MSLLHOOKSTRUCT) -> bool {
    // Our own injected input never counts as the user's.
    let real = ms.dwExtraInfo != INJECTED_INPUT_TAG;
    match mouse_button(msg, ms.mouseData) {
        Some((button, down)) => real && s.match_mouse_button(button, down) != Verdict::Pass,
        None => false,
    }
}

fn mouse_button(msg: u32, mouse_data: u32) -> Option<(MouseButton, bool)> {
    Some(match msg {
        WM_LBUTTONDOWN => (MouseButton::Left, true),
        WM_LBUTTONUP => (MouseButton::Left, false),
        WM_RBUTTONDOWN => (MouseButton::Right, true),
        WM_RBUTTONUP => (MouseButton::Right, false),
        WM_MBUTTONDOWN => (MouseButton::Middle, true),
        WM_MBUTTONUP => (MouseButton::Middle, false),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let button = match (mouse_data >> 16) as u16 {
                XBUTTON1_ID => MouseButton::X1,
                XBUTTON2_ID => MouseButton::X2,
                _ => return None,
            };
            (button, msg == WM_XBUTTONDOWN)
        }
        _ => return None,
    })
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        if let Some(s) = SHARED.get() {
            let kb = &*(lparam as *const KBDLLHOOKSTRUCT);
            let down = matches!(wparam as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let up = matches!(wparam as u32, WM_KEYUP | WM_SYSKEYUP);
            if kb.dwExtraInfo != INJECTED_INPUT_TAG && (down || up) {
                let vk = normalize_vk(kb.vkCode);
                let (scan, extended) = (kb.scanCode, kb.flags & LLKHF_EXTENDED != 0);
                let matched = s.match_key(vk, down, || key_label(vk, scan, extended));
                if s.forward_key(vk, down) || matched != Verdict::Pass {
                    return 1;
                }
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

/// Left/right modifier VKs fold into one id, so either Ctrl/Alt/Shift/Win
/// matches (as RegisterHotKey did).
fn normalize_vk(vk: u32) -> u32 {
    match vk {
        0xA0 | 0xA1 => 0x10,
        0xA2 | 0xA3 => 0x11,
        0xA4 | 0xA5 => 0x12,
        0x5C => 0x5B,
        _ => vk,
    }
}

fn key_label(vk: u32, scan: u32, extended: bool) -> String {
    match vk {
        0x10 => return "Shift".into(),
        0x11 => return "Ctrl".into(),
        0x12 => return "Alt".into(),
        0x5B => return "Win".into(),
        _ => {}
    }
    let scan = match scan {
        0 => unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) },
        s => s,
    };
    let ext = extended as i32;
    let mut buf = [0u16; 64];
    let n = unsafe { GetKeyNameTextW(((scan as i32) << 16) | (ext << 24), buf.as_mut_ptr(), buf.len() as i32) };
    if n > 0 {
        String::from_utf16_lossy(&buf[..n as usize])
    } else {
        format!("Key 0x{vk:02X}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hooks_go_and_come_back() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let b = WindowsInputBackend::new(tx);
        b.stop();
        for _ in 0..2 {
            b.start().unwrap();
            assert!(b.is_running());
            b.stop();
            assert!(!b.is_running());
        }
    }

    #[test]
    fn only_plain_key_chords_become_hotkeys() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(hotkey_chord(&v(&["k:17", "k:16", "k:32"])), Some((MOD_CONTROL | MOD_SHIFT, 32)));
        assert_eq!(hotkey_chord(&v(&["k:112"])), Some((0, 112)));
        assert_eq!(hotkey_chord(&v(&["k:17", "k:18"])), None); // modifiers only
        assert_eq!(hotkey_chord(&v(&["k:65", "k:66"])), None); // two keys
        assert_eq!(hotkey_chord(&v(&["k:17", "m:x1"])), None); // mouse
    }

    #[test]
    fn mouse_side_buttons_are_decoded() {
        assert_eq!(mouse_button(WM_XBUTTONDOWN, 1 << 16), Some((MouseButton::X1, true)));
        assert_eq!(mouse_button(WM_XBUTTONUP, 2 << 16), Some((MouseButton::X2, false)));
        assert_eq!(mouse_button(0x0200, 0), None); // WM_MOUSEMOVE
    }
}
