//! Overlay storage, separate from the deck's split files (the two share only the
//! action catalog):
//!
//!   overlay/index.json           — default profile, global keybind, and one
//!                               summary per profile (id, name, icon, keybind,
//!                               auto_open, assistant), in list order
//!   overlay/profiles/<id>.json   — one full profile tree per file
//!
//! The backend reads only the index at startup; profile trees load on demand.

use anyhow::{Context, Result};
use log::info;
use serde_json::Value;
use std::path::{Path, PathBuf};

use crate::config::{atomic_write_text, backup_before_write, config_dir, read_or_default};

pub const OVERLAY_DIR: &str = "overlay";
const INDEX_FILE: &str = "index.json";
const PROFILES_DIR: &str = "profiles";

pub const DEFAULT_OVERLAY_INDEX: &str = include_str!("../defaults/overlay/index.json");
pub const DEFAULT_OVERLAY_PROFILE: &str = include_str!("../defaults/overlay/profiles/quick-actions.json");

/// Profile fields mirrored into the index so startup never opens a profile file.
const SUMMARY_KEYS: [&str; 6] = ["id", "name", "icon", "keybind", "auto_open", "assistant"];

/// `%APPDATA%\NerveDeck\overlay`, with its `profiles` subdirectory created if missing.
pub fn overlay_dir() -> Result<PathBuf> {
    let dir = config_dir()?.join(OVERLAY_DIR);
    std::fs::create_dir_all(dir.join(PROFILES_DIR))
        .with_context(|| format!("failed to create overlay dir {dir:?}"))?;
    Ok(dir)
}

/// Profile ids become file names: ASCII letters, digits, `-`, `_`.
pub fn is_valid_profile_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn profile_path(dir: &Path, id: &str) -> Result<PathBuf> {
    anyhow::ensure!(is_valid_profile_id(id), "invalid overlay profile id {id:?}");
    Ok(dir.join(PROFILES_DIR).join(format!("{id}.json")))
}

fn write_json(path: PathBuf, value: &Value) -> Result<()> {
    atomic_write_text(path, &serde_json::to_string_pretty(value)?)
}

/// Seed the shipped profile + index on a true first run (no index yet).
pub fn ensure_overlay_seeded() -> Result<()> {
    seed_in(&overlay_dir()?)
}

fn seed_in(dir: &Path) -> Result<()> {
    if dir.join(INDEX_FILE).exists() {
        return Ok(());
    }
    std::fs::create_dir_all(dir.join(PROFILES_DIR))?;
    let seed = crate::config::localize_seed(DEFAULT_OVERLAY_PROFILE);
    let profile: Value = serde_json::from_str(&seed)?;
    let id = profile["id"].as_str().unwrap_or_default();
    atomic_write_text(profile_path(dir, id)?, &seed)?;
    // Index last: its presence marks the seed complete.
    atomic_write_text(dir.join(INDEX_FILE), DEFAULT_OVERLAY_INDEX)?;
    info!("Seeded overlay storage");
    Ok(())
}

pub fn read_overlay_index() -> Result<Value> {
    read_index_in(&overlay_dir()?)
}

fn read_index_in(dir: &Path) -> Result<Value> {
    let text = read_or_default(dir.join(INDEX_FILE), DEFAULT_OVERLAY_INDEX)?;
    serde_json::from_str(&text).context("failed to parse overlay index")
}

pub fn read_overlay_profile(id: &str) -> Result<Value> {
    read_profile_in(&overlay_dir()?, id)
}

fn read_profile_in(dir: &Path, id: &str) -> Result<Value> {
    let path = profile_path(dir, id)?;
    let text = std::fs::read_to_string(&path).with_context(|| format!("failed to read {path:?}"))?;
    serde_json::from_str(&text).with_context(|| format!("failed to parse {path:?}"))
}

/// Replace the index (profile order, default profile, global keybind).
pub fn write_overlay_index(index: &Value) -> Result<()> {
    let dir = overlay_dir()?;
    backup_before_write("overlay-index", std::fs::read_to_string(dir.join(INDEX_FILE)).ok());
    write_index_in(&dir, index)
}

