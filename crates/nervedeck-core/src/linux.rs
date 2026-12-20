//! Linux OS integration shared by the core actions and the Tauri app: the
//! evdev keycode table, key injection through uinput, master volume, the
//! session's lock/power calls (logind), MPRIS media seek, the screenshot
//! portal, the focused window (Hyprland IPC or X11), app activation, XDG
//! desktop entries, terminals and icon lookup.
//!
//! Desktop-agnostic routes come first (kernel uinput, logind and portals over
//! D-Bus, XDG files); compositor-specific ones (Hyprland IPC, EWMH on X11) only
//! fill in what Wayland has no common protocol for.
//!
//! Permissions: reading `/dev/input/event*` needs the `input` group, and
//! `/dev/uinput` needs write access (the udev rule shipped in
//! `app/src-tauri/linux/60-nervedeck-uinput.rules`).

use anyhow::{bail, Context, Result};
use log::{debug, info, warn};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

// ── Keycode table ───────────────────────────────────────────────────────────

/// (Linux evdev keycode, Windows VK, label). Every platform speaks Windows VKs
/// (`k:<vk>` trigger ids, the overlay's key events), so this is the one
/// translation table. Left/right modifiers fold into one side-agnostic VK;
/// the first entry per VK is the canonical key.
pub const KEYS: &[(u16, u32, &str)] = &[
    (30, 0x41, "A"), (48, 0x42, "B"), (46, 0x43, "C"), (32, 0x44, "D"),
    (18, 0x45, "E"), (33, 0x46, "F"), (34, 0x47, "G"), (35, 0x48, "H"),
    (23, 0x49, "I"), (36, 0x4A, "J"), (37, 0x4B, "K"), (38, 0x4C, "L"),
    (50, 0x4D, "M"), (49, 0x4E, "N"), (24, 0x4F, "O"), (25, 0x50, "P"),
    (16, 0x51, "Q"), (19, 0x52, "R"), (31, 0x53, "S"), (20, 0x54, "T"),
    (22, 0x55, "U"), (47, 0x56, "V"), (17, 0x57, "W"), (45, 0x58, "X"),
    (21, 0x59, "Y"), (44, 0x5A, "Z"),
    (11, 0x30, "0"), (2, 0x31, "1"), (3, 0x32, "2"), (4, 0x33, "3"),
    (5, 0x34, "4"), (6, 0x35, "5"), (7, 0x36, "6"), (8, 0x37, "7"),
    (9, 0x38, "8"), (10, 0x39, "9"),
    (59, 0x70, "F1"), (60, 0x71, "F2"), (61, 0x72, "F3"), (62, 0x73, "F4"),
    (63, 0x74, "F5"), (64, 0x75, "F6"), (65, 0x76, "F7"), (66, 0x77, "F8"),
    (67, 0x78, "F9"), (68, 0x79, "F10"), (87, 0x7A, "F11"), (88, 0x7B, "F12"),
    (183, 0x7C, "F13"), (184, 0x7D, "F14"), (185, 0x7E, "F15"), (186, 0x7F, "F16"),
    (187, 0x80, "F17"), (188, 0x81, "F18"), (189, 0x82, "F19"), (190, 0x83, "F20"),
    (191, 0x84, "F21"), (192, 0x85, "F22"), (193, 0x86, "F23"), (194, 0x87, "F24"),
    (57, 0x20, "Space"), (28, 0x0D, "Enter"), (96, 0x0D, "Num Enter"), (15, 0x09, "Tab"),
    (14, 0x08, "Backspace"), (1, 0x1B, "Esc"), (111, 0x2E, "Delete"), (110, 0x2D, "Insert"),
    (102, 0x24, "Home"), (107, 0x23, "End"), (104, 0x21, "Page Up"), (109, 0x22, "Page Down"),
    (105, 0x25, "Left"), (103, 0x26, "Up"), (106, 0x27, "Right"), (108, 0x28, "Down"),
    (39, 0xBA, ";"), (13, 0xBB, "="), (51, 0xBC, ","), (12, 0xBD, "-"),
    (52, 0xBE, "."), (53, 0xBF, "/"), (41, 0xC0, "`"), (26, 0xDB, "["),
    (43, 0xDC, "\\"), (27, 0xDD, "]"), (40, 0xDE, "'"), (86, 0xE2, "<>"),
    (82, 0x60, "Num 0"), (79, 0x61, "Num 1"), (80, 0x62, "Num 2"), (81, 0x63, "Num 3"),
    (75, 0x64, "Num 4"), (76, 0x65, "Num 5"), (77, 0x66, "Num 6"), (71, 0x67, "Num 7"),
    (72, 0x68, "Num 8"), (73, 0x69, "Num 9"), (55, 0x6A, "Num *"), (78, 0x6B, "Num +"),
    (74, 0x6D, "Num -"), (83, 0x6E, "Num ."), (98, 0x6F, "Num /"),
    (58, 0x14, "Caps Lock"), (69, 0x90, "Num Lock"), (70, 0x91, "Scroll Lock"),
    (99, 0x2C, "Print Screen"), (119, 0x13, "Pause"), (127, 0x5D, "Menu"),
    (113, 0xAD, "Mute"), (114, 0xAE, "Volume Down"), (115, 0xAF, "Volume Up"),
    (163, 0xB0, "Next Track"), (165, 0xB1, "Previous Track"), (166, 0xB2, "Stop"),
    (164, 0xB3, "Play/Pause"),
    // Modifiers.
    (42, 0x10, "Shift"), (54, 0x10, "Shift"),
    (29, 0x11, "Ctrl"), (97, 0x11, "Ctrl"),
    (56, 0x12, "Alt"), (100, 0x12, "Alt"),
    (125, 0x5B, "Super"), (126, 0x5B, "Super"),
];

