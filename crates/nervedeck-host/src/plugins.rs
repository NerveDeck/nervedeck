//! Plugin process manager (Tauri-side).
//!
//! Owns the loaded plugin catalog and the plugin child processes. Each plugin
//! is a native executable spawned with piped stdio (see `plugin_host`), inside
//! a Windows Job Object so it dies with NerveDeck even on a crash.
//!
//! Lifecycle: a plugin starts when it has ≥1 placed instance or something
//! needs it (an invoke, a config-time query) and stops after 60 s idle with no
//! instances. A supervisor restarts an unexpectedly exited plugin with backoff
//! (1 s → 2 s → 5 s → 30 s); after 5 failures in 2 minutes it is marked
//! `crashed` and left alone until the user restarts it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use nervedeck_api::Event;
use nervedeck_core::plugin::{self, Manifest, PluginCatalog, MIN_PROTOCOL, PROTOCOL};
use log::{info, warn};
use crate::host::Host;

use crate::plugin_host::{self, PluginHost};

/// Restart delays after the 1st, 2nd, 3rd and later unexpected exits.
const BACKOFF: [Duration; 4] = [
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(30),
];
/// This many unexpected exits within `CRASH_WINDOW` → `crashed`.
const MAX_FAILURES: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(120);
/// Stop a plugin with no placed instances after this long without use.
const IDLE_STOP: Duration = Duration::from_secs(60);
/// How long a plugin gets to exit after `shutdown` before it is killed.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

struct Running {
    child: Child,
    gen: u64,
}

/// Tauri-managed plugin state: the catalog + running plugin processes.
#[derive(Default)]
pub struct PluginManager {
    app: OnceLock<Host>,
    /// Loaded catalog (manifest + actions per plugin), refreshed on change.
    catalog: Mutex<Vec<PluginCatalog>>,
    /// plugin id → running process.
    running: Mutex<HashMap<String, Running>>,
    next_gen: AtomicU64,
    /// plugin id → times of recent unexpected exits.
    failures: Mutex<HashMap<String, Vec<Instant>>>,
    crashed: Mutex<HashSet<String>>,
    /// What the window was told last about which run.
    told: Mutex<HashMap<String, String>>,
    /// plugin id → last time something needed it (for idle stop).
    last_used: Mutex<HashMap<String, Instant>>,
    /// Plugins that report a signal some profile rule uses: they stay up (`signals::update`).
    signal_owners: Mutex<HashSet<String>>,
    /// The unpacked plugins in the registry, `(id, folder)`, refreshed by `reload`. Empty
    /// (the usual case) means `check_unpacked` has nothing to look at.
    unpacked: Mutex<Vec<(String, String)>>,
    /// Unpacked plugin id → mtimes of its exe, manifest.json and actions.json.
    unpacked_stamps: Mutex<HashMap<String, Vec<Option<std::time::SystemTime>>>>,
    /// plugin id → running setup child process (one per plugin, short-lived).
    /// Shared so both the reaper thread and cancel_setup can reach the child.
    #[cfg(windows)]
    job: OnceLock<Option<job::Job>>,
}

impl PluginManager {
    /// Give the manager the app handle. Call once in `setup` before any spawn.
    pub fn init(&self, app: Host) {
        let _ = self.app.set(app);
        #[cfg(windows)]
        let _ = self.job.set(job::Job::new());
    }

    fn app(&self) -> &Host {
        self.app.get().expect("PluginManager::init not called")
    }

