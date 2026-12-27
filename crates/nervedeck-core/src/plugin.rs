//! Plugin registry, loader, and `.ndplugin` installer.
//!
//! A plugin is a folder (installed under `%APPDATA%\NerveDeck\plugins\<id>\`)
//! containing:
//!   - `manifest.json` — identity + runtime (how the plugin executes)
//!   - `actions.json`  — the catalog of actions surfaced to the config screen
//!   - `<executable>`  — the program that performs the actions (external only)
//!   - `icons/`        — image icons the plugin ships
//!
//! Plugins are distributed as `.ndplugin` files (a zip of the folder contents). On
//! install we extract into `plugins/<id>/`, copy its icons into the source
//! image store at `icons/imports/<id>/`, and record it in `plugin-registry.json`.
//!
//! NerveDeck's built-in native actions are compiled into the app itself. The only
//! bundled asset kept here is the `nervedeck-actions` icon pack, which is copied
//! into the central icon cache at startup.
//!
//! The backend never interprets action inputs — it only routes execution based
//! on whether an action is native (compiled in) or external (plugin process).

use anyhow::{anyhow, Context, Result};
use log::{info, warn};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use crate::config;

/// The plugin protocol range this host loads (newline-delimited JSON over stdio), from the shared
/// `nervedeck-protocol` crate. Manifests must declare a number in `MIN_PROTOCOL..=PROTOCOL`; plugins
/// outside it are refused with "update this plugin" (older) or "update NerveDeck" (newer). See the
/// SDK's `COMPAT.md`.
pub use nervedeck_protocol::{protocol_supported, MIN_PROTOCOL, PROTOCOL};

/// How an external plugin's process is launched: a native executable the host
/// spawns and talks to over stdio.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Runtime {
    /// The executable, relative to the plugin dir (or an absolute path for
    /// dev builds). The fallback when `executables` has no entry for this OS.
    #[serde(default)]
    pub executable: Option<String>,
    /// Per-OS executables, keyed `"<os>-<arch>"` or `"<os>"` (`windows`,
    /// `macos`; `x86_64`, `aarch64`), e.g. `"macos-aarch64": "bin/plugin"`.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub executables: HashMap<String, String>,
    /// Extra args appended after the executable.
    #[serde(default)]
    pub args: Vec<String>,
    /// `"node"`: a TypeScript/JavaScript plugin, run in NerveDeck's shared Node runner from
    /// `entry` instead of as a native executable. Absent: native.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// A Stream Deck plugin's program is `executable`; true when it is a Windows build run through
    /// Wine (see `plugin_runtime.rs`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wine: bool,
    /// The plugin's JavaScript file, relative to the plugin dir (with `language: "node"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    /// How long (ms) the backend waits for a plugin to `ack` an invoke before
    /// flagging the instance as "not responding". None → default (3000ms).
    #[serde(default)]
    pub ack_timeout_ms: Option<u64>,
    /// How long (ms) the backend waits for a `query_result` before failing a
    /// `query`. None → default (10000ms).
    #[serde(default)]
    pub query_timeout_ms: Option<u64>,
}

/// How the plugin's setup program is executed.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SetupRuntime {
    /// Setup executable, relative to the plugin dir.
    #[serde(default)]
    pub executable: Option<String>,
    /// Per-OS setup executables, same keys as `Runtime::executables`.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub executables: HashMap<String, String>,
    /// Fixed args passed to the script (not the engine).
    #[serde(default)]
    pub args: Vec<String>,
    /// Optional plugin-owned setup page entrypoint bundled with the plugin,
    /// relative to the plugin dir (for example `setup-ui/setup.html`).
    #[serde(default)]
    pub page: Option<String>,
}

/// Pick the executable for this OS: `executables["<os>-<arch>"]`, then
/// `executables["<os>"]`, then the plain `executable`.
fn executable_for_os(executables: &HashMap<String, String>, fallback: &Option<String>) -> Option<String> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    executables
        .get(&format!("{os}-{arch}"))
        .or_else(|| executables.get(os))
        .or(fallback.as_ref())
        .cloned()
}

impl Runtime {
    /// Whether this plugin runs in the shared Node runner.
    pub fn is_sd_plugin(&self) -> bool {
        self.language.as_deref() == Some(crate::sd_manifest::LANGUAGE)
    }

    pub fn is_node(&self) -> bool {
        self.language.as_deref() == Some("node")
    }

    /// The executable to spawn on this OS.
    pub fn resolved_executable(&self) -> Option<String> {
        executable_for_os(&self.executables, &self.executable)
    }
}

impl SetupRuntime {
    /// The setup executable to spawn on this OS.
    pub fn resolved_executable(&self) -> Option<String> {
        executable_for_os(&self.executables, &self.executable)
    }
}

