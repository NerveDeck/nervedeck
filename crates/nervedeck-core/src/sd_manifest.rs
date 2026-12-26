//! Reading a Stream Deck plugin's `manifest.json` into the host's catalog.
//!
//! The manifest (PascalCase `Actions`, `CodePath*`, `Encoder`, `States`, `Devices`, …) is the
//! plugin's whole declaration. It is turned into the host's [`Manifest`] plus its action list when
//! it is read, so the catalog, the config screens and the install flow have one code path. What
//! runs the plugin is `crates/nervedeck-host/src/plugin_runtime.rs`: the host starts the program and
//! speaks the Stream Deck WebSocket contract to it.

use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::Path;

use crate::plugin::{Manifest, Runtime, PROTOCOL};

/// `runtime.language` of these plugins.
pub const LANGUAGE: &str = "sd";
/// Sidecar written at install: the plugin's own UUID, since the installed folder is named by id.
/// The reason shown on an action this app can't run.
pub const NOT_SUPPORTED: &str = "Not supported";
pub const UUID_FILE: &str = "plugin-uuid.json";

/// Is this `manifest.json` a Stream Deck one?
pub fn is_sd_plugin(v: &Value) -> bool {
    v.get("id").is_none() && (v.get("Actions").is_some() || v.get("CodePath").is_some() || v.get("CodePaths").is_some())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Raw {
    #[serde(default, rename = "UUID")]
    uuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    code_path: Option<String>,
    #[serde(default, alias = "CodePathWindows")]
    code_path_win: Option<String>,
    #[serde(default, alias = "CodePathMacOS")]
    code_path_mac: Option<String>,
    #[serde(default, alias = "CodePathLin")]
    code_path_linux: Option<String>,
    #[serde(default)]
    code_paths: Option<HashMap<String, String>>,
    #[serde(default, rename = "OS")]
    os: Vec<Value>,
    /// The settings page every action uses unless it names its own.
    #[serde(default)]
    property_inspector_path: Option<String>,
    #[serde(default)]
    icon: Option<String>,
    #[serde(default)]
    actions: Vec<RawAction>,
    /// NerveDeck extension: hardware a headless plugin brings (`Devices.Layouts`: the profile layouts
    /// its devices use). Stream Deck ignores the key.
    #[serde(default)]
    devices: Option<RawDevices>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawDevices {
    #[serde(default)]
    layouts: Vec<Value>,
    #[serde(default)]
    host_layouts: Vec<String>,
    #[serde(default)]
    on_demand: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct RawAction {
    #[serde(rename = "UUID")]
    uuid: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    tooltip: Option<String>,
    #[serde(default)]
    controllers: Vec<String>,
    /// The picture in the action list.
    #[serde(default)]
    icon: Option<String>,
    /// A dial's own settings; its `Icon` is the picture on the dial.
    #[serde(default)]
    encoder: Option<Value>,
    #[serde(default)]
    states: Vec<Value>,
    #[serde(default)]
    property_inspector_path: Option<String>,
    /// The plugin keeps the state itself (`setState`); the host must not flip it on a press.
    #[serde(default)]
    disable_automatic_states: bool,
}

/// `id` for a plugin UUID: lowercase, `[a-z0-9._-]`, prefixed `oa-`. Idempotent.
pub fn plugin_id(uuid: &str) -> String {
    let s: String = uuid
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    let s = s.trim_matches('-').to_string();
    if s.starts_with("oa-") { s } else { format!("oa-{s}") }
}

/// The same `<plugin>-<action>-<sha1(plugin:action)[..8]>` the SDK's `make_full_id` makes.
fn full_id(plugin: &str, action: &str) -> String {
    let d = Sha1::digest(format!("{plugin}:{action}").as_bytes());
    let hash: String = d.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("{plugin}-{action}-{hash}")
}

fn local_name(plugin_uuid: &str, action_uuid: &str) -> String {
    let rest = action_uuid.strip_prefix(plugin_uuid).unwrap_or(action_uuid);
    let s = plugin_id(rest).trim_start_matches("oa-").to_string();
    if s.is_empty() { plugin_id(action_uuid).trim_start_matches("oa-").to_string() } else { s }
}

fn triple_is_here(t: &str) -> bool {
    let arch = if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" };
    let os = if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "darwin" } else { "linux" };
    t.starts_with(arch) && t.contains(os)
}

fn here_name() -> &'static str {
    if cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "mac" } else { "linux" }
}

