//! Hardware devices that plugins bring (`nervedeck-protocol` feature `device`).
//!
//! A device plugin tells the host which devices are plugged in (`device_attach` / `device_detach`)
//! and relays what their users do (`device_command`); the host answers like it does a phone and
//! pushes the device's deck as `device_event` frames. A device is a deck client with a profile type
//! the plugin's manifest declared (`device.profile_types`); everything about what it shows is
//! `deck_views`. This module is the device's identity and the user's settings for it:
//!
//!   key     `<plugin id>:<device id>`: the id `deck_views` knows it by
//!   record  `plugin-devices.json`: a device is **off until the user switches it on** (Devices),
//!           and keeps its profile settings (the profiles it may use, its default, its lock) while
//!           unplugged
//!   live    which devices are plugged in now

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use nervedeck_core::config;
use nervedeck_protocol::device::{DeviceAsset, DeviceAttach, DeviceCommand, DeviceEvent};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::plugin_host::PluginHost;
use crate::plugins::PluginManager;

/// What the user and the plugin have said about one device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceRecord {
    /// `<plugin id>:<device id>`.
    pub id: String,
    pub plugin: String,
    pub device_id: String,
    /// The profile type: `<plugin id>:<layout>`.
    pub profile_type: String,
    /// What the plugin calls it (its model).
    #[serde(default)]
    pub label: String,
    /// The user's own name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Off until the user switches it on in Devices.
    #[serde(default)]
    pub enabled: bool,
    /// The profiles it may use (None = every profile of its type) and its own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_profiles: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_default: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_lock: Option<String>,
    /// The device's own background images (hashes, `device_backgrounds/`): its whole display and its
    /// strip alone. None = the theme's / none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_background: Option<String>,
}

pub fn key(plugin: &str, device_id: &str) -> String {
    format!("{plugin}:{device_id}")
}

/// The devices' records: `plugin-devices.json`, read once and kept (see `file_cache`). Every write
/// goes through [`save`], so the list here is what the file holds.
static RECORDS: crate::file_cache::ListCache<DeviceRecord> = crate::file_cache::ListCache::new();

fn read_file() -> Vec<DeviceRecord> {
    let text = config::read_plugin_devices().unwrap_or_else(|_| "[]".to_owned());
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn load() -> Vec<DeviceRecord> {
    RECORDS.get(read_file)
}

fn save(list: &[DeviceRecord]) {
    if let Ok(text) = serde_json::to_string_pretty(list) {
        if let Err(e) = config::write_plugin_devices(&text) {
            log::warn!("plugin-devices.json could not be written: {e:#}");
        }
        RECORDS.set(list.to_vec());
    }
}

/// The record of device `id` (its key), if there is one.
pub fn record(id: &str) -> Option<DeviceRecord> {
    RECORDS.with(read_file, |list| list.iter().find(|r| r.id == id).cloned())
}

/// Whether device `id` is known and switched on, without copying its record: asked for every
/// command a hardware deck sends (each key press, each dial tick).
pub fn is_enabled(id: &str) -> bool {
    RECORDS.with(read_file, |list| list.iter().any(|r| r.id == id && r.enabled))
}

/// Change record `id` and save it when it changed. False when there is no such device.
fn edit(id: &str, f: impl FnOnce(&mut DeviceRecord)) -> bool {
    let mut list = load();
    let Some(r) = list.iter_mut().find(|r| r.id == id) else { return false };
    let before = r.clone();
    f(r);
    if *r != before {
        save(&list);
    }
    true
}

pub fn set_background_hash(id: &str, which: crate::device_backgrounds::Which, hash: Option<String>) {
    edit(id, |r| match which {
        crate::device_backgrounds::Which::Full => r.background = hash,
        crate::device_backgrounds::Which::Strip => r.strip_background = hash,
    });
}

pub fn set_deck_lock(id: &str, profile: Option<String>) {
    edit(id, |r| r.deck_lock = profile);
}

#[derive(Default)]
pub struct PluginDevices {
    /// Devices plugged in now: key → the plugin that owns it.
    live: Mutex<HashMap<String, String>>,
    /// Previews a plugin is drawing now: key → where its images go.
    previews: Mutex<HashMap<String, std::sync::mpsc::Sender<Value>>>,
}

/// How long an editor waits for a plugin to draw a preview.
const PREVIEW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Have `plugin` draw `view` (a deck view of its `layout`, with the images it names) exactly as it
/// would on the device. Sends it a `preview` device event under a one-off id; it answers with the
/// `preview_done` device command. Blocks until then.
pub fn preview(app: &AppHandle, plugin: &str, layout: &str, view: Value, assets: Vec<(String, Vec<u8>)>) -> Result<Value, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let device_id = format!("preview-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let id = key(plugin, &device_id);
    let (tx, rx) = std::sync::mpsc::channel();
    devices(app)?.previews.lock().unwrap().insert(id.clone(), tx);
    emit(app, plugin, device_id, "preview", serde_json::json!({ "layout": layout, "view": view }), assets);
    let answer = rx.recv_timeout(PREVIEW_TIMEOUT).map_err(|_| format!("{plugin} drew no preview"));
    devices(app)?.previews.lock().unwrap().remove(&id);
    answer
}

impl PluginDevices {
    pub fn live_ids(&self) -> Vec<String> {
        self.live.lock().unwrap().keys().cloned().collect()
    }
}

/// The plugin that owns device `id` while it is plugged in.
pub fn owner(app: &AppHandle, id: &str) -> Option<String> {
    app.try_state::<Arc<PluginDevices>>()?.live.lock().unwrap().get(id).cloned()
}

fn devices(app: &AppHandle) -> Result<tauri::State<'_, Arc<PluginDevices>>, String> {
    app.try_state::<Arc<PluginDevices>>().ok_or_else(|| "devices are not available".to_owned())
}