/// A plugin's identity, read from `manifest.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Plugin protocol version; must be in `MIN_PROTOCOL..=PROTOCOL` for the host to start it.
    #[serde(default)]
    pub protocol: Option<u32>,
    #[serde(default)]
    pub runtime: Runtime,
    /// Present when the plugin ships a setup script. Contains how to spawn it.
    #[serde(default)]
    pub setup: Option<SetupRuntime>,
    /// When true the plugin requires user setup before its actions are usable.
    /// Flipped to false by the host after a successful setup run.
    #[serde(default)]
    pub setup_required: bool,
    /// Input fields the host should collect from the user before running the
    /// setup script. Passed to the script via the NERVEDECK_SETUP_INPUTS env var
    /// as a JSON-encoded key→value map. Each entry is an opaque descriptor
    /// `{ key, label, type, placeholder?, default?, required? }`.
    #[serde(default)]
    pub setup_inputs: Vec<serde_json::Value>,
    /// OSes the plugin runs on (`"windows"`, `"macos"`). Missing = all. The
    /// host won't start it elsewhere and the UI hides its actions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platforms: Option<Vec<String>>,
    /// The OS context the plugin can read through the SDK (`window`, `apps`, `focus`,
    /// `selection`, `clipboard`), from the SDK features it was built with. Shown read-only on
    /// the plugins page; it can't see direct OS calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uses: Vec<String>,
    /// The signals this plugin reports (values about the user's context that profile auto-open
    /// rules can test). Declared here so the rule editor knows them while the plugin is not
    /// running; see `nervedeck_protocol::signals`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub signals: Vec<nervedeck_protocol::signals::SignalDecl>,
    /// Add-ons inside other apps this plugin needs (a browser extension, an IDE plugin…). The
    /// registry's companions list adds where they run and store links.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub companions: Vec<CompanionRef>,
    /// Present when the plugin brings hardware devices (it has no actions of its own, or not only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceDecl>,
}

/// What a device plugin declares in `manifest.device`: the profile layouts its devices use.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeviceDecl {
    #[serde(default)]
    pub profile_types: Vec<crate::profile_types::LayoutDecl>,
    /// Layouts of the host its devices show (`profile_types::is_host_layout`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub host_layouts: Vec<String>,
    /// Its devices open when the host summons them (a menu on the screen) and close again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub on_demand: bool,
}

/// One `manifest.companions` entry.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CompanionRef {
    /// The registry's companion id (`/v2/companions.json`).
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Where to get it when the registry can't be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

impl Manifest {
    /// The layouts this plugin provides here (none when it doesn't run on this OS).
    pub fn layouts(&self) -> &[crate::profile_types::LayoutDecl] {
        match self.device_here() {
            Some(d) => &d.profile_types,
            None => &[],
        }
    }

    /// What it declares about devices, on an OS it runs on.
    fn device_here(&self) -> Option<&DeviceDecl> {
        self.device.as_ref().filter(|_| self.supports_this_os())
    }

    /// Whether it brings devices here, with layouts of its own or the host's.
    pub fn brings_devices(&self) -> bool {
        self.device_here().is_some_and(|d| !d.profile_types.is_empty() || !d.host_layouts.is_empty())
    }

    /// Whether its devices open on demand.
    pub fn is_on_demand(&self) -> bool {
        self.brings_devices() && self.device_here().is_some_and(|d| d.on_demand)
    }

    /// The profile type a device that attaches with `layout` shows: one of the plugin's own layouts, or
    /// one of the host's it declared. None: the manifest names no such layout.
    pub fn profile_type_of(&self, layout: &str) -> Option<String> {
        let d = self.device_here()?;
        if d.profile_types.iter().any(|l| l.id == layout) {
            return Some(crate::profile_types::plugin_type_id(&self.id, layout));
        }
        (d.host_layouts.iter().any(|l| l == layout) && crate::profile_types::is_host_layout(layout)).then(|| layout.to_owned())
    }

    /// Whether the plugin declares a protocol this host can run (`MIN_PROTOCOL..=PROTOCOL`).
    pub fn protocol_supported(&self) -> bool {
        self.protocol.is_some_and(protocol_supported)
    }

    /// Whether this plugin declares support for the OS NerveDeck runs on.
    pub fn supports_this_os(&self) -> bool {
        self.platforms
            .as_ref()
            .is_none_or(|p| p.is_empty() || p.iter().any(|os| os == std::env::consts::OS))
    }
}

/// One entry in `plugin-registry.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    /// Absolute path to the plugin's installed folder.
    pub dir: String,
    /// True for plugins loaded directly from a source folder via "Load unpacked".
    /// The folder is NOT copied — the app executes from it in-place.
    #[serde(default)]
    pub unpacked: bool,
}