fn write_index_in(dir: &Path, index: &Value) -> Result<()> {
    anyhow::ensure!(index["profiles"].is_array(), "overlay index needs a profiles array");
    write_json(dir.join(INDEX_FILE), index)
}

/// Write a profile tree and mirror its summary into the index (appended when
/// new). Returns the updated index.
pub fn write_overlay_profile(profile: &Value) -> Result<Value> {
    let dir = overlay_dir()?;
    if let Some(id) = profile["id"].as_str().filter(|id| is_valid_profile_id(id)) {
        backup_before_write(
            &format!("overlay-profile-{id}"),
            std::fs::read_to_string(profile_path(&dir, id)?).ok(),
        );
    }
    write_profile_in(&dir, profile)
}

fn write_profile_in(dir: &Path, profile: &Value) -> Result<Value> {
    let id = profile["id"].as_str().unwrap_or_default();
    write_json(profile_path(dir, id)?, profile)?;
    let summary: serde_json::Map<String, Value> = SUMMARY_KEYS
        .iter()
        .map(|k| (k.to_string(), profile.get(*k).cloned().unwrap_or(Value::Null)))
        .collect();
    let mut index = read_index_in(dir)?;
    let entries = index["profiles"].as_array_mut().context("overlay index needs a profiles array")?;
    match entries.iter_mut().find(|e| e["id"].as_str() == Some(id)) {
        Some(entry) => *entry = Value::Object(summary),
        None => entries.push(Value::Object(summary)),
    }
    write_index_in(dir, &index)?;
    Ok(index)
}

/// Delete a profile file and its index entry; a deleted default falls back to
/// the first remaining profile. Returns the updated index.
pub fn delete_overlay_profile(id: &str) -> Result<Value> {
    let dir = overlay_dir()?;
    let path = profile_path(&dir, id)?;
    backup_before_write(&format!("overlay-profile-{id}"), std::fs::read_to_string(&path).ok());
    delete_profile_in(&dir, id)
}

fn delete_profile_in(dir: &Path, id: &str) -> Result<Value> {
    let path = profile_path(dir, id)?;
    if path.exists() {
        std::fs::remove_file(&path).with_context(|| format!("failed to delete {path:?}"))?;
    }
    let mut index = read_index_in(dir)?;
    if let Some(entries) = index["profiles"].as_array_mut() {
        entries.retain(|e| e["id"].as_str() != Some(id));
    }
    if index["default_profile"].as_str() == Some(id) {
        index["default_profile"] = index["profiles"][0]["id"].clone();
    }
    write_index_in(dir, &index)?;
    Ok(index)
}

/// One armed overlay keybind: the global keybind (`profile_id: None`, opens the
/// auto-open match or the default profile) or a profile's own keybind.
#[derive(Debug, Clone, PartialEq)]
pub struct OverlayTrigger {
    pub profile_id: Option<String>,
    /// Input ids that must all be held: `k:<vk>`, `m:<button>` or `h:...`.
    pub inputs: Vec<String>,
    pub toggle: bool,
}

fn parse_keybind(keybind: &Value, profile_id: Option<String>) -> Option<OverlayTrigger> {
    let inputs: Vec<String> = keybind["inputs"]
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    (!inputs.is_empty()).then(|| OverlayTrigger {
        profile_id,
        inputs,
        toggle: keybind["mode"].as_str() != Some("hold"),
    })
}

/// Every keybind in the index, global first.
pub fn overlay_triggers(index: &Value) -> Vec<OverlayTrigger> {
    let global = parse_keybind(&index["global_keybind"], None);
    let profiles = index["profiles"].as_array().into_iter().flatten().filter_map(|p| {
        parse_keybind(&p["keybind"], Some(p["id"].as_str()?.to_owned()))
    });
    global.into_iter().chain(profiles).collect()
}

