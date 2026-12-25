//! Linux input backend. Same model as the Windows and macOS backends, read
//! from the kernel instead of a window system so it works the same under X11
//! and every Wayland compositor:
//!
//! - **OS input** — every keyboard and mouse under `/dev/input/event*` is
//!   read through evdev (one thread polls them all; rescanned every 2 s
//!   for hotplug; motion events masked in the kernel). Keys and mouse buttons feed the shared trigger matcher.
//! - **HID** — hidapi (hidraw) reads vendor collections (`hid.rs`).
//!
//! Linux keycodes are translated to Windows virtual-key codes so trigger ids
//! (`k:<vk>`) and the overlay's key handling are identical on every OS.
//!
//! Differences from the other OSes:
//!
//! - **Nothing is swallowed.** Reading evdev is passive; hiding an event
//!   would mean grabbing every device and re-emitting the rest through
//!   uinput. A trigger chord therefore also reaches the focused app, so pick
//!   one nothing else uses (F13–F24, a mouse side button, a macro key).
//! - **Permissions.** Reading `/dev/input/event*` needs NerveDeck's udev rule
//!   (`uaccess`, applied at once) or the `input` group. Without it the scanner
//!   keeps retrying, so granting access takes effect without a restart.
//! - NerveDeck's own injected keys come from its uinput device, which the
//!   scanner skips by name.

use crate::matcher::Matcher;
use crate::shared::Shared;
use crate::{CapturedBinding, InputBackend, InputEvent, InputPermissions, MouseButton};
use anyhow::{Context, Result};
use crossbeam_channel::Sender;
use nervedeck_core::linux::{is_virtual_device, keycode_to_vk};
use log::{debug, info, warn};
use std::collections::HashMap;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;
const BTN_SIDE: u16 = 0x113;
const BTN_EXTRA: u16 = 0x114;
const KEY_A: u16 = 30;
const KEY_F13: u16 = 183;

// ── Held keys (stale-key pruning) ───────────────────────────────────────────

/// VK → how many physical keys (across devices) hold it down.
fn held() -> &'static Mutex<HashMap<u32, u32>> {
    static HELD: OnceLock<Mutex<HashMap<u32, u32>>> = OnceLock::new();
    HELD.get_or_init(Default::default)
}

fn note_key(vk: u32, down: bool) {
    let mut h = held().lock().unwrap();
    let n = h.entry(vk).or_insert(0);
    *n = if down { (*n + 1).min(2) } else { n.saturating_sub(1) };
    if *n == 0 {
        h.remove(&vk);
    }
}

/// Whether a key is physically held, from the readers' own bookkeeping.
pub(crate) fn key_is_down(vk: u32) -> bool {
    held().lock().unwrap().contains_key(&vk)
}

/// Linux desktops have no release-opens-a-menu behaviour to suppress here:
/// the chord's other key reached the compositor too, so a Super tap never
/// counts as a lone press.
pub(crate) fn after_fire(_m: &Matcher) {}

// ── Permissions ─────────────────────────────────────────────────────────────

fn event_nodes() -> Vec<PathBuf> {
    let mut nodes: Vec<PathBuf> = std::fs::read_dir("/dev/input")
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event")))
        .collect();
    nodes.sort();
    nodes
}

/// Whether this process may read `path`, without opening it: closing an input device takes the kernel
/// milliseconds, and a computer has dozens of them.
fn may_read(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: `path` is a NUL-terminated string that outlives the call.
    unsafe { libc::access(path.as_ptr(), libc::R_OK) == 0 }
}

/// `accessibility`: input devices are readable (overlay keybinds work).
/// `input_monitoring`: `/dev/uinput` is writable (sendkeys works).
pub fn input_permissions() -> InputPermissions {
    // Every node, not any: udev's uaccess ACL already opens some devices
    // (joysticks, gaming mice) to the seat user while keyboards stay closed.
    let nodes = event_nodes();
    let readable = !nodes.is_empty() && nodes.iter().all(|p| may_read(p));
    InputPermissions { accessibility: readable, input_monitoring: nervedeck_core::linux::can_inject_keys() }
}

/// The udev rules the packages install, for builds run outside a package.
const INPUT_RULE: &str = include_str!("../../../app/src-tauri/linux/60-nervedeck-input.rules");
const UINPUT_RULE: &str = include_str!("../../../app/src-tauri/linux/60-nervedeck-uinput.rules");