/// The merged manifest + parsed `actions.json` surfaced to the UI.
/// `manifest.setup_required` holds the effective state from `setup.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginCatalog {
    pub manifest: Manifest,
    /// Why setup is required again, when the plugin said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup_reason: Option<String>,
    /// The raw parsed `actions.json`. Opaque here.
    pub actions: serde_json::Value,
    /// Absolute path to the plugin's installed folder.
    pub dir: String,
}

// ── Registry I/O ────────────────────────────────────────────────────────────

/// Read the plugin registry, or an empty list if it doesn't exist yet.
pub fn load_registry() -> Result<Vec<RegistryEntry>> {
    let path = config::plugin_registry_path()?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))?;
    serde_json::from_str(&text).with_context(|| format!("failed to parse {path:?}"))
}

/// Persist the plugin registry.
fn save_registry(entries: &[RegistryEntry]) -> Result<()> {
    let text = serde_json::to_string_pretty(entries).context("failed to serialize registry")?;
    config::atomic_write_text(config::plugin_registry_path()?, &text)
}

/// Held while a plugin is installed, loaded or removed: each reads the registry, changes it and writes it back, and
/// installs unpack into the same place.
static CHANGING: Mutex<()> = Mutex::new(());

fn changing() -> MutexGuard<'static, ()> {
    CHANGING.lock().unwrap_or_else(|e| e.into_inner())
}

/// A folder that is gone when it is done with, also after an error.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Insert or replace a registry entry (matched by id).
fn upsert_registry(entry: RegistryEntry) -> Result<()> {
    let mut list = load_registry()?;
    list.retain(|e| e.id != entry.id);
    list.push(entry);
    save_registry(&list)
}

// ── Manifest / catalog loading ──────────────────────────────────────────────

/// Read + parse a plugin folder's `manifest.json`. The id becomes a folder
/// name (`plugins/<id>`, `plugin-data/<id>`), so it must be a plain path segment.
pub fn read_manifest(dir: &Path) -> Result<Manifest> {
    let path = dir.join("manifest.json");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("invalid manifest {path:?}"))?;
    if !crate::sd_manifest::is_sd_plugin(&value) {
        return Err(anyhow!("{path:?} is not a Stream Deck plugin manifest (it needs Actions, UUID and CodePath); only Stream Deck contract plugins load"));
    }
    let manifest: Manifest = crate::sd_manifest::load(dir, &value)?.0;
    if !config::is_valid_plugin_id(&manifest.id) {
        return Err(anyhow!("invalid plugin id {:?} in {path:?}", manifest.id));
    }
    Ok(manifest)
}

/// The plugin's action catalog, derived from its Stream Deck `manifest.json` (empty if unreadable).
fn read_actions(dir: &Path) -> serde_json::Value {
    if let Some(v) = std::fs::read_to_string(dir.join("manifest.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        if crate::sd_manifest::is_sd_plugin(&v) {
            return crate::sd_manifest::load(dir, &v).map(|(_, a)| a).unwrap_or_else(|e| {
                warn!("plugin {dir:?}: {e}");
                serde_json::json!({ "actions": [] })
            });
        }
    }
    serde_json::json!({ "actions": [] })
}

/// Load the full catalog for every registered plugin. Entries whose folder or
/// manifest is missing/invalid are skipped with a warning (so one bad plugin
/// never breaks the whole config screen).
///
/// Unpacked plugins refresh their icon cache on every load so that icon changes
/// in the source folder are visible without re-registering the plugin.
pub fn load_catalog() -> Result<Vec<PluginCatalog>> {
    let mut out = Vec::new();
    let mut old_format = Vec::new();
    for entry in load_registry()? {
        let dir = PathBuf::from(&entry.dir);
        let manifest = match read_manifest(&dir) {
            Ok(m) => m,
            Err(e) => {
                if is_old_format(&dir) {
                    old_format.push(format!("{} ({})", entry.name, entry.id));
                } else {
                    warn_once(format!("skipping plugin '{}': {e}", entry.id));
                }
                continue;
            }
        };
        if entry.unpacked {
            if let Err(e) = copy_icons_to_cache(&dir, &entry.id) {
                warn!(
                    "failed to refresh icons for unpacked plugin '{}': {e}",
                    entry.id
                );
            }
        }
        out.push(catalog_entry(manifest, &dir));
    }
    if !old_format.is_empty() {
        warn_once(format!(
            "not loaded, built for an older version (only Stream Deck contract plugins run): {}",
            old_format.join(", ")
        ));
    }
    Ok(out)
}

/// A readable manifest that is not a Stream Deck one.
fn is_old_format(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .is_some_and(|v| !crate::sd_manifest::is_sd_plugin(&v))
}

