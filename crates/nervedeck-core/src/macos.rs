//! macOS OS integration shared by the core actions and the Tauri app: the
//! keycode table, key/media-key injection, master volume and app icons. The
//! frontmost window and app activation live in `nervedeck-os`.
//!
//! Key injection needs the Accessibility permission (same grant as the input
//! backend's event tap).

use anyhow::{bail, Context, Result};
use objc2::rc::Retained;
use objc2::AllocAnyThread;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSEvent, NSEventModifierFlags, NSEventType,
    NSWorkspace,
};
use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
use std::ffi::c_void;

// ── Keycode table ───────────────────────────────────────────────────────────

/// (macOS kVK keycode, Windows VK, label). Every platform speaks Windows VKs
/// (`k:<vk>` trigger ids, a menu's keys, sendkeys), so this is the
/// one translation table. Modifiers appear twice (left/right) and fold into
/// one side-agnostic VK; the first entry per VK is the canonical key.
pub const KEYS: &[(u16, u32, &str)] = &[
    (0x00, 0x41, "A"), (0x0B, 0x42, "B"), (0x08, 0x43, "C"), (0x02, 0x44, "D"),
    (0x0E, 0x45, "E"), (0x03, 0x46, "F"), (0x05, 0x47, "G"), (0x04, 0x48, "H"),
    (0x22, 0x49, "I"), (0x26, 0x4A, "J"), (0x28, 0x4B, "K"), (0x25, 0x4C, "L"),
    (0x2E, 0x4D, "M"), (0x2D, 0x4E, "N"), (0x1F, 0x4F, "O"), (0x23, 0x50, "P"),
    (0x0C, 0x51, "Q"), (0x0F, 0x52, "R"), (0x01, 0x53, "S"), (0x11, 0x54, "T"),
    (0x20, 0x55, "U"), (0x09, 0x56, "V"), (0x0D, 0x57, "W"), (0x07, 0x58, "X"),
    (0x10, 0x59, "Y"), (0x06, 0x5A, "Z"),
    (0x1D, 0x30, "0"), (0x12, 0x31, "1"), (0x13, 0x32, "2"), (0x14, 0x33, "3"),
    (0x15, 0x34, "4"), (0x17, 0x35, "5"), (0x16, 0x36, "6"), (0x1A, 0x37, "7"),
    (0x1C, 0x38, "8"), (0x19, 0x39, "9"),
    (0x7A, 0x70, "F1"), (0x78, 0x71, "F2"), (0x63, 0x72, "F3"), (0x76, 0x73, "F4"),
    (0x60, 0x74, "F5"), (0x61, 0x75, "F6"), (0x62, 0x76, "F7"), (0x64, 0x77, "F8"),
    (0x65, 0x78, "F9"), (0x6D, 0x79, "F10"), (0x67, 0x7A, "F11"), (0x6F, 0x7B, "F12"),
    (0x69, 0x7C, "F13"), (0x6B, 0x7D, "F14"), (0x71, 0x7E, "F15"), (0x6A, 0x7F, "F16"),
    (0x40, 0x80, "F17"), (0x4F, 0x81, "F18"), (0x50, 0x82, "F19"), (0x5A, 0x83, "F20"),
    (0x31, 0x20, "Space"), (0x24, 0x0D, "Return"), (0x4C, 0x0D, "Enter"), (0x30, 0x09, "Tab"),
    (0x33, 0x08, "Delete"), (0x35, 0x1B, "Esc"), (0x75, 0x2E, "Forward Delete"),
    (0x72, 0x2D, "Help"), (0x73, 0x24, "Home"), (0x77, 0x23, "End"),
    (0x74, 0x21, "Page Up"), (0x79, 0x22, "Page Down"),
    (0x7B, 0x25, "Left"), (0x7E, 0x26, "Up"), (0x7C, 0x27, "Right"), (0x7D, 0x28, "Down"),
    (0x29, 0xBA, ";"), (0x18, 0xBB, "="), (0x2B, 0xBC, ","), (0x1B, 0xBD, "-"),
    (0x2F, 0xBE, "."), (0x2C, 0xBF, "/"), (0x32, 0xC0, "`"), (0x21, 0xDB, "["),
    (0x2A, 0xDC, "\\"), (0x1E, 0xDD, "]"), (0x27, 0xDE, "'"), (0x0A, 0xE2, "§"),
    (0x52, 0x60, "Num 0"), (0x53, 0x61, "Num 1"), (0x54, 0x62, "Num 2"), (0x55, 0x63, "Num 3"),
    (0x56, 0x64, "Num 4"), (0x57, 0x65, "Num 5"), (0x58, 0x66, "Num 6"), (0x59, 0x67, "Num 7"),
    (0x5B, 0x68, "Num 8"), (0x5C, 0x69, "Num 9"), (0x43, 0x6A, "Num *"), (0x45, 0x6B, "Num +"),
    (0x4E, 0x6D, "Num -"), (0x41, 0x6E, "Num ."), (0x4B, 0x6F, "Num /"), (0x47, 0x0C, "Clear"),
    (0x39, 0x14, "Caps Lock"),
    // Modifiers (FlagsChanged events).
    (0x38, 0x10, "Shift"), (0x3C, 0x10, "Shift"),
    (0x3B, 0x11, "Control"), (0x3E, 0x11, "Control"),
    (0x3A, 0x12, "Option"), (0x3D, 0x12, "Option"),
    (0x37, 0x5B, "Command"), (0x36, 0x5B, "Command"),
];