/// `device_attach`: a device is plugged in. Unknown devices get a record (off); a known one keeps
/// its settings. The layout must be one the plugin's manifest declares.
pub fn attach(app: &AppHandle, plugin: &str, params: Value) -> Result<Value, String> {
    let p: DeviceAttach = serde_json::from_value(params).map_err(|e| format!("device_attach: bad params ({e})"))?;
    if p.device_id.is_empty() || p.device_id.len() > 128 {
        return Err("device_attach: bad device_id".into());
    }
    let manifest = app.try_state::<Arc<PluginManager>>().and_then(|m| m.lookup(plugin)).map(|(m, _)| m).ok_or("device_attach: unknown plugin")?;
    if !manifest.layouts().iter().any(|l| l.id == p.layout) {
        return Err(format!("device_attach: the manifest declares no layout '{}'", p.layout));
    }
    let id = key(plugin, &p.device_id);
    let profile_type = nervedeck_core::profile_types::plugin_type_id(plugin, &p.layout);
    let mut list = load();
    match list.iter_mut().find(|r| r.id == id) {
        Some(r) => {
            r.profile_type = profile_type;
            r.label = p.label.or(p.model).unwrap_or_else(|| manifest.name.clone());
        }
        None => list.push(DeviceRecord {
            id: id.clone(),
            plugin: plugin.to_owned(),
            device_id: p.device_id,
            profile_type,
            label: p.label.or(p.model).unwrap_or_else(|| manifest.name.clone()),
            name: None,
            enabled: false,
            deck_profiles: None,
            deck_default: None,
            deck_lock: None,
            background: None,
            strip_background: None,
        }),
    }
    save(&list);
    devices(app)?.live.lock().unwrap().insert(id, plugin.to_owned());
    Ok(Value::Null)
}

/// `device_detach`: the device is gone. Its view keeps its place for when it is back.
pub fn detach(app: &AppHandle, plugin: &str, params: Value) -> Result<Value, String> {
    let device_id = params["device_id"].as_str().ok_or("device_detach: missing device_id")?;
    let id = key(plugin, device_id);
    devices(app)?.live.lock().unwrap().remove(&id);
    crate::deck_views::close(app, &id);
    Ok(Value::Null)
}

/// A plugin stopped: its devices are gone.
pub fn plugin_stopped(app: &AppHandle, plugin: &str) {
    let Ok(devs) = devices(app) else { return };
    let gone: Vec<String> = {
        let mut live = devs.live.lock().unwrap();
        let gone: Vec<String> = live.iter().filter(|(_, p)| p.as_str() == plugin).map(|(id, _)| id.clone()).collect();
        for id in &gone {
            live.remove(id);
        }
        gone
    };
    for id in gone {
        crate::deck_views::close(app, &id);
    }
}

/// `device_command`: what a device asks or did. The images its answer names arrive first as a
/// `device_event` named `assets`.
pub fn command(app: &AppHandle, plugin: &str, params: Value) -> Result<Value, String> {
    let c: DeviceCommand = serde_json::from_value(params).map_err(|e| format!("device_command: bad params ({e})"))?;
    let id = key(plugin, &c.device_id);
    if c.cmd == "preview_done" {
        // A preview's id is no device: only the plugin asked can answer (the key holds its id).
        if let Some(tx) = devices(app)?.previews.lock().unwrap().remove(&id) {
            let _ = tx.send(c.params);
        }
        return Ok(Value::Null);
    }
    if owner(app, &id).as_deref() != Some(plugin) {
        return Err("device_command: that device is not attached".into());
    }
    if !is_enabled(&id) {
        return Err("this device is switched off in NerveDeck's Devices".into());
    }
    let (value, assets) = match c.cmd.as_str() {
        "deck_view_open" => {
            crate::deck_views::set_atlas(app, &id, true);
            let cols = c.params["cols"].as_u64().unwrap_or(4) as usize;
            let rows = c.params["rows"].as_u64().unwrap_or(4) as usize;
            let opened = crate::deck_views::open_raw(app, &id, cols, rows)?;
            // The device's backgrounds follow (the plugin draws every tile on them).
            crate::device_backgrounds::push(app, &id);
            opened
        }
        "deck_view_intent" => tauri::async_runtime::block_on(crate::deck_views::intent_raw(app, &id, &c.params))?,
        other => return Err(format!("device_command: '{other}' is not allowed")),
    };
    if !assets.is_empty() {
        send_event(app, &id, "assets", Value::Null, assets);
    }
    Ok(value)
}