fn is_js(p: &str) -> bool {
    let p = p.to_lowercase();
    p.ends_with(".js") || p.ends_with(".mjs") || p.ends_with(".cjs")
}

/// The program for this OS and whether it must run through Wine.
fn code_for_this_os(r: &Raw) -> Result<(String, bool)> {
    let per_os = if cfg!(windows) { &r.code_path_win } else if cfg!(target_os = "macos") { &r.code_path_mac } else { &r.code_path_linux };
    let triple = r.code_paths.as_ref().and_then(|t| t.iter().find(|(k, _)| triple_is_here(k)).map(|(_, v)| v.clone()));
    let lists_here = r.os.is_empty() || r.os.iter().any(|o| o["Platform"].as_str() == Some(here_name()));
    let lists_windows = r.os.iter().any(|o| o["Platform"].as_str() == Some("windows"));
    // Plain CodePath serves every listed OS; a windows-only list makes it a Windows program.
    let plain = r.code_path.clone().filter(|p| is_js(p) || lists_here || !lists_windows);
    if let Some(p) = triple.or_else(|| per_os.clone()).or(plain) {
        return Ok((p, false));
    }
    if !cfg!(windows) {
        if let Some(p) = r.code_path_win.clone().or_else(|| r.code_path.clone()) {
            return Ok((p, true));
        }
    }
    bail!("this plugin has no program for this operating system")
}

/// The plugin's own UUID: the manifest's, else the one saved at install, else the folder's name.
pub fn uuid_of(dir: &Path, manifest_uuid: &str) -> String {
    if !manifest_uuid.is_empty() {
        return manifest_uuid.to_string();
    }
    if let Some(u) = std::fs::read_to_string(dir.join(UUID_FILE)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|j| j["uuid"].as_str().map(str::to_owned)) {
        return u;
    }
    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.strip_suffix(".sdPlugin").unwrap_or(&name).to_string()
}