    /// Load the catalog from the registry into memory. Call after seeding
    /// bundled icons and after any install/remove.
    pub fn reload(&self) {
        match plugin::load_catalog() {
            Ok(cat) => {
                // The profile types plugins provide follow the catalog: a removed plugin's go too.
                let types_before = serde_json::to_string(&nervedeck_core::profile_types::all()).unwrap_or_default();
                let known = self.catalog.lock().unwrap().iter().map(|c| c.manifest.id.clone()).collect::<Vec<_>>();
                for id in known.iter().filter(|id| !cat.iter().any(|c| &c.manifest.id == *id)) {
                    nervedeck_core::profile_types::set_plugin_types(id, &[]);
                }
                for c in &cat {
                    nervedeck_core::profile_types::set_plugin_types(&c.manifest.id, c.manifest.layouts());
                }
                *self.catalog.lock().unwrap() = cat;
                // A layout that changed changes how the profiles of its type are processed.
                if self.app.get().is_some() && serde_json::to_string(&nervedeck_core::profile_types::all()).unwrap_or_default() != types_before {
                    crate::deck_views::on_profiles(self.app(), crate::deck_views::DeckChange::Types);
                }
            }
            Err(e) => warn!("failed to load plugin catalog: {e}"),
        }
        if let Ok(registry) = plugin::load_registry() {
            *self.unpacked.lock().unwrap() =
                registry.into_iter().filter(|e| e.unpacked).map(|e| (e.id, e.dir)).collect();
        }
        plugin_host::wake_reaper();
        if self.app.get().is_some() {
            crate::signals::sync_declarations(self.app());
            let devices: Vec<String> =
                self.catalog.lock().unwrap().iter().filter(|c| c.manifest.brings_devices()).map(|c| c.manifest.id.clone()).collect();
            for id in devices {
                if let Err(e) = self.ensure_running(&id) {
                    warn!("device plugin '{id}' not started: {e}");
                }
            }
        }
    }

    /// `(plugin id, its signals)` for the plugins that declare any and run on this OS.
    pub fn signal_plugins(&self) -> Vec<(String, Vec<nervedeck_protocol::signals::SignalDecl>)> {
        self.catalog
            .lock()
            .unwrap()
            .iter()
            .filter(|c| !c.manifest.signals.is_empty() && c.manifest.supports_this_os())
            .map(|c| (c.manifest.id.clone(), c.manifest.signals.clone()))
            .collect()
    }

    /// The plugins that must not idle out because a rule uses one of their signals.
    pub fn set_signal_owners(&self, owners: HashSet<String>) {
        *self.signal_owners.lock().unwrap() = owners;
    }

    /// Whether `check_unpacked` has anything to do: the developer option is on (Settings →
    /// General) and an unpacked plugin is registered. Otherwise nothing is scanned.
    pub fn watching_unpacked(&self) -> bool {
        nervedeck_core::config::settings_json()["developer_mode"].as_bool() == Some(true)
            && !self.unpacked.lock().unwrap().is_empty()
    }

    /// When the first running plugin without placed instances becomes idle enough to stop.
    pub fn next_idle_due(&self, host: &PluginHost) -> Option<Instant> {
        let running = self.running.lock().unwrap();
        let last_used = self.last_used.lock().unwrap();
        running
            .keys()
            .filter(|id| host.instances_for(id).is_empty() && !self.signal_owners.lock().unwrap().contains(*id) && !self.is_device_plugin(id))
            .map(|id| last_used.get(id).copied().unwrap_or_else(Instant::now) + IDLE_STOP)
            .min()
    }

    /// A plugin that brings devices here: it must be running to see one plug in, or to open its menu at
    /// once, so it starts with NerveDeck and never idles out.
    fn is_device_plugin(&self, id: &str) -> bool {
        self.catalog.lock().unwrap().iter().any(|c| c.manifest.id == id && c.manifest.brings_devices())
    }

    /// The catalog for the UI (`{ plugins: [...] }`).
    ///
    /// Self-healing: if the in-memory catalog is empty we load it on demand, so
    /// a webview that asks before `setup()` finished still gets a full palette.
    pub fn catalog_value(&self) -> serde_json::Value {
        if self.catalog.lock().unwrap().is_empty() {
            self.reload();
        }
        let mut catalog = serde_json::json!({ "plugins": &*self.catalog.lock().unwrap() });
        for (id, _) in self.unpacked.lock().unwrap().iter() {
            if let Some(plugin) = catalog["plugins"].as_array_mut().into_iter().flatten().find(|plugin| plugin["manifest"]["id"] == **id) {
                plugin["unpacked"] = true.into();
            }
        }
        catalog
    }