pub fn keycode_to_vk(keycode: u16) -> Option<(u32, &'static str)> {
    KEYS.iter().find(|(k, _, _)| *k == keycode).map(|(_, vk, label)| (*vk, *label))
}

/// Canonical evdev keycode for a Windows VK.
pub fn vk_to_keycode(vk: u32) -> Option<u16> {
    KEYS.iter().find(|(_, v, _)| *v == vk).map(|(k, _, _)| *k)
}

/// Name of NerveDeck's uinput keyboard. The input backend skips this device,
/// so injected keys never count as the user's (the `INJECTED_INPUT_TAG` of
/// the other OSes).
pub const VIRTUAL_KEYBOARD_NAME: &str = "NerveDeck Virtual Keyboard";

/// One sendkeys token as an evdev keycode. `mod` is Ctrl (the primary
/// shortcut modifier on Linux desktops), `win`/`cmd`/`super` is Super.
fn token_to_keycode(token: &str) -> Option<u16> {
    let t = token.to_ascii_lowercase();
    Some(match t.as_str() {
        "ctrl" | "control" | "lctrl" | "mod" => 29,
        "rctrl" => 97,
        "alt" | "lalt" | "opt" | "option" => 56,
        "ralt" | "altgr" => 100,
        "shift" | "lshift" => 42,
        "rshift" => 54,
        "win" | "meta" | "cmd" | "command" | "super" | "lwin" => 125,
        "rwin" => 126,
        "apps" | "menu" => 127,
        "volup" | "volumeup" => 115,
        "voldown" | "volumedown" => 114,
        "mute" | "volumemute" => 113,
        "playpause" | "play" => 164,
        "next" | "nexttrack" => 163,
        "prev" | "prevtrack" => 165,
        "stop" | "mediastop" => 166,
        "enter" | "return" => 28,
        "esc" | "escape" => 1,
        "space" => 57,
        "tab" => 15,
        "backspace" => 14,
        "del" | "delete" => 111,
        "ins" | "insert" => 110,
        "home" => 102,
        "end" => 107,
        "pgup" | "pageup" => 104,
        "pgdn" | "pagedown" => 109,
        "left" => 105,
        "right" => 106,
        "up" => 103,
        "down" => 108,
        "." | "period" => 52,
        "," | "comma" => 51,
        ";" | "semicolon" => 39,
        "/" | "slash" => 53,
        "`" | "backtick" | "grave" => 41,
        "[" | "lbracket" => 26,
        "\\" | "backslash" => 43,
        "]" | "rbracket" => 27,
        "'" | "quote" | "apostrophe" => 40,
        "-" | "minus" => 12,
        "=" | "equals" => 13,
        "printscreen" | "prtsc" => 99,
        "capslock" => 58,
        "numlock" => 69,
        "scrolllock" => 70,
        "pause" | "break" => 119,
        f if f.len() > 1 && f.starts_with('f') && f[1..].parse::<u32>().is_ok_and(|n| (1..=24).contains(&n)) => {
            vk_to_keycode(0x6F + f[1..].parse::<u32>().unwrap())?
        }
        _ => {
            let mut chars = t.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => vk_to_keycode(c.to_ascii_uppercase() as u32)?,
                _ => return None,
            }
        }
    })
}

// ── Key injection (uinput) ──────────────────────────────────────────────────

static KEYBOARD: OnceLock<Mutex<Option<evdev::uinput::VirtualDevice>>> = OnceLock::new();

fn with_virtual_keyboard<T>(f: impl FnOnce(&mut evdev::uinput::VirtualDevice) -> Result<T>) -> Result<T> {
    let cell = KEYBOARD.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut keys = evdev::AttributeSet::<evdev::KeyCode>::new();
        for (code, _, _) in KEYS {
            keys.insert(evdev::KeyCode::new(*code));
        }
        let dev = evdev::uinput::VirtualDevice::builder()
            .and_then(|b| b.name(VIRTUAL_KEYBOARD_NAME).with_keys(&keys))
            .and_then(|b| b.build())
            .map_err(|e| {
                anyhow::anyhow!(
                    "can't create a virtual keyboard ({e}). NerveDeck needs write access to /dev/uinput: \
                     install the NerveDeck udev rule (or add your user to the group that owns /dev/uinput) \
                     and log in again"
                )
            })?;
        // The compositor/X server adds a new input device asynchronously;
        // keys sent before it's picked up are dropped.
        std::thread::sleep(Duration::from_millis(250));
        info!("Created uinput device {VIRTUAL_KEYBOARD_NAME:?}");
        *guard = Some(dev);
    }
    f(guard.as_mut().unwrap())
}

