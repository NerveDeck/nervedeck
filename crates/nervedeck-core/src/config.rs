//! File I/O for the config files.
//!
//!   settings.json  — editor UI prefs only (opaque to backend)
//!   deck_profiles.json — every profile (phones, hardware decks, menus); folders live inside profiles
//!   overlay/          — what the overlay of 0.6 and older kept, read once by `overlay_move`
//!
//! Runtime slice state (toggle/hold/error) is NOT persisted: it is owned by the
//! plugins and lives only in memory. On (re)connect a plugin is handed its
//! instance list and reports the current state per instance, so any on-disk
//! copy would only go stale when the world changes while the app is closed.
//!
//! Directory:
//!   Windows : %APPDATA%\NerveDeck\
//!   macOS   : ~/Library/Application Support/NerveDeck/
//!   Linux   : ~/.config/NerveDeck/
//!
//! On first run the defaults that ship with the app are copied into place.

use anyhow::{Context, Result};
use log::info;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const APP_NAME: &str = "NerveDeck";
pub const SETTINGS_FILE: &str = "settings.json";
pub const PROFILES_FILE: &str = "profiles.json";
pub const DECK_PROFILES_FILE: &str = "deck_profiles.json";
/// What the deck profiles were called before the naming reset; renamed once by `retire_old_deck_files`.
const OLD_DECK_PROFILES_FILE: &str = "profile_deck.json";
/// Pre-migration deck folders; read once by `migrate_deck_folders`, then removed.
const FOLDER_DECK_FILE: &str = "folder_deck.json";
/// A leftover record (the old deck "overlay" with its name and opacity) nothing reads; removed once.
const OLD_DECK_SETTINGS_FILE: &str = "overlay_deck.json";
pub const NOTIFICATIONS_FILE: &str = "notifications.json";
/// Approved devices (control gateway). Backend-owned security data
/// (unlike opaque profiles/settings) — a JSON array of
/// `{ id, token, label, approved_at }`.
pub const APPROVED_CLIENTS_FILE: &str = "approved-clients.json";
/// The hardware devices plugins brought and the user's settings for them (`plugin_devices.rs`).
pub const PLUGIN_DEVICES_FILE: &str = "plugin-devices.json";
/// Subdirectory holding one folder per installed external plugin.
pub const PLUGINS_DIR: &str = "plugins";
/// Per-plugin data (credentials, setup state, logs). Survives plugin
/// update/reinstall; deleted only when the user removes the plugin's data.
pub const PLUGIN_DATA_DIR: &str = "plugin-data";
/// Installed/imported icon packs. One subdirectory per pack.
pub const ICONS_DIR: &str = "icons";
/// Under `icons/`: every icon that is not from an icon pack (imports, plugin images, app icons).
pub const IMPORTS_DIR: &str = "imports";
/// Under `icons/`: one folder per installed icon pack.
pub const PACKS_DIR: &str = "packs";
/// Deduplicated runtime cache holding only actually-used icons.
pub const ICON_CACHE_DIR: &str = "icon-cache";
/// Application logs written by production builds.
pub const LOGS_DIR: &str = "logs";
/// Registry mapping plugin id → its stored folder metadata.
pub const PLUGIN_REGISTRY_FILE: &str = "plugin-registry.json";
/// The icons that were picked last.
const RECENT_ICONS_FILE: &str = "recent-icons.json";
/// Rolling copies of profiles/settings taken before they are overwritten.
pub const BACKUPS_DIR: &str = "backups";
/// Backups kept per file.
const MAX_BACKUPS: usize = 10;
/// At most one backup per file in this window, so an autosave burst doesn't
/// push every older version out of the rolling set.
const BACKUP_INTERVAL_MS: u128 = 5 * 60 * 1000;

/// Default file contents that ship with the binary. The UI can regenerate or
/// edit these freely afterwards; the backend only uses them to seed first run.
pub const DEFAULT_SETTINGS: &str = include_str!("../defaults/settings.json");
pub const DEFAULT_DECK_PROFILES: &str = include_str!("../defaults/deck_profiles.json");
/// The first ring, made when a menu is first installed and there is none (`deck::sample_ring`).
pub(crate) const SAMPLE_RING: &str = include_str!("../defaults/radial_profile.json");