    /// Find a plugin's manifest + folder by id (from the in-memory catalog).
    /// `manifest.setup_required` is the effective (persisted) setup state.
    pub fn lookup(&self, id: &str) -> Option<(Manifest, String)> {
        let guard = self.catalog.lock().unwrap();
        guard
            .iter()
            .find(|c| c.manifest.id == id)
            .map(|c| (c.manifest.clone(), c.dir.clone()))
    }

    /// All plugin ids in the catalog.
    pub fn ids(&self) -> Vec<String> {
        self.catalog
            .lock()
            .unwrap()
            .iter()
            .map(|c| c.manifest.id.clone())
            .collect()
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.lock().unwrap().contains_key(id)
    }

    /// Ensure a plugin's process is alive; spawn it if not. Also marks the
    /// plugin as recently used (see idle stop).
    pub fn ensure_running(&self, id: &str) -> Result<(), String> {
        let (manifest, dir) = self
            .lookup(id)
            .ok_or_else(|| format!("plugin '{id}' not found"))?;
        if !manifest.protocol_supported() {
            return Err(match manifest.protocol {
                Some(p) if p > PROTOCOL => format!(
                    "plugin '{id}' needs a newer NerveDeck — update NerveDeck (it is built for protocol {p}, this app speaks {PROTOCOL})"
                ),
                _ => format!(
                    "plugin '{id}' is outdated — update this plugin (needs protocol {MIN_PROTOCOL} to {PROTOCOL})"
                ),
            });
        }
        if manifest.setup_required {
            return Err(format!("plugin '{id}' requires setup"));
        }
        if self.crashed.lock().unwrap().contains(id) {
            return Err(format!("plugin '{id}' crashed — restart it from the Plugins view"));
        }
        self.last_used
            .lock()
            .unwrap()
            .insert(id.to_string(), Instant::now());

        let mut running = self.running.lock().unwrap();
        if running.contains_key(id) {
            return Ok(());
        }
        if !manifest.supports_this_os() {
            return Err(format!("plugin '{id}' is not available on {}", std::env::consts::OS));
        }
        let data_dir = nervedeck_core::config::plugin_data_dir(id).map_err(|e| e.to_string())?;
        if manifest.runtime.is_sd_plugin() {
            let gen = self.next_gen.fetch_add(1, Ordering::Relaxed);
            let child = crate::plugin_runtime::spawn(self.app(), id, &manifest, &dir, &data_dir, gen)?;
            #[cfg(windows)]
            if let Some(Some(job)) = self.job.get() {
                if !job.assign(&child) {
                    warn!("Plugin '{id}' could not be added to the job object");
                }
            }
            info!("Plugin '{id}' started");
            running.insert(id.to_string(), Running { child, gen });
            drop(running);
            self.tell();
            plugin_host::wake_reaper();
            return Ok(());
        }
        Err(format!("plugin '{id}' is not a Stream Deck plugin: only Stream Deck contract plugins run here"))
    }