/// Runs as root under pkexec. `$1`/`$2`: install the input / uinput rule
/// (`1` or `0`); `$3`/`$4`: their contents.
const GRANT_SCRIPT: &str = r#"set -e
if [ "$2" = 1 ]; then
    printf '%s' "$4" > /etc/udev/rules.d/60-nervedeck-uinput.rules
    echo uinput > /etc/modules-load.d/nervedeck-uinput.conf
    modprobe uinput 2>/dev/null || true
fi
[ "$1" = 1 ] && printf '%s' "$3" > /etc/udev/rules.d/60-nervedeck-input.rules
udevadm control --reload-rules
[ "$1" = 1 ] && udevadm trigger --settle --subsystem-match=input
[ "$2" = 1 ] && udevadm trigger --settle --subsystem-match=misc --sysname-match=uinput
exit 0
"#;

/// Grant what's missing in one polkit prompt (the desktop's own password
/// dialog) by installing NerveDeck's udev rules. They tag the devices
/// `uaccess`, so logind gives the seat user an ACL right away: unlike joining
/// the `input` group, nothing waits for a new login (which on Plasma 6 / GNOME
/// can mean a reboot, as the systemd user manager keeps its boot-time groups).
pub fn request_input_permissions() -> Result<(), String> {
    let now = input_permissions();
    let (need_input, need_uinput) = (!now.accessibility, !now.input_monitoring);
    if !need_input && !need_uinput {
        return Ok(());
    }
    let flag = |b: bool| if b { "1" } else { "0" };
    let status = std::process::Command::new("pkexec")
        .args(["/bin/sh", "-c", GRANT_SCRIPT, "nervedeck-grant"])
        .args([flag(need_input), flag(need_uinput), INPUT_RULE, UINPUT_RULE])
        .status()
        .map_err(|e| format!("can't run pkexec ({e}); run the command shown instead"))?;
    match status.code() {
        Some(0) => Ok(()),
        // pkexec: 126 dismissed / not authorized, 127 no polkit agent.
        Some(126) => Err("cancelled".into()),
        Some(127) => Err("no polkit authentication agent is running; run the command shown instead".into()),
        _ => Err(format!("granting access failed ({status})")),
    }
}

/// No settings pane grants device access; the UI shows the commands instead.
pub fn open_permission_settings(_kind: &str) {}

/// Pointer warping isn't available to Wayland clients; the overlay's edge clamp
/// just doesn't move the pointer on Linux.
pub fn warp_pointer(_dx: f64, _dy: f64, _scale: f64) {}

// ── Backend ─────────────────────────────────────────────────────────────────

pub struct LinuxInputBackend {
    shared: Arc<Shared>,
    running: Mutex<Option<Running>>,
}

/// The threads of one `start`.
struct Running {
    stop: Arc<Stop>,
    hid_stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

/// Tells the scanner to end, also while it sleeps in `poll`.
struct Stop {
    now: AtomicBool,
    wake: OwnedFd,
}

impl Stop {
    fn new() -> Result<Self> {
        // SAFETY: no pointers; the result is checked before it is owned.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error()).context("eventfd");
        }
        // SAFETY: a file descriptor just made, owned by nobody else.
        Ok(Stop { now: AtomicBool::new(false), wake: unsafe { OwnedFd::from_raw_fd(fd) } })
    }

    fn set(&self) {
        self.now.store(true, Ordering::SeqCst);
        // SAFETY: a live eventfd and the 8 bytes it takes.
        unsafe { libc::write(self.wake.as_raw_fd(), (&1u64 as *const u64).cast(), 8) };
    }

    fn is_set(&self) -> bool {
        self.now.load(Ordering::Relaxed)
    }
}