/// `NERVEDECK_HOME=/absolute/folder` runs a second, separate NerveDeck for testing: its data is in
/// that folder, and everything that exists once per user (sockets, the "already running" check,
/// ports) gets a name of its own from [`instance_suffix`]. The keyboard, a Stream Deck's USB
/// connection and the plugins' saved sign-ins are still shared with the installed app.
pub const HOME_VAR: &str = "NERVEDECK_HOME";

/// The test folder, if there is one. Set but not absolute is an error, never the user's real folder.
fn test_home() -> Result<Option<PathBuf>> {
    let Some(v) = std::env::var_os(HOME_VAR) else { return Ok(None) };
    let dir = PathBuf::from(v);
    anyhow::ensure!(dir.is_absolute(), "{HOME_VAR} must be an absolute path, not {dir:?}");
    Ok(Some(dir))
}

/// Whether this is a separate test setup ([`HOME_VAR`]).
pub fn is_test_home() -> bool {
    std::env::var_os(HOME_VAR).is_some()
}

/// The app as users run it. Only this one may change what the user has once: the start-on-login
/// entry and the installed version.
pub fn is_installed_app() -> bool {
    !cfg!(debug_assertions) && !is_test_home()
}

/// What a name that exists once per user ends with: nothing normally, `-t<hash of the folder>` in
/// a test setup. Starts with a letter after the dash, so it also fits in a D-Bus name.
pub fn instance_suffix() -> String {
    std::env::var_os(HOME_VAR).map(|v| suffix_of(std::path::Path::new(&v))).unwrap_or_default()
}

fn suffix_of(home: &std::path::Path) -> String {
    use std::hash::{Hash, Hasher};
    // By component, so a trailing slash is the same folder. `new()` has fixed keys: every process
    // of one build gets the same answer.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    home.components().for_each(|c| c.hash(&mut h));
    format!("-t{:08x}", h.finish() as u32)
}

/// The folder of the local sockets, private to the user: `$XDG_RUNTIME_DIR/nervedeck` on Linux (else
/// a per-user folder in `/tmp`), `$TMPDIR/nervedeck` on macOS, which is per user already. Not in the
/// data folder: a socket's path may only be about 100 characters long.
#[cfg(unix)]
pub fn socket_dir() -> PathBuf {
    #[cfg(target_os = "linux")]
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("nervedeck-{}", unsafe { libc::getuid() })));
    #[cfg(not(target_os = "linux"))]
    let base = std::env::temp_dir();
    base.join(format!("nervedeck{}", instance_suffix()))
}

/// The config directory, created if missing.
pub fn config_dir() -> Result<PathBuf> {
    let dir = match test_home()? {
        Some(dir) => dir,
        None => dirs::config_dir().context("could not determine OS config directory")?.join(APP_NAME),
    };
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create config dir {dir:?}"))?;
    Ok(dir)
}

pub fn settings_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(SETTINGS_FILE))
}

pub fn profiles_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(PROFILES_FILE))
}

pub fn deck_profiles_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(DECK_PROFILES_FILE))
}

fn folder_deck_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(FOLDER_DECK_FILE))
}


pub fn notifications_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(NOTIFICATIONS_FILE))
}

pub fn plugin_devices_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(PLUGIN_DEVICES_FILE))
}

pub fn approved_clients_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(APPROVED_CLIENTS_FILE))
}

/// The plugins directory (`%APPDATA%\NerveDeck\plugins`), created if missing.
pub fn plugins_dir() -> Result<PathBuf> {
    let dir = config_dir()?.join(PLUGINS_DIR);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create plugins dir {dir:?}"))?;
    Ok(dir)
}