pub fn keycode_to_vk(keycode: u16) -> Option<(u32, &'static str)> {
    KEYS.iter().find(|(k, _, _)| *k == keycode).map(|(_, vk, label)| (*vk, *label))
}

/// Canonical macOS keycode for a Windows VK.
pub fn vk_to_keycode(vk: u32) -> Option<u16> {
    KEYS.iter().find(|(_, v, _)| *v == vk).map(|(k, _, _)| *k)
}

// ── CoreGraphics FFI ────────────────────────────────────────────────────────

type CGEventRef = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventCreateKeyboardEvent(source: *const c_void, keycode: u16, down: bool) -> CGEventRef;
    fn CGEventSetFlags(event: CGEventRef, flags: u64);
    fn CGEventSetIntegerValueField(event: CGEventRef, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: CGEventRef);
    fn AXIsProcessTrusted() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(cf: *const c_void);
}

const TAP_HID: u32 = 0;
const FIELD_SOURCE_USER_DATA: u32 = 42;

const FLAG_SHIFT: u64 = 0x0002_0000;
const FLAG_CONTROL: u64 = 0x0004_0000;
const FLAG_OPTION: u64 = 0x0008_0000;
const FLAG_COMMAND: u64 = 0x0010_0000;
const FLAG_NUMERIC_PAD: u64 = 0x0020_0000;
const FLAG_SECONDARY_FN: u64 = 0x0080_0000;

/// Flags a real keyboard sets on a key's own events: arrows carry NumericPad +
/// Fn, and F-keys / Home / End / Page Up/Down / Forward Delete / Help carry Fn.
/// System shortcuts are matched against the full mask (Mission Control is
/// ⌃↑ with Fn, `0x840000`), so injected keys without them never trigger.
fn implicit_flags(keycode: u16) -> u64 {
    match keycode {
        123..=126 => FLAG_NUMERIC_PAD | FLAG_SECONDARY_FN,
        // F1–F20
        122 | 120 | 99 | 118 | 96 | 97 | 98 | 100 | 101 | 109 | 103 | 111 | 105 | 107 | 113 | 106 | 64 | 79 | 80 | 90 => FLAG_SECONDARY_FN,
        // Home, End, Page Up, Page Down, Forward Delete, Help
        115 | 119 | 116 | 121 | 117 | 114 => FLAG_SECONDARY_FN,
        _ => 0,
    }
}

fn modifier_flag(vk: u32) -> u64 {
    match vk {
        0x10 | 0xA0 | 0xA1 => FLAG_SHIFT,
        0x11 | 0xA2 | 0xA3 => FLAG_CONTROL,
        0x12 | 0xA4 | 0xA5 => FLAG_OPTION,
        0x5B | 0x5C => FLAG_COMMAND,
        _ => 0,
    }
}

// ── Key injection ───────────────────────────────────────────────────────────

/// A sendkeys token: a key (as a Windows VK) or a media key (NX_KEYTYPE_*).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Token {
    Key(u32),
    Media(i64),
}

