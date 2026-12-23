//! Action execution engine.
//!
//! All actions are `ActionDef` plugin descriptors. Built-ins use
//! `executable = "builtin:<verb>"` and route to the Win32 / macOS
//! (`crate::macos`) / process helpers below. External plugins are spawned as a subprocess.

use crate::model::ActionDef;
use anyhow::{Context, Result};
use log::{info, warn};
#[cfg(target_os = "windows")]
use std::sync::{Mutex, OnceLock};

/// Execute an `ActionDef`. Called by the engine after the user commits a slice.
pub fn execute(action: &ActionDef) -> Result<()> {
    match execute_inner(action) {
        // The user cancelled an `{input:…}` box: nothing to run, nothing to report.
        Err(e) if e.is::<crate::placeholders::Cancelled>() => {
            info!("{}: input box cancelled", action.executable);
            Ok(())
        }
        other => other,
    }
}

fn execute_inner(action: &ActionDef) -> Result<()> {
    use crate::placeholders::{expand, Escape};
    // Placeholders ({selection}, {date}…) in a path or in the arguments, each argument as it is.
    let expand_all = |params: &[String]| params.iter().map(|p| expand(p, Escape::Raw)).collect::<Result<Vec<_>>>();
    if let Some(verb) = action.executable.strip_prefix("builtin:") {
        match verb {
            "launch" => {
                let params = expand_all(&action.params)?;
                let path = params.first().map(|s| s.as_str()).unwrap_or("");
                if path.is_empty() {
                    warn!("builtin:launch — no path in params");
                    return Ok(());
                }
                launch_app(path, &params[1..], action.cwd.as_deref())
            }
            "launch-or-focus" => {
                let params = expand_all(&action.params)?;
                let path = params.first().map(|s| s.as_str()).unwrap_or("");
                if path.is_empty() {
                    warn!("builtin:launch-or-focus — no path in params");
                    return Ok(());
                }
                launch_app_or_focus(path, &params[1..], action.cwd.as_deref(), Some(action.name.as_str()), Some(action.id.as_str()))
            }
            "sendkeys" => {
                let keys = action.params.first().map(|s| s.as_str()).unwrap_or("");
                if keys.is_empty() {
                    warn!("builtin:sendkeys — no key string in params");
                    return Ok(());
                }
                send_keys(keys)
            }
            "run" => {
                let cmd = action.params.first().map(|s| s.as_str()).unwrap_or("");
                let visible = action
                    .params
                    .get(1)
                    .map(|s| s == "visible")
                    .unwrap_or(false);
                if cmd.is_empty() {
                    warn!("builtin:run — no command in params");
                    return Ok(());
                }
                run_command(cmd, visible)
            }
            "open-url" => {
                let url = action.params.first().map(|s| s.as_str()).unwrap_or("");
                if url.is_empty() {
                    warn!("builtin:open-url — no url in params");
                    return Ok(());
                }
                // Values are percent-encoded, except a placeholder that is the whole start
                // (`{clipboard}` opens a copied URL).
                open_url(&expand(url, Escape::Url)?)
            }
            "launch-shortcut" => {
                let path = action.params.first().map(|s| s.as_str()).unwrap_or("");
                if path.is_empty() {
                    warn!("builtin:launch-shortcut — no shortcut path in params");
                    return Ok(());
                }
                launch_shortcut(path)
            }
            "media-seek" => {
                let direction = action
                    .params
                    .first()
                    .map(|s| s.as_str())
                    .unwrap_or("forward");
                let seconds: f64 = action
                    .params
                    .get(1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(10.0);
                media_seek(direction != "backward", seconds)
            }
            "delay" => {
                // shortcut: capped at 60 s so a typo can't park a workflow for hours.
                let ms: u64 = action.params.first().and_then(|s| s.parse().ok()).unwrap_or(0);
                std::thread::sleep(std::time::Duration::from_millis(ms.min(60_000)));
                Ok(())
            }
            "lock-screen" => lock_screen(),
            // Linux-only verbs (logind, the screenshot portal, the file manager).
            "power" => power(action.params.first().map(|s| s.as_str()).unwrap_or("")),
            "screenshot" => screenshot(),
            "empty-trash" => empty_trash(),
            "reveal" => {
                let path = action.params.first().map(|s| s.as_str()).unwrap_or("");
                if path.is_empty() {
                    warn!("builtin:reveal — no path in params");
                    return Ok(());
                }
                reveal(&expand(path, Escape::Raw)?)
            }
            // A dial's turn: the system volume moved by `params[0]` percent (negative = down), kept in 0..=100.
            "volume-step" => {
                let delta: f64 = action.params.first().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let now = get_system_volume()?;
                set_system_volume((now + delta).clamp(0.0, 100.0))
            }
            "volume-set" => {
                let pct: f64 = action
                    .params
                    .first()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(50.0);
                set_system_volume(pct)
            }
            other => {
                warn!("Unknown builtin verb: {:?}", other);
                Ok(())
            }
        }
    } else {
        // External plugin: spawn the executable.
        info!(
            "Plugin: {:?} {:?} (cwd={:?})",
            action.executable, action.params, action.cwd
        );
        // Third-party program: under the Shell, outside NerveDeck's process tree.
        #[cfg(target_os = "windows")]
        nervedeck_os::launch::run(
            &action.executable,
            &action.params,
            action.cwd.as_deref().filter(|d| !d.is_empty()).map(std::path::Path::new),
            nervedeck_os::launch::Console::New,
            &[],
        )
        .map_err(|e| anyhow::anyhow!("failed to spawn plugin {:?}: {e}", action.executable))?;
        #[cfg(not(target_os = "windows"))]
        {
            let argv: Vec<String> = std::iter::once(&action.executable).chain(&action.params).cloned().collect();
            detach(&argv, &action.executable, action.cwd.as_deref()).with_context(|| format!("failed to spawn plugin {:?}", action.executable))?;
        }
        Ok(())
    }
}

// ── LaunchApp ─────────────────────────────────────────────────────────────────

/// macOS and Linux: run a program or shell command as its own process, not our child
/// (`nervedeck_os::launch::detach`), without the variables NerveDeck set only for itself.
#[cfg(not(target_os = "windows"))]
pub(crate) fn detach(argv: &[String], id: &str, cwd: Option<&str>) -> Result<()> {
    #[cfg(target_os = "linux")]
    let env_remove = crate::linux::own_env();
    #[cfg(not(target_os = "linux"))]
    let env_remove: Vec<&str> = Vec::new();
    let cwd = cwd.filter(|d| !d.is_empty()).map(std::path::Path::new);
    nervedeck_os::launch::detach(argv, id, cwd, &env_remove).map_err(|e| anyhow::anyhow!("{e}"))
}

/// Start `path` as the desktop's own launcher would (`nervedeck_os::launch`), never as NerveDeck's
/// child: Windows creates it under Explorer with Explorer's token (outside NerveDeck's process tree,
/// with a fresh user environment), macOS goes through LaunchServices, Linux through `gio launch`
/// in a systemd scope of the app's own. A spawned child would be grouped under NerveDeck in Task Manager,
/// run inside its environment, and on macOS start a second copy of a running app.
/// `cwd`, when given, is the folder to start in (apps such as OBS find their files relative to it).
fn launch_app(path: &str, args: &[String], cwd: Option<&str>) -> Result<()> {
    info!("LaunchApp: {:?} {:?} cwd={:?}", path, args, cwd);
    #[cfg(target_os = "linux")]
    let (path, cwd) = (crate::linux::expand_home(path), cwd.filter(|d| !d.is_empty()).map(crate::linux::expand_home));
    #[cfg(target_os = "linux")]
    let (path, cwd) = (path.as_str(), cwd.as_deref());
    #[cfg(target_os = "linux")]
    let env_remove = crate::linux::own_env();
    #[cfg(not(target_os = "linux"))]
    let env_remove: Vec<&str> = Vec::new();
    let cwd = cwd.filter(|d| !d.is_empty()).map(std::path::Path::new);
    nervedeck_os::launch::launch_with(path, args, cwd, &env_remove)
        .map_err(|e| anyhow::anyhow!("failed to launch {path:?}: {e}"))
}

/// Launch the app, or focus its existing window if one is already running (`nervedeck-os`:
/// the app's frontmost window by exe name / bundle id / window class, restored and raised).
/// `title_hint` is the action's name (a packaged Windows app has no exe to match);
/// `exe_hint` the action id, tried as an app on macOS and Linux.
fn launch_app_or_focus(
    path: &str,
    args: &[String],
    cwd: Option<&str>,
    title_hint: Option<&str>,
    exe_hint: Option<&str>,
) -> Result<()> {
    info!("LaunchAppOrFocus: {:?} {:?}", path, args);
    if focus_existing_app(path, title_hint, exe_hint) {
        return Ok(());
    }
    launch_app(path, args, cwd)
}

fn focus_existing_app(path: &str, title_hint: Option<&str>, exe_hint: Option<&str>) -> bool {
    let focus = |app: &str, hint: Option<&str>| match nervedeck_os::window::focus_app(app, hint) {
        Ok(found) => found,
        Err(e) => {
            warn!("focus {app:?}: {e}");
            false
        }
    };
    #[cfg(target_os = "linux")]
    let path = &crate::linux::expand_home(path);
    focus(path, title_hint) || (cfg!(not(target_os = "windows")) && exe_hint.is_some_and(|exe| !exe.is_empty() && focus(exe, None)))
}

// ── Lock screen ──────────────────────────────────────────────────────────────

/// Lock through the OS, not a shortcut (Windows' Lock is `LockWorkStation`
/// via `os::lock`; this verb is the macOS route).
#[cfg(target_os = "macos")]
fn lock_screen() -> Result<()> {
    crate::macos::lock_screen()
}

/// Linux: logind's session Lock, which the desktop's locker handles.
#[cfg(target_os = "linux")]
fn lock_screen() -> Result<()> {
    crate::linux::lock_screen()
}

#[cfg(target_os = "windows")]
fn lock_screen() -> Result<()> {
    anyhow::bail!("builtin:lock-screen is the macOS/Linux lock; Windows uses LockWorkStation")
}

// ── Linux session verbs ──────────────────────────────────────────────────────

#[cfg(target_os = "linux")]
fn power(what: &str) -> Result<()> {
    crate::linux::power(what)
}
#[cfg(target_os = "linux")]
fn screenshot() -> Result<()> {
    crate::linux::screenshot()
}
#[cfg(target_os = "linux")]
fn empty_trash() -> Result<()> {
    crate::linux::empty_trash()
}
#[cfg(target_os = "linux")]
fn reveal(path: &str) -> Result<()> {
    crate::linux::reveal(path)
}
#[cfg(not(target_os = "linux"))]
fn power(_what: &str) -> Result<()> {
    anyhow::bail!("builtin:power is Linux-only")
}
#[cfg(not(target_os = "linux"))]
fn screenshot() -> Result<()> {
    anyhow::bail!("builtin:screenshot is Linux-only")
}
#[cfg(not(target_os = "linux"))]
fn empty_trash() -> Result<()> {
    anyhow::bail!("builtin:empty-trash is Linux-only")
}
#[cfg(not(target_os = "linux"))]
fn reveal(_path: &str) -> Result<()> {
    anyhow::bail!("builtin:reveal is Linux-only")
}

// ── SendKeys ──────────────────────────────────────────────────────────────────

/// Parse a space-separated key combo string into virtual-key codes + modifiers,
/// then dispatch via the platform implementation.
///
/// Token grammar (case-insensitive, space-separated):
///   modifier  = "ctrl" | "alt" | "shift" | "win" | "meta"
///   key       = single alphanumeric char | "f1"…"f24"
///             | "tab" | "enter" | "esc" | "space" | "backspace"
///             | "left" | "right" | "up" | "down"
///             | "home" | "end" | "pgup" | "pgdn"
///             | "del" | "ins" | "printscreen" | "pause"
///             | "capslock" | "numlock" | "scrolllock"
///   punctuation (named aliases):
///             | "period" | "comma" | "semicolon" | "slash" | "backslash"
///             | "minus"  | "equals" | "quote" | "backtick"
///             | "lbracket" | "rbracket"
///
/// Examples: `"ctrl shift s"`, `"alt f4"`, `"win d"`, `"win period"`
pub fn send_keys(keys: &str) -> Result<()> {
    info!("SendKeys: {:?}", keys);
    let tokens: Vec<&str> = keys.split_whitespace().collect();
    if tokens.is_empty() {
        warn!("SendKeys called with empty key string");
        return Ok(());
    }
    platform_send_keys(&tokens)
}

/// `dwExtraInfo` stamped on input NerveDeck injects, so the input backend can
/// ignore it and a sendkeys action can never re-fire an overlay trigger.
pub const INJECTED_INPUT_TAG: usize = 0x4B4E_4F42; // "KNOB"

#[cfg(target_os = "windows")]
fn platform_send_keys(tokens: &[&str]) -> Result<()> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    };

    let vkeys: Vec<u16> = tokens.iter().filter_map(|t| token_to_vk(t)).collect();
    if vkeys.is_empty() {
        warn!("SendKeys: no recognised keys in {:?}", tokens);
        return Ok(());
    }

    // Build events with the REAL Win32 INPUT struct so the size passed to
    // SendInput matches sizeof(INPUT) (40 bytes on x64). The previous
    // hand-rolled struct was the wrong size, so SendInput silently sent nothing
    // — that was why keybind actions never executed.
    let kb = |vk: u16, up: bool| -> INPUT {
        let mut inp: INPUT = unsafe { std::mem::zeroed() };
        inp.r#type = INPUT_KEYBOARD;
        inp.Anonymous.ki = KEYBDINPUT {
            wVk: vk,
            wScan: 0,
            dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
            time: 0,
            dwExtraInfo: INJECTED_INPUT_TAG,
        };
        inp
    };

    // Press each key in order, then release in reverse (standard chord).
    let mut inputs: Vec<INPUT> = Vec::with_capacity(vkeys.len() * 2);
    for &vk in &vkeys {
        inputs.push(kb(vk, false));
    }
    for &vk in vkeys.iter().rev() {
        inputs.push(kb(vk, true));
    }

    let n = inputs.len() as u32;
    let sent = unsafe { SendInput(n, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) };
    if sent != n {
        anyhow::bail!("SendInput only sent {}/{} events", sent, n);
    }
    Ok(())
}