/// Whether `/dev/uinput` can be opened for writing (key injection).
pub fn can_inject_keys() -> bool {
    std::fs::OpenOptions::new().write(true).open("/dev/uinput").is_ok()
}

/// Press every key in order, then release in reverse (a chord). Unknown
/// tokens are an error, so a typo never sends half a chord.
pub fn send_keys(tokens: &[&str]) -> Result<()> {
    let codes: Vec<u16> = tokens
        .iter()
        .map(|t| token_to_keycode(t).with_context(|| format!("unknown key {t:?}")))
        .collect::<Result<_>>()?;
    with_virtual_keyboard(|dev| {
        let key = |code: u16, value: i32| evdev::InputEvent::new(evdev::EventType::KEY.0, code, value);
        for &c in &codes {
            dev.emit(&[key(c, 1)])?;
            std::thread::sleep(Duration::from_millis(4));
        }
        for &c in codes.iter().rev() {
            dev.emit(&[key(c, 0)])?;
            std::thread::sleep(Duration::from_millis(4));
        }
        Ok(())
    })
}

/// The virtual keyboard our plugins press keys with (`nervedeck-plugins/common/keys`).
const PLUGIN_KEYBOARD_NAME: &str = "NerveDeck Plugin Keyboard";

/// Whether `name` is one of our own injection devices: NerveDeck's virtual keyboard or the plugins'.
/// Its keys must never be taken for the user's and fire a trigger.
pub fn is_virtual_device(name: &str) -> bool {
    name == VIRTUAL_KEYBOARD_NAME || name == PLUGIN_KEYBOARD_NAME
}

// ── Processes ───────────────────────────────────────────────────────────────

/// Remove what NerveDeck sets only for its own processes' allocator (`MALLOC_ARENA_MAX`, see
/// the app's `linux_window`) from a child's environment: plugins, and the apps they launch,
/// keep the user's defaults. A no-op when the user set it themselves.
pub fn strip_forced_malloc_env(cmd: &mut Command) {
    if std::env::var_os("NERVEDECK_FORCED_MALLOC_ARENA").is_some() {
        cmd.env_remove("MALLOC_ARENA_MAX").env_remove("NERVEDECK_FORCED_MALLOC_ARENA");
    }
}

/// The variables NerveDeck set only for its own process and webviews (with their markers), to leave
/// out of anything it starts.
pub fn own_env() -> Vec<&'static str> {
    let mut out = Vec::new();
    for (marker, var) in [
        ("NERVEDECK_FORCED_GDK_BACKEND", "GDK_BACKEND"),
        ("NERVEDECK_FORCED_WEBKIT_SHM", "WEBKIT_DMABUF_RENDERER_FORCE_SHM"),
        ("NERVEDECK_FORCED_MALLOC_ARENA", "MALLOC_ARENA_MAX"),
    ] {
        if std::env::var_os(marker).is_some() {
            out.push(var);
            out.push(marker);
        }
    }
    out
}

/// A `Command` for a third-party program: its own process group (so it
/// outlives NerveDeck and never gets our terminal's signals), with the
/// environment NerveDeck set only for its own webviews removed.
pub fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(program);
    cmd.process_group(0);
    if std::env::var_os("NERVEDECK_FORCED_GDK_BACKEND").is_some() {
        cmd.env_remove("GDK_BACKEND").env_remove("NERVEDECK_FORCED_GDK_BACKEND");
    }
    if std::env::var_os("NERVEDECK_FORCED_WEBKIT_SHM").is_some() {
        cmd.env_remove("WEBKIT_DMABUF_RENDERER_FORCE_SHM").env_remove("NERVEDECK_FORCED_WEBKIT_SHM");
    }
    strip_forced_malloc_env(&mut cmd);
    cmd
}