/// Plugin ids become folder names: lowercase ASCII letters, digits, `-`, `_`,
/// `.`, not starting with `.`.
pub fn is_valid_plugin_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// `%APPDATA%\NerveDeck\plugin-data\<id>`, created if missing.
pub fn plugin_data_dir(id: &str) -> Result<PathBuf> {
    anyhow::ensure!(is_valid_plugin_id(id), "invalid plugin id {id:?}");
    let dir = config_dir()?.join(PLUGIN_DATA_DIR).join(id);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create plugin data dir {dir:?}"))?;
    Ok(dir)
}

/// The installed/imported icon-packs directory (`%APPDATA%\NerveDeck\icons`), created if missing.
pub fn icons_dir() -> Result<PathBuf> {
    let dir = config_dir()?.join(ICONS_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("failed to create icons dir {dir:?}"))?;
    Ok(dir)
}

pub fn recent_icons_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(RECENT_ICONS_FILE))
}

/// The deduplicated runtime icon cache directory (`%APPDATA%\NerveDeck\icon-cache`).
pub fn icon_cache_dir() -> Result<PathBuf> {
    let dir = config_dir()?.join(ICON_CACHE_DIR);
    std::fs::create_dir_all(&dir)
        .with_context(|| format!("failed to create icon cache dir {dir:?}"))?;
    Ok(dir)
}

/// The application logs directory (`%APPDATA%\\NerveDeck\\logs`), created if missing.
pub fn logs_dir() -> Result<PathBuf> {
    let dir = config_dir()?.join(LOGS_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("failed to create logs dir {dir:?}"))?;
    Ok(dir)
}

/// Path to the plugin registry JSON.
pub fn plugin_registry_path() -> Result<PathBuf> {
    Ok(config_dir()?.join(PLUGIN_REGISTRY_FILE))
}

/// Adapt shipped seed JSON to the OS it's being installed on. The seeds are
/// authored for Windows; on macOS the folder paths, shortcuts and the sample
/// app become their Mac equivalents. Identity on Windows.
pub fn localize_seed(text: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        let mut out = text.to_owned();
        for folder in ["Downloads", "Documents", "Desktop", "Pictures"] {
            out = out.replace(&format!("\"%USERPROFILE%\\\\{folder}\""), &format!("\"~/{folder}\""));
        }
        for (from, to) in [
            ("\"%USERPROFILE%\"", "\"~\""),
            ("\"ctrl c\"", "\"cmd c\""),
            ("\"ctrl v\"", "\"cmd v\""),
            ("\"ctrl s\"", "\"cmd s\""),
            // Show Desktop / screenshot toolbar.
            ("\"win d\"", "\"f11\""),
            ("\"win shift s\"", "\"cmd shift 5\""),
            ("\"notepad.exe\"", "\"/System/Applications/TextEdit.app\""),
            ("\"Notepad\"", "\"TextEdit\""),
            ("\"This PC\"", "\"Finder\""),
        ] {
            out = out.replace(from, to);
        }
        out
    }
    #[cfg(target_os = "linux")]
    {
        localize_seed_linux(text)
    }
    #[cfg(target_os = "windows")]
    text.to_owned()
}

