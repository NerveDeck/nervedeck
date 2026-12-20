//! Whether the companions a running plugin needs are connected, for the plugin page, the plugins
//! sidebar and placed actions (`plugin-companions` event, `get_plugin_companions`).
//!
//! Nothing is polled: the state exists only while the plugin runs (it starts once one of its
//! actions is placed). Two sources:
//! - hub companions: the plugin accepts companions through the hub, so the hub's links say it;
//! - direct companions (the plugin listens or overlays itself): the plugin's `companion` frames.
//!
//! "Missing" waits for [`GRACE`] after the plugin started, so a companion that reconnects with
//! backoff (the browser extension waits up to 30 s) isn't reported missing in the meantime.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::plugin_host::bus_emit;
use crate::plugins::PluginManager;

/// How long after a plugin starts its companions get to connect before they count as missing.
pub const GRACE: Duration = Duration::from_secs(40);

pub const EVENT: &str = "plugin-companions";

#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Running, within the grace period, nothing heard yet.
    Waiting,
    Connected,
    Missing,
    /// A direct companion the plugin hasn't said anything about (an older plugin, or one that only
    /// finds out when an action runs).
    Unknown,
}

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Entry {
    pub id: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Default)]
struct PluginState {
    started: Option<Instant>,
    /// Direct reports: companion id → (connected, detail).
    reports: HashMap<String, (bool, Option<String>)>,
}

#[derive(Default)]
pub struct CompanionStates {
    plugins: Mutex<HashMap<String, PluginState>>,
}

impl CompanionStates {
    /// A plugin (re)started: forget what an earlier process said and start the grace period.
    pub fn started(&self, plugin: &str) {
        self.plugins.lock().unwrap().insert(plugin.to_string(), PluginState { started: Some(Instant::now()), ..Default::default() });
    }

    /// DORMANT until the companion extension of the contract lands (plan §5): nothing reports today, the tests do.
    /// A `companion` frame.
    #[allow(dead_code)]
    pub fn report(&self, plugin: &str, id: &str, connected: bool, detail: Option<String>) {
        let mut plugins = self.plugins.lock().unwrap();
        let st = plugins.entry(plugin.to_string()).or_default();
        st.reports.insert(id.to_string(), (connected, detail));
    }

    /// The state of `declared` companions of a running plugin. `hub_links`: the app names of the
    /// plugin's hub links, or `None` when the plugin doesn't take hub companions.
    fn entries(&self, plugin: &str, declared: &[String], hub_links: Option<&[String]>, now: Instant) -> Vec<Entry> {
        let plugins = self.plugins.lock().unwrap();
        let st = plugins.get(plugin);
        let in_grace = st.and_then(|s| s.started).is_some_and(|t| now.duration_since(t) < GRACE);
        declared
            .iter()
            .map(|id| {
                let report = st.and_then(|s| s.reports.get(id));
                let (status, detail) = match (report, hub_links) {
                    (Some((true, d)), _) => (Status::Connected, d.clone()),
                    (_, Some(apps)) if !apps.is_empty() => (Status::Connected, Some(apps.join(", "))),
                    // A direct companion the plugin never reported on: unknown, never "missing".
                    (None, None) => (Status::Unknown, None),
                    _ if in_grace => (Status::Waiting, None),
                    (Some((false, d)), _) => (Status::Missing, d.clone()),
                    (None, Some(_)) => (Status::Missing, None),
                };
                Entry { id: id.clone(), status, detail }
            })
            .collect()
    }
}

/// The companion ids a plugin needs: its manifest's, else the registry's list for it.
pub fn declared(app: &AppHandle, plugin: &str) -> Vec<String> {
    let mgr = app.state::<Arc<PluginManager>>();
    let Some((manifest, _)) = mgr.lookup(plugin) else { return vec![] };
    let own: Vec<String> = manifest.companions.iter().map(|c| c.id.clone()).collect();
    if !own.is_empty() {
        return own;
    }
    Vec::new()
}