/// Spawn and reap in the background, so finished children don't linger as zombies.
pub fn spawn_and_reap(mut cmd: Command) -> std::io::Result<()> {
    let mut child = cmd.stdin(Stdio::null()).spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub use nervedeck_os::linux::desktop::in_path;

/// `~` and `~/…` are the user's home folder.
pub fn expand_home(path: &str) -> String {
    match (path.strip_prefix('~'), std::env::var("HOME")) {
        (Some(rest), Ok(home)) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
        _ => path.to_owned(),
    }
}

/// Open a URL, URI or path with the desktop's handler (`xdg-open`).
pub fn open(target: &str) -> Result<()> {
    let target = expand_home(target);
    let mut child = command("xdg-open")
        .arg(&target)
        .stdin(Stdio::null())
        .spawn()
        .context("failed to run xdg-open (is xdg-utils installed?)")?;
    // xdg-open usually exits at once; when it falls back to running the
    // handler itself it keeps running, which is fine.
    for _ in 0..30 {
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                bail!("no application can open {target:?} (xdg-open exited with {status})");
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Show a file selected in the file manager (`org.freedesktop.FileManager1`,
/// implemented by Nautilus, Dolphin, Nemo, Thunar, …), else open its folder.
pub fn reveal(path: &str) -> Result<()> {
    let path = expand_home(path);
    let uri = file_uri(Path::new(&path));
    let shown = session_bus().and_then(|c| {
        c.call_method(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            Some("org.freedesktop.FileManager1"),
            "ShowItems",
            &(vec![uri.as_str()], ""),
        )
        .map_err(anyhow::Error::from)
    });
    match shown {
        Ok(_) => Ok(()),
        Err(e) => {
            debug!("FileManager1.ShowItems failed ({e:#}); opening the folder instead");
            let dir = Path::new(&path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or(path);
            open(&dir)
        }
    }
}

fn file_uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// ── Terminals ───────────────────────────────────────────────────────────────

/// (program, args placed before the command to run). `xdg-terminal-exec` is
/// the XDG default-terminal launcher; the rest are tried in order.
const TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("kgx", &["--"]),
    ("gnome-terminal", &["--"]),
    ("ptyxis", &["--"]),
    ("konsole", &["-e"]),
    ("kitty", &[]),
    ("alacritty", &["-e"]),
    ("foot", &[]),
    ("ghostty", &["-e"]),
    ("wezterm", &["start", "--"]),
    ("xfce4-terminal", &["-x"]),
    ("mate-terminal", &["-x"]),
    ("tilix", &["-e"]),
    ("lxterminal", &["-e"]),
    ("terminator", &["-x"]),
    ("xterm", &["-e"]),
];

/// argv that opens a terminal window, running `program` in it when given.
pub fn terminal_argv(program: Option<&[String]>) -> Result<Vec<String>> {
    // $TERMINAL is a user override; most terminals take -e.
    let user = std::env::var("TERMINAL").ok().filter(|t| !t.trim().is_empty() && in_path(t.trim()).is_some());
    let (bin, prefix): (String, Vec<String>) = match user {
        Some(t) => {
            let t = t.trim().to_owned();
            let known = TERMINALS.iter().find(|(n, _)| Path::new(&t).file_name().is_some_and(|f| f == *n));
            let prefix = known.map(|(_, p)| p.iter().map(|s| s.to_string()).collect()).unwrap_or_else(|| vec!["-e".into()]);
            (t, prefix)
        }
        None => {
            let (n, p) = TERMINALS
                .iter()
                .find(|(n, _)| in_path(n).is_some())
                .context("no terminal emulator found (set $TERMINAL or install xdg-terminal-exec)")?;
            (n.to_string(), p.iter().map(|s| s.to_string()).collect())
        }
    };
    let mut argv = vec![bin];
    if let Some(program) = program {
        argv.extend(prefix);
        argv.extend(program.iter().cloned());
    }
    Ok(argv)
}

/// The user's login shell.
pub fn user_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())
}

/// Run `command` in a new terminal window that stays open afterwards.
pub fn run_in_terminal(command: &str) -> Result<()> {
    let shell = user_shell();
    let script = format!("{command}\nexec \"{shell}\"");
    let argv = terminal_argv(Some(&[shell.clone(), "-lc".into(), script]))?;
    spawn_and_reap({
        let mut c = self::command(&argv[0]);
        c.args(&argv[1..]);
        c
    })
    .with_context(|| format!("failed to start terminal {:?}", argv[0]))
}

// ── Desktop entries ─────────────────────────────────────────────────────────

pub use nervedeck_os::linux::desktop::{data_dirs, desktop_entries, split_exec, DesktopEntry};

/// Start the app a desktop entry describes.
pub fn launch_entry(e: &DesktopEntry, extra: &[String], cwd: Option<&str>) -> Result<()> {
    let mut argv = e.argv(extra);
    if argv.is_empty() {
        bail!("{} has an empty Exec line", e.path.display());
    }
    if e.terminal {
        argv = terminal_argv(Some(&argv))?;
    }
    let mut cmd = command(&argv[0]);
    cmd.args(&argv[1..]);
    if let Some(dir) = cwd.filter(|d| !d.is_empty()).map(str::to_owned).or_else(|| e.working_dir.clone()) {
        cmd.current_dir(expand_home(&dir));
    }
    info!("Launching {} as {:?}", e.path.display(), argv);
    spawn_and_reap(cmd).with_context(|| format!("failed to launch {:?}", argv[0]))
}

// ── Icons ───────────────────────────────────────────────────────────────────

/// Resolve an icon name (or absolute path) to a PNG or SVG file through the
/// icon themes, preferring sizes near `size` px.
pub fn find_icon(name: &str, size: u32) -> Option<PathBuf> {
    let p = Path::new(name);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_owned());
    }
    let mut themes = vec![];
    if let Some(t) = current_icon_theme() {
        themes.push(t);
    }
    for t in ["hicolor", "Adwaita", "breeze", "Papirus", "elementary", "gnome"] {
        if !themes.iter().any(|x| x == t) {
            themes.push(t.to_owned());
        }
    }
    let mut sizes: Vec<String> = [256u32, 128, 512, 96, 64, 48, 32]
        .iter()
        .map(|s| format!("{s}x{s}"))
        .collect();
    sizes.sort_by_key(|s| s.split('x').next().and_then(|n| n.parse::<i64>().ok()).map(|n| (n - size as i64).abs()).unwrap_or(0));
    sizes.push("scalable".into());
    let mut roots = vec![];
    if let Some(h) = std::env::var_os("HOME") {
        roots.push(PathBuf::from(h).join(".icons"));
    }
    roots.extend(data_dirs().into_iter().map(|d| d.join("icons")));
    for theme in &themes {
        for root in &roots {
            let base = root.join(theme);
            if !base.is_dir() {
                continue;
            }
            for s in &sizes {
                for layout in [format!("{s}/apps"), format!("apps/{s}")] {
                    for ext in ["png", "svg"] {
                        let f = base.join(&layout).join(format!("{name}.{ext}"));
                        if f.is_file() {
                            return Some(f);
                        }
                    }
                }
            }
        }
    }
    for ext in ["png", "svg", "xpm"] {
        let f = PathBuf::from("/usr/share/pixmaps").join(format!("{name}.{ext}"));
        if f.is_file() && ext != "xpm" {
            return Some(f);
        }
    }
    None
}