/// Linux: home-relative folders, the screenshot keybind becomes the
/// Screenshot action (the portal; desktops bind different keys), and the
/// sample Notepad slice opens the desktop's default text editor.
#[cfg(target_os = "linux")]
fn localize_seed_linux(text: &str) -> String {
    let mut out = text.to_owned();
    for folder in ["Downloads", "Documents", "Desktop", "Pictures"] {
        out = out.replace(&format!("\"%USERPROFILE%\\\\{folder}\""), &format!("\"~/{folder}\""));
    }
    out = out.replace("\"%USERPROFILE%\"", "\"~\"").replace("\"This PC\"", "\"Home\"");
    let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&out) else { return out };
    let editor = default_text_editor();
    fn walk(v: &mut serde_json::Value, editor: &Option<(String, String)>) {
        match v {
            serde_json::Value::Object(map) => {
                let input = |map: &serde_json::Map<String, serde_json::Value>, k: &str| {
                    map.get("inputs").and_then(|i| i.get(k)).and_then(|v| v.as_str()).map(str::to_owned)
                };
                if map.get("action_type").and_then(|a| a.as_str()) == Some("keybind")
                    && input(map, "preset").as_deref() == Some("win shift s")
                {
                    map.insert("action_type".into(), "screenshot".into());
                    map.insert("inputs".into(), serde_json::json!({}));
                }
                if input(map, "app").as_deref() == Some("notepad.exe") {
                    if let Some((path, _)) = editor {
                        map["inputs"]["app"] = path.clone().into();
                    }
                }
                if map.get("label").and_then(|l| l.as_str()) == Some("Notepad") {
                    if let Some((_, name)) = editor {
                        map.insert("label".into(), name.clone().into());
                    }
                }
                for child in map.values_mut() {
                    walk(child, editor);
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(|c| walk(c, editor)),
            _ => {}
        }
    }
    walk(&mut v, &editor);
    serde_json::to_string_pretty(&v).unwrap_or(out)
}

/// (desktop file path, name) of the handler for `text/plain`.
#[cfg(target_os = "linux")]
fn default_text_editor() -> Option<(String, String)> {
    let id = std::process::Command::new("xdg-mime")
        .args(["query", "default", "text/plain"])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|s| s.ends_with(".desktop"));
    let entries = crate::linux::desktop_entries();
    let by_id = |id: &str| entries.iter().find(|e| e.path.file_name().is_some_and(|f| f == id));
    let entry = id.as_deref().and_then(by_id).or_else(|| {
        ["org.gnome.TextEditor.desktop", "org.kde.kate.desktop", "org.xfce.mousepad.desktop", "org.gnome.gedit.desktop", "xed.desktop", "pluma.desktop"]
            .iter()
            .find_map(|id| by_id(id))
    })?;
    Some((entry.path.to_string_lossy().into_owned(), entry.name.clone()))
}

/// Copy the shipped defaults into the config dir for any file that's missing.
/// Called once at startup.
pub fn ensure_defaults() -> Result<()> {
    let s = settings_path()?;
    if !s.exists() {
        std::fs::write(&s, DEFAULT_SETTINGS).with_context(|| format!("failed to seed {s:?}"))?;
        info!("Seeded default settings.json");
    }
    retire_old_deck_files()?;
    ensure_profile_files_seeded()?;
    retire_legacy_profiles()?;
    migrate_deck_folders()?;
    Ok(())
}

/// Read `settings.json` as raw text, falling back to the shipped default.
pub fn read_settings() -> Result<String> {
    read_or_default(settings_path()?, DEFAULT_SETTINGS)
}

/// `settings.json` parsed, for backend code that reads a setting on a hot path. The parse is kept until the file's size or modification time changes, so a write
/// from anywhere (the UI, the MCP server, a text editor) is picked up by the next call and an
/// unchanged file costs one `stat`. Unreadable or invalid JSON reads as `{}`.
pub fn settings_json() -> std::sync::Arc<serde_json::Value> {
    use std::sync::{Arc, Mutex};
    type Stamp = Option<(u64, SystemTime)>;
    static CACHE: Mutex<Option<(Stamp, Arc<serde_json::Value>)>> = Mutex::new(None);

    let path = settings_path().ok();
    let stamp: Stamp = path
        .as_ref()
        .and_then(|p| std::fs::metadata(p).ok())
        .and_then(|m| Some((m.len(), m.modified().ok()?)));
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((cached, value)) = cache.as_ref() {
        if stamp.is_some() && *cached == stamp {
            return Arc::clone(value);
        }
    }
    let value: serde_json::Value = read_settings()
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let value = Arc::new(value);
    *cache = Some((stamp, Arc::clone(&value)));
    value
}

/// Read the deck profiles document (`{ deck_profiles }`), seeding the shipped default first.
pub fn read_profiles() -> Result<String> {
    ensure_profile_files_seeded()?;
    read_profiles_split()
}

fn read_profiles_split() -> Result<String> {
    let combined = serde_json::json!({
        "deck_profiles": read_json_array(deck_profiles_path()?)?,
    });
    serde_json::to_string_pretty(&combined).context("failed to serialize combined profiles")
}

pub(crate) fn read_or_default(path: PathBuf, default: &str) -> Result<String> {
    if path.exists() {
        std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))
    } else {
        Ok(default.to_owned())
    }
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