/// Map a token string to a Windows VK code.
#[cfg(target_os = "windows")]
fn token_to_vk(token: &str) -> Option<u16> {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let t = token.to_ascii_lowercase();
    Some(match t.as_str() {
        "ctrl" | "control" => VK_CONTROL,
        "lctrl" => VK_LCONTROL,
        "rctrl" => VK_RCONTROL,
        "alt" => VK_MENU,
        "lalt" => VK_LMENU,
        "ralt" => VK_RMENU,
        "shift" => VK_SHIFT,
        "lshift" => VK_LSHIFT,
        "rshift" => VK_RSHIFT,
        "win" | "meta" | "cmd" | "command" | "super" => VK_LWIN,
        // `mod` is the platform's primary shortcut modifier: Ctrl here, Command on macOS.
        "mod" => VK_CONTROL,
        "opt" | "option" => VK_MENU,
        "apps" | "menu" => VK_APPS,
        // Media / volume keys (used by the built-in media plugin).
        "volup" | "volumeup" => VK_VOLUME_UP,
        "voldown" | "volumedown" => VK_VOLUME_DOWN,
        "mute" | "volumemute" => VK_VOLUME_MUTE,
        "playpause" | "play" => VK_MEDIA_PLAY_PAUSE,
        "next" | "nexttrack" => VK_MEDIA_NEXT_TRACK,
        "prev" | "prevtrack" => VK_MEDIA_PREV_TRACK,
        "stop" | "mediastop" => VK_MEDIA_STOP,
        "enter" | "return" => VK_RETURN,
        "esc" | "escape" => VK_ESCAPE,
        "space" => VK_SPACE,
        "tab" => VK_TAB,
        "backspace" => VK_BACK,
        "del" | "delete" => VK_DELETE,
        "ins" | "insert" => VK_INSERT,
        "home" => VK_HOME,
        "end" => VK_END,
        "pgup" | "pageup" => VK_PRIOR,
        "pgdn" | "pagedown" => VK_NEXT,
        "left" => VK_LEFT,
        "right" => VK_RIGHT,
        "up" => VK_UP,
        "down" => VK_DOWN,
        "f1" => VK_F1,
        "f2" => VK_F2,
        "f3" => VK_F3,
        "f4" => VK_F4,
        "f5" => VK_F5,
        "f6" => VK_F6,
        "f7" => VK_F7,
        "f8" => VK_F8,
        "f9" => VK_F9,
        "f10" => VK_F10,
        "f11" => VK_F11,
        "f12" => VK_F12,
        "f13" => VK_F13,
        "f14" => VK_F14,
        "f15" => VK_F15,
        "f16" => VK_F16,
        "f17" => VK_F17,
        "f18" => VK_F18,
        "f19" => VK_F19,
        "f20" => VK_F20,
        "f21" => VK_F21,
        "f22" => VK_F22,
        "f23" => VK_F23,
        "f24" => VK_F24,
        // OEM / punctuation keys (use named aliases in key strings).
        "." | "period" => VK_OEM_PERIOD,
        "," | "comma" => VK_OEM_COMMA,
        ";" | "semicolon" => VK_OEM_1,
        "/" | "slash" => VK_OEM_2,
        "`" | "backtick" | "grave" => VK_OEM_3,
        "[" | "lbracket" => VK_OEM_4,
        "\\" | "backslash" => VK_OEM_5,
        "]" | "rbracket" => VK_OEM_6,
        "'" | "quote" | "apostrophe" => VK_OEM_7,
        "-" | "minus" => VK_OEM_MINUS,
        "=" | "equals" => VK_OEM_PLUS,
        // Extra system keys.
        "printscreen" | "prtsc" => VK_SNAPSHOT,
        "capslock" => VK_CAPITAL,
        "numlock" => VK_NUMLOCK,
        "scrolllock" => VK_SCROLL,
        "pause" | "break" => VK_PAUSE,
        _ => {
            let chars: Vec<char> = t.chars().collect();
            if chars.len() == 1 {
                let c = chars[0].to_ascii_uppercase();
                if c.is_ascii_alphanumeric() {
                    return Some(c as u16);
                }
            }
            return None;
        }
    } as u16)
}