/// `{ plugin id → [Entry] }` for every running plugin that needs a companion.
pub fn snapshot(app: &AppHandle) -> HashMap<String, Vec<Entry>> {
    let Some(states) = app.try_state::<Arc<CompanionStates>>() else { return HashMap::new() };
    let mgr = app.state::<Arc<PluginManager>>();
    let hub = app.try_state::<Arc<crate::companion_hub::Hub>>();
    let now = Instant::now();
    let mut out = HashMap::new();
    for id in mgr.ids() {
        if !mgr.is_running(&id) {
            continue;
        }
        let declared = declared(app, &id);
        if declared.is_empty() {
            continue;
        }
        // No Stream Deck plugin takes companions yet (`plugin_host::HubSide`).
        let takes_hub = false;
        let links: Option<Vec<String>> = takes_hub.then(|| hub.as_ref().map(|h| h.links_for(&id).into_iter().map(|l| l.app).collect()).unwrap_or_default());
        out.insert(id.clone(), states.entries(&id, &declared, links.as_deref(), now));
    }
    out
}

/// Tell the windows the companion state changed.
pub fn changed(app: &AppHandle) {
    bus_emit(app, EVENT, snapshot(app));
}

/// A plugin is ready: start its grace period, and say so again when it ends.
pub fn plugin_started(app: &AppHandle, plugin: &str) {
    if declared(app, plugin).is_empty() {
        return;
    }
    if let Some(states) = app.try_state::<Arc<CompanionStates>>() {
        states.started(plugin);
    }
    changed(app);
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(GRACE + Duration::from_millis(200));
        changed(&app);
    });
}

#[tauri::command]
pub fn get_plugin_companions(app: AppHandle) -> HashMap<String, Vec<Entry>> {
    snapshot(&app)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(e: &[Entry]) -> Vec<(Status, Option<String>)> {
        e.iter().map(|e| (e.status.clone(), e.detail.clone())).collect()
    }

    #[test]
    fn waits_through_the_grace_period_then_reports_missing() {
        let s = CompanionStates::default();
        s.started("browser-plugin");
        let ids = vec!["browser".to_string()];
        let t0 = Instant::now();
        // Older plugin that never reports: unknown, never "missing".
        assert_eq!(st(&s.entries("browser-plugin", &ids, None, t0 + GRACE * 2)), [(Status::Unknown, None)]);
        s.report("browser-plugin", "browser", false, None);
        assert_eq!(st(&s.entries("browser-plugin", &ids, None, t0)), [(Status::Waiting, None)]);
        assert_eq!(st(&s.entries("browser-plugin", &ids, None, t0 + GRACE * 2)), [(Status::Missing, None)]);
        s.report("browser-plugin", "browser", true, Some("Chrome".into()));
        assert_eq!(st(&s.entries("browser-plugin", &ids, None, t0)), [(Status::Connected, Some("Chrome".into()))]);
    }

    #[test]
    fn hub_links_decide_for_hub_companions() {
        let s = CompanionStates::default();
        s.started("vscode");
        let ids = vec!["vscode".to_string()];
        let t0 = Instant::now();
        assert_eq!(st(&s.entries("vscode", &ids, Some(&[]), t0)), [(Status::Waiting, None)]);
        assert_eq!(st(&s.entries("vscode", &ids, Some(&[]), t0 + GRACE * 2)), [(Status::Missing, None)]);
        let apps = ["VS Code".to_string()];
        assert_eq!(st(&s.entries("vscode", &ids, Some(&apps), t0)), [(Status::Connected, Some("VS Code".into()))]);
    }

    #[test]
    fn a_restart_forgets_old_reports() {
        let s = CompanionStates::default();
        s.report("p", "c", true, None);
        s.started("p");
        assert_eq!(st(&s.entries("p", &["c".into()], None, Instant::now())), [(Status::Unknown, None)]);
    }
}
