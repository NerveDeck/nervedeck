//! Export and import of overlay and deck profiles, as one JSON file:
//!
//! ```json
//! { "format": "nervedeck-profiles", "version": 1, "kind": "overlay", "profiles": [ <profile>, … ],
//!   "plugins": [ { "id": "spotify", "name": "Spotify" }, … ] }
//! ```
//!
//! The same file is a shared profile (one) or a backup (every profile of a kind). `plugins`
//! names the plugins the profiles use, so the importing app can install those it lacks;
//! files from before it have none and still import.
//!
//! Import adds the file's profiles next to the existing ones and never replaces any:
//!   - every profile, item and workflow step gets a fresh id. Item ids are plugin instance
//!     ids and global, so re-importing your own export must not reuse them.
//!   - links between imported profiles follow the new ids; a link to a profile that is
//!     neither imported nor here is cleared.
//!   - a keybind already used here (or twice in the file) is dropped, and a name already
//!     used gets " (imported)" (" (imported 2)", … when that is taken too).
//!   - a deck profile must keep folders one level deep.

use anyhow::{bail, ensure, Result};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};

pub const FORMAT: &str = "nervedeck-profiles";
pub const VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Overlay,
    Deck,
}

impl Kind {
    pub fn parse(s: &str) -> Result<Self> {
        match s {
            "overlay" => Ok(Kind::Overlay),
            "deck" => Ok(Kind::Deck),
            other => bail!("unknown profile kind {other:?}"),
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Overlay => "overlay",
            Kind::Deck => "deck",
        }
    }
    /// The key that holds a profile's (and a folder's) items.
    pub fn items_key(self) -> &'static str {
        match self {
            Kind::Overlay => "items",
            Kind::Deck => "slices",
        }
    }
    fn id_prefix(self) -> (&'static str, &'static str) {
        match self {
            Kind::Overlay => ("p", "item"),
            Kind::Deck => ("deck", "slice"),
        }
    }
}

/// Where an exported tile carries its OpenAction plugin's settings (`kind.inputs.<this>`).
pub const OA_SETTINGS: &str = "sd_settings";

/// Call `f` on every tile (overlay item or deck slice) of a profile, folders at any depth included.
pub fn for_each_tile(profile: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    fn walk(list: &mut Value, f: &mut dyn FnMut(&mut Value)) {
        for tile in list.as_array_mut().into_iter().flatten() {
            if !tile.is_object() {
                continue;
            }
            f(tile);
            for key in ["items", "slices"] {
                if tile["kind"][key].is_array() {
                    walk(&mut tile["kind"][key], f);
                }
            }
        }
    }
    for key in ["items", "slices"] {
        if profile[key].is_array() {
            walk(&mut profile[key], f);
        }
    }
}

/// A plugin an export file's profiles use.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct PluginRef {
    pub id: String,
    #[serde(default)]
    pub name: String,
}

/// The export file for `profiles` (full trees, in list order) and the plugins they use.
pub fn bundle(kind: Kind, profiles: Vec<Value>, plugins: Vec<PluginRef>) -> Value {
    json!({ "format": FORMAT, "version": VERSION, "kind": kind.as_str(), "profiles": profiles, "plugins": plugins })
}

/// Every `plugin` and `action_type` named anywhere in `profiles` (items, folders,
/// workflow steps), for working out which plugins an export needs.
pub fn referenced_actions(profiles: &[Value]) -> (BTreeSet<String>, BTreeSet<String>) {
    fn walk(v: &Value, plugins: &mut BTreeSet<String>, actions: &mut BTreeSet<String>) {
        match v {
            Value::Object(map) => {
                for (k, child) in map {
                    match (k.as_str(), child.as_str()) {
                        ("plugin", Some(id)) if !id.is_empty() => {
                            plugins.insert(id.to_owned());
                        }
                        ("action_type", Some(id)) if !id.is_empty() => {
                            actions.insert(id.to_owned());
                        }
                        _ => walk(child, plugins, actions),
                    }
                }
            }
            Value::Array(list) => list.iter().for_each(|c| walk(c, plugins, actions)),
            _ => {}
        }
    }
    let (mut plugins, mut actions) = (BTreeSet::new(), BTreeSet::new());
    profiles.iter().for_each(|p| walk(p, &mut plugins, &mut actions));
    (plugins, actions)
}