impl LinuxInputBackend {
    pub fn new(tx: Sender<InputEvent>) -> Self {
        Self { shared: Arc::new(Shared::new(tx)), running: Mutex::new(None) }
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

impl InputBackend for LinuxInputBackend {
    fn start(&self) -> Result<()> {
        let mut running = self.running.lock().unwrap();
        if running.is_some() {
            return Ok(());
        }
        let (stop, hid_stop) = (Arc::new(Stop::new()?), Arc::new(AtomicBool::new(false)));
        let r = running.insert(Running { stop: Arc::clone(&stop), hid_stop: Arc::clone(&hid_stop), threads: Vec::new() });
        let shared = Arc::clone(&self.shared);
        r.threads.push(
            thread::Builder::new()
                .name("nervedeck-input-scan".into())
                .spawn(move || run_scanner(shared, stop))
                .context("failed to spawn input scanner thread")?,
        );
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
        r.stop.set();
        r.hid_stop.store(true, Ordering::SeqCst);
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

// ── Device scanning ─────────────────────────────────────────────────────────

/// Keyboards (letter or F13+ keys: macro pads), mice (buttons) and anything
/// else reporting keys the matcher knows.
fn is_input_device(dev: &evdev::Device) -> bool {
    if dev.name().is_some_and(is_virtual_device) {
        return false;
    }
    let Some(keys) = dev.supported_keys() else { return false };
    [KEY_A, KEY_F13, BTN_LEFT, BTN_SIDE, 164 /* play/pause */]
        .iter()
        .any(|c| keys.contains(evdev::KeyCode::new(*c)))
}

/// How often the device list is rescanned for hotplug.
const SCAN_EVERY: Duration = Duration::from_secs(2);

/// One open device: its keys seen down, released into the matcher if it vanishes.
struct Reader {
    path: PathBuf,
    dev: evdev::Device,
    down: Vec<u32>,
}

/// One thread reads every device: `poll` sleeps until one has a key or button event (or the
/// next hotplug rescan is due). Motion, scroll and touch events are masked in the kernel
/// ([`mask_motion`]), so moving a mouse doesn't wake the thread at all.
fn run_scanner(shared: Arc<Shared>, stop: Arc<Stop>) {
    let mut readers: Vec<Reader> = Vec::new();
    let mut skipped: Vec<PathBuf> = Vec::new();
    let mut warned_access = false;
    let mut next_scan = std::time::Instant::now();
    while !stop.is_set() {
        let now = std::time::Instant::now();
        if now >= next_scan {
            scan_devices(&mut readers, &mut skipped, &mut warned_access);
            next_scan = now + SCAN_EVERY;
        }
        let timeout = next_scan.saturating_duration_since(std::time::Instant::now());
        let mut fds: Vec<libc::pollfd> =
            readers.iter().map(|r| r.dev.as_raw_fd()).chain([stop.wake.as_raw_fd()]).map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
        let ms = timeout.as_millis().clamp(1, i32::MAX as u128) as i32;
        // SAFETY: `fds` is a live array of `fds.len()` pollfd structs.
        let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, ms) };
        if r < 0 {
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                thread::sleep(Duration::from_millis(100));
            }
            continue;
        }
        let mut gone = Vec::new();
        for (i, pfd) in fds[..readers.len()].iter().enumerate() {
            if pfd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0 {
                gone.push(i);
            } else if pfd.revents & libc::POLLIN != 0 && !read_events(&mut readers[i], &shared) {
                gone.push(i);
            }
        }
        // Highest first, so the indices still point at the right readers.
        for i in gone.into_iter().rev() {
            let reader = readers.remove(i);
            release_keys(reader, &shared);
        }
    }
    for reader in readers {
        release_keys(reader, &shared);
    }
}

/// Open the event nodes not read yet (keyboards, mice, macro pads).
fn scan_devices(readers: &mut Vec<Reader>, skipped: &mut Vec<PathBuf>, warned_access: &mut bool) {
    let nodes = event_nodes();
    skipped.retain(|p| nodes.contains(p));
    let mut denied = 0;
    for path in nodes {
        if readers.iter().any(|r| r.path == path) || skipped.contains(&path) {
            continue;
        }
        match evdev::Device::open(&path) {
            Ok(dev) if is_input_device(&dev) => {
                if let Err(e) = dev.set_nonblocking(true) {
                    warn!("input device {}: can't set non-blocking: {e}", path.display());
                    continue;
                }
                mask_motion(&dev);
                info!("Reading input device {:?} ({})", dev.name().unwrap_or("?"), path.display());
                readers.push(Reader { path, dev, down: Vec::new() });
            }
            Ok(_) => skipped.push(path),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => denied += 1,
            Err(e) => debug!("{} not readable: {e}", path.display()),
        }
    }
    if denied > 0 && readers.is_empty() && !*warned_access {
        warn!(
            "No permission to read /dev/input: overlay keybinds won't work until input access is \
             allowed (Settings → Permissions)"
        );
        *warned_access = true;
    }
}

/// Stop the kernel from queueing (and waking us for) relative, absolute and misc events on
/// this fd: only keys and buttons are read. A packet left with nothing in it isn't delivered
/// at all (the kernel drops empty SYN_REPORTs), so mouse motion costs nothing. Per open file:
/// other readers of the device are unaffected. Best effort (EVIOCSMASK is Linux 4.4+).
fn mask_motion(dev: &evdev::Device) {
    #[repr(C)]
    struct InputMask {
        kind: u32,
        codes_size: u32,
        codes_ptr: u64,
    }
    // _IOW('E', 0x93, struct input_mask) with the generic ioctl layout (x86, ARM, RISC-V).
    #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64", target_arch = "arm", target_arch = "riscv64"))]
    const EVIOCSMASK: libc::c_ulong =
        (1 << 30) | ((std::mem::size_of::<InputMask>() as libc::c_ulong) << 16) | ((b'E' as libc::c_ulong) << 8) | 0x93;
    #[cfg(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64", target_arch = "arm", target_arch = "riscv64"))]
    for kind in [0x02u32 /* EV_REL */, 0x03 /* EV_ABS */, 0x04 /* EV_MSC */] {
        // An empty code bitmap masks every code of this type.
        let mask = InputMask { kind, codes_size: 0, codes_ptr: 0 };
        // SAFETY: a valid evdev fd and a pointer to a live input_mask.
        let r = unsafe { libc::ioctl(dev.as_raw_fd(), EVIOCSMASK as _, &mask as *const InputMask) };
        if r < 0 {
            debug!("EVIOCSMASK not supported: {}", std::io::Error::last_os_error());
            return;
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "x86", target_arch = "aarch64", target_arch = "arm", target_arch = "riscv64")))]
    let _ = dev;
}