/// Token grammar shared with Windows (`action::send_keys`). `mod` is Command
/// here (Ctrl on Windows); `win`/`meta`/`cmd` are the Command key.
pub(crate) fn parse_token(token: &str) -> Option<Token> {
    let t = token.to_ascii_lowercase();
    let vk = match t.as_str() {
        "ctrl" | "control" | "lctrl" | "rctrl" => 0x11,
        "alt" | "opt" | "option" | "lalt" | "ralt" => 0x12,
        "shift" | "lshift" | "rshift" => 0x10,
        "win" | "meta" | "cmd" | "command" | "super" | "mod" => 0x5B,
        "volup" | "volumeup" => return Some(Token::Media(0)),
        "voldown" | "volumedown" => return Some(Token::Media(1)),
        "mute" | "volumemute" => return Some(Token::Media(7)),
        "playpause" | "play" => return Some(Token::Media(16)),
        "next" | "nexttrack" => return Some(Token::Media(17)),
        "prev" | "prevtrack" => return Some(Token::Media(18)),
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "space" => 0x20,
        "tab" => 0x09,
        "backspace" => 0x08,
        "del" | "delete" => 0x2E,
        "ins" | "insert" | "help" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pgup" | "pageup" => 0x21,
        "pgdn" | "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "." | "period" => 0xBE,
        "," | "comma" => 0xBC,
        ";" | "semicolon" => 0xBA,
        "/" | "slash" => 0xBF,
        "`" | "backtick" | "grave" => 0xC0,
        "[" | "lbracket" => 0xDB,
        "\\" | "backslash" => 0xDC,
        "]" | "rbracket" => 0xDD,
        "'" | "quote" | "apostrophe" => 0xDE,
        "-" | "minus" => 0xBD,
        "=" | "equals" => 0xBB,
        "capslock" => 0x14,
        f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u32>().is_ok_and(|n| (1..=20).contains(&n)) => {
            0x6F + f[1..].parse::<u32>().unwrap()
        }
        _ => {
            let mut chars = t.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => c.to_ascii_uppercase() as u32,
                _ => return None,
            }
        }
    };
    Some(Token::Key(vk))
}

