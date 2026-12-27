//! Native NerveDeck action compiler — backend equivalent of `native.js`.
//!
//! Given an action id and its input values (from the slice's `kind.inputs`),
//! returns the `ActionDef` (`{ executable, params }`) ready for `execute()`.
//!
//! This is the only place in Rust that knows the mapping from action id →
//! builtin verb + parameters. OS-specific built-ins (settings, terminal,
//! files, lock, power, trash, screenshot) compile through `os::`, one module
//! per platform. Saved slices store only `action_type + inputs`, so the
//! output can differ per OS without any profile migration.

use nervedeck_core::model::ActionDef;
use serde_json::Value;

fn str_val<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("")
}

fn stringish_val(v: &Value, key: &str) -> String {
    if let Some(s) = v[key].as_str() {
        return s.to_owned();
    }
    v[key]
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn object_stringish_val(v: &Value, key: &str, child: &str) -> String {
    v[key]
        .get(child)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned()
}

fn bool_val(v: &Value, key: &str) -> bool {
    v[key].as_bool().unwrap_or(false)
}

/// Working directory to launch with for the launch-action combobox's `path` —
/// the picked app's `cwd` (stashed by the config UI when the value matches a
/// known installed app; see `ActionCombobox`/`maybeAdoptAppCwd` in
/// SliceConfig.jsx). A manually typed path usually has no known install
/// folder, so it keeps the OS default (inherits NerveDeck's own cwd), same as
/// before this field existed.
///
/// Falls back to a fresh `installed_apps` lookup keyed by the picked app's
/// path when `cwd` wasn't stashed — e.g. a slice saved by an older build (or
/// hand-edited in profiles.json) before this field existed. Older
/// `mode`/`app`/`preset` launch slices are still supported too.
fn launch_cwd(inputs: &Value) -> Option<String> {
    let cwd = str_val(inputs, "cwd");
    if !cwd.is_empty() {
        return Some(cwd.to_owned());
    }
    let path = launch_path(inputs);
    if path.is_empty() {
        return None;
    }
    nervedeck_os::apps::installed()
        .into_iter()
        .find(|a| a.value.eq_ignore_ascii_case(&path))
        .and_then(|a| a.working_dir)
}

fn launch_path(inputs: &Value) -> String {
    // Pasted "Copy as path" values arrive wrapped in double quotes.
    let path = stringish_val(inputs, "path").trim().trim_matches('"').trim().to_owned();
    if !path.is_empty() {
        return path;
    }
    let app = stringish_val(inputs, "app");
    if !app.is_empty() {
        return app;
    }
    let preset = str_val(inputs, "preset");
    if !preset.is_empty() && preset != "__custom__" {
        return preset.to_owned();
    }
    String::new()
}

/// The built-in dial actions: what a turn or the press of `action_id` compiles to. `inputs.ticks` is
/// how far a turn went. None when `action_id` isn't a built-in dial.
pub fn compile_native_dial(action_id: &str, trigger: &str, inputs: &Value) -> Option<ActionDef> {
    match action_id {
        "volume-dial" => Some(match trigger {
            "left" | "right" => {
                let step = inputs["step"]
                    .as_f64()
                    .or_else(|| inputs["step"].as_str().and_then(|s| s.trim().parse().ok()))
                    .filter(|s| *s > 0.0)
                    .unwrap_or(2.0)
                    .min(25.0);
                let ticks = inputs["ticks"].as_f64().unwrap_or(1.0).max(1.0);
                let sign = if trigger == "left" { -1.0 } else { 1.0 };
                ActionDef { executable: "builtin:volume-step".into(), params: vec![format!("{}", sign * step * ticks)], ..Default::default() }
            }
            // The press of a volume dial mutes (the OS media key, so the volume HUD shows it).
            _ => sendkeys("mute"),
        }),
        _ => None,
    }
}

fn sendkeys(keys: &str) -> ActionDef {
    ActionDef {
        executable: "builtin:sendkeys".into(),
        params: vec![keys.into()],
        ..Default::default()
    }
}

fn launch(path: &str, args: Vec<String>) -> ActionDef {
    let mut params = vec![path.to_owned()];
    params.extend(args);
    ActionDef {
        executable: "builtin:launch".into(),
        params,
        ..Default::default()
    }
}

fn launch_or_focus(path: &str, args: Vec<String>) -> ActionDef {
    let mut params = vec![path.to_owned()];
    params.extend(args);
    ActionDef {
        executable: "builtin:launch-or-focus".into(),
        params,
        ..Default::default()
    }
}

fn run(command: &str) -> ActionDef {
    ActionDef {
        executable: "builtin:run".into(),
        params: vec![command.into()],
        ..Default::default()
    }
}

fn run_visible(command: &str) -> ActionDef {
    ActionDef {
        executable: "builtin:run".into(),
        params: vec![command.into(), "visible".into()],
        ..Default::default()
    }
}

/// Compile a native action's inputs to an `ActionDef`. Returns `None` when the
/// action id is not a known native action (caller should route to plugin WS).
pub fn compile_native(action_id: &str, inputs: &Value) -> Option<ActionDef> {
    Some(match action_id {
        // ── Keyboard ────────────────────────────────────────────────────────
        "keybind" => {
            let preset = str_val(inputs, "preset");
            let keys = if preset == "__custom__" {
                str_val(inputs, "keys").to_owned()
            } else {
                preset.to_owned()
            };
            sendkeys(&keys)
        }

        // ── Apps ─────────────────────────────────────────────────────────────
        "launch" => {
            // New slices store the executable in `path` via the combobox. Keep
            // older `app`/`preset` launch shapes working too.
            let path = launch_path(inputs);
            let args: Vec<String> = str_val(inputs, "args")
                .split('\n')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            // `cwd` is stashed on the slice when the combobox value matches a
            // known installed app — apps like OBS need it set to their own
            // install/bin folder or they fail to start.
            let cwd = launch_cwd(inputs);
            let mut def = if bool_val(inputs, "focus_if_open") {
                launch_or_focus(&path, args)
            } else {
                launch(&path, args)
            };
            if bool_val(inputs, "focus_if_open") {
                def.name = object_stringish_val(inputs, "path", "label");
                def.id = object_stringish_val(inputs, "path", "executable");
            }
            def.cwd = cwd;
            def
        }
        "windows-settings" => os::settings(),
        "open-terminal"    => os::terminal(),
        "open-path" => os::open_path(str_val(inputs, "path"), bool_val(inputs, "isDirectory")),
        "open-explorer" => os::files(),

        // ── System ────────────────────────────────────────────────────────────
        "run" => {
            let cmd = str_val(inputs, "command");
            if bool_val(inputs, "visible") {
                run_visible(cmd)
            } else {
                run(cmd)
            }
        }
        "delay" => {
            let ms = inputs["ms"].as_u64().or_else(|| str_val(inputs, "ms").trim().parse().ok());
            ActionDef {
                executable: "builtin:delay".into(),
                params: vec![ms.unwrap_or(500).to_string()],
                ..Default::default()
            }
        }
        "lock"     => os::lock(),
        "sleep"    => os::sleep(),
        "shutdown" => os::shutdown(),
        "restart"  => os::restart(),
        "signout"  => os::signout(),
        "empty-recycle" => os::empty_trash(),
        "screenshot" => os::screenshot(),

        // ── Media ─────────────────────────────────────────────────────────────
        // Media/volume *keys*, not app shortcuts: the OS routes them to the
        // current Now Playing session / volume control and shows its HUD, and
        // apps don't own them. On macOS they are also the only route (the
        // MediaRemote API is restricted to Apple's apps since 15.4).
        "play-pause" => sendkeys("playpause"),
        "next-track" => sendkeys("next"),
        "prev-track" => sendkeys("prev"),
        "seek-forward" => {
            let preset = str_val(inputs, "preset");
            let secs = if preset == "__custom__" {
                let c = str_val(inputs, "custom");
                if c.is_empty() { "10" } else { c }
            } else if preset.is_empty() { "10" } else { preset };
            ActionDef {
                executable: "builtin:media-seek".into(),
                params: vec!["forward".into(), secs.to_owned()],
                ..Default::default()
            }
        }
        "seek-backward" => {
            let preset = str_val(inputs, "preset");
            let secs = if preset == "__custom__" {
                let c = str_val(inputs, "custom");
                if c.is_empty() { "10" } else { c }
            } else if preset.is_empty() { "10" } else { preset };
            ActionDef {
                executable: "builtin:media-seek".into(),
                params: vec!["backward".into(), secs.to_owned()],
                ..Default::default()
            }
        }
        "vol-up"     => sendkeys("volup"),
        "vol-down"   => sendkeys("voldown"),
        "mute"       => sendkeys("mute"),
        "volume" => {
            // The dragged slider percentage (0-100) is merged into
            // `inputs.value` by `execute_slice`'s "slider" branch (see
            // lib.rs) for the "adjust" trigger, before this compiler ever
            // sees it.
            let value = inputs["value"].as_f64().unwrap_or(50.0);
            ActionDef {
                executable: "builtin:volume-set".into(),
                params: vec![format!("{value}")],
                ..Default::default()
            }
        }

        // ── Web ───────────────────────────────────────────────────────────────
        "open-url" => {
            let preset = str_val(inputs, "preset");
            let url = if preset == "__custom__" {
                str_val(inputs, "url").to_owned()
            } else {
                preset.to_owned()
            };
            ActionDef {
                executable: "builtin:open-url".into(),
                params: vec![url],
                ..Default::default()
            }
        }
        "launch-shortcut" => ActionDef {
            executable: "builtin:launch-shortcut".into(),
            params: vec![str_val(inputs, "shortcut_path").to_owned()],
            ..Default::default()
        },

        _ => return None,
    })
}

// ── Per-OS built-ins ────────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
mod os {
    use super::*;

    pub fn settings() -> ActionDef { launch("explorer.exe", vec!["ms-settings:".into()]) }
    pub fn terminal() -> ActionDef { launch("wt.exe", vec![]) }
    pub fn open_path(path: &str, is_dir: bool) -> ActionDef {
        if is_dir {
            launch("explorer.exe", vec![path.to_owned()])
        } else {
            launch("explorer.exe", vec![format!("/select,{path}")])
        }
    }
    pub fn files() -> ActionDef { launch("explorer.exe", vec!["shell:MyComputerFolder".into()]) }
    pub fn lock() -> ActionDef { run("rundll32.exe user32.dll,LockWorkStation") }
    pub fn sleep() -> ActionDef { run("rundll32.exe powrprof.dll,SetSuspendState 0,1,0") }
    pub fn shutdown() -> ActionDef { run("shutdown /s /t 0") }
    pub fn restart() -> ActionDef { run("shutdown /r /t 0") }
    pub fn signout() -> ActionDef { run("shutdown /l") }
    pub fn empty_trash() -> ActionDef {
        run("PowerShell.exe -NoProfile -Command \"Clear-RecycleBin -Force -ErrorAction SilentlyContinue\"")
    }
    /// The Snipping Tool overlay through its URI (not Win+Shift+S, which apps can swallow).
    pub fn screenshot() -> ActionDef { launch("explorer.exe", vec!["ms-screenclip:".into()]) }
}

/// macOS: LaunchServices (`open`) for apps and folders, the system lock call
/// and the Screenshot app (no shortcuts), System Events / Finder (Apple
/// Events, one-time Automation prompt) for power and trash.
#[cfg(target_os = "macos")]
mod os {
    use super::*;

    const OPEN: &str = "/usr/bin/open";

    pub fn settings() -> ActionDef { launch(OPEN, vec!["-b".into(), "com.apple.systempreferences".into()]) }
    pub fn terminal() -> ActionDef { launch(OPEN, vec!["-b".into(), "com.apple.Terminal".into()]) }
    pub fn open_path(path: &str, is_dir: bool) -> ActionDef {
        let path = expand_home(path);
        if is_dir {
            launch(OPEN, vec![path])
        } else {
            // Reveal the file in Finder, like Explorer's /select.
            launch(OPEN, vec!["-R".into(), path])
        }
    }

    /// `~` and `~/…` are the user's home folder.
    fn expand_home(path: &str) -> String {
        match (path.strip_prefix('~'), std::env::var("HOME")) {
            (Some(rest), Ok(home)) if rest.is_empty() || rest.starts_with('/') => format!("{home}{rest}"),
            _ => path.to_owned(),
        }
    }
    pub fn files() -> ActionDef {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        launch(OPEN, vec![home])
    }
    /// The system lock call ( ▸ Lock Screen), not the ⌃⌘Q shortcut.
    pub fn lock() -> ActionDef {
        ActionDef { executable: "builtin:lock-screen".into(), ..Default::default() }
    }
    pub fn sleep() -> ActionDef { run("pmset sleepnow") }
    pub fn shutdown() -> ActionDef { run("osascript -e 'tell application \"System Events\" to shut down'") }
    pub fn restart() -> ActionDef { run("osascript -e 'tell application \"System Events\" to restart'") }
    pub fn signout() -> ActionDef { run("osascript -e 'tell application \"System Events\" to log out'") }
    pub fn empty_trash() -> ActionDef { run("osascript -e 'tell application \"Finder\" to empty trash'") }
    /// The Screenshot app (the ⇧⌘5 toolbar), launched rather than keyed.
    pub fn screenshot() -> ActionDef { launch(OPEN, vec!["-b".into(), "com.apple.screenshot.launcher".into()]) }
}

/// Linux: XDG routes that work on any desktop — `xdg-open` for folders and
/// URLs, the FileManager1 D-Bus API to reveal a file, logind for lock and
/// power, the screenshot portal, the shared freedesktop trash. Settings and
/// the terminal have no XDG standard, so the desktop's own app is looked up.
#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use nervedeck_core::linux;

    fn verb(name: &str, params: Vec<String>) -> ActionDef {
        ActionDef { executable: format!("builtin:{name}"), params, ..Default::default() }
    }

    /// The running desktop's settings app, first one found.
    pub fn settings() -> ActionDef {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_ascii_lowercase();
        let mut apps = vec![
            "gnome-control-center", "systemsettings", "systemsettings5", "xfce4-settings-manager",
            "cinnamon-settings", "mate-control-center", "budgie-control-center", "cosmic-settings",
            "lxqt-config", "nwg-look",
        ];
        // Prefer the current desktop's own app when several are installed.
        let first = if desktop.contains("kde") {
            Some("systemsettings")
        } else if desktop.contains("xfce") {
            Some("xfce4-settings-manager")
        } else if desktop.contains("cinnamon") {
            Some("cinnamon-settings")
        } else if desktop.contains("mate") {
            Some("mate-control-center")
        } else if desktop.contains("cosmic") {
            Some("cosmic-settings")
        } else {
            None
        };
        if let Some(f) = first {
            apps.retain(|a| *a != f);
            apps.insert(0, f);
        }
        match apps.iter().find(|a| linux::in_path(a).is_some()) {
            Some(app) => launch(app, vec![]),
            None => verb("open-url", vec!["settings://".into()]),
        }
    }
    pub fn terminal() -> ActionDef {
        match linux::terminal_argv(None) {
            Ok(argv) => launch(&argv[0], argv[1..].to_vec()),
            Err(_) => launch("x-terminal-emulator", vec![]),
        }
    }
    pub fn open_path(path: &str, is_dir: bool) -> ActionDef {
        let path = linux::expand_home(path);
        if is_dir {
            verb("open-url", vec![path])
        } else {
            // Show the file selected in the file manager, like Explorer's /select.
            verb("reveal", vec![path])
        }
    }
    pub fn files() -> ActionDef {
        verb("open-url", vec![std::env::var("HOME").unwrap_or_else(|_| "/".into())])
    }
    pub fn lock() -> ActionDef { verb("lock-screen", vec![]) }
    pub fn sleep() -> ActionDef { verb("power", vec!["sleep".into()]) }
    pub fn shutdown() -> ActionDef { verb("power", vec!["shutdown".into()]) }
    pub fn restart() -> ActionDef { verb("power", vec!["restart".into()]) }
    pub fn signout() -> ActionDef { verb("power", vec!["signout".into()]) }
    pub fn empty_trash() -> ActionDef { verb("empty-trash", vec![]) }
    /// The XDG screenshot portal (the desktop's own screenshot UI), not a key.
    pub fn screenshot() -> ActionDef { verb("screenshot", vec![]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn params_of(action_id: &str, inputs: Value) -> Vec<String> {
        compile_native(action_id, &inputs)
            .expect("known action")
            .params
    }

    #[test]
    fn every_action_that_is_offered_does_something() {
        let actions = nervedeck_core::actions::Actions::default();
        for (kind, trigger) in [("key", "press"), ("dial", "left")] {
            for action in actions.choices(kind).flat_map(|(_, actions)| actions) {
                let inputs = action.filled_in(&Value::Null);
                let does = compile_native_dial(&action.id, trigger, &inputs).or_else(|| compile_native(&action.id, &inputs));
                assert!(does.is_some(), "{}", action.id);
            }
        }
    }

    #[test]
    fn the_volume_dial_steps_by_ticks_and_presses_mute() {
        let step = |trigger: &str, inputs: Value| compile_native_dial("volume-dial", trigger, &inputs).unwrap().params;
        assert_eq!(step("right", json!({"ticks": 3})), ["6"], "2 % per tick by default");
        assert_eq!(step("left", json!({"step": "5", "ticks": 2})), ["-10"]);
        assert_eq!(step("right", json!({"step": 500})), ["25"], "a step is capped");
        assert_eq!(step("left", json!({"step": "x"})), ["-2"]);
        let press = compile_native_dial("volume-dial", "press", &json!({})).unwrap();
        assert_eq!((press.executable.as_str(), press.params.clone()), ("builtin:sendkeys", vec!["mute".to_string()]));
        assert!(compile_native_dial("volume", "left", &json!({})).is_none());
        assert!(compile_native("volume-dial", &json!({})).is_none(), "a dial is not run as a plain native action");
    }

    #[test]
    fn delay_takes_ms_as_number_or_string() {
        assert_eq!(params_of("delay", json!({"ms": 250})), ["250"]);
        assert_eq!(params_of("delay", json!({"ms": " 750 "})), ["750"]);
        assert_eq!(params_of("delay", json!({})), ["500"]);
    }

    #[test]
    fn the_sample_ring_uses_only_known_actions() {
        fn walk(items: &Value) {
            for item in items.as_array().into_iter().flatten() {
                let kind = &item["kind"];
                if let Some(action) = kind["action_type"].as_str() {
                    assert!(compile_native(action, &kind["inputs"]).is_some(), "{action}");
                }
                walk(&kind["slices"]);
            }
        }
        walk(&nervedeck_core::deck::sample_ring()["slices"]);
    }

    #[test]
    fn launch_combobox_uses_path_field() {
        let inputs = json!({ "path": "C:\\Apps\\thing.exe", "args": "" });
        assert_eq!(params_of("launch", inputs), vec!["C:\\Apps\\thing.exe".to_string()]);
    }

    #[test]
    fn launch_combobox_object_uses_value_field() {
        let inputs = json!({ "path": { "label": "Discord", "value": "C:\\Apps\\Discord\\Discord.exe" }, "args": "" });
        assert_eq!(
            params_of("launch", inputs),
            vec!["C:\\Apps\\Discord\\Discord.exe".to_string()]
        );
    }

    #[test]
    fn launch_path_strips_pasted_quotes() {
        let inputs = json!({ "path": "\"C:\\Apps\\thing.exe\"", "args": "" });
        assert_eq!(params_of("launch", inputs), vec!["C:\\Apps\\thing.exe".to_string()]);
    }

    #[test]
    fn launch_legacy_app_field_still_works() {
        let inputs = json!({ "app": "notepad.exe", "args": "" });
        assert_eq!(
            params_of("launch", inputs),
            vec!["notepad.exe".to_string()]
        );
    }

    #[test]
    fn launch_legacy_preset_is_treated_as_installed_app() {
        // Old saved slices only had `preset` (bare exe name) — no `mode`/`app`.
        let inputs = json!({ "preset": "mspaint.exe", "args": "" });
        assert_eq!(params_of("launch", inputs), vec!["mspaint.exe".to_string()]);
    }

    #[test]
    fn launch_legacy_preset_custom_falls_back_to_path() {
        let inputs = json!({ "preset": "__custom__", "path": "C:\\Old\\custom.exe", "args": "" });
        assert_eq!(
            params_of("launch", inputs),
            vec!["C:\\Old\\custom.exe".to_string()]
        );
    }

    #[test]
    fn launch_focus_if_open_picks_launch_or_focus_verb() {
        let inputs = json!({ "path": "notepad.exe", "args": "", "focus_if_open": true });
        let def = compile_native("launch", &inputs).unwrap();
        assert_eq!(def.executable, "builtin:launch-or-focus");
    }

    #[test]
    fn launch_combobox_carries_cwd_through() {
        // Regression guard for the OBS-style "wrong working directory" bug:
        // an installed-app pick's stashed `cwd` must reach the ActionDef.
        let inputs = json!({
            "path": "C:\\obs-studio\\bin\\64bit\\obs64.exe",
            "cwd": "C:\\obs-studio\\bin\\64bit", "args": "",
        });
        let def = compile_native("launch", &inputs).unwrap();
        assert_eq!(def.cwd.as_deref(), Some("C:\\obs-studio\\bin\\64bit"));
    }

    #[test]
    fn launch_manual_path_without_cwd_leaves_none() {
        let inputs = json!({ "path": "C:\\Apps\\thing.exe", "args": "" });
        let def = compile_native("launch", &inputs).unwrap();
        assert_eq!(def.cwd, None);
    }

    #[test]
    fn launch_path_falls_back_to_installed_apps_lookup_when_cwd_missing() {
        // Simulates a slice saved before `cwd` was stashed at config time: no
        // `cwd` on the inputs, but `path` matches something the installed-apps
        // scan reports a working_dir for. Degrades gracefully (skips) on a
        // machine/CI where nothing scanned happens to have one.
        let apps = nervedeck_os::apps::installed();
        let Some(with_cwd) = apps.iter().find(|a| a.working_dir.is_some()) else {
            eprintln!("no scanned app with a working_dir on this machine — skipping");
            return;
        };
        let inputs = json!({ "path": with_cwd.value, "args": "" });
        let def = compile_native("launch", &inputs).unwrap();
        assert_eq!(def.cwd.as_deref(), with_cwd.working_dir.as_deref());
    }

    #[test]
    fn seek_forward_uses_preset_seconds() {
        let inputs = json!({ "preset": "30" });
        let def = compile_native("seek-forward", &inputs).unwrap();
        assert_eq!(def.executable, "builtin:media-seek");
        assert_eq!(def.params, vec!["forward".to_string(), "30".to_string()]);
    }

    #[test]
    fn seek_backward_uses_custom_seconds() {
        let inputs = json!({ "preset": "__custom__", "custom": "45" });
        let def = compile_native("seek-backward", &inputs).unwrap();
        assert_eq!(def.executable, "builtin:media-seek");
        assert_eq!(def.params, vec!["backward".to_string(), "45".to_string()]);
    }

    #[test]
    fn volume_uses_dragged_value() {
        // Mirrors what execute_slice merges into inputs.value on a slider's
        // "adjust" trigger (see lib.rs) before this compiler ever runs.
        let inputs = json!({ "value": 42.0 });
        let def = compile_native("volume", &inputs).unwrap();
        assert_eq!(def.executable, "builtin:volume-set");
        assert_eq!(def.params, vec!["42".to_string()]);
    }

    #[test]
    fn volume_defaults_when_value_missing() {
        let def = compile_native("volume", &json!({})).unwrap();
        assert_eq!(def.executable, "builtin:volume-set");
        assert_eq!(def.params, vec!["50".to_string()]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_builtins_use_xdg_routes() {
        let def = compile_native("open-path", &json!({ "path": "/tmp/a.txt", "isDirectory": false })).unwrap();
        assert_eq!((def.executable.as_str(), def.params.as_slice()), ("builtin:reveal", &["/tmp/a.txt".to_string()][..]));
        let home = std::env::var("HOME").unwrap();
        let dir = compile_native("open-path", &json!({ "path": "~/Downloads", "isDirectory": true })).unwrap();
        assert_eq!(dir.executable, "builtin:open-url");
        assert_eq!(dir.params, [format!("{home}/Downloads")]);
        assert_eq!(compile_native("lock", &json!({})).unwrap().executable, "builtin:lock-screen");
        assert_eq!(params_of("shutdown", json!({})), ["shutdown"]);
        assert_eq!(compile_native("screenshot", &json!({})).unwrap().executable, "builtin:screenshot");
        assert_eq!(compile_native("empty-recycle", &json!({})).unwrap().executable, "builtin:empty-trash");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_builtins_use_macos_tools() {
        let def = compile_native("open-path", &json!({ "path": "/tmp/a.txt", "isDirectory": false })).unwrap();
        assert_eq!(def.executable, "builtin:launch");
        assert_eq!(def.params, ["/usr/bin/open", "-R", "/tmp/a.txt"]);
        assert_eq!(compile_native("lock", &json!({})).unwrap().executable, "builtin:lock-screen");
        assert_eq!(params_of("screenshot", json!({})), ["/usr/bin/open", "-b", "com.apple.screenshot.launcher"]);
        let home = std::env::var("HOME").unwrap();
        let dir = compile_native("open-path", &json!({ "path": "~/Downloads", "isDirectory": true })).unwrap();
        assert_eq!(dir.params, ["/usr/bin/open".to_string(), format!("{home}/Downloads")]);
        assert!(params_of("empty-recycle", json!({}))[0].contains("Finder"));
    }
}