    /// Called by the host when process `gen` of `id` closed its stdout. If it
    /// wasn't stopped on purpose, restart it with backoff or mark it crashed.
    pub fn on_exit(&self, id: &str, gen: u64) {
        let mut running = self.running.lock().unwrap();
        if running.get(id).map(|r| r.gen) != Some(gen) {
            return; // stopped on purpose, or already replaced
        }
        let mut proc = running.remove(id).expect("checked above");
        drop(running);
        // stdout closed = connection lost; make sure the process is really gone.
        let _ = proc.child.kill();
        let status = proc.child.wait();
        warn!("Plugin '{id}' exited unexpectedly ({status:?})");
        self.tell();
        crate::companion_state::changed(self.app());
        crate::plugin_devices::plugin_stopped(self.app(), id);

        let delay = {
            let mut failures = self.failures.lock().unwrap();
            next_restart(failures.entry(id.to_string()).or_default(), Instant::now())
        };
        let app = self.app().clone();
        match delay {
            Some(delay) => {
                let id = id.to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(delay);
                    let mgr = &app.plugins;
                    if !mgr.is_running(&id) && mgr.lookup(&id).is_some() {
                        if let Err(e) = mgr.ensure_running(&id) {
                            warn!("Restart of plugin '{id}' failed: {e}");
                        }
                    }
                });
            }
            None => {
                self.crashed.lock().unwrap().insert(id.to_string());
                self.tell();
                log::error!("Plugin '{id}' crashed {MAX_FAILURES} times in 2 minutes; giving up");
                plugin_host::report_error_on_all(&app, id, "plugin crashed");
                let name = self.lookup(id).map(|(m, _)| m.name).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string());
                plugin_host::notify(&app, "error", id, format!("{name} stopped working and was turned off. Start it again from Plugins."), Some("restart"));
                app.to_window(Event::PluginCatalogChanged);
            }
        }
    }

    /// The loader wrote that process `gen` of `id` needs a library this system does not have. Starting it
    /// again can't help, so say what is missing. The message can also be about a program the plugin
    /// started: then the plugin itself is still running and is left alone.
    pub fn on_missing_library(&self, id: &str, gen: u64, library: &str) {
        // The loader ends the process right after its message, with 127.
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            {
                let mut running = self.running.lock().unwrap();
                let Some(proc) = running.get_mut(id).filter(|r| r.gen == gen) else { return };
                match proc.child.try_wait() {
                    Ok(Some(status)) if status.code() == Some(127) => {
                        running.remove(id);
                        break;
                    }
                    Ok(None) if Instant::now() < deadline => {}
                    _ => return,
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.crashed.lock().unwrap().insert(id.to_string());
        self.tell();
        log::error!("Plugin '{id}' can't start: {library} is not installed");
        let app = self.app();
        let name = self.lookup(id).map(|(m, _)| m.name).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string());
        let message = format!("{name} can't start: it needs {library}, which is not installed. Install it, then start the plugin again.");
        plugin_host::report_error_on_all(app, id, &message);
        plugin_host::notify(app, "error", id, message, Some("restart"));
        app.to_window(Event::PluginCatalogChanged);
    }

    /// The plugin that owns a catalog action id (first match).
    pub fn plugin_for_action(&self, action_id: &str) -> Option<String> {
        let guard = self.catalog.lock().unwrap();
        guard
            .iter()
            .find(|cat| {
                cat.actions["actions"]
                    .as_array()
                    .is_some_and(|arr| arr.iter().any(|a| a["id"].as_str() == Some(action_id)))
            })
            .map(|cat| cat.manifest.id.clone())
    }

    /// Stop a plugin on purpose: `shutdown`, up to 2 s to exit, then kill.
    /// The supervisor does not restart it.
    pub fn kill_and_remove(&self, id: &str) {
        let Some(mut proc) = self.running.lock().unwrap().remove(id) else {
            return;
        };
        self.app().plugin_host.send(id, plugin_host::Cmd::Shutdown);
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while Instant::now() < deadline && matches!(proc.child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = proc.child.kill();
        let _ = proc.child.wait();
        info!("Plugin '{id}' stopped");
        self.tell();
        crate::companion_state::changed(self.app());
        crate::plugin_devices::plugin_stopped(self.app(), id);
    }

    /// The app starts again as the same process, so no child may be left: ask all of them, give them the
    /// time one gets, then end them.
    #[cfg(target_os = "linux")]
    pub fn stop_all(&self) {
        let mut all = std::mem::take(&mut *self.running.lock().unwrap());
        for id in all.keys() {
            self.app().plugin_host.send(id, plugin_host::Cmd::Shutdown);
        }
        let deadline = Instant::now() + SHUTDOWN_GRACE;
        while Instant::now() < deadline && all.values_mut().any(|p| matches!(p.child.try_wait(), Ok(None))) {
            std::thread::sleep(Duration::from_millis(20));
        }
        for proc in all.values_mut() {
            let _ = proc.child.kill();
            let _ = proc.child.wait();
        }
    }

    /// Stop a plugin without restarting it.
    pub fn stop_plugin(&self, id: &str) {
        self.kill_and_remove(id);
    }

    /// User-initiated restart: also clears the crashed state.
    pub fn restart_plugin(&self, id: &str) -> Result<(), String> {
        self.kill_and_remove(id);
        self.crashed.lock().unwrap().remove(id);
        self.failures.lock().unwrap().remove(id);
        self.ensure_running(id)
    }

    /// Stop plugins that have no placed instances and weren't used for `IDLE_STOP`.
    pub fn stop_idle(&self, host: &PluginHost) {
        let idle: Vec<String> = {
            let running = self.running.lock().unwrap();
            let last_used = self.last_used.lock().unwrap();
            running
                .keys()
                .filter(|id| host.instances_for(id).is_empty() && !self.signal_owners.lock().unwrap().contains(*id) && !self.is_device_plugin(id))
                .filter(|id| last_used.get(*id).is_none_or(|t| t.elapsed() >= IDLE_STOP))
                .cloned()
                .collect()
        };
        for id in idle {
            info!("Plugin '{id}' idle with no instances; stopping");
            self.kill_and_remove(&id);
        }
    }

    /// Dev workflow: when an unpacked plugin's executable, `manifest.json` or
    /// `actions.json` changes (e.g. `nervedeck-plugin dev --watch` rebuilt it),
    /// reload the catalog and restart the plugin. The reaper calls it every second, only while
    /// `watching_unpacked`.
    pub fn check_unpacked(&self) {
        // Only unpacked plugins are watched; without any (the usual case) there's no disk access.
        let unpacked = self.unpacked.lock().unwrap().clone();
        if unpacked.is_empty() {
            return;
        }
        let mut changed = Vec::new();
        {
            let mut stamps = self.unpacked_stamps.lock().unwrap();
            for (id, dir_str) in &unpacked {
                let dir = Path::new(dir_str);
                let exe = plugin::read_manifest(dir)
                    .ok()
                    .and_then(|m| m.runtime.resolved_executable())
                    .map(|exe| resolve_executable(dir_str, &exe));
                let stamp: Vec<_> = [Some(dir.join("manifest.json")), Some(dir.join("actions.json")), exe]
                    .into_iter()
                    .flatten()
                    .map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok())
                    .collect();
                if stamps.insert(id.clone(), stamp.clone()).is_some_and(|prev| prev != stamp) {
                    changed.push(id.clone());
                }
            }
        }
        if changed.is_empty() {
            return;
        }
        self.reload();
        for id in &changed {
            info!("Unpacked plugin '{id}' changed on disk; restarting");
            let was_running = self.is_running(id);
            self.kill_and_remove(id);
            self.crashed.lock().unwrap().remove(id);
            self.failures.lock().unwrap().remove(id);
            if was_running {
                if let Err(e) = self.ensure_running(id) {
                    warn!("Restart of unpacked plugin '{id}' failed: {e}");
                }
            }
        }
        self.app().to_window(Event::PluginCatalogChanged);
    }

    /// Every installed plugin with its status, for the control API's `list_plugins`.
    pub fn summaries(&self) -> Vec<nervedeck_protocol::control::PluginSummary> {
        let statuses = self.plugin_statuses();
        let mut out: Vec<_> = self
            .catalog
            .lock()
            .unwrap()
            .iter()
            .map(|c| nervedeck_protocol::control::PluginSummary {
                id: c.manifest.id.clone(),
                name: c.manifest.name.clone(),
                version: c.manifest.version.clone(),
                status: statuses.get(&c.manifest.id).cloned().unwrap_or_else(|| "stopped".into()),
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// Say which plugins run, if that isn't what was said last. Not with `running` or `crashed` locked.
    fn tell(&self) {
        // Held until it is sent, so that what is sent last is what is true.
        let mut told = self.told.lock().unwrap();
        let now = self.plugin_statuses();
        if *told != now {
            self.app().to_window(Event::PluginStatuses(serde_json::json!(now)));
            *told = now;
        }
    }

    /// `{ plugin_id → running | stopped | crashed | setup_required | outdated }`.
    pub fn plugin_statuses(&self) -> HashMap<String, String> {
        let catalog = self.catalog.lock().unwrap().clone();
        let running = self.running.lock().unwrap();
        let crashed = self.crashed.lock().unwrap();
        catalog
            .iter()
            .map(|c| {
                let id = &c.manifest.id;
                let status = if !c.manifest.protocol_supported() {
                    "outdated"
                } else if c.manifest.setup_required {
                    "setup_required"
                } else if crashed.contains(id) {
                    "crashed"
                } else if running.contains_key(id) {
                    "running"
                } else {
                    "stopped"
                };
                (id.clone(), status.to_string())
            })
            .collect()
    }

}

/// Record an unexpected exit at `now` and decide what to do: `Some(delay)` to
/// restart after `delay`, `None` once it has failed `MAX_FAILURES` times
/// within `CRASH_WINDOW`.
fn next_restart(failures: &mut Vec<Instant>, now: Instant) -> Option<Duration> {
    failures.retain(|t| now.duration_since(*t) < CRASH_WINDOW);
    failures.push(now);
    let n = failures.len();
    (n < MAX_FAILURES).then(|| BACKOFF[(n - 1).min(BACKOFF.len() - 1)])
}

/// A manifest executable relative to the plugin dir, or absolute (dev builds).
fn resolve_executable(plugin_dir: &str, exe: &str) -> PathBuf {
    let candidate = Path::new(plugin_dir).join(exe);
    if candidate.exists() {
        candidate
    } else {
        PathBuf::from(exe)
    }
}

/// A Job Object with KILL_ON_JOB_CLOSE: its handle is never closed, so when
/// NerveDeck exits (cleanly or not) Windows kills every plugin assigned to it.
#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub struct Job(HANDLE);
    // The handle is only passed to thread-safe Win32 calls.
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> Option<Self> {
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    log::warn!("CreateJobObjectW failed; plugins may outlive NerveDeck");
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    log::warn!("SetInformationJobObject failed; plugins may outlive NerveDeck");
                    return None;
                }
                Some(Job(handle))
            }
        }

        pub fn assign(&self, child: &std::process::Child) -> bool {
            unsafe { AssignProcessToJobObject(self.0, child.as_raw_handle() as HANDLE) != 0 }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supervisor_backs_off_then_gives_up() {
        let t0 = Instant::now();
        let mut f = Vec::new();
        let delays: Vec<_> = (0..5)
            .map(|i| next_restart(&mut f, t0 + Duration::from_secs(i)))
            .collect();
        assert_eq!(
            delays,
            vec![
                Some(Duration::from_secs(1)),
                Some(Duration::from_secs(2)),
                Some(Duration::from_secs(5)),
                Some(Duration::from_secs(30)),
                None,
            ]
        );
    }

    #[test]
    fn supervisor_forgets_old_failures() {
        let t0 = Instant::now();
        let mut f = Vec::new();
        for i in 0..4 {
            next_restart(&mut f, t0 + Duration::from_secs(i));
        }
        // Long after the window: counts from one again.
        assert_eq!(
            next_restart(&mut f, t0 + Duration::from_secs(600)),
            Some(Duration::from_secs(1))
        );
    }
}