fn current_icon_theme() -> Option<String> {
    // GTK settings file first (no subprocess), then gsettings.
    let cfg = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    for f in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
        if let Ok(t) = std::fs::read_to_string(cfg.join(f)) {
            if let Some(v) = t.lines().find_map(|l| l.trim().strip_prefix("gtk-icon-theme-name")) {
                let v = v.trim_start_matches([' ', '=']).trim().trim_matches('"');
                if !v.is_empty() {
                    return Some(v.to_owned());
                }
            }
        }
    }
    None
}

// ── Volume ──────────────────────────────────────────────────────────────────
//
// shortcut: PipeWire's `wpctl`, else PulseAudio's `pactl` (system tools, rule
// 1 step 4). Linking libpulse/libpipewire would be the OS-API route.

fn run_output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn get_system_volume() -> Result<f64> {
    if let Some(out) = run_output("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"]) {
        // "Volume: 0.45" or "Volume: 0.45 [MUTED]"
        if let Some(v) = out.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()) {
            return Ok((v * 100.0).clamp(0.0, 100.0));
        }
    }
    if let Some(out) = run_output("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]) {
        // "Volume: front-left: 29491 /  45% / -20.81 dB,   front-right: ..."
        if let Some(pct) = out.split('/').nth(1).and_then(|s| s.trim().trim_end_matches('%').parse::<f64>().ok()) {
            return Ok(pct.clamp(0.0, 100.0));
        }
    }
    bail!("couldn't read the volume (needs PipeWire's wpctl or PulseAudio's pactl)")
}

/// Run `on_sink_event` on every change to a playback sink or the default sink, until `stop` is
/// set (or the watch's drop kills the listener). PulseAudio's `pactl subscribe`, which
/// PipeWire serves through pipewire-pulse: one long-lived process, woken only by events.
/// False when it can't be started or ends on its own; the caller then polls instead.
pub fn audio_events(
    child_slot: &Mutex<Option<std::process::Child>>,
    stop: &std::sync::atomic::AtomicBool,
    on_sink_event: &mut dyn FnMut(),
) -> bool {
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::Ordering;
    let Ok(mut child) = Command::new("pactl").arg("subscribe").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    let Some(out) = child.stdout.take() else {
        let _ = child.kill();
        return false;
    };
    *child_slot.lock().unwrap() = Some(child);
    if stop.load(Ordering::SeqCst) {
        // Dropped before the listener was stored: nobody else will kill it.
        if let Some(mut c) = child_slot.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        return true;
    }
    debug!("volume watch: listening to pactl subscribe");
    // "Event 'change' on sink #57"; "on server" when the default sink changes. Client events
    // (our own wpctl reads among them) are ignored.
    for line in BufReader::new(out).lines() {
        let Ok(line) = line else { break };
        if stop.load(Ordering::SeqCst) {
            return true;
        }
        if line.contains("'change' on sink ") || line.contains(" on server") {
            on_sink_event();
        }
    }
    if stop.load(Ordering::SeqCst) {
        return true;
    }
    warn!("volume watch: pactl subscribe ended; polling instead");
    if let Some(mut c) = child_slot.lock().unwrap().take() {
        let _ = c.kill();
        let _ = c.wait();
    }
    false
}

pub fn set_system_volume(pct: f64) -> Result<()> {
    let pct = pct.clamp(0.0, 100.0);
    let ok = |program: &str, args: &[&str]| {
        Command::new(program).args(args).stdin(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    if ok("wpctl", &["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{:.3}", pct / 100.0)]) {
        ok("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", "0"]);
        return Ok(());
    }
    if ok("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{}%", pct.round())]) {
        ok("pactl", &["set-sink-mute", "@DEFAULT_SINK@", "0"]);
        return Ok(());
    }
    bail!("couldn't set the volume (needs PipeWire's wpctl or PulseAudio's pactl)")
}

// ── Network adapters (the phone's Wake-on-LAN targets) ────────────────────

/// Whether `iface` is a physical wired adapter: `Some(false)` Wi-Fi, `None` virtual / unknown.
pub fn adapter_is_wired(iface: &str) -> Option<bool> {
    let dir = Path::new("/sys/class/net").join(iface);
    if !dir.join("device").exists() {
        return None; // bridges, VPN tunnels, docker, veth
    }
    if dir.join("wireless").exists() || dir.join("phy80211").exists() {
        return Some(false);
    }
    let kind = std::fs::read_to_string(dir.join("type")).ok()?;
    (kind.trim() == "1").then_some(true)
}