#[cfg(target_os = "macos")]
fn platform_send_keys(tokens: &[&str]) -> Result<()> {
    crate::macos::send_keys(tokens)
}

/// Linux: a uinput virtual keyboard, which X11 and every Wayland compositor
/// treat as real hardware.
#[cfg(target_os = "linux")]
fn platform_send_keys(tokens: &[&str]) -> Result<()> {
    crate::linux::send_keys(tokens)
}

// ── MediaSeek ─────────────────────────────────────────────────────────────────

/// Skip the currently-playing media forward or backward by `seconds`.
///
/// There is no VK_MEDIA_* key for "seek by N seconds" — the keyboard media
/// keys only cover play/pause/next/previous/stop. Instead this uses the
/// Global System Media Transport Controls (GSMTC), the same WinRT API behind
/// the volume flyout's media thumbnail, to read the active session's current
/// playback position and jump to `position ± seconds`, clamped to the app's
/// reported seekable range.
///
/// GSMTC's `Position` is only a snapshot — Microsoft's own docs say it is
/// "current as of `LastUpdatedTime`", not live. Apps only push timeline
/// updates occasionally (on play/pause/seek/track-change), not every tick.
/// If we seeked from the raw `Position` alone, using Skip Ahead once, then
/// again minutes later with playback continuing uninterrupted in between,
/// would jump from a position that's stale by however long it's been since
/// the last update. We compute the live position by adding elapsed
/// wall-clock time (scaled by playback rate) since `LastUpdatedTime`, but
/// only while the session is actually playing.
///
/// That alone isn't enough, though: many apps don't push a fresh
/// `LastUpdatedTime` update immediately after WE change their position via
/// `TryChangePlaybackPositionAsync` — GSMTC can keep reporting the OLD
/// `Position`/`LastUpdatedTime` for a moment after our own seek succeeds. If
/// the user presses Skip Ahead again before that update lands, extrapolating
/// from the stale `LastUpdatedTime` would re-add the seek delta on top of the
/// pre-seek position instead of the post-seek one. So we remember our own
/// last seek (the position we set it to, and OUR wall-clock timestamp for
/// when we set it — not GSMTC's) per media session, and each call uses
/// whichever of "our own last seek" vs. "GSMTC's LastUpdatedTime" is more
/// recent as the baseline to extrapolate from.
///
/// Freshness alone isn't sufficient either: some apps (browser-tab media
/// sessions especially) keep nudging `LastUpdatedTime` forward on a periodic
/// heartbeat even while reporting a bogus/empty `Position` of 0 with
/// `MinSeekTime == MaxSeekTime` (paused, an ad playing, between tracks, tab
/// backgrounded, etc). Their "fresher" timestamp doesn't mean the reading is
/// valid — trusting it resets the baseline to 0 and every subsequent seek
/// silently restarts from there instead of the real position. So a
/// zero-width seek range from GSMTC is treated as untrustworthy: when we have
/// a cached baseline for the same session, it's preferred over an
/// invalid-range API reading regardless of which timestamp is newer. A real
/// new position/track always arrives together with a valid (non-zero) range.
#[cfg(target_os = "windows")]
fn media_seek(forward: bool, seconds: f64) -> Result<()> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as SessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    };

    info!(
        "MediaSeek: {} {}s",
        if forward { "forward" } else { "backward" },
        seconds
    );

    let manager = SessionManager::RequestAsync()
        .context("GSMTC RequestAsync failed")?
        .get()
        .context("GSMTC RequestAsync did not complete")?;

    let session = manager
        .GetCurrentSession()
        .context("No active media session to seek (nothing reporting playback info)")?;

    // Identifies which app/session this is, so a cached baseline from a
    // previous session (e.g. a different app, or a track change) never gets
    // applied to the wrong one.
    let source_app_id = session
        .SourceAppUserModelId()
        .map(|s| s.to_string_lossy())
        .unwrap_or_default();

    let timeline = session
        .GetTimelineProperties()
        .context("No active media session to seek (nothing is reporting playback info)")?;

    let position_ticks = timeline.Position().context("no Position")?.Duration;
    let min_ticks = timeline.MinSeekTime().context("no MinSeekTime")?.Duration;
    let max_ticks = timeline.MaxSeekTime().context("no MaxSeekTime")?.Duration;
    let last_updated_ticks = timeline
        .LastUpdatedTime()
        .context("no LastUpdatedTime")?
        .UniversalTime;

    let playback_info = session
        .GetPlaybackInfo()
        .context("GetPlaybackInfo failed")?;
    let is_playing = playback_info
        .PlaybackStatus()
        .map(|s| s == PlaybackStatus::Playing)
        .unwrap_or(false);
    let rate = playback_info
        .PlaybackRate()
        .ok()
        .and_then(|r| r.Value().ok())
        .unwrap_or(1.0);

    let now_ticks = filetime_epoch_ticks_now();

    // ── Debug visibility into the whole baseline decision ───────────────────
    let secs = |t: i64| t as f64 / 10_000_000.0;
    {
        let cache = last_seek_cell().lock().unwrap_or_else(|e| e.into_inner());
        match cache.as_ref() {
            Some(b) => {
                info!(
                "MediaSeek[cache]: app='{}' cached_pos={:.2}s cached_set_at={} (age {:.2}s ago)",
                b.source_app_id, secs(b.position_ticks), b.set_at_ticks,
                secs((now_ticks - b.set_at_ticks).max(0)),
            )
            }
            None => info!("MediaSeek[cache]: empty (no prior seek recorded yet)"),
        }
    }
    info!(
        "MediaSeek[api]: app='{}' api_pos={:.2}s api_last_updated={} (age {:.2}s ago) is_playing={} rate={}",
        source_app_id, secs(position_ticks), last_updated_ticks,
        secs((now_ticks - last_updated_ticks).max(0)), is_playing, rate,
    );

    // A zero-width seek range (Min == Max, usually paired with Position == 0)
    // is GSMTC's "nothing valid to report" state — some apps emit it while
    // paused/idle/mid-ad even as LastUpdatedTime keeps ticking forward. It
    // must never be trusted as a real position, no matter how fresh its
    // timestamp looks.
    let api_range_valid = max_ticks > min_ticks;

    // Pick the more recent of "our own last seek for this session" and
    // "what GSMTC itself last reported" as the baseline to extrapolate from
    // — but only trust GSMTC's reading at all when its range is valid.
    let cache = last_seek_cell().lock().unwrap_or_else(|e| e.into_inner());
    let (baseline_position_ticks, baseline_time_ticks, baseline_source) = match cache.as_ref() {
        Some(b) if b.source_app_id != source_app_id => (
            position_ticks,
            last_updated_ticks,
            "api (different session than cached)",
        ),
        Some(b) if !api_range_valid => (
            b.position_ticks,
            b.set_at_ticks,
            "cache (api reported invalid/zero seek range)",
        ),
        Some(b) if b.set_at_ticks > last_updated_ticks => {
            (b.position_ticks, b.set_at_ticks, "cache (fresher than api)")
        }
        _ => (
            position_ticks,
            last_updated_ticks,
            "api (fresher or no cache)",
        ),
    };
    drop(cache);
    info!(
        "MediaSeek[baseline]: using {baseline_source} -> pos={:.2}s at_ticks={}",
        secs(baseline_position_ticks),
        baseline_time_ticks,
    );

    // Extrapolate to "now" only while playing — a paused session's baseline
    // position is already the live one (nothing has moved since).
    let live_position_ticks = if is_playing {
        let elapsed_ticks = (now_ticks - baseline_time_ticks).max(0);
        baseline_position_ticks + (elapsed_ticks as f64 * rate).round() as i64
    } else {
        baseline_position_ticks
    };
    info!(
        "MediaSeek[live]: extrapolated live_pos={:.2}s",
        secs(live_position_ticks)
    );

    // TimeSpan ticks are 100ns units, same as Win32 FILETIME.
    let delta_ticks = (seconds * 10_000_000.0).round() as i64;
    let mut new_ticks = if forward {
        live_position_ticks + delta_ticks
    } else {
        live_position_ticks - delta_ticks
    };
    if max_ticks > min_ticks {
        new_ticks = new_ticks.clamp(min_ticks, max_ticks);
    } else {
        new_ticks = new_ticks.max(0);
    }
    info!(
        "MediaSeek[target]: delta={:+.2}s -> new_pos={:.2}s (seekable range {:.2}s..{:.2}s)",
        if forward { seconds } else { -seconds },
        secs(new_ticks),
        secs(min_ticks),
        secs(max_ticks),
    );

    let ok = session
        .TryChangePlaybackPositionAsync(new_ticks)
        .context("TryChangePlaybackPositionAsync failed")?
        .get()
        .context("TryChangePlaybackPositionAsync did not complete")?;
    if !ok {
        anyhow::bail!("The active media app rejected the seek request");
    }

    // Remember OUR OWN timestamp for this seek (not GSMTC's, which may not
    // reflect it for a while) so the next seek call can tell whether GSMTC's
    // LastUpdatedTime is actually fresher than what we just did.
    *last_seek_cell().lock().unwrap_or_else(|e| e.into_inner()) = Some(SeekBaseline {
        source_app_id,
        position_ticks: new_ticks,
        set_at_ticks: now_ticks,
    });
    info!(
        "MediaSeek[cache]: recorded new_pos={:.2}s at_ticks={}",
        secs(new_ticks),
        now_ticks
    );

    Ok(())
}