/// Warnings reach the user as toasts and the catalog is reloaded after every plugin change, so
/// each one is raised once per run.
fn warn_once(message: String) {
    static SEEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    if SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert(message.clone()) {
        warn!("{message}");
    }
}

/// Look up a single plugin's manifest by id (from the registry).
pub fn manifest_by_id(id: &str) -> Result<Option<(Manifest, PathBuf)>> {
    for entry in load_registry()? {
        if entry.id == id {
            let dir = PathBuf::from(&entry.dir);
            return Ok(Some((read_manifest(&dir)?, dir)));
        }
    }
    Ok(None)
}

/// Whether a plugin needs (re)setup. Lives in `plugin-data/<id>/setup.json` so
/// it survives plugin updates; the plugin decides when setup expired, the host
/// only remembers it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetupState {
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Unix seconds of the last successful setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<u64>,
}

fn setup_state_path(id: &str) -> Result<PathBuf> {
    Ok(config::plugin_data_dir(id)?.join("setup.json"))
}

/// The plugin's setup state. Without a `setup.json` (fresh install) the
/// manifest's `setup_required` is the initial default.
pub fn setup_state(manifest: &Manifest) -> SetupState {
    let saved = setup_state_path(&manifest.id)
        .ok()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok());
    saved.unwrap_or(SetupState {
        required: manifest.setup_required && manifest.setup.is_some(),
        ..Default::default()
    })
}

pub fn write_setup_state(id: &str, state: &SetupState) -> Result<()> {
    let path = setup_state_path(id)?;
    let text = serde_json::to_string_pretty(state).context("failed to serialize setup state")?;
    std::fs::write(&path, text).with_context(|| format!("failed to write {path:?}"))?;
    info!("Plugin '{id}' setup state: {state:?}");
    Ok(())
}

/// Build a catalog entry, applying the persisted setup state.
fn catalog_entry(mut manifest: Manifest, dir: &Path) -> PluginCatalog {
    let setup = setup_state(&manifest);
    manifest.setup_required = setup.required;
    PluginCatalog {
        setup_reason: setup.reason.filter(|_| setup.required),
        actions: read_actions(dir),
        manifest,
        dir: dir.to_string_lossy().into_owned(),
    }
}

// ── Icon cache ──────────────────────────────────────────────────────────────

/// Copy a plugin's `icons/` folder into the source icon-pack store `icons/imports/<id>/`.
fn copy_icons_to_cache(plugin_dir: &Path, id: &str) -> Result<()> {
    let src = plugin_dir.join("icons");
    if !src.is_dir() {
        return Ok(());
    }
    let dst = config::icons_dir()?.join(config::IMPORTS_DIR).join(id);
    copy_dir_recursive(&src, &dst)
        .with_context(|| format!("failed to cache icons for plugin '{id}'"))
}

/// Seed a built-in icon pack into the central `icons/imports/<pack_id>/` store.
pub fn seed_builtin_icon_pack(icons_src: &Path, pack_id: &str) -> Result<()> {
    if !icons_src.is_dir() {
        return Ok(());
    }
    let dst = config::icons_dir()?.join(config::IMPORTS_DIR).join(pack_id);
    copy_dir_recursive(icons_src, &dst)
        .with_context(|| format!("failed to seed builtin icon pack '{pack_id}'"))
}

// ── .ndplugin install / remove ──────────────────────────────────────────────────