/// Write via a synced temp file + rename, so a crash or power loss leaves
/// either the old or the new file, never a truncated one. `rename` replaces
/// the target atomically on Windows too (MoveFileEx REPLACE_EXISTING).
/// Two writers of the same file get different temp files (the counter), even in the same millisecond.
pub fn atomic_write_text(path: PathBuf, text: &str) -> Result<()> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = path.with_extension(format!("{}-{}-{seq}.tmp", now_ms(), std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("failed to write temp file {tmp:?}"));
    }
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        anyhow::anyhow!("failed to move temp file {tmp:?} to {path:?}: {e}")
    })
}

/// Save `previous` as `<dir>/<stem>.<unix_ms>.json` and prune to the newest
/// `MAX_BACKUPS` for that stem. Skipped if the newest backup is younger than
/// `BACKUP_INTERVAL_MS`.
fn backup_previous(dir: &Path, stem: &str, previous: &str, now: u128) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("failed to create {dir:?}"))?;
    let mut existing: Vec<(u128, PathBuf)> = std::fs::read_dir(dir)?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            let ts = name
                .strip_prefix(stem)?
                .strip_prefix('.')?
                .strip_suffix(".json")?
                .parse()
                .ok()?;
            Some((ts, entry.path()))
        })
        .collect();
    existing.sort();
    if existing
        .last()
        .is_some_and(|(ts, _)| now.saturating_sub(*ts) < BACKUP_INTERVAL_MS)
    {
        return Ok(());
    }
    atomic_write_text(dir.join(format!("{stem}.{now}.json")), previous)?;
    for (_, path) in existing.iter().rev().skip(MAX_BACKUPS - 1) {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

/// Best-effort backup: a failed backup must never block the save itself.
pub(crate) fn backup_before_write(stem: &str, previous: Option<String>) {
    let Some(previous) = previous else { return };
    let result = config_dir()
        .and_then(|dir| backup_previous(&dir.join(BACKUPS_DIR), stem, &previous, now_ms()));
    if let Err(e) = result {
        log::warn!("Backup of {stem} failed: {e:#}");
    }
}

fn read_json_array(path: PathBuf) -> Result<Vec<serde_json::Value>> {
    let text = read_or_default(path.clone(), "[]")?;
    let value: serde_json::Value = serde_json::from_str(&text)
        .with_context(|| format!("failed to parse JSON array from {path:?}"))?;
    value
        .as_array()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("expected JSON array in {path:?}"))
}

/// DEPRECATED (remove once every dev machine has run it): one-time cleanup after the naming reset: the deck profiles file got its name (`deck_profiles.json`),
/// the leftover `overlay_deck.json` record goes, and so does `active_overlay` in settings.json (it
/// picked among the old deck "overlays").
fn retire_old_deck_files() -> Result<()> {
    let old = config_dir()?.join(OLD_DECK_PROFILES_FILE);
    let new = deck_profiles_path()?;
    if old.exists() && !new.exists() {
        std::fs::rename(&old, &new).with_context(|| format!("failed to rename {old:?}"))?;
        info!("Renamed {OLD_DECK_PROFILES_FILE} -> {DECK_PROFILES_FILE}");
    }
    let leftover = config_dir()?.join(OLD_DECK_SETTINGS_FILE);
    if leftover.exists() {
        std::fs::remove_file(&leftover).with_context(|| format!("failed to remove {leftover:?}"))?;
    }
    if let Ok(text) = read_settings() {
        if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&text) {
            if v.as_object_mut().is_some_and(|o| o.remove("active_overlay").is_some()) {
                write_settings(&serde_json::to_string_pretty(&v)?)?;
            }
        }
    }
    Ok(())
}

/// One-time migration off the legacy combined `profiles.json`: rename it `profiles.legacy.json`
/// so it is never read or written again.
fn retire_legacy_profiles() -> Result<()> {
    let legacy = profiles_path()?;
    if !legacy.exists() {
        return Ok(());
    }
    let to = legacy.with_file_name("profiles.legacy.json");
    std::fs::rename(&legacy, &to).with_context(|| format!("failed to rename {legacy:?}"))?;
    info!("Retired legacy profiles.json -> {to:?}");
    Ok(())
}