// ── D-Bus: session lock and power (logind) ──────────────────────────────────

fn session_bus() -> Result<&'static zbus::blocking::Connection> {
    static BUS: OnceLock<zbus::blocking::Connection> = OnceLock::new();
    if let Some(c) = BUS.get() {
        return Ok(c);
    }
    let c = zbus::blocking::Connection::session().context("no D-Bus session bus")?;
    Ok(BUS.get_or_init(|| c))
}

fn system_bus() -> Result<zbus::blocking::Connection> {
    zbus::blocking::Connection::system().context("no D-Bus system bus")
}

const LOGIND: &str = "org.freedesktop.login1";
const LOGIND_SESSION: &str = "/org/freedesktop/login1/session/auto";

/// Lock the session through logind, which the desktop's locker listens to
/// (GNOME, KDE, hypridle, xss-lock, …); `org.freedesktop.ScreenSaver` when
/// logind refuses.
pub fn lock_screen() -> Result<()> {
    let logind = system_bus().and_then(|bus| {
        bus.call_method(Some(LOGIND), LOGIND_SESSION, Some("org.freedesktop.login1.Session"), "Lock", &())
            .map_err(anyhow::Error::from)
    });
    match logind {
        Ok(_) => Ok(()),
        Err(e) => {
            warn!("logind Lock failed ({e:#}); trying org.freedesktop.ScreenSaver");
            session_bus()?
                .call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "Lock",
                    &(),
                )
                .context("no screen locker answered")?;
            Ok(())
        }
    }
}

/// Suspend, power off, reboot or end the session through logind (polkit lets
/// the active local session do this without a password).
pub fn power(action: &str) -> Result<()> {
    let bus = system_bus()?;
    let manager = |method: &str| {
        bus.call_method(Some(LOGIND), "/org/freedesktop/login1", Some("org.freedesktop.login1.Manager"), method, &(false,))
            .map(|_| ())
            .with_context(|| format!("logind {method} failed"))
    };
    match action {
        "sleep" => manager("Suspend"),
        "shutdown" => manager("PowerOff"),
        "restart" => manager("Reboot"),
        "signout" => {
            bus.call_method(Some(LOGIND), LOGIND_SESSION, Some("org.freedesktop.login1.Session"), "Terminate", &())
                .context("logind Terminate failed")?;
            Ok(())
        }
        other => bail!("unknown power action {other:?}"),
    }
}

// ── D-Bus: MPRIS media seek ─────────────────────────────────────────────────

fn mpris_property(bus: &zbus::blocking::Connection, name: &str, prop: &str) -> Option<zbus::zvariant::OwnedValue> {
    let reply = bus
        .call_method(
            Some(name),
            "/org/mpris/MediaPlayer2",
            Some("org.freedesktop.DBus.Properties"),
            "Get",
            &("org.mpris.MediaPlayer2.Player", prop),
        )
        .ok()?;
    reply.body().deserialize::<zbus::zvariant::OwnedValue>().ok()
}

/// Seek the active MPRIS player (a playing one first, else a paused one) by
/// `seconds` — the session-wide media API every Linux player implements.
pub fn media_seek(forward: bool, seconds: f64) -> Result<()> {
    let bus = session_bus()?;
    let names: Vec<String> = bus
        .call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "ListNames", &())?
        .body()
        .deserialize()?;
    let mut best: Option<(u8, String)> = None;
    for name in names.into_iter().filter(|n| n.starts_with("org.mpris.MediaPlayer2.")) {
        let can_seek = mpris_property(bus, &name, "CanSeek").and_then(|v| bool::try_from(v).ok()).unwrap_or(true);
        if !can_seek {
            continue;
        }
        let status = mpris_property(bus, &name, "PlaybackStatus").and_then(|v| String::try_from(v).ok()).unwrap_or_default();
        let rank = match status.as_str() {
            "Playing" => 2,
            "Paused" => 1,
            _ => 0,
        };
        if best.as_ref().is_none_or(|(r, _)| rank > *r) {
            best = Some((rank, name));
        }
    }
    let Some((_, player)) = best else { bail!("no media player that can seek is running") };
    let offset = (seconds * 1_000_000.0).round() as i64 * if forward { 1 } else { -1 };
    info!("MediaSeek: {player} by {offset}µs");
    bus.call_method(Some(player.as_str()), "/org/mpris/MediaPlayer2", Some("org.mpris.MediaPlayer2.Player"), "Seek", &(offset,))
        .with_context(|| format!("{player} rejected the seek"))?;
    Ok(())
}

// ── D-Bus: screenshot portal ────────────────────────────────────────────────