/// Our own record of the last seek performed by this process, keyed by media
/// session, so repeated Skip Ahead/Back presses don't keep extrapolating
/// from a `LastUpdatedTime` that GSMTC hasn't refreshed yet since our last
/// seek. See the `media_seek` doc comment for why this exists.
#[cfg(target_os = "windows")]
struct SeekBaseline {
    source_app_id: String,
    /// Position (100ns ticks) we set via `TryChangePlaybackPositionAsync`.
    position_ticks: i64,
    /// OUR wall-clock timestamp (FILETIME-epoch ticks) for when that
    /// position was set — independent of GSMTC's own `LastUpdatedTime`.
    set_at_ticks: i64,
}

#[cfg(target_os = "windows")]
fn last_seek_cell() -> &'static Mutex<Option<SeekBaseline>> {
    static LAST_SEEK: OnceLock<Mutex<Option<SeekBaseline>>> = OnceLock::new();
    LAST_SEEK.get_or_init(|| Mutex::new(None))
}

/// Current time expressed in the same unit/epoch as WinRT's
/// `Windows::Foundation::DateTime.UniversalTime` (100ns ticks since
/// 1601-01-01 UTC — the FILETIME epoch), so it can be diffed directly against
/// GSMTC's `LastUpdatedTime` without an extra Win32 call.
#[cfg(target_os = "windows")]
fn filetime_epoch_ticks_now() -> i64 {
    const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
    let unix_100ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| (d.as_nanos() / 100) as i64)
        .unwrap_or(0);
    unix_100ns + EPOCH_DIFF_100NS
}

