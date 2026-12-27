//! The devices plugins bring (`nervedeck-protocol` feature `device`): hardware, and menus on the screen
//! that open on demand (`menu.rs`).
//!
//! A device plugin tells the host which devices are plugged in (`device_attach` / `device_detach`)
//! and relays what their users do (`device_command`); the host answers like it does a phone and
//! pushes the device's deck as `device_event` frames. A device is a deck client with a profile type
//! the plugin's manifest declared (`device.profile_types`); everything about what it shows is
//! `deck_views`. This module is the device's identity and the user's settings for it:
//!
//!   key     `<plugin id>:<device id>`: the id `deck_views` knows it by
//!   record  `plugin-devices.json`: hardware is **off until the user switches it on** (Devices); a menu,
//!           which nobody can plug in by accident, is on. Its profile settings (the profiles it may use,
//!           its default, its lock) are kept while it is unplugged
//!   live    which devices are plugged in now

use std::collections::HashMap;
use std::sync::Mutex;

use base64::Engine as _;
use nervedeck_core::config;
use nervedeck_core::profile_types::RADIAL_TYPE;
use nervedeck_protocol::device::on_demand as wire;
use nervedeck_protocol::device::{DeviceAsset, DeviceAttach, DeviceCommand, DeviceEvent};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use crate::host::Host;

use crate::deck_views::Start;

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
    /// Switched on in Devices.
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
    /// strip alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_background: Option<String>,
    /// On demand: the shortcut that opens it (`{ inputs, mode: toggle | hold, label }`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keybind: Option<Value>,
}

impl DeviceRecord {
    fn new(plugin: &str, device_id: &str, profile_type: String, label: String) -> Self {
        DeviceRecord {
            id: key(plugin, device_id),
            plugin: plugin.to_owned(),
            device_id: device_id.to_owned(),
            profile_type,
            label,
            name: None,
            enabled: false,
            deck_profiles: None,
            deck_default: None,
            deck_lock: None,
            background: None,
            strip_background: None,
            keybind: None,
        }
    }
}

pub fn key(plugin: &str, device_id: &str) -> String {
    format!("{plugin}:{device_id}")
}

/// The devices' records: `plugin-devices.json`, read once and kept (see `file_cache`). Every write
/// goes through [`change`], so the list here is what the file holds.
static RECORDS: crate::file_cache::ListCache<DeviceRecord> = crate::file_cache::ListCache::new();