/// Take an interactive screenshot through the XDG desktop portal (the
/// desktop's own screenshot UI where it has one). The portal hands the
/// result to the caller, so it's moved into `~/Pictures/Screenshots` unless
/// the desktop already saved it under the Pictures folder.
pub fn screenshot() -> Result<()> {
    use zbus::zvariant::{OwnedObjectPath, Value};
    let bus = session_bus()?;
    let token = format!("nervedeck{}", std::process::id());
    let mut opts = std::collections::HashMap::<&str, Value>::new();
    opts.insert("interactive", Value::from(true));
    opts.insert("handle_token", Value::from(token.as_str()));
    let handle: OwnedObjectPath = bus
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Screenshot"),
            "Screenshot",
            &("", opts),
        )
        .context("the screenshot portal isn't available (install xdg-desktop-portal and a backend)")?
        .body()
        .deserialize()?;
    let bus = bus.clone();
    std::thread::spawn(move || {
        let Ok(proxy) = zbus::blocking::Proxy::new(&bus, "org.freedesktop.portal.Desktop", handle, "org.freedesktop.portal.Request") else { return };
        let Ok(mut signals) = proxy.receive_signal("Response") else { return };
        let Some(msg) = signals.next() else { return };
        let Ok((code, results)) = msg.body().deserialize::<(u32, std::collections::HashMap<String, zbus::zvariant::OwnedValue>)>() else { return };
        if code != 0 {
            return;
        }
        let Some(uri) = results.get("uri").and_then(|v| String::try_from(v.clone()).ok()) else { return };
        if let Err(e) = keep_screenshot(&uri) {
            warn!("screenshot taken but not moved: {e:#}");
        }
    });
    Ok(())
}

fn pictures_dir() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let cfg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".config"));
    std::fs::read_to_string(cfg.join("user-dirs.dirs"))
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| l.strip_prefix("XDG_PICTURES_DIR=")).map(|v| {
                PathBuf::from(v.trim_matches('"').replace("$HOME", &home.to_string_lossy()))
            })
        })
        .unwrap_or_else(|| home.join("Pictures"))
}

fn keep_screenshot(uri: &str) -> Result<()> {
    let path = PathBuf::from(percent_decode(uri.strip_prefix("file://").context("not a file uri")?));
    let pictures = pictures_dir();
    if path.starts_with(&pictures) {
        return Ok(());
    }
    let dir = pictures.join("Screenshots");
    std::fs::create_dir_all(&dir)?;
    let dest = dir.join(path.file_name().context("no file name")?);
    if std::fs::rename(&path, &dest).is_err() {
        std::fs::copy(&path, &dest)?;
        let _ = std::fs::remove_file(&path);
    }
    info!("Screenshot saved to {}", dest.display());
    Ok(())
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Empty the trash through GIO (`gio trash --empty`), the freedesktop trash
/// every desktop's file manager shares.
pub fn empty_trash() -> Result<()> {
    let status = Command::new("gio").args(["trash", "--empty"]).status().context("failed to run gio")?;
    if !status.success() {
        bail!("gio trash --empty exited with {status}");
    }
    Ok(())
}

// ── Compositor: Hyprland IPC, KWin (the pointer) ────────────────────────────
//
// The focused window, focusing and window state come from `nervedeck-os`.

fn is_wayland() -> bool {
    nervedeck_os::linux::is_wayland()
}

fn hyprland_socket() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    [runtime.join("hypr").join(&sig).join(".socket.sock"), PathBuf::from("/tmp/hypr").join(&sig).join(".socket.sock")]
        .into_iter()
        .find(|p| p.exists())
}

/// One request on Hyprland's command socket.
pub fn hyprctl(request: &str) -> Option<String> {
    use std::io::{Read, Write};
    let mut s = std::os::unix::net::UnixStream::connect(hyprland_socket()?).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.write_all(request.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn hyprctl_json(request: &str) -> Option<serde_json::Value> {
    serde_json::from_str(&hyprctl(&format!("j/{request}"))?).ok()
}

/// Cursor position in global logical px, where the compositor reports it
/// (Hyprland, KWin). `None` elsewhere; the caller falls back to the windowing
/// toolkit. Under Wayland that fallback is XWayland's pointer, which only moves
/// while the pointer is over an X window, so it's stale over native apps.
pub fn cursor_position() -> Option<(f64, f64)> {
    if let Some(v) = hyprctl_json("cursorpos") {
        return Some((v["x"].as_f64()?, v["y"].as_f64()?));
    }
    if is_wayland() && is_kde() {
        match kwin::cursor_position() {
            Ok(p) => return Some(p),
            Err(e) => warn!("KWin cursor query failed: {e:#}"),
        }
    }
    None
}

fn is_kde() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("KDE")))
}