/// macOS 15.4+ only lets Apple-entitled processes read or change the
/// system now-playing session, so relative seek isn't available. The action
/// is hidden in the macOS catalog; this only answers stale profiles.
#[cfg(target_os = "macos")]
fn media_seek(_forward: bool, _seconds: f64) -> Result<()> {
    anyhow::bail!("Seeking media isn't supported on macOS")
}

/// Linux: MPRIS `Player.Seek` on the active player over D-Bus.
#[cfg(target_os = "linux")]
fn media_seek(forward: bool, seconds: f64) -> Result<()> {
    crate::linux::media_seek(forward, seconds)
}

// ── Volume (slider) ───────────────────────────────────────────────────────────

/// Set the default playback device's master volume to `pct` (0.0–100.0,
/// clamped), via the Core Audio `IAudioEndpointVolume` COM API — the same
/// absolute-level control the OS volume flyout/mixer uses. Unlike
/// `vol-up`/`vol-down` (which just replay the VK_VOLUME_* media keys, each
/// nudging by whatever step size Windows/the driver decides), a slider needs
/// to set an EXACT level, which those keys can't do.
///
/// Also clears mute, same as the `VK_VOLUME_UP`/`VK_VOLUME_DOWN` keys
/// (`vol-up`/`vol-down`) already do — otherwise dragging the slider up from
/// a muted state would silently change the level while sound stayed off,
/// which would look broken (and doesn't match "works the same as volume
/// up/down, but as a slider").
#[cfg(target_os = "windows")]
fn set_system_volume(pct: f64) -> Result<()> {
    let scalar = (pct.clamp(0.0, 100.0) / 100.0) as f32;
    info!("SetSystemVolume: {:.0}%", pct.clamp(0.0, 100.0));
    with_endpoint_volume(|endpoint| unsafe {
        endpoint.SetMasterVolumeLevelScalar(scalar, std::ptr::null())?;
        endpoint.SetMute(false, std::ptr::null())
    })
}