/// One-time move of `folder_deck.json` into the profiles that link it (see
/// `deck::migrate_split_doc`). A dedicated backup stem, so the 5-minute backup
/// throttle can't skip it.
fn migrate_deck_folders() -> Result<()> {
    let folders = folder_deck_path()?;
    if !folders.exists() {
        return Ok(());
    }
    let mut doc: serde_json::Value = serde_json::from_str(&read_profiles_split()?)?;
    doc["deck_menus"] = read_json_array(folders.clone())?.into();
    let previous = serde_json::to_string_pretty(&doc)?;
    backup_before_write("profiles-pre-folders", Some(previous));
    crate::deck::migrate_split_doc(&mut doc, now_ms());
    write_profiles_split(&doc.to_string())?;
    std::fs::remove_file(&folders).with_context(|| format!("failed to remove {folders:?}"))?;
    info!("Moved deck folders into their profiles");
    Ok(())
}

/// Seed split storage only on a true first run (no split file exists): from
/// the legacy combined `profiles.json` if present, else the shipped defaults.
/// An empty store the user made on purpose is never reseeded.
fn ensure_profile_files_seeded() -> Result<()> {
    if deck_profiles_path()?.exists() {
        return Ok(());
    }
    let legacy = profiles_path()?;
    let seed = if legacy.exists() {
        std::fs::read_to_string(&legacy).with_context(|| format!("failed to read {legacy:?}"))?
    } else {
        localize_seed(DEFAULT_DECK_PROFILES)
    };
    // A legacy combined file still has `deck_menus`; on the new shape this is a no-op.
    let mut doc: serde_json::Value = serde_json::from_str(&seed).context("failed to parse seed profiles")?;
    crate::deck::migrate_split_doc(&mut doc, now_ms());
    write_profiles_split(&doc.to_string())?;
    info!("Seeded split profile storage");
    Ok(())
}

/// Write a split file, skipping the write when its content is unchanged.
fn write_json_array(path: PathBuf, values: &[serde_json::Value]) -> Result<()> {
    let text = serde_json::to_string_pretty(values)
        .with_context(|| format!("failed to serialize {path:?}"))?;
    if std::fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(());
    }
    atomic_write_text(path, &text)
}

fn write_profiles_split(text: &str) -> Result<()> {
    let value: serde_json::Value =
        serde_json::from_str(text).context("failed to parse profiles JSON")?;
    let deck_profiles = value["deck_profiles"]
        .as_array()
        .cloned()
        .unwrap_or_default();

    write_json_array(deck_profiles_path()?, &deck_profiles)?;
    Ok(())
}

/// Write raw text to `settings.json` (content produced by the UI, unparsed).
pub fn write_settings(text: &str) -> Result<()> {
    let path = settings_path()?;
    backup_before_write("settings", std::fs::read_to_string(&path).ok());
    atomic_write_text(path.clone(), text)?;
    info!("Wrote {path:?}");
    Ok(())
}

/// Read `notifications.json`, returning `"[]"` if the file doesn't exist yet.
pub fn read_notifications() -> Result<String> {
    let path = notifications_path()?;
    if path.exists() {
        std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))
    } else {
        Ok("[]".to_owned())
    }
}

/// Write raw JSON to `notifications.json` (content produced by the UI, unparsed).
pub fn write_notifications(text: &str) -> Result<()> {
    let path = notifications_path()?;
    atomic_write_text(path, text)?;
    Ok(())
}

/// Read `approved-clients.json`, returning `"[]"` if the file doesn't exist yet.
pub fn read_approved_clients() -> Result<String> {
    let path = approved_clients_path()?;
    if path.exists() {
        std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))
    } else {
        Ok("[]".to_owned())
    }
}

/// Write raw JSON to `approved-clients.json`.
pub fn write_approved_clients(text: &str) -> Result<()> {
    let path = approved_clients_path()?;
    atomic_write_text(path, text)?;
    Ok(())
}