/// Install a `.ndplugin` bundle: extract into `plugins/<id>/` and cache its icons.
/// Returns the newly installed plugin's catalog.
///
/// `on_replace` is invoked with the plugin id right before an *existing* install
/// of the same id is deleted, so the host can stop that version's running
/// process first. On Windows a live `.exe` (and the process's working directory)
/// is locked and cannot be removed — without this hook, reinstalling over a
/// running plugin fails and the old version is left in place.
///
/// The source `.ndplugin` file is NOT deleted — it stays where the user put it.
pub fn install_plugin_bundle(
    bundle_path: &Path,
    on_replace: impl FnOnce(&str),
) -> Result<PluginCatalog> {
    let file = std::fs::File::open(bundle_path)
        .with_context(|| format!("failed to open {bundle_path:?}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("{bundle_path:?} is not a valid plugin package (zip) file"))?;

    // Extract to a temp folder first so we can read the manifest id, then move
    // it into place under the real id (bundles need not be zipped id-first).
    let _alone = changing();
    let plugins_root = config::plugins_dir()?;
    let staging = Staging(plugins_root.join(format!(".staging-{}", std::process::id())));
    if staging.0.exists() {
        let _ = std::fs::remove_dir_all(&staging.0);
    }
    extract_zip(&mut archive, &staging.0)?;

    // The manifest may be at the archive root or inside a single top folder.
    let manifest_dir = find_manifest_dir(&staging.0)
        .ok_or_else(|| anyhow!("no manifest.json found in {bundle_path:?}"))?;
    let manifest = read_manifest(&manifest_dir)?;
    if !manifest.supports_this_os() {
        return Err(anyhow!("'{}' is not for {}; nothing was installed", manifest.id, std::env::consts::OS));
    }

    let dest = plugins_root.join(&manifest.id);
    if dest.exists() {
        // Let the host stop the old version's running process first — on Windows
        // a running plugin locks its own dir/exe and the removal below would fail.
        on_replace(&manifest.id);
        remove_dir_all_retry(&dest).with_context(|| format!("failed to replace existing plugin '{}'", manifest.id))?;
    }
    // Move the manifest dir into its final location.
    copy_dir_recursive(&manifest_dir, &dest)?;
    crate::sd_manifest::save_uuid(&manifest_dir, &dest);
    drop(staging);

    mark_executables(&dest, &manifest);
    copy_icons_to_cache(&dest, &manifest.id)?;
    upsert_registry(RegistryEntry {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        dir: dest.to_string_lossy().into_owned(),
        unpacked: false,
    })?;

    info!("Installed plugin '{}'", manifest.id);
    Ok(catalog_entry(manifest, &dest))
}

/// Read a `.ndplugin` bundle's manifest without installing it. The manifest may be at the
/// archive root or inside a single top folder, as `install_plugin_bundle` accepts.
pub fn bundle_manifest(bundle_path: &Path) -> Result<Manifest> {
    let file = std::fs::File::open(bundle_path)
        .with_context(|| format!("failed to open {bundle_path:?}"))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("{bundle_path:?} is not a valid plugin package (zip) file"))?;
    let name = (0..archive.len())
        .filter_map(|i| archive.by_index(i).ok().and_then(|f| f.enclosed_name()))
        .filter(|p| p.file_name().is_some_and(|n| n == "manifest.json") && p.components().count() <= 2)
        .min_by_key(|p| p.components().count())
        .ok_or_else(|| anyhow!("no manifest.json found in {bundle_path:?}"))?;
    let mut text = String::new();
    std::io::Read::read_to_string(&mut archive.by_name(&name.to_string_lossy().replace('\\', "/"))?, &mut text)?;
    serde_json::from_str(&text).with_context(|| format!("invalid manifest.json in {bundle_path:?}"))
}

/// Whether version `candidate` is newer than `current`. A leading `v` and what follows a `+` don't count, a missing
/// part is 0 (Stream Deck plugins have four), and a pre-release comes before its release.
pub fn version_newer(candidate: &str, current: &str) -> bool {
    let read = |v: &str| {
        let v = v.trim().trim_start_matches('v').split('+').next().unwrap_or_default().to_owned();
        let (numbers, before) = v.split_once('-').map_or((v.as_str(), None), |(numbers, before)| (numbers, Some(before.to_owned())));
        let mut parts: Vec<u64> = numbers.split('.').map(|part| part.parse().unwrap_or(0)).collect();
        while parts.last() == Some(&0) {
            parts.pop();
        }
        (parts, before.is_none(), before)
    };
    read(candidate) > read(current)
}

/// Register a plugin folder in-place as an "unpacked" plugin (dev mode).
///
/// The folder is NOT copied into `%APPDATA%\NerveDeck\plugins\` — the app reads
/// and executes it directly from `dir`. This is the "Load Unpacked" dev workflow:
/// point the app at your source folder and iterate without building a `.ndplugin`.
///
/// Icons are still cached from the folder (so the icon picker works), but the
/// folder itself stays where it is. The registry entry is marked `unpacked: true`
/// so the UI can show the dev badge and so `remove_plugin` only removes the
/// registry entry (not the folder).
pub fn load_unpacked_plugin(dir: &Path) -> Result<PluginCatalog> {
    let manifest = read_manifest(dir)?;
    let _alone = changing();

    // Cache icons so the icon picker can resolve `icon:<id>/...` refs.
    copy_icons_to_cache(dir, &manifest.id)?;

    upsert_registry(RegistryEntry {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        dir: dir.to_string_lossy().into_owned(),
        unpacked: true,
    })?;

    info!("Loaded unpacked plugin '{}' from {:?}", manifest.id, dir);
    Ok(catalog_entry(manifest, dir))
}

/// Remove an installed plugin. Deletes the plugin folder, its icon cache, and
/// the registry entry.
///
/// `on_remove` is invoked with the plugin id before the folder is deleted so the
/// host can stop the plugin's running process — on Windows a live `.exe` (and
/// its working directory) is locked and can't be removed while running, which is
/// why the folder used to linger in `%APPDATA%` after a "remove".
pub fn remove_plugin(id: &str, on_remove: impl FnOnce(&str)) -> Result<()> {
    let _alone = changing();
    let mut list = load_registry()?;
    let entry = list
        .iter()
        .find(|e| e.id == id)
        .cloned()
        .ok_or_else(|| anyhow!("plugin '{id}' is not registered"))?;
    // Unpacked plugins: only remove the registry entry + icon cache — never
    // delete the source folder (it's the developer's working directory).
    if !entry.unpacked {
        // Stop the running process first so its dir/exe are no longer locked.
        on_remove(id);
        let dir = PathBuf::from(&entry.dir);
        if let Err(e) = remove_dir_all_retry(&dir) {
            return Err(e)
                .with_context(|| format!("failed to delete plugin folder for '{id}' at {dir:?}"));
        }
    }
    if let Ok(icons) = config::icons_dir() {
        let _ = std::fs::remove_dir_all(icons.join(config::IMPORTS_DIR).join(id));
    }
    list.retain(|e| e.id != id);
    save_registry(&list)?;
    info!("Removed plugin '{}'", id);
    Ok(())
}

// ── Filesystem helpers ────────────────────────────────────────────────────────

/// Recursively delete a directory, retrying briefly on failure.
///
/// After a plugin process is killed, Windows can hold the exe/dir handles open
/// for a short window (the OS reaps the process asynchronously), so a delete
/// that races the kill fails with "access denied" / "in use". A few retries
/// with a small backoff clears the transient lock. A missing dir is success.
fn remove_dir_all_retry(dir: &Path) -> std::io::Result<()> {
    const ATTEMPTS: u32 = 10;
    for attempt in 0..ATTEMPTS {
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) if attempt + 1 < ATTEMPTS => {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Recursively copy a directory tree (files + subdirs).
fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<()> {
    std::fs::create_dir_all(dst).with_context(|| format!("failed to create {dst:?}"))?;
    for entry in std::fs::read_dir(src).with_context(|| format!("failed to read {src:?}"))? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)
                .with_context(|| format!("failed to copy {from:?} -> {to:?}"))?;
        }
    }
    Ok(())
}