/// The kind of profiles an export file holds, so an import lands on the right page
/// whichever one it was started from.
pub fn file_kind(text: &str) -> Result<Kind> {
    let file: Value = serde_json::from_str(text).map_err(|e| anyhow::anyhow!("this isn't a NerveDeck profiles file ({e})"))?;
    ensure!(file["format"] == FORMAT, "this isn't a NerveDeck profiles file");
    Kind::parse(file["kind"].as_str().unwrap_or_default())
}

/// What an import did, for the message the app shows.
#[derive(Debug, Default, Clone, serde::Serialize, PartialEq)]
pub struct ImportReport {
    /// Names of the imported profiles, in order.
    pub imported: Vec<String>,
    /// Their new ids, in the same order.
    pub ids: Vec<String>,
    /// Profiles whose keybind was dropped because it was already in use.
    pub keybinds_dropped: Vec<String>,
    /// Links to a profile that wasn't in the file or here, now cleared.
    pub links_cleared: usize,
    /// The kind the profiles were added to.
    pub kind: String,
    /// The plugins the file says its profiles use.
    pub plugins: Vec<PluginRef>,
    /// Registry profiles: labels of the items left out (not for this OS, or not runnable here).
    pub skipped: Vec<String>,
    /// Registry profiles: the plugins it uses that still need their setup run.
    pub setup: Vec<PluginRef>,
}

/// What the app already has, so imported profiles don't clash with it.
#[derive(Default)]
pub struct Existing {
    pub ids: HashSet<String>,
    pub names: HashSet<String>,
    /// Every keybind's `inputs`, sorted.
    pub keybinds: Vec<Vec<String>>,
}

impl Existing {
    /// From an index (`{ global_keybind?, profiles: [{ id, name, keybind? }] }`).
    pub fn from_index(index: &Value) -> Self {
        let mut e = Existing::default();
        if let Some(k) = keybind_inputs(&index["global_keybind"]) {
            e.keybinds.push(k);
        }
        for p in index["profiles"].as_array().into_iter().flatten() {
            if let Some(id) = p["id"].as_str() {
                e.ids.insert(id.to_owned());
            }
            if let Some(name) = p["name"].as_str() {
                e.names.insert(name.to_owned());
            }
            if let Some(k) = keybind_inputs(&p["keybind"]) {
                e.keybinds.push(k);
            }
        }
        e
    }
}

fn keybind_inputs(keybind: &Value) -> Option<Vec<String>> {
    let mut inputs: Vec<String> = keybind["inputs"].as_array()?.iter().filter_map(|i| i.as_str().map(str::to_owned)).collect();
    if inputs.is_empty() {
        return None;
    }
    inputs.sort();
    Some(inputs)
}