/// KDE Plasma (Wayland): KWin's scripting API is the only interface that knows
/// the global pointer. A one-shot script reads `workspace.cursorPos` and hands
/// it back by calling `Cursor` on an object served on our session-bus
/// connection (KWin scripts can call D-Bus but can't return values to the
/// loader); then it's unloaded.
mod kwin {
    use super::session_bus;
    use anyhow::{bail, Context, Result};
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};

    const PATH: &str = "/dev/nervedeck/KWinCursor";
    const IFACE: &str = "dev.nervedeck.KWinCursor";
    /// The overlay waits on this, so give up quickly and fall back.
    const TIMEOUT: Duration = Duration::from_millis(400);

    static REPLIES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    static ARRIVED: Condvar = Condvar::new();
    static SEQ: AtomicU64 = AtomicU64::new(0);

    struct Receiver;

    #[zbus::interface(name = "dev.nervedeck.KWinCursor")]
    impl Receiver {
        fn cursor(&self, token: String, pos: String) {
            REPLIES.lock().unwrap().get_or_insert_with(HashMap::new).insert(token, pos);
            ARRIVED.notify_all();
        }
    }

    fn call<R: serde::de::DeserializeOwned + zbus::zvariant::Type>(
        conn: &zbus::blocking::Connection,
        path: &str,
        iface: &str,
        method: &str,
        body: &(impl serde::Serialize + zbus::zvariant::DynamicType),
    ) -> Result<R> {
        let msg = conn.call_method(Some("org.kde.KWin"), path, Some(iface), method, body)?;
        Ok(msg.body().deserialize::<R>()?)
    }

    pub fn cursor_position() -> Result<(f64, f64)> {
        let pos = query("workspace.cursorPos.x + \",\" + workspace.cursorPos.y")?;
        parse(&pos).with_context(|| format!("bad reply {pos:?}"))
    }

    /// Evaluate a JavaScript expression (a string) in a one-shot KWin script.
    fn query(expr: &str) -> Result<String> {
        let conn = session_bus()?;
        static SERVED: OnceLock<std::result::Result<(), String>> = OnceLock::new();
        SERVED
            .get_or_init(|| conn.object_server().at(PATH, Receiver).map(|_| ()).map_err(|e| e.to_string()))
            .clone()
            .map_err(anyhow::Error::msg)
            .context("couldn't serve the reply object")?;
        let service = conn.unique_name().context("no unique bus name")?.to_string();
        let token = format!("{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed));
        let plugin = format!("nervedeck-cursor-{token}");
        let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
        let file = dir.join(format!("{plugin}.js"));
        let js = format!("callDBus({service:?}, {PATH:?}, {IFACE:?}, \"Cursor\", {token:?}, {expr});\n");
        std::fs::write(&file, js).context("couldn't write the KWin script")?;
        let result = run(conn, &file, &plugin, &token);
        let _ = call::<bool>(conn, "/Scripting", "org.kde.kwin.Scripting", "unloadScript", &(plugin.as_str(),));
        let _ = std::fs::remove_file(&file);
        result
    }

    fn run(conn: &zbus::blocking::Connection, file: &std::path::Path, plugin: &str, token: &str) -> Result<String> {
        let path = file.to_string_lossy();
        let id: i32 = call(conn, "/Scripting", "org.kde.kwin.Scripting", "loadScript", &(path.as_ref(), plugin))
            .context("KWin scripting isn't available")?;
        if id < 0 {
            bail!("KWin refused the script");
        }
        // Plasma 6 puts scripts at /Scripting/Script<id>; Plasma 5 used /<id>.
        if call::<()>(conn, &format!("/Scripting/Script{id}"), "org.kde.kwin.Script", "run", &()).is_err() {
            call::<()>(conn, &format!("/{id}"), "org.kde.kwin.Script", "run", &())?;
        }
        let deadline = Instant::now() + TIMEOUT;
        let mut replies = REPLIES.lock().unwrap();
        loop {
            if let Some(reply) = replies.get_or_insert_with(HashMap::new).remove(token) {
                return Ok(reply);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                bail!("KWin didn't answer");
            }
            replies = ARRIVED.wait_timeout(replies, left).unwrap().0;
        }
    }

    pub(super) fn parse(pos: &str) -> Option<(f64, f64)> {
        let (x, y) = pos.split_once(',')?;
        Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kwin_cursor_reply_parses() {
        assert_eq!(kwin::parse("484,1332"), Some((484.0, 1332.0)));
        assert_eq!(kwin::parse("2560.5, 10"), Some((2560.5, 10.0)));
        assert_eq!(kwin::parse("nope"), None);
    }

    /// Needs a Plasma Wayland session: `cargo test -p nervedeck-core kwin_cursor_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn kwin_cursor_live() {
        for _ in 0..3 {
            let t = std::time::Instant::now();
            let p = kwin::cursor_position().unwrap();
            eprintln!("cursor {p:?} in {:?}", t.elapsed());
        }
    }

    #[test]
    fn every_token_maps() {
        for t in ["ctrl", "mod", "super", "shift", "alt", "f13", "f24", "a", "7", "period", "playpause", "volup"] {
            assert!(token_to_keycode(t).is_some(), "{t}");
        }
        assert!(token_to_keycode("nonsense").is_none());
        assert_eq!(token_to_keycode("c"), Some(46));
    }

    #[test]
    fn vk_table_roundtrips() {
        for (code, vk, _) in KEYS {
            let canonical = vk_to_keycode(*vk).unwrap();
            assert_eq!(keycode_to_vk(canonical).unwrap().0, *vk, "keycode {code}");
        }
    }

    #[test]
    fn file_uris_are_encoded() {
        assert_eq!(file_uri(Path::new("/tmp/a b#.txt")), "file:///tmp/a%20b%23.txt");
        assert_eq!(percent_decode("/tmp/a%20b%23.txt"), "/tmp/a b#.txt");
    }
}