/// Send an event of device `id`'s deck to its plugin.
pub fn send_event(app: &AppHandle, id: &str, event: &str, payload: Value, assets: Vec<(String, Vec<u8>)>) {
    let Some(plugin) = owner(app, id) else { return };
    let device_id = id.strip_prefix(&format!("{plugin}:")).unwrap_or(id).to_owned();
    emit(app, &plugin, device_id, event, payload, assets);
}

fn emit(app: &AppHandle, plugin: &str, device_id: String, event: &str, payload: Value, assets: Vec<(String, Vec<u8>)>) {
    let b64 = base64::engine::general_purpose::STANDARD;
    let assets = assets
        .into_iter()
        .map(|(name, bytes)| DeviceAsset { id: name, mime: "image/png".into(), data: b64.encode(bytes) })
        .collect();
    let frame = DeviceEvent { device_id, event: event.to_owned(), payload, assets };
    if let Ok(v) = serde_json::to_value(&frame) {
        app.state::<Arc<PluginHost>>().send(plugin, crate::plugin_host::Cmd::Device(v));
    }
}

/// Devices → a plugin device's profiles: which it may use and its own default. False when unknown.
pub fn set_deck_scope(id: &str, profiles: Option<Vec<String>>, default: Option<String>) -> bool {
    edit(id, |r| {
        r.deck_profiles = profiles;
        r.deck_default = default;
    })
}

pub fn set_enabled(app: &AppHandle, id: &str, on: bool) -> bool {
    let found = edit(id, |r| r.enabled = on);
    if found && !on {
        crate::deck_views::close(app, id);
    }
    found
}

pub fn rename(id: &str, name: &str) -> bool {
    let name = name.trim();
    edit(id, |r| r.name = (!name.is_empty()).then(|| name.chars().take(60).collect()))
}

/// Forget a device (its settings): only one that is not plugged in.
pub fn forget(app: &AppHandle, id: &str) -> bool {
    if owner(app, id).is_some() {
        return false;
    }
    let mut list = load();
    let before = list.len();
    list.retain(|r| r.id != id);
    if list.len() == before {
        return false;
    }
    save(&list);
    crate::deck_views::forget(app, id);
    true
}

/// The Devices page's list: every known device, with whether it is plugged in now.
pub fn list_json(app: &AppHandle) -> Value {
    let live = app.try_state::<Arc<PluginDevices>>().map(|d| d.live_ids()).unwrap_or_default();
    let types = nervedeck_core::profile_types::all();
    let rows: Vec<Value> = load()
        .into_iter()
        .map(|r| {
            let ty = types.iter().find(|t| t.id == r.profile_type);
            let label = ty.map(|t| t.label.clone());
            json!({
                "id": r.id, "plugin": r.plugin, "label": r.label, "name": r.name, "enabled": r.enabled,
                "connected": live.contains(&r.id), "profile_type": r.profile_type, "profile_type_label": label,
                "deck_profiles": r.deck_profiles, "deck_default": r.deck_default,
                "deck_lock": r.deck_lock,
                "background": r.background, "strip_background": r.strip_background,
                "screen": ty.and_then(|t| t.screen), "strip": ty.and_then(|t| t.strip),
            })
        })
        .collect();
    json!({ "devices": rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, enabled: bool) -> DeviceRecord {
        DeviceRecord {
            id: id.to_owned(),
            plugin: "p".into(),
            device_id: id.to_owned(),
            profile_type: "p:layout".into(),
            label: String::new(),
            name: None,
            enabled,
            deck_profiles: None,
            deck_default: None,
            deck_lock: None,
            background: None,
            strip_background: None,
        }
    }

    /// Every command of a hardware deck asks whether the device is on; that never touches the file
    /// once the list is in memory (a write puts it there).
    #[test]
    fn asking_about_a_device_does_not_read_the_file() {
        RECORDS.set(vec![rec("p:on", true), rec("p:off", false)]);
        let before = RECORDS.reads();
        for _ in 0..500 {
            assert!(is_enabled("p:on"));
            assert!(!is_enabled("p:off"));
            assert!(!is_enabled("p:unknown"));
            assert_eq!(record("p:off").map(|r| r.enabled), Some(false));
        }
        assert_eq!(load().len(), 2);
        assert_eq!(RECORDS.reads(), before, "no read of plugin-devices.json");
        RECORDS.set(Vec::new());
    }
}