/// Parse an export file of `kind` and make its profiles ready to save next to `existing`.
/// `stamp` makes the new ids unique (the caller passes the time).
pub fn prepare_import(kind: Kind, text: &str, existing: &Existing, stamp: u128) -> Result<(Vec<Value>, ImportReport)> {
    let file: Value = serde_json::from_str(text).map_err(|e| anyhow::anyhow!("this isn't a NerveDeck profiles file ({e})"))?;
    ensure!(file["format"] == FORMAT, "this isn't a NerveDeck profiles file");
    let version = file["version"].as_u64().unwrap_or(0);
    ensure!(version >= 1 && version <= VERSION, "this file is from a newer NerveDeck (format {version}); update the app first");
    let file_kind = file["kind"].as_str().unwrap_or_default();
    if file_kind != kind.as_str() {
        bail!("this file has {file_kind} profiles; import it on the {} page", if file_kind == "deck" { "Deck" } else { "Overlay" });
    }
    let mut profiles: Vec<Value> = file["profiles"].as_array().cloned().unwrap_or_default();
    profiles.retain(Value::is_object);
    ensure!(!profiles.is_empty(), "the file has no profiles");

    let (profile_prefix, item_prefix) = kind.id_prefix();
    let mut counter = 0u64;
    let mut fresh = |prefix: &str| {
        counter += 1;
        format!("{prefix}-i{stamp:x}-{counter:x}")
    };

    // New profile ids first, so links can follow them.
    let id_map: HashMap<String, String> = profiles
        .iter()
        .filter_map(|p| p["id"].as_str().map(str::to_owned))
        .map(|old| (old, fresh(profile_prefix)))
        .collect();

    let mut report = ImportReport { kind: kind.as_str().into(), ..Default::default() };
    report.plugins = serde_json::from_value::<Vec<PluginRef>>(file["plugins"].clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| !p.id.is_empty())
        .collect();
    let mut keybinds = existing.keybinds.clone();
    let mut names = existing.names.clone();
    let key = kind.items_key();

    for p in profiles.iter_mut() {
        let new_id = p["id"].as_str().and_then(|old| id_map.get(old).cloned()).unwrap_or_else(|| fresh(profile_prefix));
        p["id"] = json!(new_id);
        report.ids.push(new_id.clone());

        let mut name = p["name"].as_str().unwrap_or_default().trim().to_owned();
        if name.is_empty() {
            name = "Imported".into();
        }
        if names.contains(&name) {
            // "Main (imported)", then "Main (imported 2)", … : importing the same file again never
            // gives two profiles one name.
            let base = name;
            name = format!("{base} (imported)");
            let mut n = 2;
            while names.contains(&name) {
                name = format!("{base} (imported {n})");
                n += 1;
            }
        }
        names.insert(name.clone());
        p["name"] = json!(name);

        if let Some(inputs) = keybind_inputs(&p["keybind"]) {
            if keybinds.contains(&inputs) {
                p["keybind"] = Value::Null;
                report.keybinds_dropped.push(name.clone());
            } else {
                keybinds.push(inputs);
            }
        }

        renew_tree(&mut p[key], key, item_prefix, &mut fresh, &id_map, &existing.ids, &mut report.links_cleared);
        if kind == Kind::Deck {
            crate::deck::check_folder_depth(p).map_err(|e| anyhow::anyhow!("deck profile '{name}': {e}"))?;
        }
        report.imported.push(name);
    }
    Ok((profiles, report))
}