/// The profile the global keybind opens: the profile whose auto-open rule matches the
/// foreground window best (`auto_open::pick`), else the default profile.
pub fn pick_overlay_profile(index: &Value, ctx: &crate::auto_open::Context) -> Option<String> {
    crate::auto_open::pick(index["profiles"].as_array().into_iter().flatten(), ctx)
        .and_then(|p| p["id"].as_str())
        .or_else(|| index["default_profile"].as_str())
        .map(str::to_owned)
}

/// Backspace: back one level in the open overlay.
const BACKSPACE: u32 = 0x08;
/// Keys that can't be an item key: modifiers and the keys the overlay already uses
/// (`RESERVED` in app/src/overlay/runtime/quickkeys.js).
const RESERVED_KEYS: [u32; 12] = [0x10, 0x11, 0x12, 0x5B, 0x5C, 0x1B, 0x0D, 0x08, 0x25, 0x26, 0x27, 0x28];

/// Every key `profile` can use while its overlay is open, as Windows VK codes: its items' own
/// keys (`"key": "k:<vk>"`, at any folder depth), the digits (row and numpad) when items are
/// numbered (`numberKeys` overlay setting), and Backspace. The input backend hides these from
/// other apps while the overlay is open. Same rules as app/src/overlay/runtime/quickkeys.js.
pub fn overlay_keys(profile: &Value, number_keys: bool) -> Vec<u32> {
    fn walk(items: &Value, out: &mut Vec<u32>) {
        for item in items.as_array().into_iter().flatten() {
            let vk = item["key"].as_str().and_then(|k| k.strip_prefix("k:")).and_then(|n| n.parse::<u32>().ok());
            if let Some(vk) = vk.filter(|vk| !RESERVED_KEYS.contains(vk)) {
                // A digit works from the row and the numpad alike.
                let row = if (0x60..=0x69).contains(&vk) { vk - 0x30 } else { vk };
                out.push(row);
                if (0x30..=0x39).contains(&row) {
                    out.push(row + 0x30);
                }
            }
            if item["kind"]["type"] == "folder" {
                walk(&item["kind"]["items"], out);
            }
        }
    }
    let mut keys = vec![BACKSPACE];
    if number_keys {
        keys.extend((0x30..=0x39).chain(0x60..=0x69));
    }
    walk(&profile["items"], &mut keys);
    keys.sort_unstable();
    keys.dedup();
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overlay_keys_cover_item_keys_at_any_depth_and_the_digits() {
        let profile = json!({"items": [
            {"id": "a", "key": "k:65", "kind": {"type": "key"}},
            {"id": "f", "kind": {"type": "folder", "items": [
                {"id": "g", "kind": {"type": "folder", "items": [{"id": "deep", "key": "k:112", "kind": {"type": "key"}}]}},
                {"id": "n", "key": "k:99", "kind": {"type": "key"}},
            ]}},
            {"id": "x", "key": "k:13", "kind": {"type": "key"}},
            {"id": "m", "key": "m:middle", "kind": {"type": "key"}},
        ]});
        let numbered = overlay_keys(&profile, true);
        for vk in [0x08, 0x30, 0x39, 0x60, 0x69, 65, 112] {
            assert!(numbered.contains(&vk), "missing {vk:#x}");
        }
        let plain = overlay_keys(&profile, false);
        assert_eq!(plain, vec![0x08, 0x33, 65, 0x63, 112], "Num 3 counts as 3 too; Enter and mouse ids are no item keys");
    }

    fn collect_items<'a>(items: &'a Value, out: &mut Vec<&'a Value>) {
        for item in items.as_array().into_iter().flatten() {
            out.push(item);
            collect_items(&item["kind"]["items"], out);
        }
    }

    #[test]
    fn seed_is_one_default_profile_with_one_folder() {
        let index: Value = serde_json::from_str(DEFAULT_OVERLAY_INDEX).unwrap();
        let profile: Value = serde_json::from_str(DEFAULT_OVERLAY_PROFILE).unwrap();
        assert_eq!(index["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(index["default_profile"], profile["id"]);
        assert_eq!(index["profiles"][0]["id"], profile["id"]);
        let mut items = Vec::new();
        collect_items(&profile["items"], &mut items);
        let folders = items.iter().filter(|i| i["kind"]["type"] == "folder").count();
        assert_eq!(folders, 1);
        let mut ids: Vec<_> = items.iter().map(|i| i["id"].as_str().unwrap()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), items.len(), "item ids are unique");
    }

    #[test]
    fn seed_runs_once_and_profile_round_trips_through_index() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        seed_in(dir).unwrap();
        assert_eq!(read_profile_in(dir, "quick-actions").unwrap()["name"], "Quick Actions");

        let profile = json!({ "id": "p-code", "name": "Code", "icon": null,
            "auto_open": { "match": "code.exe", "match_mode": "process" }, "items": [] });
        let index = write_profile_in(dir, &profile).unwrap();
        assert_eq!(index["profiles"][1]["auto_open"]["match"], "code.exe");
        assert!(index["profiles"][1].get("items").is_none(), "index holds summaries only");

        let renamed = json!({ "id": "p-code", "name": "Coding", "items": [] });
        let index = write_profile_in(dir, &renamed).unwrap();
        assert_eq!(index["profiles"].as_array().unwrap().len(), 2);
        assert_eq!(index["profiles"][1]["name"], "Coding");

        // A user-emptied store is never reseeded.
        let index = delete_profile_in(dir, "quick-actions").unwrap();
        assert_eq!(index["default_profile"], "p-code");
        let index = delete_profile_in(dir, "p-code").unwrap();
        assert!(index["default_profile"].is_null());
        seed_in(dir).unwrap();
        assert!(read_index_in(dir).unwrap()["profiles"].as_array().unwrap().is_empty());
    }

    #[test]
    fn triggers_and_auto_open_resolve_from_the_index() {
        let index = json!({
            "default_profile": "main",
            "global_keybind": { "inputs": ["k:17", "k:32"], "mode": "toggle" },
            "profiles": [
                { "id": "main", "keybind": null, "auto_open": null },
                { "id": "code", "keybind": { "inputs": ["m:x1"], "mode": "hold" },
                  "auto_open": { "match": "Code.exe", "match_mode": "process" } },
                { "id": "yt", "keybind": { "inputs": [] },
                  "auto_open": { "match": "youtube", "match_mode": "title" } }
            ]
        });
        let triggers = overlay_triggers(&index);
        assert_eq!(triggers.len(), 2, "empty keybinds are skipped");
        assert_eq!(triggers[0], OverlayTrigger { profile_id: None, inputs: vec!["k:17".into(), "k:32".into()], toggle: true });
        assert_eq!(triggers[1].profile_id.as_deref(), Some("code"));
        assert!(!triggers[1].toggle);

        let pick = |process: Option<&str>, title: Option<&str>| {
            let mut s = nervedeck_events::Snapshot::new();
            if let Some(p) = process {
                s.insert("core.window.app".into(), json!(p));
            }
            if let Some(t) = title {
                s.insert("core.window.title".into(), json!(t));
            }
            pick_overlay_profile(&index, &crate::auto_open::Context { signals: Some(&s), pointer: None })
        };
        assert_eq!(pick(Some("code.exe"), None).as_deref(), Some("code"));
        assert_eq!(pick(Some("chrome.exe"), Some("Music - YouTube")).as_deref(), Some("yt"));
        assert_eq!(pick(Some("chrome.exe"), Some("Docs")).as_deref(), Some("main"));
        assert_eq!(pick(None, None).as_deref(), Some("main"));
    }

    #[test]
    fn profile_ids_cannot_escape_the_profiles_dir() {
        for bad in ["", "..", "../x", "a/b", "a\\b", "c:x", "a.json"] {
            assert!(!is_valid_profile_id(bad), "{bad}");
        }
        let tmp = tempfile::tempdir().unwrap();
        assert!(write_profile_in(tmp.path(), &json!({ "id": "../evil" })).is_err());
    }
}