/// Lock the screen now, as  ▸ Lock Screen does (`SACLockScreenImmediate` in
/// the private login.framework, stable since macOS 10.13). Resolved at call
/// time so a macOS without it reports an error instead of failing to launch.
pub fn lock_screen() -> Result<()> {
    extern "C" {
        fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut std::ffi::c_void;
        fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    const RTLD_LAZY: i32 = 1;
    let h = unsafe { dlopen(c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login".as_ptr(), RTLD_LAZY) };
    let f = if h.is_null() { std::ptr::null_mut() } else { unsafe { dlsym(h, c"SACLockScreenImmediate".as_ptr()) } };
    if f.is_null() {
        bail!("this macOS has no lock-screen call (SACLockScreenImmediate)");
    }
    let f: extern "C" fn() -> i32 = unsafe { std::mem::transmute(f) };
    match f() {
        0 => Ok(()),
        e => bail!("lock screen failed (error {e})"),
    }
}

/// Press every key in order, then release in reverse (a chord). Media keys
/// are tapped one after another. Unknown tokens are an error, so a typo never
/// sends half a chord.
pub fn send_keys(tokens: &[&str]) -> Result<()> {
    let parsed: Vec<Token> = tokens
        .iter()
        .map(|t| parse_token(t).with_context(|| format!("unknown key {t:?}")))
        .collect::<Result<_>>()?;
    if !unsafe { AXIsProcessTrusted() } {
        bail!("NerveDeck needs the Accessibility permission to send keys (System Settings → Privacy & Security → Accessibility)");
    }
    let mut keys = Vec::new();
    for tok in parsed {
        match tok {
            Token::Media(key) => {
                post_media_key(key, true)?;
                post_media_key(key, false)?;
            }
            Token::Key(vk) => keys.push((vk, vk_to_keycode(vk).with_context(|| format!("no macOS key for VK {vk:#x}"))?)),
        }
    }
    let mut flags = 0u64;
    for &(vk, code) in &keys {
        flags |= modifier_flag(vk);
        post_key(code, true, flags | implicit_flags(code));
    }
    for &(vk, code) in keys.iter().rev() {
        post_key(code, false, flags | implicit_flags(code));
        flags &= !modifier_flag(vk);
    }
    Ok(())
}

fn post_key(keycode: u16, down: bool, flags: u64) {
    unsafe {
        let ev = CGEventCreateKeyboardEvent(std::ptr::null(), keycode, down);
        if ev.is_null() {
            return;
        }
        CGEventSetFlags(ev, flags);
        CGEventSetIntegerValueField(ev, FIELD_SOURCE_USER_DATA, crate::action::INJECTED_INPUT_TAG as i64);
        CGEventPost(TAP_HID, ev);
        CFRelease(ev);
    }
}

/// Media/volume keys are NX_SYSDEFINED events (subtype 8), the same events
/// the keyboard's F7–F12 media row sends, so the system HUD shows too.
fn post_media_key(key: i64, down: bool) -> Result<()> {
    let state: i64 = if down { 0xA } else { 0xB };
    let ev = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
        NSEventType::SystemDefined,
        NSPoint::new(0.0, 0.0),
        NSEventModifierFlags((state as usize) << 8),
        0.0,
        0,
        None,
        8,
        ((key << 16) | (state << 8)) as isize,
        -1,
    )
    .context("could not create media key event")?;
    let cg = ev.CGEvent().context("media key event has no CGEvent")?;
    let raw = Retained::as_ptr(&cg) as CGEventRef;
    unsafe {
        CGEventSetIntegerValueField(raw, FIELD_SOURCE_USER_DATA, crate::action::INJECTED_INPUT_TAG as i64);
        CGEventPost(TAP_HID, raw);
    }
    Ok(())
}

// ── Volume (CoreAudio) ──────────────────────────────────────────────────────

#[repr(C)]
struct PropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[link(name = "CoreAudio", kind = "framework")]
extern "C" {
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn AudioObjectSetPropertyData(
        object: u32,
        address: *const PropertyAddress,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        data: *const c_void,
    ) -> i32;
}

const fn fourcc(s: &[u8; 4]) -> u32 {
    ((s[0] as u32) << 24) | ((s[1] as u32) << 16) | ((s[2] as u32) << 8) | s[3] as u32
}

const SYSTEM_OBJECT: u32 = 1;
const SCOPE_GLOBAL: u32 = fourcc(b"glob");
const SCOPE_OUTPUT: u32 = fourcc(b"outp");
const DEFAULT_OUTPUT_DEVICE: u32 = fourcc(b"dOut");
/// kAudioHardwareServiceDeviceProperty_VirtualMainVolume: the one master
/// level the menu-bar slider moves, whatever the device's channel layout.
const VIRTUAL_MAIN_VOLUME: u32 = fourcc(b"vmvc");
const MUTE: u32 = fourcc(b"mute");

fn default_output_device() -> Result<u32> {
    let addr = PropertyAddress { selector: DEFAULT_OUTPUT_DEVICE, scope: SCOPE_GLOBAL, element: 0 };
    let mut device: u32 = 0;
    let mut size = std::mem::size_of::<u32>() as u32;
    let err = unsafe {
        AudioObjectGetPropertyData(SYSTEM_OBJECT, &addr, 0, std::ptr::null(), &mut size, &mut device as *mut u32 as *mut c_void)
    };
    if err != 0 || device == 0 {
        bail!("no default audio output device (CoreAudio error {err})");
    }
    Ok(device)
}

/// Master volume of the default output device, 0–100.
pub fn get_system_volume() -> Result<f64> {
    let device = default_output_device()?;
    let addr = PropertyAddress { selector: VIRTUAL_MAIN_VOLUME, scope: SCOPE_OUTPUT, element: 0 };
    let mut v: f32 = 0.0;
    let mut size = std::mem::size_of::<f32>() as u32;
    let err = unsafe { AudioObjectGetPropertyData(device, &addr, 0, std::ptr::null(), &mut size, &mut v as *mut f32 as *mut c_void) };
    if err != 0 {
        bail!("this output device has no adjustable volume (CoreAudio error {err})");
    }
    Ok((v as f64 * 100.0).clamp(0.0, 100.0))
}

/// Set the master volume (0–100) and unmute, like the volume keys do.
pub fn set_system_volume(pct: f64) -> Result<()> {
    let device = default_output_device()?;
    let v = (pct.clamp(0.0, 100.0) / 100.0) as f32;
    let addr = PropertyAddress { selector: VIRTUAL_MAIN_VOLUME, scope: SCOPE_OUTPUT, element: 0 };
    let err = unsafe {
        AudioObjectSetPropertyData(device, &addr, 0, std::ptr::null(), std::mem::size_of::<f32>() as u32, &v as *const f32 as *const c_void)
    };
    if err != 0 {
        bail!("could not set volume (CoreAudio error {err})");
    }
    let unmute: u32 = 0;
    let mute_addr = PropertyAddress { selector: MUTE, scope: SCOPE_OUTPUT, element: 0 };
    unsafe {
        AudioObjectSetPropertyData(device, &mute_addr, 0, std::ptr::null(), 4, &unmute as *const u32 as *const c_void);
    }
    Ok(())
}

// ── Apps ────────────────────────────────────────────────────────────────────

/// The Finder icon of a file or `.app` bundle as a `size`×`size` PNG.
pub fn file_icon_png(path: &str, size: f64) -> Option<Vec<u8>> {
    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path));
    let mut rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(size, size));
    let cg = unsafe { image.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let rep = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
    let props = NSDictionary::new();
    let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }?;
    Some(data.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_parse_with_mac_aliases() {
        assert_eq!(parse_token("mod"), Some(Token::Key(0x5B)));
        assert_eq!(parse_token("Cmd"), Some(Token::Key(0x5B)));
        assert_eq!(parse_token("option"), Some(Token::Key(0x12)));
        assert_eq!(parse_token("f12"), Some(Token::Key(0x7B)));
        assert_eq!(parse_token("f"), Some(Token::Key(0x46)));
        assert_eq!(parse_token("playpause"), Some(Token::Media(16)));
        assert_eq!(parse_token("nope"), None);
    }

    #[test]
    fn arrows_and_function_keys_carry_fn_like_a_keyboard() {
        let code = |vk: u32| vk_to_keycode(vk).unwrap();
        // ⌃↑ must post 0x840000 to match the Mission Control hotkey.
        assert_eq!(FLAG_CONTROL | implicit_flags(code(0x26)), 0x84_0000 | FLAG_NUMERIC_PAD);
        for vk in [0x25, 0x26, 0x27, 0x28] {
            assert_eq!(implicit_flags(code(vk)), FLAG_NUMERIC_PAD | FLAG_SECONDARY_FN, "arrow VK {vk:#x}");
        }
        for vk in (0x70..=0x83).chain([0x24, 0x23, 0x21, 0x22, 0x2E]) {
            assert_eq!(implicit_flags(code(vk)), FLAG_SECONDARY_FN, "VK {vk:#x}");
        }
        for vk in [0x41, 0x0D, 0x20, 0x1B, 0x09] {
            assert_eq!(implicit_flags(code(vk)), 0, "VK {vk:#x}");
        }
    }

    #[test]
    fn lock_screen_entry_point_exists() {
        extern "C" {
            fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut std::ffi::c_void;
            fn dlsym(handle: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
        }
        let h = unsafe { dlopen(c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login".as_ptr(), 1) };
        assert!(!h.is_null() && !unsafe { dlsym(h, c"SACLockScreenImmediate".as_ptr()) }.is_null());
    }

    #[test]
    fn unknown_tokens_are_an_error() {
        assert!(send_keys(&["cmd", "nope"]).is_err());
    }

    #[test]
    fn vk_table_round_trips() {
        assert_eq!(vk_to_keycode(0x0D), Some(0x24), "Return, not keypad Enter");
        assert_eq!(keycode_to_vk(0x36).map(|k| k.0), Some(0x5B));
        for f in 0x70..=0x83 {
            assert!(vk_to_keycode(f).is_some(), "F-key VK {f:#x}");
        }
    }
}

// ── Network adapters (the phone's Wake-on-LAN targets) ──────────────────────

/// BSD names of the Wi-Fi ports (`networksetup -listallhardwareports`), e.g. `["en0"]`.
pub fn wifi_devices() -> Vec<String> {
    let Ok(out) = std::process::Command::new("/usr/sbin/networksetup").arg("-listallhardwareports").output() else {
        return Vec::new();
    };
    parse_wifi_ports(&String::from_utf8_lossy(&out.stdout))
}

fn parse_wifi_ports(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut wifi = false;
    for line in text.lines() {
        if let Some(port) = line.strip_prefix("Hardware Port: ") {
            wifi = port == "Wi-Fi" || port == "AirPort";
        } else if let (true, Some(dev)) = (wifi, line.strip_prefix("Device: ")) {
            out.push(dev.trim().to_owned());
            wifi = false;
        }
    }
    out
}

#[cfg(test)]
mod adapter_tests {
    #[test]
    fn reads_networksetup() {
        let ports = "Hardware Port: Ethernet\nDevice: en1\n\nHardware Port: Wi-Fi\nDevice: en0\nEthernet Address: aa\n";
        assert_eq!(super::parse_wifi_ports(ports), vec!["en0".to_owned()]);
    }
}