/// Fresh ids for every item (and step) of a ring at any folder depth; links remapped.
fn renew_tree(
    items: &mut Value,
    key: &str,
    prefix: &str,
    fresh: &mut dyn FnMut(&str) -> String,
    id_map: &HashMap<String, String>,
    existing: &HashSet<String>,
    links_cleared: &mut usize,
) {
    for item in items.as_array_mut().into_iter().flatten() {
        if !item.is_object() {
            continue;
        }
        item["id"] = json!(fresh(prefix));
        let kind = &mut item["kind"];
        for steps in ["actions", "toggles"] {
            for step in kind[steps].as_array_mut().into_iter().flatten() {
                if step.is_object() {
                    step["cid"] = json!(fresh("step"));
                }
            }
        }
        if let Some(target) = kind["profile_id"].as_str().map(str::to_owned) {
            if let Some(new) = id_map.get(&target) {
                kind["profile_id"] = json!(new);
            } else if !existing.contains(&target) {
                kind["profile_id"] = Value::Null;
                *links_cleared += 1;
            }
        }
        if kind[key].is_array() {
            renew_tree(&mut kind[key], key, prefix, fresh, id_map, existing, links_cleared);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(items: &Value, key: &str, out: &mut Vec<String>) {
        for i in items.as_array().into_iter().flatten() {
            out.push(i["id"].as_str().unwrap().to_owned());
            for s in i["kind"]["actions"].as_array().into_iter().flatten() {
                out.push(s["cid"].as_str().unwrap().to_owned());
            }
            ids(&i["kind"][key], key, out);
        }
    }

    fn overlay_file() -> String {
        bundle(
            Kind::Overlay,
            vec![
                json!({"id": "p-a", "name": "Main", "keybind": {"inputs": ["k:32", "k:17"], "mode": "hold"}, "items": [
                    {"id": "i1", "label": "Go", "key": "k:49", "kind": {"type": "link", "profile_id": "p-b"}},
                    {"id": "f", "kind": {"type": "folder", "items": [
                        {"id": "g", "kind": {"type": "folder", "items": [{"id": "deep", "kind": {"type": "multi", "actions": [{"cid": "s1"}]}}]}},
                    ]}},
                    {"id": "gone", "kind": {"type": "link", "profile_id": "p-missing"}},
                    {"id": "kept", "kind": {"type": "link", "profile_id": "p-here"}},
                ]}),
                json!({"id": "p-b", "name": "Code", "keybind": {"inputs": ["k:113"]}, "items": []}),
            ],
            vec![PluginRef { id: "spotify".into(), name: "Spotify".into() }],
        )
        .to_string()
    }

    #[test]
    fn walks_tiles_at_every_depth_of_both_kinds() {
        let mut overlay = json!({"items": [{"id": "a", "kind": {"type": "folder", "items": [{"id": "b", "kind": {}}]}}]});
        let mut deck = json!({"slices": [{"id": "c", "kind": {"type": "folder", "slices": [{"id": "d", "kind": {}}]}}]});
        let mut seen = Vec::new();
        for p in [&mut overlay, &mut deck] {
            for_each_tile(p, &mut |t| seen.push(t["id"].as_str().unwrap().to_owned()));
        }
        assert_eq!(seen, ["a", "b", "c", "d"]);
    }

    #[test]
    fn import_renews_every_id_and_follows_links() {
        let existing = Existing { ids: ["p-a".into(), "p-here".into(), "i1".into()].into(), ..Default::default() };
        let (profiles, report) = prepare_import(Kind::Overlay, &overlay_file(), &existing, 0xabc).unwrap();
        assert_eq!(report.imported, vec!["Main", "Code"]);
        assert_eq!(report.kind, "overlay");
        assert_eq!(report.plugins, vec![PluginRef { id: "spotify".into(), name: "Spotify".into() }]);
        let (a, b) = (&profiles[0], &profiles[1]);
        assert!(a["id"].as_str().unwrap().starts_with("p-iabc-"));
        assert_ne!(a["id"], "p-a", "importing your own export must not overwrite the original");
        assert_eq!(a["items"][0]["kind"]["profile_id"], b["id"], "a link to an imported profile follows its new id");
        assert_eq!(a["items"][3]["kind"]["profile_id"], "p-here", "a link to a profile that's here stays");
        assert!(a["items"][2]["kind"]["profile_id"].is_null());
        assert_eq!(report.links_cleared, 1);
        assert_eq!(a["items"][0]["key"], "k:49", "everything else is kept");

        let mut all = vec![];
        ids(&a["items"], "items", &mut all);
        assert_eq!(all.len(), 7, "items at every depth and their steps");
        assert!(all.iter().all(|id| id.contains("-iabc-")), "{all:?}");
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len(), "no id twice");
    }

    #[test]
    fn import_drops_clashing_keybinds_and_renames_clashing_names() {
        let index = json!({"global_keybind": {"inputs": ["k:113"]}, "profiles": [
            {"id": "x", "name": "Main", "keybind": {"inputs": ["k:17", "k:32"]}},
        ]});
        let (profiles, report) = prepare_import(Kind::Overlay, &overlay_file(), &Existing::from_index(&index), 1).unwrap();
        assert!(profiles[0]["keybind"].is_null(), "Ctrl+Space is taken (in any order)");
        assert!(profiles[1]["keybind"].is_null(), "F2 is the global keybind");
        assert_eq!(report.keybinds_dropped, vec!["Main (imported)", "Code"]);
        assert_eq!(profiles[0]["name"], "Main (imported)");
    }

    #[test]
    fn import_refuses_other_files() {
        let e = Existing::default();
        assert!(prepare_import(Kind::Deck, &overlay_file(), &e, 1).unwrap_err().to_string().contains("Overlay page"));
        assert!(prepare_import(Kind::Overlay, "{}", &e, 1).is_err());
        assert!(prepare_import(Kind::Overlay, "not json", &e, 1).is_err());
        let newer = json!({"format": FORMAT, "version": 99, "kind": "overlay", "profiles": [{}]}).to_string();
        assert!(prepare_import(Kind::Overlay, &newer, &e, 1).unwrap_err().to_string().contains("newer"));
        let empty = bundle(Kind::Overlay, vec![], vec![]).to_string();
        assert!(prepare_import(Kind::Overlay, &empty, &e, 1).is_err());
    }

    #[test]
    fn deck_import_keeps_folders_one_level_deep() {
        let ok = bundle(Kind::Deck, vec![json!({"id": "deck-1", "name": "Stream", "slices": [
            {"id": "s1", "kind": {"type": "folder", "slices": [{"id": "s2", "kind": {"type": "key"}}]}},
        ]})], vec![]);
        let (p, _) = prepare_import(Kind::Deck, &ok.to_string(), &Existing::default(), 2).unwrap();
        assert!(p[0]["id"].as_str().unwrap().starts_with("deck-i2-"));
        assert!(p[0]["slices"][0]["kind"]["slices"][0]["id"].as_str().unwrap().starts_with("slice-i2-"));
        let deep = bundle(Kind::Deck, vec![json!({"id": "d", "name": "X", "slices": [
            {"id": "s1", "kind": {"type": "folder", "slices": [{"id": "s2", "kind": {"type": "folder", "slices": []}}]}},
        ]})], vec![]);
        assert!(prepare_import(Kind::Deck, &deep.to_string(), &Existing::default(), 2).is_err());
    }

    #[test]
    fn referenced_actions_walks_folders_and_steps() {
        let p = json!({"items": [
            {"kind": {"type": "key", "plugin": "obs", "action_type": "obs-scene-1"}},
            {"kind": {"type": "folder", "items": [
                {"kind": {"type": "multi", "actions": [{"action_type": "launch"}, {"action_type": "spotify-play-2"}]}},
            ]}},
            {"kind": {"type": "link", "plugin": null}},
        ]});
        let (plugins, actions) = referenced_actions(&[p]);
        assert_eq!(plugins.into_iter().collect::<Vec<_>>(), ["obs"]);
        assert_eq!(actions.into_iter().collect::<Vec<_>>(), ["launch", "obs-scene-1", "spotify-play-2"]);
    }

    #[test]
    fn file_kind_reads_the_files_kind() {
        assert_eq!(file_kind(&overlay_file()).unwrap(), Kind::Overlay);
        assert!(file_kind("{}").is_err());
    }

    /// What the app's index holds after saving `profiles` (as the commands do), for the next import.
    fn index_of(existing: &Value, profiles: &[Value]) -> Value {
        let mut list = existing["profiles"].as_array().cloned().unwrap_or_default();
        list.extend(profiles.iter().map(|p| json!({"id": p["id"], "name": p["name"], "keybind": p["keybind"]})));
        json!({"profiles": list})
    }

    #[test]
    fn single_share_round_trips_into_a_new_app() {
        // Share one profile: the file holds just it; a fresh app takes it as it was, with new ids.
        let file = bundle(Kind::Overlay, vec![json!({"id": "p-a", "name": "Main", "keybind": {"inputs": ["k:32", "k:17"]},
            "items": [{"id": "i1", "label": "Play", "icon": "play", "kind": {"type": "key", "plugin": "spotify", "action_type": "spotify-play",
                "inputs": {"sd_settings": {"volume": 3}}}}]})], vec![PluginRef { id: "spotify".into(), name: "Spotify".into() }]);
        let text = serde_json::to_string_pretty(&file).unwrap();
        assert_eq!(file_kind(&text).unwrap(), Kind::Overlay);
        let (p, report) = prepare_import(Kind::Overlay, &text, &Existing::default(), 7).unwrap();
        assert_eq!(report.imported, ["Main"]);
        assert!(report.keybinds_dropped.is_empty());
        assert_eq!(p[0]["keybind"]["inputs"], json!(["k:32", "k:17"]), "a free keybind is kept");
        let item = &p[0]["items"][0];
        assert_eq!((item["label"].as_str(), item["icon"].as_str()), (Some("Play"), Some("play")));
        assert_eq!(item["kind"]["inputs"]["sd_settings"]["volume"], 3, "tile settings travel in the item");
    }

    #[test]
    fn backup_reimported_twice_keeps_every_profile_apart() {
        // Backup every profile, then load it back twice on the same app: nothing is replaced,
        // no id or name repeats, keybinds stay with the originals, links stay inside each copy.
        let app = json!({"profiles": [
            {"id": "p-a", "name": "Main", "keybind": {"inputs": ["k:17", "k:32"]}},
            {"id": "p-b", "name": "Code", "keybind": {"inputs": ["k:113"]}},
        ]});
        let text = overlay_file();
        let (first, r1) = prepare_import(Kind::Overlay, &text, &Existing::from_index(&app), 1).unwrap();
        let app = index_of(&app, &first);
        let (second, r2) = prepare_import(Kind::Overlay, &text, &Existing::from_index(&app), 2).unwrap();
        let app = index_of(&app, &second);

        assert_eq!(r1.imported, ["Main (imported)", "Code (imported)"]);
        assert_eq!(r2.imported, ["Main (imported 2)", "Code (imported 2)"]);
        assert_eq!(r1.keybinds_dropped.len(), 2, "the originals keep their keybinds");
        let names: Vec<_> = app["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names.iter().collect::<HashSet<_>>().len(), 6, "{names:?}");
        let mut all = vec![];
        for p in first.iter().chain(&second) {
            all.push(p["id"].as_str().unwrap().to_owned());
            ids(&p["items"], "items", &mut all);
        }
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len(), "no id twice across both imports");
        assert_eq!(first[0]["items"][0]["kind"]["profile_id"], first[1]["id"]);
        assert_eq!(second[0]["items"][0]["kind"]["profile_id"], second[1]["id"]);
    }

    #[test]
    fn deck_backup_round_trips_folders_and_dial_slots() {
        let file = bundle(Kind::Deck, vec![
            json!({"id": "deck-1", "name": "Stream", "slices": [
                {"id": "s1", "kind": {"type": "folder", "slices": [{"id": "s2", "kind": {"type": "key", "action_type": "launch"}}]}},
                {"id": "s3", "kind": {"type": "dial_slot", "layout": "stack", "slices": [
                    {"id": "d1", "kind": {"type": "dial", "action_type": "volume"}},
                    {"id": "d2", "kind": {"type": "dial", "action_type": "brightness"}},
                ]}},
                {"id": "s4", "kind": {"type": "link", "profile_id": "deck-2"}},
            ]}),
            json!({"id": "deck-2", "name": "Edit", "slices": []}),
        ], vec![]);
        let (p, report) = prepare_import(Kind::Deck, &file.to_string(), &Existing::default(), 3).unwrap();
        assert_eq!(report.imported, ["Stream", "Edit"]);
        let slot = &p[0]["slices"][1]["kind"];
        assert_eq!(slot["layout"], "stack");
        let cells: Vec<_> = slot["slices"].as_array().unwrap().iter().map(|c| c["id"].as_str().unwrap()).collect();
        assert!(cells.iter().all(|id| id.starts_with("slice-i3-")), "a dial slot's actions get new ids: {cells:?}");
        assert_eq!(slot["slices"][1]["kind"]["action_type"], "brightness");
        assert_eq!(p[0]["slices"][2]["kind"]["profile_id"], p[1]["id"]);
        assert!(prepare_import(Kind::Overlay, &file.to_string(), &Existing::default(), 3).unwrap_err().to_string().contains("Deck page"));
    }
}