fn read_file() -> Vec<DeviceRecord> {
    let text = config::read_plugin_devices().unwrap_or_else(|_| "[]".to_owned());
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn load() -> Vec<DeviceRecord> {
    RECORDS.get(read_file)
}

/// Change the list and save it. `f` gives None when there is nothing to save.
fn change<R>(f: impl FnOnce(&mut Vec<DeviceRecord>) -> Option<R>) -> Option<R> {
    let write = |list: &[DeviceRecord]| {
        if let Err(e) = serde_json::to_string_pretty(list).map_err(Into::into).and_then(|text| config::write_plugin_devices(&text)) {
            log::warn!("plugin-devices.json could not be written: {e:#}");
        }
    };
    RECORDS.change(read_file, write, f)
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
    let mut found = false;
    change(|list| {
        let r = list.iter_mut().find(|r| r.id == id)?;
        found = true;
        let before = r.clone();
        f(r);
        (*r != before).then_some(())
    });
    found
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

/// A device that is plugged in, or a menu that can be opened.
struct Live {
    /// The plugin that owns it.
    plugin: String,
    /// It opens on demand.
    on_demand: bool,
    /// On demand: the process its window belongs to, which is never the app the user is in.
    pid: Option<u32>,
}

#[derive(Default)]
pub struct PluginDevices {
    /// key → the device.
    live: Mutex<HashMap<String, Live>>,
    /// Previews a plugin is drawing now: key → where its images go.
    previews: Mutex<HashMap<String, std::sync::mpsc::Sender<Value>>>,
}

/// How long an editor waits for a plugin to draw a preview.
const PREVIEW_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Have `plugin` draw `view` (a deck view of its `layout`, with the images it names) exactly as it
/// would on the device. Sends it a `preview` device event under a one-off id; it answers with the
/// `preview_done` device command. Blocks until then.
pub fn preview(app: &Host, plugin: &str, layout: &str, view: Value, assets: Vec<(String, Vec<u8>)>) -> Result<Value, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let device_id = format!("preview-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let id = key(plugin, &device_id);
    let (tx, rx) = std::sync::mpsc::channel();
    app.devices.previews.lock().unwrap().insert(id.clone(), tx);
    emit(app, plugin, device_id, "preview", serde_json::json!({ "layout": layout, "view": view }), assets);
    let answer = rx.recv_timeout(PREVIEW_TIMEOUT).map_err(|_| format!("{plugin} drew no preview"));
    app.devices.previews.lock().unwrap().remove(&id);
    answer
}

impl PluginDevices {
    pub fn live_ids(&self) -> Vec<String> {
        self.live.lock().unwrap().keys().cloned().collect()
    }
}

/// The plugin that owns device `id` while it is plugged in.
pub fn owner(app: &Host, id: &str) -> Option<String> {
    app.devices.live.lock().unwrap().get(id).map(|l| l.plugin.clone())
}

/// Whether device `id` is there and opens on demand.
pub fn is_on_demand(app: &Host, id: &str) -> bool {
    app.devices.live.lock().unwrap().get(id).is_some_and(|l| l.on_demand)
}

/// The menus that can be opened now: there, and switched on. Always in the same order.
pub fn on_demand_ready(app: &Host) -> Vec<DeviceRecord> {
    let mut ready: Vec<_> = load().into_iter().filter(|r| r.enabled && is_on_demand(app, &r.id)).collect();
    ready.sort_by(|a, b| a.id.cmp(&b.id));
    ready
}

/// Device `id` is no longer there.
fn unplug(app: &Host, id: &str) {
    let devices = &app.devices;
    let gone = {
        let mut live = devices.live.lock().unwrap();
        let gone = live.remove(id);
        if let Some(pid) = gone.as_ref().and_then(|g| g.pid) {
            if !live.values().any(|l| l.pid == Some(pid)) {
                nervedeck_os::window::include_pid(pid);
            }
        }
        gone
    };
    if gone.is_some_and(|g| g.on_demand) {
        crate::menu::gone(app, id);
        crate::menu::update(app);
    }
    crate::deck_views::close(app, id);
    app.devices_changed();
}

/// `device_attach`: a device is plugged in. An unknown one gets a record; a known one keeps
/// its settings. The layout must be one the plugin's manifest names.
pub fn attach(app: &Host, plugin: &str, params: Value) -> Result<Value, String> {
    let p: DeviceAttach = serde_json::from_value(params).map_err(|e| format!("device_attach: bad params ({e})"))?;
    if p.device_id.is_empty() || p.device_id.len() > 128 {
        return Err("device_attach: bad device_id".into());
    }
    let manifest = app.plugins.lookup(plugin).map(|(m, _)| m).ok_or("device_attach: unknown plugin")?;
    let profile_type = manifest.profile_type_of(&p.layout).ok_or_else(|| format!("device_attach: the manifest names no layout '{}'", p.layout))?;
    let on_demand = manifest.is_on_demand();
    let id = key(plugin, &p.device_id);
    let label = p.label.or(p.model).unwrap_or_else(|| manifest.name.clone());
    let is_new = change(|list| {
        let has_shortcut = list.iter().any(|r| r.keybind.is_some());
        match list.iter_mut().find(|r| r.id == id) {
            Some(r) => {
                r.profile_type = profile_type.clone();
                r.label = label;
                Some(false)
            }
            None => {
                let mut new = DeviceRecord::new(plugin, &p.device_id, profile_type.clone(), label);
                new.enabled = on_demand;
                new.keybind = (on_demand && !has_shortcut).then(first_shortcut);
                list.push(new);
                Some(true)
            }
        }
    }) == Some(true);
    let pid = if on_demand { app.plugin_host.pid(plugin) } else { None };
    if let Some(pid) = pid {
        nervedeck_os::window::exclude_pid(pid);
    }
    app.devices.live.lock().unwrap().insert(id, Live { plugin: plugin.to_owned(), on_demand, pid });
    if on_demand {
        if is_new && profile_type == RADIAL_TYPE {
            add_sample_ring(app);
        }
        crate::menu::update(app);
    }
    app.devices_changed();
    Ok(Value::Null)
}

/// Ctrl+Alt+Space, which a first menu opens with.
fn first_shortcut() -> Value {
    json!({ "inputs": ["k:17", "k:18", "k:32"], "mode": "toggle", "label": "Ctrl + Alt + Space" })
}

/// The first menu has something to show: a ring of everyday actions, unless there is a ring already.
fn add_sample_ring(app: &Host) {
    let doc = app.profiles.snapshot();
    if doc["deck_profiles"].as_array().into_iter().flatten().any(|p| nervedeck_core::deck::profile_type(p) == RADIAL_TYPE) {
        return;
    }
    if let Err(e) = crate::cmd_config::edit_deck_doc(app, |doc| nervedeck_core::deck::put_profile(doc, nervedeck_core::deck::sample_ring())) {
        log::warn!("The first ring was not added: {e}");
    }
}

/// The plugin that shows the old overlay's profiles, and what it calls its device.
const RADIAL_PLUGIN: &str = "oa-com-nervedeck-radial";
const RADIAL_DEVICE: &str = "radial";

/// The old overlay's profiles moved (`nervedeck_core::overlay_move`): keep its shortcut and its default
/// profile for the menu that shows them now, which may not be installed yet.
pub fn keep_moved(moved: &nervedeck_core::overlay_move::Moved) -> anyhow::Result<()> {
    let _alone = RECORDS.changing();
    // Read strictly: a damaged file must stop the move, not be written over.
    let text = config::read_plugin_devices()?;
    let list = with_moved(serde_json::from_str(&text)?, moved);
    config::write_plugin_devices(&serde_json::to_string_pretty(&list)?)?;
    RECORDS.set(list);
    Ok(())
}

fn with_moved(mut list: Vec<DeviceRecord>, moved: &nervedeck_core::overlay_move::Moved) -> Vec<DeviceRecord> {
    if moved.profiles.is_empty() {
        return list; // the menu starts as a new one
    }
    let id = key(RADIAL_PLUGIN, RADIAL_DEVICE);
    if !list.iter().any(|r| r.id == id) {
        let mut new = DeviceRecord::new(RADIAL_PLUGIN, RADIAL_DEVICE, RADIAL_TYPE.to_owned(), "Radial Menu".to_owned());
        new.enabled = true;
        list.push(new);
    }
    if let Some(r) = list.iter_mut().find(|r| r.id == id) {
        r.keybind = r.keybind.take().or_else(|| moved.keybind.clone());
        r.deck_default = r.deck_default.take().or_else(|| moved.default_profile.clone());
    }
    list
}

/// `device_detach`: the device is gone. Its view keeps its place for when it is back.
pub fn detach(app: &Host, plugin: &str, params: Value) -> Result<Value, String> {
    let device_id = params["device_id"].as_str().ok_or("device_detach: missing device_id")?;
    unplug(app, &key(plugin, device_id));
    Ok(Value::Null)
}

/// A plugin stopped: its devices are gone.
pub fn plugin_stopped(app: &Host, plugin: &str) {
    let devs = &app.devices;
    let gone: Vec<String> = devs.live.lock().unwrap().iter().filter(|(_, l)| l.plugin == plugin).map(|(id, _)| id.clone()).collect();
    for id in gone {
        unplug(app, &id);
    }
}

/// `device_command`: what a device asks or did. The images its answer names arrive first as a
/// `device_event` named `assets`.
pub fn command(app: &Host, plugin: &str, params: Value) -> Result<Value, String> {
    let c: DeviceCommand = serde_json::from_value(params).map_err(|e| format!("device_command: bad params ({e})"))?;
    let id = key(plugin, &c.device_id);
    if c.cmd == "preview_done" {
        // A preview's id is no device: only the plugin asked can answer (the key holds its id).
        if let Some(tx) = app.devices.previews.lock().unwrap().remove(&id) {
            let _ = tx.send(c.params);
        }
        return Ok(Value::Null);
    }
    if owner(app, &id).as_deref() != Some(plugin) {
        return Err("device_command: that device is not attached".into());
    }
    let on_demand = is_on_demand(app, &id);
    if on_demand && c.cmd == "deck_view_close" {
        // Also from a menu that was just switched off.
        let closed: wire::Close = serde_json::from_value(c.params).map_err(|e| format!("deck_view_close: bad params ({e})"))?;
        crate::menu::view_closed(app, &id, closed.session);
        return Ok(Value::Null);
    }
    if !is_enabled(&id) {
        return Err("this device is switched off in NerveDeck's Devices".into());
    }
    let (value, assets) = match c.cmd.as_str() {
        "deck_view_open" if on_demand => open_menu(app, &id, &c.params)?,
        "deck_view_intent" if on_demand && !crate::menu::is_open(app, &id) => return Err("this menu is not open".into()),
        "deck_view_open" => {
            crate::deck_views::set_atlas(app, &id, true);
            let (cols, rows) = grid(&c.params);
            let opened = crate::deck_views::open_raw(app, &id, cols, rows, Start::Resume)?;
            // The device's backgrounds follow (the plugin draws every tile on them).
            crate::device_backgrounds::push(app, &id);
            opened
        }
        "deck_view_intent" => crate::runtime::block_on(crate::deck_views::intent_raw(app, &id, &c.params))?,
        other => return Err(format!("device_command: '{other}' is not allowed")),
    };
    if !assets.is_empty() {
        send_event(app, &id, "assets", Value::Null, assets);
    }
    Ok(value)
}

fn grid(params: &Value) -> (usize, usize) {
    let dim = |k: &str| params[k].as_u64().unwrap_or(4) as usize;
    (dim("cols"), dim("rows"))
}

/// A menu's `deck_view_open`: its view, for as long as the opening it answers lasts.
fn open_menu(app: &Host, id: &str, params: &Value) -> Result<(Value, Vec<(String, Vec<u8>)>), String> {
    let asked: wire::Open = serde_json::from_value(params.clone()).map_err(|e| format!("deck_view_open: bad params ({e})"))?;
    let opening = crate::menu::view_open(app, id, asked.session)?;
    let start = if opening.first {
        Start::Fresh { profile: opening.profile, over: opening.over.app, pointer: asked.pointer }
    } else {
        Start::Stay
    };
    crate::deck_views::set_atlas(app, id, true);
    let (cols, rows) = grid(params);
    let made = crate::deck_views::open_raw(app, id, cols, rows, start)
        .and_then(|view| crate::menu::view_made(app, id, asked.session, view.0["profile"].as_str().unwrap_or_default()).map(|()| view));
    if made.is_err() {
        // Over already, or there is nothing to show.
        crate::menu::view_closed(app, id, asked.session);
        crate::deck_views::close(app, id);
    }
    made
}

/// Send an event of device `id`'s deck to its plugin.
pub fn send_event(app: &Host, id: &str, event: &str, payload: Value, assets: Vec<(String, Vec<u8>)>) {
    let Some(plugin) = owner(app, id) else { return };
    let device_id = id.strip_prefix(&format!("{plugin}:")).unwrap_or(id).to_owned();
    emit(app, &plugin, device_id, event, payload, assets);
}

fn emit(app: &Host, plugin: &str, device_id: String, event: &str, payload: Value, assets: Vec<(String, Vec<u8>)>) {
    let b64 = base64::engine::general_purpose::STANDARD;
    let assets = assets
        .into_iter()
        .map(|(name, bytes)| DeviceAsset { id: name, mime: "image/png".into(), data: b64.encode(bytes) })
        .collect();
    let frame = DeviceEvent { device_id, event: event.to_owned(), payload, assets };
    if let Ok(v) = serde_json::to_value(&frame) {
        app.plugin_host.send(plugin, crate::plugin_host::Cmd::Device(v));
    }
}

/// Devices → a plugin device's profiles: which it may use and its own default. False when unknown.
pub fn set_deck_scope(id: &str, profiles: Option<Vec<String>>, default: Option<String>) -> bool {
    edit(id, |r| {
        r.deck_profiles = profiles;
        r.deck_default = default;
    })
}

pub fn set_enabled(app: &Host, id: &str, on: bool) -> bool {
    let found = edit(id, |r| r.enabled = on);
    if found && !on {
        crate::menu::switched_off(app, id);
        crate::deck_views::close(app, id);
    }
    crate::menu::update(app);
    found
}

pub fn set_keybind(id: &str, keybind: Option<Value>) -> bool {
    edit(id, |r| r.keybind = keybind.filter(|keybind| nervedeck_core::deck::shortcut(keybind).is_some()))
}

pub fn rename(id: &str, name: &str) -> bool {
    let name = name.trim();
    edit(id, |r| r.name = (!name.is_empty()).then(|| name.chars().take(60).collect()))
}

/// Forget a device (its settings): only one that is not plugged in.
pub fn forget(app: &Host, id: &str) -> bool {
    if owner(app, id).is_some() {
        return false;
    }
    let forgotten = change(|list| {
        let before = list.len();
        list.retain(|r| r.id != id);
        (list.len() != before).then_some(())
    });
    if forgotten.is_some() {
        crate::deck_views::forget(app, id);
    }
    forgotten.is_some()
}

/// The Devices page's list: every known device, with whether it is plugged in now.
pub fn list_json(app: &Host) -> Value {
    let live = app.devices.live_ids();
    let types = nervedeck_core::profile_types::all();
    let rows: Vec<Value> = load()
        .iter()
        .map(|r| {
            let manifest = app.plugins.lookup(&r.plugin).map(|(manifest, _)| manifest);
            row(r, live.contains(&r.id), manifest.as_ref(), types.iter().find(|t| t.id == r.profile_type))
        })
        .collect();
    json!({ "devices": rows })
}

/// As [`nervedeck_api::PluginDevice`].
fn row(r: &DeviceRecord, connected: bool, manifest: Option<&nervedeck_core::plugin::Manifest>, layout: Option<&nervedeck_core::profile_types::ProfileType>) -> Value {
    json!({
        "id": r.id, "plugin": r.plugin, "plugin_name": manifest.map_or(&r.plugin, |manifest| &manifest.name),
        "label": r.label, "name": r.name, "enabled": r.enabled,
        "connected": connected, "profile_type": r.profile_type, "profile_type_label": layout.map(|t| &t.label),
        "deck_profiles": r.deck_profiles, "deck_default": r.deck_default,
        "deck_lock": r.deck_lock, "keybind": r.keybind,
        // A menu is one also while its plugin doesn't run, or isn't installed yet.
        "on_demand": manifest.map_or(r.keybind.is_some(), |manifest| manifest.is_on_demand()),
        "background": r.background, "strip_background": r.strip_background,
        "screen": layout.and_then(|t| t.screen), "strip": layout.and_then(|t| t.strip),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, enabled: bool) -> DeviceRecord {
        DeviceRecord { id: id.to_owned(), enabled, ..DeviceRecord::new("p", id, "p:layout".into(), String::new()) }
    }

    #[test]
    fn the_window_can_read_every_device() {
        let manifest = |device: Value| serde_json::from_value(json!({ "id": "p", "name": "Studio", "device": device })).unwrap();
        let hardware = manifest(json!({ "profile_types": [{ "id": "one", "label": "One", "matrix": [["key"]], "screen": { "w": 800, "h": 480 } }] }));
        let menu = manifest(json!({ "host_layouts": ["radial"], "on_demand": true }));
        let layout: nervedeck_core::profile_types::ProfileType = serde_json::from_value(json!({ "id": "p:one", "label": "One", "kinds": [], "matrix": [["key"]], "screen": { "w": 800, "h": 480 } })).unwrap();
        let read = |r: &DeviceRecord, manifest, layout| serde_json::from_value::<nervedeck_api::PluginDevice>(row(r, true, manifest, layout)).unwrap();
        let plain = read(&rec("a", true), Some(&hardware), Some(&layout));
        assert_eq!((plain.plugin_name.as_str(), plain.on_demand, plain.screen.map(|s| (s.width, s.height)), plain.strip.is_some()), ("Studio", false, Some((800, 480)), false));
        assert!(read(&rec("a", true), Some(&menu), None).on_demand);
        let mut moved = rec("a", true);
        assert_eq!((read(&moved, None, None).on_demand, read(&moved, None, None).plugin_name.as_str()), (false, "p"));
        moved.keybind = Some(first_shortcut());
        assert!(read(&moved, None, None).on_demand, "one whose plugin isn't here");
    }

    /// The menu may be installed long after its profiles moved, and the move may run twice.
    #[test]
    fn the_old_overlays_shortcut_and_default_wait_for_the_menu() {
        let moved = nervedeck_core::overlay_move::Moved {
            profiles: vec!["Main".into()],
            default_profile: Some("main".into()),
            keybind: Some(json!({ "inputs": ["k:113"] })),
            left_out: Vec::new(),
        };
        let list = with_moved(vec![rec("p:deck", false)], &moved);
        assert_eq!(list.len(), 2);
        let menu = &list[1];
        assert_eq!((menu.id.as_str(), menu.profile_type.as_str(), menu.enabled), ("oa-com-nervedeck-radial:radial", RADIAL_TYPE, true));
        assert_eq!((menu.deck_default.as_deref(), menu.keybind.as_ref().unwrap()["inputs"][0].as_str()), (Some("main"), Some("k:113")));
        // Again, after the user chose another shortcut.
        let mut changed = list.clone();
        changed[1].keybind = Some(json!({ "inputs": ["k:114"] }));
        assert_eq!(with_moved(changed.clone(), &moved), changed);
        assert!(with_moved(Vec::new(), &Default::default()).is_empty(), "nothing moved: the menu starts as a new one");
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