/// Called at install, before the folder is renamed to its id: remember the real UUID.
pub fn save_uuid(src_dir: &Path, dest_dir: &Path) {
    let Some(v) = std::fs::read_to_string(src_dir.join("manifest.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
    if is_sd_plugin(&v) {
        let uuid = uuid_of(src_dir, v["UUID"].as_str().unwrap_or(""));
        let _ = std::fs::write(dest_dir.join(UUID_FILE), json!({ "uuid": uuid }).to_string());
    }
}

/// The icon a manifest names, as an icon value. Stream Deck reads it from the plugin's own folder,
/// usually without an extension: `plugins/<folder>/<path>`. With no such file the name is kept as
/// written, for the app to take as a Lucide name.
fn manifest_icon(dir: &Path, name: Option<&str>) -> Option<String> {
    let name = name.map(str::trim).filter(|n| !n.is_empty())?;
    let rel = name.replace('\\', "/");
    let rel = rel.trim_start_matches("./");
    let inside = !rel.contains(':') && Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    let file = inside
        .then(|| {
            // Vector first, then the sharper of the two bitmaps.
            ["", ".svg", "@2x.png", ".png", ".gif", ".jpg", ".jpeg"].iter().map(|suffix| format!("{rel}{suffix}")).find(|candidate| {
                let path = dir.join(candidate);
                let image = path.extension().and_then(|e| e.to_str()).is_some_and(|e| ["svg", "png", "gif", "jpg", "jpeg", "webp"].contains(&e.to_ascii_lowercase().as_str()));
                image && path.is_file()
            })
        })
        .flatten();
    Some(match (file, dir.file_name()) {
        (Some(file), Some(folder)) => format!("{}/{}/{file}", crate::config::PLUGINS_DIR, folder.to_string_lossy()),
        _ => name.to_string(),
    })
}

/// Turn a Stream Deck manifest into the host's manifest and `actions.json` value.
/// `dir` names the plugin (without `.sdPlugin`) when the manifest has no `UUID`.
pub fn load(dir: &Path, v: &Value) -> Result<(Manifest, Value)> {
    let raw: Raw = serde_json::from_value(v.clone()).context("invalid plugin manifest")?;
    let uuid = uuid_of(dir, &raw.uuid);
    if uuid.is_empty() {
        bail!("the plugin has no UUID");
    }
    let id = plugin_id(&uuid);
    let (code, wine) = code_for_this_os(&raw)?;
    if code.to_lowercase().ends_with(".html") || code.to_lowercase().ends_with(".htm") {
        bail!("this plugin runs inside a web page ({code}); only programs and Node scripts are supported");
    }
    let mut platforms = Vec::new();
    for o in &raw.os {
        match o["Platform"].as_str() {
            Some("windows") => platforms.push("windows".to_string()),
            Some("mac") => platforms.push("macos".to_string()),
            Some("linux") => platforms.push("linux".to_string()),
            _ => {}
        }
    }
    // Node scripts and native builds for this OS (triples, CodePathLin) run here whatever the list says.
    let native_here = is_js(&code) || wine || raw.code_paths.as_ref().is_some_and(|t| t.keys().any(|k| triple_is_here(k)));
    let platforms = if platforms.is_empty() || native_here || raw.code_path_linux.is_some() { None } else { Some(platforms) };

    let manifest = Manifest {
        id: id.clone(),
        name: if raw.name.is_empty() { uuid.clone() } else { raw.name.clone() },
        icon: manifest_icon(dir, raw.icon.as_deref()),
        version: Some(raw.version.clone()).filter(|s| !s.is_empty()),
        author: Some(raw.author.clone()).filter(|s| !s.is_empty()),
        description: Some(raw.description.clone()).filter(|s| !s.is_empty()),
        protocol: Some(PROTOCOL),
        runtime: Runtime { executable: Some(code), language: Some(LANGUAGE.into()), wine, ..Default::default() },
        setup: None,
        setup_required: false,
        setup_inputs: Vec::new(),
        platforms,
        uses: Vec::new(),
        signals: vec![],
        companions: Vec::new(),
        device: device_decl(&raw),
    };

    let mut actions = Vec::new();
    for a in &raw.actions {
        let controllers: Vec<String> = if a.controllers.is_empty() { vec!["Keypad".into()] } else { a.controllers.clone() };
        // Only what matches our action types runs: keys with one or two states and dials. Anything
        // else is listed, disabled, so the user sees it exists and why it can't be used.
        let supported: Vec<&String> = controllers.iter().filter(|c| *c == "Keypad" || *c == "Encoder").collect();
        let listed: Vec<&String> = if supported.is_empty() { controllers.iter().take(1).collect() } else { supported };
        for c in listed {
            let unsupported = !(c == "Keypad" || c == "Encoder");
            let both = controllers.iter().filter(|c| *c == "Keypad" || *c == "Encoder").count() > 1;
            let mut local = local_name(&uuid, &a.uuid);
            if both {
                local.push_str(if c == "Keypad" { "-key" } else { "-dial" });
            }
            let kind = if c == "Encoder" { "dial" } else { "key" };
            let label = if both { format!("{} ({})", a.name, if c == "Keypad" { "key" } else { "dial" }) } else { a.name.clone() };
            // As on a Stream Deck: the list shows the action's `Icon`, a placed key its first state's
            // `Image`, a dial its `Encoder.Icon`.
            let list_icon = manifest_icon(dir, a.icon.as_deref());
            let state_images: Vec<Option<String>> = a.states.iter().map(|s| manifest_icon(dir, s["Image"].as_str())).collect();
            let placed = if c == "Encoder" {
                manifest_icon(dir, a.encoder.as_ref().and_then(|e| e["Icon"].as_str()))
            } else {
                state_images.first().cloned().flatten()
            };
            let icon = list_icon.clone().or_else(|| placed.clone()).unwrap_or_else(|| "puzzle".into());
            let mut e = json!({
                "id": full_id(&id, &local), "label": label, "type": kind, "icon": icon, "inputs": [],
                "oa": { "uuid": a.uuid, "controller": c, "states": a.states.len().max(1),
                        // As on a Stream Deck: a multi-state key advances to its next state on a press unless the plugin says it will.
                        "auto_states": a.states.len() > 1 && !a.disable_automatic_states,
                        "pi": a.property_inspector_path.clone().or_else(|| raw.property_inspector_path.clone()) },
            });
            if let Some(p) = placed {
                e["itemIcon"] = p.into();
            }
            if let Some(t) = &a.tooltip {
                e["description"] = t.clone().into();
            }
            if kind == "dial" {
                // `setFeedback`'s indicator reaches the host as a percent state (`feedback_percent`).
                e["min"] = 0.into();
                e["max"] = 100.into();
                e["unit"] = "%".into();
            }
            if unsupported {
                e["disabled"] = NOT_SUPPORTED.into();
            }
            if e["oa"]["pi"].is_string() {
                e["inputs"] = json!([{ "key": "sd_settings", "label": "Settings", "type": "plugin_settings" }]);
            }
            if kind == "key" && a.states.len() > 1 {
                // Each state's own look, by the state number the plugin reports (`setState`).
                e["states"] = a
                    .states
                    .iter()
                    .enumerate()
                    .zip(&state_images)
                    .map(|((i, s), image)| {
                        let n = ["Name", "Title"].iter().find_map(|k| s[*k].as_str().filter(|t| !t.is_empty()));
                        json!({"label": n.map(str::to_owned).unwrap_or_else(|| format!("State {}", i + 1)), "icon": image.as_ref().unwrap_or(&icon)})
                    })
                    .collect();
            }
            actions.push(e);
        }
    }
    if actions.is_empty() && manifest.device.is_none() {
        return Err(anyhow!("the plugin has no actions this app can show (keys and dials) and brings no devices"));
    }
    Ok((manifest, json!({ "actions": actions })))
}

/// The device layouts a headless plugin declares (`Devices.Layouts` and `Devices.HostLayouts`), when it
/// has any this host can show.
fn device_decl(raw: &Raw) -> Option<crate::plugin::DeviceDecl> {
    let d = raw.devices.as_ref()?;
    let profile_types: Vec<crate::profile_types::LayoutDecl> = d.layouts.iter().filter_map(|l| serde_json::from_value(l.clone()).ok()).collect();
    let host_layouts: Vec<String> = d.host_layouts.iter().filter(|l| crate::profile_types::is_host_layout(l)).cloned().collect();
    (!profile_types.is_empty() || !host_layouts.is_empty()).then_some(crate::plugin::DeviceDecl { profile_types, host_layouts, on_demand: d.on_demand })
}

/// `ApplicationsToMonitor` for this OS: the programs whose start and exit the plugin wants to hear
/// about (`applicationDidLaunch` / `applicationDidTerminate`). Names as the plugin gave them.
pub fn monitored_apps(manifest: &Value) -> Vec<String> {
    manifest["ApplicationsToMonitor"][here_name()]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// Does a running-program name (lowercase) match a monitored one? A Windows plugin may name
/// `Discord.exe` where another system has `discord`; case and a `.exe` ending don't matter.
pub fn app_matches(running: &str, monitored: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().trim_end_matches(".exe").to_string();
    norm(running) == norm(monitored)
}

/// The programs running now, lowercase: executable names on Linux (`/proc`) and Windows
/// (`tasklist`), bundle ids on macOS (`lsappinfo`). Empty when the system can't say.
pub fn running_programs() -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    #[cfg(target_os = "linux")]
    if let Ok(dir) = std::fs::read_dir("/proc") {
        for e in dir.flatten() {
            let name = e.file_name();
            if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            // `comm` is cut at 15 characters; the executable's own name is not.
            if let Ok(exe) = std::fs::read_link(e.path().join("exe")) {
                if let Some(n) = exe.file_name() {
                    out.insert(n.to_string_lossy().to_lowercase());
                }
            }
            if let Ok(c) = std::fs::read_to_string(e.path().join("comm")) {
                out.insert(c.trim().to_lowercase());
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(o) = std::process::Command::new("lsappinfo").arg("list").output() {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(rest) = line.trim().strip_prefix("bundleID=\"") {
                if let Some(id) = rest.split('"').next() {
                    out.insert(id.to_lowercase());
                }
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Ok(o) = std::process::Command::new("tasklist").args(["/FO", "CSV", "/NH"]).creation_flags(0x0800_0000).output() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                if let Some(n) = line.trim_start_matches('"').split('"').next() {
                    out.insert(n.to_lowercase());
                }
            }
        }
    }
    out
}

/// One action of a plugin as the runtime needs it.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionInfo {
    /// The action UUID.
    pub uuid: String,
    /// `Keypad` or `Encoder`.
    pub controller: String,
    pub states: usize,
    /// A press flips the key's state before the plugin hears the key-up.
    pub auto_states: bool,
    /// The settings page (relative to the plugin folder), if it has one.
    pub pi: Option<String>,
}

/// NerveDeck action id → what it is in the plugin, from the generated `actions.json`.
pub fn action_map(actions: &Value) -> HashMap<String, ActionInfo> {
    actions["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| {
            let o = a.get("oa")?;
            Some((
                a["id"].as_str()?.to_owned(),
                ActionInfo { uuid: o["uuid"].as_str()?.to_owned(), controller: o["controller"].as_str()?.to_owned(), states: o["states"].as_u64().unwrap_or(1) as usize, auto_states: o["auto_states"].as_bool().unwrap_or(false), pi: o["pi"].as_str().map(str::to_owned) },
            ))
        })
        .collect()
}

fn num(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))
}