/// Read the default playback device's current master volume as a 0.0–100.0
/// percentage — used to seed a freshly-opened volume slider's thumb position
/// (native actions have no plugin `onOpen` to report an initial value; see
/// `get_states`/`get_volume` in the Tauri app) and to report back the ACTUAL
/// applied level after a `set_system_volume` call (the OS may round slightly
/// differently than the raw requested value).
#[cfg(target_os = "windows")]
pub fn get_system_volume() -> Result<f64> {
    let scalar = with_endpoint_volume(|endpoint| unsafe { endpoint.GetMasterVolumeLevelScalar() })?;
    Ok((scalar as f64 * 100.0).clamp(0.0, 100.0))
}

/// Activate the default playback device's `IAudioEndpointVolume` and run `f`
/// against it. Initializes COM (apartment-threaded) for the duration of the
/// call and tears it down again afterward — each `execute_slice`/`get_volume`
/// invocation may land on a different (tokio worker) thread with no COM
/// apartment of its own, so this can't rely on the process/thread already
/// being initialized elsewhere.
#[cfg(target_os = "windows")]
fn with_endpoint_volume<T>(
    f: impl FnOnce(
        &windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume,
    ) -> windows::core::Result<T>,
) -> Result<T> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };

    // S_FALSE ("already initialized on this thread") is fine; only a hard
    // failure (e.g. RPC_E_CHANGED_MODE) should skip the matching uninit.
    let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let should_uninit = init.is_ok();

    let result: windows::core::Result<T> = (|| unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None)?;
        f(&endpoint)
    })();

    if should_uninit {
        unsafe { CoUninitialize() };
    }
    result.context("Core Audio endpoint volume call failed (no default playback device?)")
}

#[cfg(target_os = "macos")]
fn set_system_volume(pct: f64) -> Result<()> {
    info!("SetSystemVolume: {:.0}%", pct.clamp(0.0, 100.0));
    crate::macos::set_system_volume(pct)
}

#[cfg(target_os = "macos")]
pub fn get_system_volume() -> Result<f64> {
    crate::macos::get_system_volume()
}

#[cfg(target_os = "linux")]
fn set_system_volume(pct: f64) -> Result<()> {
    info!("SetSystemVolume: {:.0}%", pct.clamp(0.0, 100.0));
    crate::linux::set_system_volume(pct)
}

#[cfg(target_os = "linux")]
pub fn get_system_volume() -> Result<f64> {
    crate::linux::get_system_volume()
}

// ── OpenUrl ───────────────────────────────────────────────────────────────────

/// Open a URL in the user's default browser via ShellExecuteW (Windows) or
/// LaunchServices `open` (macOS). This avoids routing through cmd.exe `start`, which
/// misinterprets `://` as a UNC path prefix on some Windows configurations.
/// Open a URL, URI or path with the system handler (also used by the app crate).
pub fn open_target(target: &str) -> Result<()> {
    open_url(target)
}

fn open_url(url: &str) -> Result<()> {
    info!("OpenUrl: {:?}", url);

    #[cfg(target_os = "windows")]
    {
        return shell_open(url);
    }

    #[cfg(target_os = "macos")]
    {
        shell_open(url)
    }

    #[cfg(target_os = "linux")]
    {
        crate::linux::open(url)
    }
}