fn mouse_button(code: u16) -> Option<MouseButton> {
    Some(match code {
        BTN_LEFT => MouseButton::Left,
        BTN_RIGHT => MouseButton::Right,
        BTN_MIDDLE => MouseButton::Middle,
        BTN_SIDE => MouseButton::X1,
        BTN_EXTRA => MouseButton::X2,
        _ => return None,
    })
}

/// Drain a readable device. False when it's gone (unplugged).
fn read_events(reader: &mut Reader, shared: &Shared) -> bool {
    let events: Vec<evdev::InputEvent> = match reader.dev.fetch_events() {
        Ok(evs) => evs.collect(),
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return true,
        Err(_) => return false,
    };
    for ev in events {
        let evdev::EventSummary::Key(_, code, value) = ev.destructure() else { continue };
        // 0 release, 1 press, 2 auto-repeat (another down, as on Windows).
        let is_down = value != 0;
        if let Some(button) = mouse_button(code.code()) {
            if value != 2 {
                shared.match_mouse_button(button, is_down);
            }
            continue;
        }
        let Some((vk, label)) = keycode_to_vk(code.code()) else { continue };
        if value != 2 {
            note_key(vk, is_down);
            if is_down {
                reader.down.push(vk);
            } else if let Some(i) = reader.down.iter().position(|v| *v == vk) {
                reader.down.swap_remove(i);
            }
        }
        shared.match_key(vk, is_down, || label.to_owned());
        shared.forward_key(vk, is_down);
    }
    true
}

/// A device went away: its held keys count as released.
fn release_keys(reader: Reader, shared: &Shared) {
    for vk in reader.down {
        note_key(vk, false);
        shared.match_key(vk, false, String::new);
    }
    debug!("input device {:?} closed", reader.dev.name());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_is_asked_without_opening() {
        let missing = std::env::temp_dir().join(format!("nervedeck-no-such-node-{}", std::process::id()));
        assert!(!may_read(&missing));
        assert!(may_read(std::path::Path::new("/dev/null")));
        // The same answer as opening, for whatever devices there are here.
        for node in event_nodes() {
            assert_eq!(may_read(&node), std::fs::File::open(&node).is_ok(), "{}", node.display());
        }
    }

    /// Starting and stopping takes no permission: without access to the devices the scanner waits for it.
    #[test]
    fn the_backend_stops_at_once_and_starts_again() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let b = LinuxInputBackend::new(tx);
        assert!(!b.is_running());
        b.stop();
        for _ in 0..2 {
            b.start().unwrap();
            b.start().unwrap();
            assert!(b.is_running());
            // Long enough for the scanner to be asleep between two scans.
            thread::sleep(Duration::from_millis(150));
            let t = std::time::Instant::now();
            b.stop();
            assert!(!b.is_running());
            assert!(t.elapsed() < Duration::from_millis(1500), "took {:?}, the scanner was not woken", t.elapsed());
        }
    }

    #[test]
    fn held_keys_count_across_devices() {
        note_key(0x7C, true);
        note_key(0x7C, true);
        note_key(0x7C, false);
        assert!(key_is_down(0x7C), "still held on the other device");
        note_key(0x7C, false);
        assert!(!key_is_down(0x7C));
    }

    #[test]
    fn mouse_buttons_are_decoded() {
        assert_eq!(mouse_button(BTN_SIDE), Some(MouseButton::X1));
        assert_eq!(mouse_button(BTN_EXTRA), Some(MouseButton::X2));
        assert_eq!(mouse_button(KEY_A), None);
    }
}