/// Read `plugin-devices.json`, `"[]"` if it doesn't exist yet.
pub fn read_plugin_devices() -> Result<String> {
    let path = plugin_devices_path()?;
    if path.exists() {
        std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))
    } else {
        Ok("[]".to_owned())
    }
}

pub fn write_plugin_devices(text: &str) -> Result<()> {
    let path = plugin_devices_path()?;
    atomic_write_text(path, text)?;
    Ok(())
}

/// Save the UI's profiles document (`{ deck_profiles }`) when it changed.
pub fn write_profiles(text: &str) -> Result<()> {
    let has_previous = deck_profiles_path()?.exists();
    backup_before_write("profiles", has_previous.then(|| read_profiles_split().ok()).flatten());
    write_profiles_split(text)?;
    info!("Wrote deck profiles");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_seeds_have_no_windows_leftovers() {
        for seed in [DEFAULT_DECK_PROFILES, SAMPLE_RING] {
            let out = localize_seed(seed);
            serde_json::from_str::<serde_json::Value>(&out).expect("localized seed is valid JSON");
            for bad in ["%USERPROFILE%", "notepad.exe", "\"ctrl c\"", "\"win shift s\"", "\"win d\""] {
                assert!(!out.contains(bad), "{bad} left in macOS seed");
            }
            assert!(out.contains("\"~/Downloads\""));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_seeds_have_no_windows_leftovers() {
        for seed in [DEFAULT_DECK_PROFILES, SAMPLE_RING] {
            let out = localize_seed(seed);
            serde_json::from_str::<serde_json::Value>(&out).expect("localized seed is valid JSON");
            for bad in ["%USERPROFILE%", "\"win shift s\"", "This PC"] {
                assert!(!out.contains(bad), "{bad} left in Linux seed");
            }
            assert!(out.contains("\"~/Downloads\""));
        }
    }

    #[test]
    fn plugin_ids_are_plain_segments() {
        for ok in ["discord", "win-tools", "a.b_c-1"] {
            assert!(is_valid_plugin_id(ok), "{ok}");
        }
        for bad in ["", "..", "../x", "a/b", "a\\b", ".hidden", "Discord", "c:x"] {
            assert!(!is_valid_plugin_id(bad), "{bad}");
        }
    }

    #[test]
    fn atomic_write_replaces_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.json");
        atomic_write_text(path.clone(), "old").unwrap();
        atomic_write_text(path.clone(), "new").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temp files left");
    }

    #[test]
    fn atomic_writes_from_many_threads_leave_one_whole_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("approved-clients.json");
        let texts: Vec<String> = (0..8).map(|i| format!("[{}]", i.to_string().repeat(10_000))).collect();
        std::thread::scope(|s| {
            for t in &texts {
                let path = path.clone();
                s.spawn(move || {
                    for _ in 0..20 {
                        atomic_write_text(path.clone(), t).unwrap();
                    }
                });
            }
        });
        let last = std::fs::read_to_string(&path).unwrap();
        assert!(texts.contains(&last), "the file is one writer's whole text");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "no temp files left");
    }

    #[test]
    fn backups_are_throttled_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let count = || std::fs::read_dir(dir.path()).unwrap().count();
        backup_previous(dir.path(), "profiles", "v0", 1_000).unwrap();
        backup_previous(dir.path(), "profiles", "v1", 2_000).unwrap();
        assert_eq!(count(), 1, "second backup inside the interval is skipped");
        for i in 1..=15u128 {
            backup_previous(dir.path(), "profiles", "v", 1_000 + i * BACKUP_INTERVAL_MS).unwrap();
        }
        assert_eq!(count(), MAX_BACKUPS);
        // Other stems are pruned independently.
        backup_previous(dir.path(), "settings", "s", 1).unwrap();
        assert_eq!(count(), MAX_BACKUPS + 1);
        let oldest_kept = format!("profiles.{}.json", 1_000 + 6 * BACKUP_INTERVAL_MS);
        assert!(dir.path().join(oldest_kept).exists());
    }
}