#[cfg(target_os = "windows")]
fn shell_open(target: &str) -> Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let to_wide = |s: &str| -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };

    let verb = to_wide("open");
    let file = to_wide(target);
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL as i32,
        )
    };
    if (result as isize) <= 32 {
        anyhow::bail!("ShellExecuteW failed with code {}", result as isize);
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn shell_open(target: &str) -> Result<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(target)
        .status()
        .with_context(|| format!("failed to open {:?}", target))?;
    if !status.success() {
        anyhow::bail!("could not open {target:?} (open exited with {status})");
    }
    Ok(())
}

// ── LaunchShortcut ────────────────────────────────────────────────────────────

/// Resolve a `.lnk`/`.url` shortcut file and dispatch it as the launch/open-url
/// it stands for. Re-parsed on every run (rather than caching the resolved
/// target on the slice) so editing the shortcut file later — e.g. re-pointing
/// it at a different exe — takes effect without re-saving the slice.
fn launch_shortcut(path: &str) -> Result<()> {
    info!("LaunchShortcut: {:?}", path);
    match crate::shortcut::resolve(path)
        .with_context(|| format!("failed to resolve shortcut {:?}", path))?
    {
        // Pass through the shortcut's own "Start in" folder as the spawned
        // process's cwd — apps like OBS need it set to their own install/bin
        // folder to find resources relative to it (dropping it, as before,
        // silently broke launches like this).
        crate::shortcut::ShortcutTarget::App {
            path,
            args,
            working_dir,
        } => launch_app(&path, &args, working_dir.as_deref()),
        crate::shortcut::ShortcutTarget::Url { url, .. } => open_url(&url),
    }
}

// ── RunCommand ────────────────────────────────────────────────────────────────