/// Extract a zip archive into `dest`.
fn extract_zip<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    dest: &Path,
) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    for i in 0..archive.len() {
        let mut zf = archive.by_index(i)?;
        let out = match zf.enclosed_name() {
            Some(p) => dest.join(p),
            None => continue, // skip unsafe/absolute paths
        };
        if zf.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(parent) = out.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let mut of =
                std::fs::File::create(&out).with_context(|| format!("failed to create {out:?}"))?;
            std::io::copy(&mut zf, &mut of)?;
            // Keep the exec bit from zips made on macOS/Linux.
            #[cfg(unix)]
            if let Some(mode) = zf.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777));
            }
        }
    }
    Ok(())
}

/// Make the manifest's own executables runnable: zips built on Windows carry
/// no unix permissions, so every file would extract as non-executable.
fn mark_executables(dir: &Path, manifest: &Manifest) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut exes: Vec<String> = manifest.runtime.executables.values().cloned().collect();
        exes.extend(manifest.runtime.executable.clone());
        if let Some(setup) = &manifest.setup {
            exes.extend(setup.executables.values().cloned());
            exes.extend(setup.executable.clone());
        }
        for exe in exes {
            let path = dir.join(&exe);
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.is_file() {
                    let mode = meta.permissions().mode() | 0o755;
                    let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode));
                }
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (dir, manifest);
}

