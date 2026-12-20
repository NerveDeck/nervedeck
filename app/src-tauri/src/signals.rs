//! The host's side of signals (`nervedeck-events`): the bus, the plugins that feed it, and the
//! readers that use it.
//!
//! - **Sources.** `core.*` come from `nervedeck_events::sources`. A plugin's come from its
//!   manifest (`signals`, declared here on every catalog reload) and its `signal` /
//!   `signal_clear` frames. A plugin's values are dropped when its process goes away.
//! - **Push only.** Nothing is read on demand: a source reports its value when it starts watching
//!   and on every change, and the bus keeps the last one.
//! - **Demand.** What some rule uses decides what runs: every signal an overlay or deck profile's
//!   rule mentions is watched. Plugins that own a used signal are started and kept from idling
//!   out; each gets a `signal_demand` frame with what to watch.
//! - **Readers.** A change reaches the devices' decks (`deck_views::on_signals`, each device
//!   re-picks within its own profiles and is told only when its pick moved). The overlay tests its
//!   rules against the bus's values as it opens (`engine::open_overlay`): an in-memory match, no I/O.

use crate::plugins::PluginManager;
use nervedeck_events::sources::{WINDOW_APP, WINDOW_TITLE};
use nervedeck_events::{Bus, Snapshot};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};

/// Create the bus with the OS sources, and make changes reach the deck and the UI.
pub fn init(app: &AppHandle) {
    let bus = Bus::new();
    nervedeck_events::sources::install(&bus);
    let handle = app.clone();
    bus.on_change(move |c| {
        // Every device's deck follows the signals its rules use.
        if handle.state::<Bus>().is_wanted(&c.signal) {
            crate::deck_views::on_signals(&handle);
        }
        let _ = handle.emit("signal-changed", json!({ "signal": c.signal, "value": c.value }));
    });
    app.manage(bus);
}

pub fn bus(app: &AppHandle) -> Bus {
    app.state::<Bus>().inner().clone()
}

/// Read the plugin catalog's `signals` into the bus: declare what is new, forget plugins that are
/// gone. Call after every catalog reload.
pub fn sync_declarations(app: &AppHandle) {
    let Some(bus) = app.try_state::<Bus>() else { return };
    let mgr = app.state::<Arc<PluginManager>>();
    let plugins = mgr.signal_plugins();
    let owners: HashSet<&str> = plugins.iter().map(|(id, _)| id.as_str()).collect();
    for d in bus.declarations() {
        if d.owner != nervedeck_events::CORE && !owners.contains(d.owner.as_str()) {
            bus.forget_owner(&d.owner);
        }
    }
    for (plugin, decls) in &plugins {
        // A plugin that dropped a signal in an update.
        let keep: HashSet<&str> = decls.iter().map(|d| d.id.as_str()).collect();
        for old in bus.declarations().into_iter().filter(|d| &d.owner == plugin && !keep.contains(d.decl.id.as_str())) {
            bus.clear(plugin, &old.decl.id);
        }
        for d in decls {
            if !d.platforms.is_empty() && !d.platforms.iter().any(|p| p == std::env::consts::OS) {
                continue;
            }
            if let Err(e) = bus.declare(plugin, d.clone()) {
                log::warn!("Plugin '{plugin}': {e}");
                continue;
            }
        }
    }
    let _ = app.emit("signals-changed", Value::Null);
    update(app);
}

/// The signals the overlay's and the decks' rules mention.
fn used(app: &AppHandle) -> HashSet<String> {
    let mut ids = {
        let index = app.state::<crate::OverlayStore>().index.lock().unwrap().clone();
        nervedeck_core::auto_open::signals_used(index["profiles"].as_array().into_iter().flatten())
    };
    let index = nervedeck_core::deck::deck_index(&app.state::<crate::ProfileStore>().snapshot());
    ids.extend(nervedeck_core::auto_open::signals_used(index["profiles"].as_array().into_iter().flatten()));
    ids
}

/// Recompute what is wanted and tell the sources and plugins. Call when profiles change or the
/// catalog changes.
pub fn update(app: &AppHandle) {
    let Some(bus) = app.try_state::<Bus>() else { return };
    let wanted = used(app);
    let declared: HashMap<String, String> = bus.declarations().into_iter().map(|d| (d.decl.id.clone(), d.owner)).collect();
    // Plugins that own anything used stay up, and each is told what to watch.
    let mut owners: HashMap<String, Vec<String>> = HashMap::new();
    for id in &wanted {
        if let Some(owner) = declared.get(id).filter(|o| *o != nervedeck_events::CORE) {
            owners.entry(owner.clone()).or_default().push(id.clone());
        }
    }
    let mgr = app.state::<Arc<PluginManager>>();
    mgr.set_signal_owners(owners.keys().cloned().collect());
    bus.set_wanted(wanted);
}

/// A plugin's process went away: what it reported no longer holds.
pub fn on_plugin_gone(app: &AppHandle, plugin: &str) {
    let Some(bus) = app.try_state::<Bus>() else { return };
    for d in bus.declarations().into_iter().filter(|d| d.owner == plugin) {
        bus.clear(plugin, &d.decl.id);
    }
}

/// The values the overlay tests its profiles against as it opens: what the bus holds, with the app
/// in front (`over`, read before the overlay took focus) as the window values. In memory, no I/O.
pub fn snapshot_for_overlay(app: &AppHandle, over: Option<&nervedeck_os::window::Window>) -> Snapshot {
    let mut snap = bus(app).snapshot();
    if let Some(w) = over {
        if !w.app_id.is_empty() {
            snap.insert(WINDOW_APP.into(), json!(w.app_id));
        }
        if let Some(t) = &w.title {
            snap.insert(WINDOW_TITLE.into(), json!(t));
        }
    }
    snap
}

// ── For the rule editors ────────────────────────────────────────────────────

/// Every signal a rule can use here: the declaration, who reports it and its value now.
#[tauri::command]
pub fn list_signals(app: AppHandle) -> Value {
    let bus = bus(&app);
    let values = bus.snapshot();
    let names: HashMap<String, String> = app
        .state::<Arc<PluginManager>>()
        .signal_plugins()
        .into_iter()
        .filter_map(|(id, _)| app.state::<Arc<PluginManager>>().lookup(&id).map(|(m, _)| (id, m.name)))
        .collect();
    let list: Vec<Value> = bus
        .declarations()
        .into_iter()
        .filter(|d| d.decl.platforms.is_empty() || d.decl.platforms.iter().any(|p| p == std::env::consts::OS))
        .map(|d| {
            let mut v = serde_json::to_value(&d.decl).unwrap_or(Value::Null);
            v["owner"] = json!(d.owner);
            v["owner_name"] = json!(names.get(&d.owner));
            v["value"] = values.get(&d.decl.id).cloned().unwrap_or(Value::Null);
            v["has_value"] = json!(values.contains_key(&d.decl.id));
            v
        })
        .collect();
    json!(list)
}

/// A signal's last reported value, for the editor's "current value" (null: none).
#[tauri::command]
pub fn read_signal(id: String, app: AppHandle) -> Value {
    bus(&app).get(&id).unwrap_or(Value::Null)
}