/// Placeholders in the command: values are single-quoted for the POSIX shell on macOS and Linux;
/// on Windows they go through environment variables (see `placeholders::expand_for_cmd`).
fn run_command(command: &str, visible: bool) -> Result<()> {
    info!("RunCommand visible={}: {:?}", visible, command);

    #[cfg(target_os = "windows")]
    {
        use nervedeck_os::launch::{run, Console};
        let (command, env) = crate::placeholders::expand_for_cmd(command)?;
        let console = if visible { Console::New } else { Console::Hidden };
        let mut args = vec!["/C".to_string(), command.clone()];
        if !env.is_empty() {
            args.insert(0, "/V:ON".into()); // delayed expansion reads the values after parsing
        }
        // Under the Shell, like a Start menu launch: outside NerveDeck's process tree.
        let shell = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        run(&shell, &args, None, console, &env).map_err(|e| anyhow::anyhow!("failed to run command {command:?}: {e}"))?;
    }
    #[cfg(not(target_os = "windows"))]
    let command = &crate::placeholders::expand(command, crate::placeholders::Escape::Shell)?;

    // Hidden: the user's login shell, so their PATH (Homebrew etc.) applies
    // even though GUI apps start with a minimal one. Visible: a Terminal tab.
    // Either way it is its own process: quitting or updating NerveDeck doesn't end it.
    #[cfg(target_os = "macos")]
    {
        if visible {
            let escaped = command.replace('\\', "\\\\").replace('"', "\\\"");
            let argv = ["/usr/bin/osascript", "-e", &format!("tell application \"Terminal\" to do script \"{escaped}\""),
                        "-e", "tell application \"Terminal\" to activate"].map(str::to_owned);
            detach(&argv, "terminal", None).with_context(|| format!("failed to run command {:?} in Terminal", command))?;
        } else {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
            detach(&[shell, "-lc".into(), command.clone()], "command", None).with_context(|| format!("failed to run command {:?}", command))?;
        }
    }

    // Hidden: the login shell, as on macOS. Visible: a terminal window.
    #[cfg(target_os = "linux")]
    {
        if visible {
            crate::linux::run_in_terminal(command)?;
        } else {
            detach(&[crate::linux::user_shell(), "-lc".into(), command.clone()], "command", None)
                .with_context(|| format!("failed to run command {:?}", command))?;
        }
    }

    Ok(())
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ActionDef;

    fn make(executable: &str, params: &[&str]) -> ActionDef {
        ActionDef {
            id: "test".into(),
            name: "test".into(),
            icon: None,
            cwd: None,
            executable: executable.into(),
            params: params.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn make_with_cwd(executable: &str, params: &[&str], cwd: &str) -> ActionDef {
        ActionDef {
            cwd: Some(cwd.into()),
            ..make(executable, params)
        }
    }

    /// A hidden command is its own process: not our child, and on a systemd desktop not in our
    /// cgroup, so quitting NerveDeck (or stopping its service) leaves it running.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_run_command_is_not_ours() {
        let dir = std::env::temp_dir().join(format!("nervedeck_run_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = dir.join("out");
        let (tmp, path) = (dir.join("tmp").display().to_string(), out.display().to_string());
        run_command(&format!("{{ awk '{{print $4}}' /proc/self/stat; pwd; cat /proc/self/cgroup; }} > '{tmp}' && mv '{tmp}' '{path}'"), false).unwrap();
        let mut text = String::new();
        for _ in 0..250 {
            if let Ok(s) = std::fs::read_to_string(&out) {
                text = s;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = std::fs::remove_dir_all(&dir);
        let mut lines = text.lines();
        assert_ne!(lines.next().expect("the command did not run"), std::process::id().to_string());
        assert_eq!(lines.next(), std::env::var("HOME").ok().as_deref(), "starts in the home folder");
        if nervedeck_os::launch::scoped(vec!["true".into()], "x").len() > 1 {
            assert_ne!(lines.collect::<Vec<_>>().join("\n"), std::fs::read_to_string("/proc/self/cgroup").unwrap().trim());
        }
    }

    #[test]
    fn builtin_unknown_verb_is_ok() {
        // Unknown builtin verb should log a warning but not error.
        let action = make("builtin:nonexistent", &[]);
        assert!(execute(&action).is_ok());
    }

    #[test]
    fn builtin_launch_empty_params_is_ok() {
        // Missing path param — should warn and return Ok.
        let action = make("builtin:launch", &[]);
        assert!(execute(&action).is_ok());
    }

    #[test]
    fn builtin_launch_invalid_path_fails() {
        // An absolute path on every OS: on Windows "/no/such/..." has no drive letter, so it is not
        // absolute there and goes to the shell (which reports no error) instead of failing up front.
        let missing = std::env::temp_dir().join("no-such-dir-nervedeck").join("nervedeck_test_xyz");
        let action = make("builtin:launch", &[missing.to_str().unwrap()]);
        assert!(execute(&action).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn builtin_launch_respects_cwd() {
        // Regression guard for the OBS-style "wrong working directory" bug:
        // spawn cmd.exe with an explicit cwd and have it create a file via a
        // RELATIVE path — the file only lands in `dir` if cwd was actually
        // applied to the child process (Command::new alone inherits ours).
        use std::time::Duration;
        let dir = std::env::temp_dir().join(format!("nervedeck_cwd_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("marker.txt");
        let _ = std::fs::remove_file(&marker);

        let action = make_with_cwd(
            "builtin:launch",
            &["cmd.exe", "/C", "copy", "nul", "marker.txt"],
            dir.to_str().unwrap(),
        );
        assert!(execute(&action).is_ok());

        // `launch_app` fire-and-forgets the child — poll briefly for it to finish.
        let mut found = false;
        for _ in 0..50 {
            if marker.exists() {
                found = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            found,
            "expected marker file inside the cwd passed via ActionDef.cwd"
        );
    }

    #[cfg(unix)]
    #[test]
    fn builtin_launch_respects_cwd() {
        // Same guard as the Windows test: a relative path only lands in `dir`
        // when ActionDef.cwd reaches the child process.
        let dir = std::env::temp_dir().join(format!("nervedeck_cwd_test_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("marker.txt");
        let action = make_with_cwd("builtin:launch", &["/bin/sh", "-c", "touch marker.txt"], dir.to_str().unwrap());
        assert!(execute(&action).is_ok());
        let found = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            marker.exists()
        });
        let _ = std::fs::remove_dir_all(&dir);
        assert!(found, "expected marker file inside the cwd passed via ActionDef.cwd");
    }

    #[cfg(unix)]
    #[test]
    fn builtin_volume_set_and_get_roundtrip() {
        // Re-applies the current level, so the machine's volume never changes.
        let Ok(pct) = get_system_volume() else {
            eprintln!("no adjustable output device on this machine — skipping");
            return;
        };
        let action = make("builtin:volume-set", &[&format!("{pct}")]);
        assert!(execute(&action).is_ok(), "{:?}", execute(&action));
        let after = get_system_volume().expect("get_system_volume after set");
        assert!((after - pct).abs() < 5.0, "expected ~{pct}, got {after}");
    }

    #[test]
    fn builtin_launch_shortcut_empty_params_is_ok() {
        // Missing shortcut path param — should warn and return Ok.
        let action = make("builtin:launch-shortcut", &[]);
        assert!(execute(&action).is_ok());
    }

    #[test]
    fn builtin_launch_shortcut_missing_file_fails() {
        let action = make("builtin:launch-shortcut", &["/no/such/shortcut.lnk"]);
        assert!(execute(&action).is_err());
    }

    #[test]
    fn builtin_launch_shortcut_unsupported_extension_fails() {
        let action = make("builtin:launch-shortcut", &["/no/such/file.txt"]);
        assert!(execute(&action).is_err());
    }

    #[test]
    fn builtin_run_echo() {
        let action = make("builtin:run", &["echo nervedeck-test"]);
        assert!(execute(&action).is_ok(), "{:?}", execute(&action));
    }

    #[test]
    fn external_plugin_missing_exe_fails() {
        let action = make("/no/such/plugin/exe", &[]);
        assert!(execute(&action).is_err());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn builtin_sendkeys_actually_injects() {
        // Regression guard for the SendInput struct-size bug: send a harmless
        // combo (Ctrl+F13 — an F-key almost no app binds). If the INPUT struct
        // size is wrong, SendInput sends 0 events and execute() errors.
        let action = make("builtin:sendkeys", &["ctrl f13"]);
        assert!(execute(&action).is_ok(), "{:?}", execute(&action));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn builtin_media_seek_does_not_crash() {
        // No assumption about an active media session — CI/dev machines may
        // or may not have one playing. This guards against panics in the
        // GSMTC/WinRT call chain; "no active session" is a valid Err outcome.
        let action = make("builtin:media-seek", &["forward", "10"]);
        let _ = execute(&action);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn builtin_volume_set_and_get_roundtrip() {
        // No assumption that a default playback device exists (CI/headless
        // runners may have none) — this just guards against panics in the
        // Core Audio COM call chain; "no default device" is a valid Err
        // outcome. When a device IS present, reads its own current level and
        // re-applies that SAME value, so the test never actually changes the
        // machine's volume.
        let Ok(pct) = get_system_volume() else {
            eprintln!("no default playback device on this machine — skipping");
            return;
        };
        let action = make("builtin:volume-set", &[&format!("{pct}")]);
        assert!(execute(&action).is_ok(), "{:?}", execute(&action));
        let after = get_system_volume().expect("get_system_volume after set");
        // SetMasterVolumeLevelScalar rounds to the driver's native step
        // size — allow a small tolerance rather than requiring exact equality.
        assert!((after - pct).abs() < 5.0, "expected ~{pct}, got {after}");
    }
}