/// Manifest runtime + serde round-trip + zip extraction tests. These cover the
/// install-specific parsing without touching the real config dir.
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_manifest_with_a_device_block_declares_layouts_and_needs_no_actions() {
        let m: Manifest = serde_json::from_str(r#"{ "id": "usb-deck", "name": "Deck", "protocol": 2,
            "device": { "profile_types": [ { "id": "keys4x2-dials4", "label": "4 x 2 keys, 4 dials",
              "matrix": [["key","key","key","key"], ["key","key","key","key"], ["strip","strip","strip","strip"], ["dial","dial","dial","dial"]] } ] } }"#).unwrap();
        assert_eq!(m.layouts().len(), 1);
        assert_eq!(m.layouts()[0].matrix[3].len(), 4);
        let plain: Manifest = serde_json::from_str(r#"{ "id": "p", "name": "P" }"#).unwrap();
        assert!(plain.layouts().is_empty());
        let other_os: Manifest = serde_json::from_str(r#"{ "id": "p", "name": "P", "platforms": ["nonexistent-os"],
            "device": { "profile_types": [ { "id": "x", "label": "X", "matrix": [] } ] } }"#).unwrap();
        assert!(other_os.layouts().is_empty() && !other_os.brings_devices(), "a plugin that doesn't run here provides nothing");
    }

    #[test]
    fn a_device_shows_a_layout_its_manifest_names_the_plugins_or_the_hosts() {
        let m: Manifest = serde_json::from_str(r#"{ "id": "menu", "name": "Menu",
            "device": { "host_layouts": ["radial", "grid", "made-up"], "on_demand": true } }"#).unwrap();
        assert!(m.layouts().is_empty() && m.brings_devices() && m.is_on_demand());
        assert_eq!(m.profile_type_of("radial").as_deref(), Some("radial"), "the host's type, tied to no plugin");
        assert_eq!(m.profile_type_of("grid"), None, "the phones' grid is no layout");
        assert_eq!(m.profile_type_of("made-up"), None);
        let hw: Manifest = serde_json::from_str(r#"{ "id": "usb", "name": "USB",
            "device": { "profile_types": [ { "id": "one", "label": "One", "matrix": [["key"]] } ] } }"#).unwrap();
        assert!(hw.brings_devices() && !hw.is_on_demand());
        assert_eq!(hw.profile_type_of("one").as_deref(), Some("usb:one"));
        assert_eq!(hw.profile_type_of("radial"), None, "it did not ask for it");
    }

    #[test]
    fn protocol_range_covers_the_current_number_and_nothing_outside_it() {
        assert!(MIN_PROTOCOL <= PROTOCOL);
        assert!(protocol_supported(PROTOCOL) && protocol_supported(MIN_PROTOCOL));
        assert!(!protocol_supported(MIN_PROTOCOL - 1), "older than the window is refused");
        assert!(!protocol_supported(PROTOCOL + 1), "newer than this host is refused");
        assert!(!protocol_supported(0));
    }

    #[test]
    fn manifest_protocol_is_checked_against_the_range() {
        let m = |p: &str| serde_json::from_str::<Manifest>(&format!(r#"{{"id":"x","name":"X"{p}}}"#)).unwrap();
        assert!(m(&format!(r#","protocol":{PROTOCOL}"#)).protocol_supported());
        assert!(!m("").protocol_supported(), "a manifest without a protocol is refused");
        assert!(!m(&format!(r#","protocol":{}"#, PROTOCOL + 1)).protocol_supported());
    }

    #[test]
    fn per_os_executable_wins_over_the_fallback() {
        let m: Manifest = serde_json::from_str(&format!(
            r#"{{"id":"x","name":"X","runtime":{{"executable":"bin/x.exe",
                "executables":{{"{os}":"bin/x-{os}","{os}-{arch}":"bin/x-{os}-{arch}"}}}}}}"#,
            os = std::env::consts::OS,
            arch = std::env::consts::ARCH
        ))
        .unwrap();
        let want = format!("bin/x-{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        assert_eq!(m.runtime.resolved_executable().as_deref(), Some(want.as_str()));
        let plain: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","runtime":{"executable":"node"}}"#).unwrap();
        assert_eq!(plain.runtime.resolved_executable().as_deref(), Some("node"));
    }

    #[cfg(unix)]
    #[test]
    fn manifest_executables_are_marked_runnable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("bin")).unwrap();
        let exe = dir.path().join("bin/plugin");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o644)).unwrap();
        let m: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","runtime":{"executables":{"macos":"bin/plugin"}}}"#).unwrap();
        mark_executables(dir.path(), &m);
        assert_eq!(std::fs::metadata(&exe).unwrap().permissions().mode() & 0o111, 0o111);
    }

    #[test]
    fn platforms_filter_this_os() {
        let any: Manifest = serde_json::from_str(r#"{"id":"x","name":"X"}"#).unwrap();
        assert!(any.supports_this_os());
        let other = if cfg!(windows) { "macos" } else { "windows" };
        let m: Manifest = serde_json::from_str(&format!(r#"{{"id":"x","name":"X","platforms":["{other}"]}}"#)).unwrap();
        assert!(!m.supports_this_os());
    }

    #[test]
    fn uses_survives_the_catalog_round_trip() {
        let m: Manifest = serde_json::from_str(r#"{"id":"x","name":"X","uses":["window","selection"]}"#).unwrap();
        assert_eq!(m.uses, ["window", "selection"]);
        assert_eq!(serde_json::to_value(&m).unwrap()["uses"], serde_json::json!(["window", "selection"]));
        let none: Manifest = serde_json::from_str(r#"{"id":"x","name":"X"}"#).unwrap();
        assert!(serde_json::to_value(&none).unwrap().get("uses").is_none());
    }

    #[test]
    fn version_newer_compares_numerically() {
        assert!(version_newer("1.0.1", "1.0.0"));
        assert!(version_newer("1.10.0", "1.9.9"));
        assert!(version_newer("v2.0.0", "1.99.99"));
        assert!(version_newer("1.1", "1.0.9"));
        assert!(!version_newer("1.0", "1.0.0"));
        assert!(!version_newer("1.0.0-beta", "1.0.0"));
        assert!(version_newer("1.0.0", "1.0.0-beta"));
        assert!(version_newer("1.0.0-rc", "1.0.0-beta"));
        assert!(!version_newer("2.0.0", "2.0.0.0"), "the registry has three parts, a manifest four");
        assert!(version_newer("2.0.0.1", "2.0.0"));
        assert!(!version_newer("1.0.0+5", "1.0.0"));
        assert!(!version_newer("0.9.0", "1.0.0"));
    }

    #[test]
    fn bundle_manifest_reads_root_or_one_folder_deep() {
        for prefix in ["", "mac-tools/"] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("p.ndplugin");
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file(format!("{prefix}icons/manifest.json"), opts).unwrap();
            zip.write_all(br#"{"id":"wrong","name":"W"}"#).unwrap();
            zip.start_file(format!("{prefix}manifest.json"), opts).unwrap();
            zip.write_all(br#"{"id":"mac-tools","name":"M","version":"1.2.3","protocol":2}"#).unwrap();
            zip.finish().unwrap();
            let m = bundle_manifest(&path).unwrap();
            assert_eq!((m.id.as_str(), m.version.as_deref(), m.protocol), ("mac-tools", Some("1.2.3"), Some(2)));
        }
    }

    #[test]
    fn runtime_defaults_are_empty() {
        let m: Manifest = serde_json::from_str(r#"{"id":"x","name":"X"}"#).unwrap();
        assert!(m.runtime.executable.is_none());
        assert!(m.protocol.is_none());
    }

    #[test]
    fn manifest_parses_external_runtime() {
        let json = r#"{"id":"p","name":"P",
            "runtime":{"executable":"node","args":["plugin.js"]}}"#;
        let m: Manifest = serde_json::from_str(json).unwrap();
        assert_eq!(m.runtime.executable.as_deref(), Some("node"));
        assert_eq!(m.runtime.args, vec!["plugin.js"]);
    }

    #[test]
    fn remove_dir_all_retry_deletes_and_tolerates_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("plugin");
        std::fs::create_dir_all(dir.join("nested")).unwrap();
        std::fs::write(dir.join("nested/file.txt"), b"hi").unwrap();

        // Deletes a populated tree.
        remove_dir_all_retry(&dir).unwrap();
        assert!(!dir.exists());

        // A missing dir is treated as success (idempotent), not an error.
        remove_dir_all_retry(&dir).unwrap();
    }

    #[test]
    fn extract_and_find_manifest_from_zip() {
        let tmp = tempfile::tempdir().unwrap();
        // Build a .ndplugin (zip) with a manifest + an icon, nested under one folder.
        let bundle = tmp.path().join("test.ndplugin");
        {
            let f = std::fs::File::create(&bundle).unwrap();
            let mut zip = zip::ZipWriter::new(f);
            let opts: zip::write::FileOptions<()> = zip::write::FileOptions::default();
            zip.start_file("myplugin/manifest.json", opts).unwrap();
            zip.write_all(br#"{"UUID":"myplugin","Name":"My Plugin","Version":"1","CodePath":"bin/p","Actions":[{"UUID":"myplugin.a","Name":"A","States":[{"Image":"i"}]}]}"#)
                .unwrap();
            zip.start_file("myplugin/icons/x.svg", opts).unwrap();
            zip.write_all(b"<svg/>").unwrap();
            zip.finish().unwrap();
        }

        let dest = tmp.path().join("extracted");
        let file = std::fs::File::open(&bundle).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        extract_zip(&mut archive, &dest).unwrap();

        let mdir = find_manifest_dir(&dest).expect("manifest dir");
        let manifest = read_manifest(&mdir).unwrap();
        assert_eq!(manifest.id, "oa-myplugin");
        assert!(mdir.join("icons/x.svg").exists());
    }
}

/// Find the directory containing `manifest.json` — the extraction root, or a
/// single top-level folder if the zip wrapped everything in one directory.
fn find_manifest_dir(root: &Path) -> Option<PathBuf> {
    if root.join("manifest.json").exists() {
        return Some(root.to_path_buf());
    }
    let entries: Vec<PathBuf> = std::fs::read_dir(root)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    let dirs: Vec<&PathBuf> = entries.iter().filter(|p| p.is_dir()).collect();
    if dirs.len() == 1 && dirs[0].join("manifest.json").exists() {
        return Some(dirs[0].clone());
    }
    None
}