/// `setFeedback`: the bar's position as 0..=100 (a number or `{value, range}` under `indicator`,
/// or under any key whose object has a `range`). NerveDeck has no layouts, so this and
/// [`feedback_title`] are all that is taken from it.
pub fn feedback_percent(payload: &Value) -> Option<f64> {
    let obj = payload.as_object()?;
    let item = obj.get("indicator").or_else(|| obj.values().find(|v| v.get("range").is_some()))?;
    let (value, range) = match item {
        Value::Object(o) => (num(o.get("value")?)?, o.get("range")),
        other => (num(other)?, None),
    };
    let (min, max) = range.and_then(|r| Some((r.get("min")?.as_f64()?, r.get("max")?.as_f64()?))).unwrap_or((0.0, 100.0));
    if max <= min {
        return None;
    }
    Some(((value - min) / (max - min) * 100.0).clamp(0.0, 100.0))
}

/// The text of `setFeedback`'s `title` item.
pub fn feedback_title(payload: &Value) -> Option<String> {
    let t = payload.get("title")?;
    t.as_str().or_else(|| t.get("value")?.as_str()).map(str::to_owned)
}

/// The text of `setFeedback`'s `value` or `icon` item (given bare, or as `{"value": …}`).
pub fn feedback_text(payload: &Value, key: &str) -> Option<String> {
    let item = payload.get(key)?;
    match item.get("value").unwrap_or(item) {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// The Stream Deck version whose behaviour this host follows. Plugins compare it before using a
/// feature (Elgato's SDK needs 7.1 for its default settings behaviour).
pub const STREAM_DECK_VERSION: &str = "7.1";

/// The `-info` JSON passed to a plugin at start, built from the contract's types (`nervedeck-contract`)
/// so it cannot drift from the documented shape. `platform` is what the plugin should believe it runs
/// on ("windows" under Wine). The `nervedeck` block is how plugins learn this host speaks the
/// NerveDeck extensions; Stream Deck never sends it.
pub fn registration_info(plugin_uuid: &str, plugin_version: &str, platform: &str, device: &str, columns: u32, rows: u32) -> Value {
    use nervedeck_contract::ext::names;
    use nervedeck_contract::registration::*;
    let info = RegistrationInfo {
        application: Application {
            font: "sans-serif".into(),
            language: "en".into(),
            platform: platform.into(),
            platform_version: "10".into(),
            version: STREAM_DECK_VERSION.into(),
        },
        colors: Some(Colors {
            button_mouse_over_background_color: "#464646".into(),
            button_pressed_background_color: "#303030".into(),
            button_pressed_border_color: "#646464".into(),
            button_pressed_text_color: "#969696".into(),
            highlight_color: "#0078ff".into(),
        }),
        device_pixel_ratio: Some(1.0),
        devices: vec![DeviceEntry { id: device.into(), name: "NerveDeck".into(), size: Size { columns, rows }, kind: 0 }],
        plugin: PluginInfo { uuid: plugin_uuid.into(), version: plugin_version.into() },
        nervedeck: Some(HostAnnouncement {
            version: env!("CARGO_PKG_VERSION").into(),
            // Only what the host handles today. `actionContent` joins once the host shows dynamic content.
            extensions: vec![names::LINUX.into(), names::DEVICES.into(), names::DEVICES_ON_DEMAND.into()],
            rest: Default::default(),
        }),
    };
    serde_json::to_value(info).expect("registration info serialises")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(extra: &str) -> Value {
        serde_json::from_str(&format!(r#"{{"Name":"X","Actions":[{{"UUID":"a.b.one","Name":"One"}}]{extra}}}"#)).unwrap()
    }

    #[test]
    fn detects_the_format() {
        assert!(is_sd_plugin(&v("")));
        assert!(!is_sd_plugin(&json!({"id": "x", "name": "X", "Actions": []})));
    }

    #[test]
    fn icons_are_read_from_the_plugin_folder() {
        let dir = std::env::temp_dir().join(format!("nd-sd-icons-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("actions")).unwrap();
        for file in ["icon.svg", "actions/mute.svg", "actions/off@2x.png", "actions/off.png"] {
            std::fs::write(dir.join(file), "x").unwrap();
        }
        let manifest = json!({"Name": "X", "UUID": "a.b", "CodePath": "p.js", "Icon": "icon", "Actions": [
            {"UUID": "a.b.mute", "Name": "Mute", "Icon": "actions/mute", "States": [{"Image": "actions/off"}, {"Image": "volume-2"}]},
            {"UUID": "a.b.none", "Name": "None"},
        ]});
        let (m, a) = load(&dir, &manifest).unwrap();
        let own = |file: &str| format!("plugins/{}/{file}", dir.file_name().unwrap().to_string_lossy());
        assert_eq!(m.icon.as_deref(), Some(own("icon.svg").as_str()));
        let mute = &a["actions"][0];
        assert_eq!(mute["icon"], own("actions/mute.svg"));
        assert_eq!(mute["itemIcon"], own("actions/off@2x.png"));
        assert_eq!(mute["states"][0]["icon"], own("actions/off@2x.png"));
        // No such file: the name stays, for the app's Lucide lookup.
        assert_eq!(mute["states"][1]["icon"], "volume-2");
        assert_eq!(a["actions"][1]["icon"], "puzzle");
        assert_eq!(manifest_icon(&dir, Some("../secret")).as_deref(), Some("../secret"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn id_is_stable_and_idempotent() {
        assert_eq!(plugin_id("me.Aman.OACounter"), "oa-me-aman-oacounter");
        assert_eq!(plugin_id(&plugin_id("me.aman.x")), plugin_id("me.aman.x"));
    }

    #[test]
    fn folder_name_stands_in_for_uuid() {
        let (m, a) = load(Path::new("/x/a.b.sdPlugin"), &v(r#","CodePath":"p.js""#)).unwrap();
        assert_eq!(m.id, "oa-a-b");
        assert_eq!(m.runtime.language.as_deref(), Some(LANGUAGE));
        assert_eq!(a["actions"][0]["oa"]["uuid"], "a.b.one");
        assert_eq!(a["actions"][0]["type"], "key");
    }

    #[test]
    fn target_triple_wins_and_windows_only_uses_wine() {
        let m = v(r#","CodePath":"w.exe","CodePaths":{"x86_64-unknown-linux-gnu":"lin","x86_64-pc-windows-msvc":"w.exe"}"#);
        let (m, _) = load(Path::new("/x/p.sdPlugin"), &m).unwrap();
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        assert_eq!(m.runtime.executable.as_deref(), Some("lin"));
        let _ = m;
        let (m, _) = load(Path::new("/x/p.sdPlugin"), &v(r#","CodePath":"w.exe","OS":[{"Platform":"windows"}]"#)).unwrap();
        assert_eq!(m.runtime.wine, !cfg!(windows));
    }

    #[test]
    fn feedback_forms() {
        assert_eq!(feedback_percent(&json!({"indicator": 40})), Some(40.0));
        assert_eq!(feedback_percent(&json!({"v": {"value": 150, "range": {"min": 100, "max": 200}}})), Some(50.0));
        assert_eq!(feedback_title(&json!({"title": {"value": "Vol"}})).as_deref(), Some("Vol"));
    }

    #[test]
    fn plugin_managed_states_are_not_flipped_by_the_host() {
        let j = json!({"UUID":"p","Name":"P","CodePath":"a.js","Actions":[
            {"UUID":"p.auto","Name":"A","States":[{},{}]},
            {"UUID":"p.own","Name":"B","States":[{},{}],"DisableAutomaticStates":true},
            {"UUID":"p.three","Name":"C","States":[{},{},{}]}]});
        let (_, a) = load(Path::new("/p.sdPlugin"), &j).unwrap();
        let auto: Vec<bool> = a["actions"].as_array().unwrap().iter().map(|x| x["oa"]["auto_states"].as_bool().unwrap()).collect();
        assert_eq!(auto, [true, false, true]);
    }

    #[test]
    fn actions_that_are_neither_keys_nor_dials_are_listed_disabled() {
        let j = json!({"UUID":"p","Name":"P","CodePath":"a.js","Actions":[
            {"UUID":"p.ok","Name":"Ok","States":[{},{}]},
            {"UUID":"p.three","Name":"Three","States":[{},{},{}]},
            {"UUID":"p.touch","Name":"Touch","Controllers":["Touchscreen"]},
            {"UUID":"p.dial3","Name":"Dial","Controllers":["Encoder"],"States":[{},{},{}]}]});
        let (_, a) = load(Path::new("/p.sdPlugin"), &j).unwrap();
        let off: Vec<bool> = a["actions"].as_array().unwrap().iter().map(|x| x["disabled"] == NOT_SUPPORTED).collect();
        assert_eq!(off, [false, false, true, false]);
    }

    #[test]
    fn monitored_apps_follow_the_os_and_ignore_case() {
        let m = json!({"ApplicationsToMonitor": {"windows": ["Discord.exe"], "mac": ["com.hnc.Discord"], "linux": ["discord"]}});
        let here = monitored_apps(&m);
        assert_eq!(here.len(), 1);
        assert!(app_matches("DISCORD.EXE", "discord"));
        assert!(!app_matches("discordcanary", "discord"));
        #[cfg(target_os = "linux")]
        {
            // The test binary itself is running.
            let me = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().to_lowercase();
            assert!(running_programs().iter().any(|p| app_matches(p, &me)), "{me}");
        }
    }

    #[test]
    fn encoder_and_keypad_split() {
        let j = json!({"UUID":"p","Name":"P","CodePath":"a.js","Actions":[{"UUID":"p.x","Name":"X","Controllers":["Keypad","Encoder"]}]});
        let (_, a) = load(Path::new("/p.sdPlugin"), &j).unwrap();
        assert_eq!(a["actions"].as_array().unwrap().len(), 2);
        assert_eq!(a["actions"][1]["type"], "dial");
        assert!(a["actions"][1]["id"].as_str().unwrap().contains("-dial-"));
        assert_eq!((a["actions"][1]["min"].as_i64(), a["actions"][1]["max"].as_i64(), a["actions"][1]["unit"].as_str()), (Some(0), Some(100), Some("%")), "a dial's feedback bar is a percent");
        assert!(a["actions"][0].get("min").is_none());
    }

    #[test]
    fn registration_info_follows_the_contract_and_announces_extensions() {
        let v = registration_info("tok", "1.2.3", "linux", "dev", 5, 3);
        assert_eq!(v["application"]["version"], STREAM_DECK_VERSION);
        let parsed: nervedeck_contract::registration::RegistrationInfo = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(parsed.plugin.uuid, "tok");
        assert_eq!(parsed.devices[0].size.columns, 5);
        assert!(parsed.has_extension("linux") && !parsed.has_extension("actionContent"), "announce only what the host handles");
        assert_eq!(v["application"]["platform"], "linux");
        assert_eq!(v["devices"][0]["type"], 0);
    }

    /// The demo plugin of nervedeck-sdk (a sibling checkout) loads: two keys, a dial, no unsupported actions.
    #[test]
    fn the_nervedeck_demo_manifest_loads() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../nervedeck-sdk/examples/sd-demo");
        let Ok(text) = std::fs::read_to_string(dir.join("manifest.json")) else { return };
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(is_sd_plugin(&v));
        let (m, a) = load(&dir, &v).unwrap();
        assert_eq!(m.id, "oa-com-nervedeck-demo");
        let types: Vec<(&str, &str)> = a["actions"].as_array().unwrap().iter().map(|x| (x["id"].as_str().unwrap(), x["type"].as_str().unwrap())).collect();
        assert!(types.iter().any(|(_, t)| *t == "dial"), "{types:?}");
        assert_eq!(types.len(), 4, "{types:?}");
        assert!(a["actions"].as_array().unwrap().iter().all(|x| x["disabled"].is_null() || x["disabled"] == false), "{a}");
    }

    /// The sd-devices plugin (a sibling checkout, built by `scripts/package.sh`) is a headless Stream Deck manifest
    /// that brings device layouts and no actions.
    #[test]
    fn a_headless_device_plugin_loads_with_its_layouts() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../nervedeck-plugins/sd-devices/dist/com.nervedeck.sd-devices.sdPlugin");
        let Ok(text) = std::fs::read_to_string(dir.join("manifest.json")) else { return };
        let v: Value = serde_json::from_str(&text).unwrap();
        assert!(is_sd_plugin(&v));
        let (m, a) = load(&dir, &v).unwrap();
        assert_eq!(m.id, "oa-com-nervedeck-sd-devices");
        assert_eq!(a["actions"], json!([]), "a device plugin has no actions");
        let layouts = &m.device.as_ref().expect("declares layouts").profile_types;
        assert!(!layouts.is_empty());
        assert!(m.supports_this_os() && !m.layouts().is_empty());
    }

    /// Prints the action ids the host gives a plugin folder's actions (to put one in a profile by hand):
    /// `SD_PLUGIN_DIR=<the .sdPlugin folder> cargo test -p nervedeck-core --lib list_action_ids -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn list_action_ids() {
        let dir = std::env::var("SD_PLUGIN_DIR").expect("SD_PLUGIN_DIR");
        let dir = Path::new(&dir);
        let v: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("manifest.json")).unwrap()).unwrap();
        let (m, a) = load(dir, &v).unwrap();
        println!("plugin {}", m.id);
        for e in a["actions"].as_array().unwrap() {
            println!("  {} ({}) disabled={:?}", e["id"], e["type"], e["disabled"]);
        }
    }
}
