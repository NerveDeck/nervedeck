//! The one-time move of the old overlay's profiles into the deck's store. **Delete this file in the
//! release after 0.7.0.**
//!
//! Until 0.6.x the radial overlay had files of its own (`overlay/index.json`, `overlay/profiles/<id>.json`).
//! Its profiles are now `radial` ones in `deck_profiles.json`, shown by the radial plugin's device.
//!
//! - Items keep their ids (plugins store each item's settings under them), profiles too unless a
//!   profile of another type has the id already.
//! - A ring has 8 places and a folder 7, its first being Back. What does not fit, and a folder inside a
//!   folder, is left out and named in [`Moved::left_out`].
//! - The files that change are copied first, the `overlay/` folder is never touched, and the marker is
//!   written last: a move that failed half way is done again, and finds what it has moved already.

use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::config::{atomic_write_text, BACKUPS_DIR, DECK_PROFILES_FILE, PLUGIN_DEVICES_FILE, SETTINGS_FILE};
use crate::deck::{profile_type, GRID};
use crate::profile_types::RADIAL_TYPE;

/// `settings.json`: the move is done.
const MARKER: &str = "overlay_moved";
/// Where the files are copied to before they change (in the backups folder).
const COPIES_DIR: &str = "before-0.7.0";
/// The places of a ring, and of a folder in one (the first is Back).
const RING: usize = 8;
const IN_FOLDER: usize = RING - 1;

/// What was moved, and what the ring's device needs of it.
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// The profiles added, by name.
    pub profiles: Vec<String>,
    /// The profile the global shortcut opened when no rule matched.
    pub default_profile: Option<String>,
    /// The global shortcut (`{ inputs, mode, … }`).
    pub keybind: Option<Value>,
    /// What had no place, as lines for the log.
    pub left_out: Vec<String>,
}

/// Move the overlay profiles of the data folder `dir`, unless that was done before or there are none.
/// `keep_device` stores [`Moved::keybind`] and [`Moved::default_profile`] with the ring's device; the
/// move counts as done only when it succeeded.
pub fn run(dir: &Path, keep_device: impl FnOnce(&Moved) -> Result<()>) -> Result<Option<Moved>> {
    let index_file = dir.join("overlay").join("index.json");
    if !index_file.exists() {
        return Ok(None);
    }
    let settings_file = dir.join(SETTINGS_FILE);
    let mut settings: Value = if settings_file.exists() { read_json(&settings_file)? } else { json!({}) };
    anyhow::ensure!(settings.is_object(), "{SETTINGS_FILE} is not an object");
    if settings[MARKER] == true {
        return Ok(None);
    }
    let index = read_json(&index_file)?;
    let deck_file = dir.join(DECK_PROFILES_FILE);
    let deck: Vec<Value> = if deck_file.exists() {
        serde_json::from_value(read_json(&deck_file)?).with_context(|| format!("{DECK_PROFILES_FILE} is not a list"))?
    } else {
        Vec::new()
    };

    let mut unread = Vec::new();
    let mut old = Vec::new();
    for id in index["profiles"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()) {
        // One damaged profile does not hold the others back; its file stays where it is.
        match read_json(&dir.join("overlay").join("profiles").join(format!("{id}.json"))) {
            Ok(p) if p["items"].is_array() => old.push(p),
            Ok(_) => unread.push(format!("profile '{id}': it has no items list")),
            Err(e) => unread.push(format!("profile '{id}': {e:#}")),
        }
    }
    let (deck, mut moved) = convert(&index, &old, deck);
    moved.left_out.splice(0..0, unread);

    copy_first(dir)?;
    atomic_write_text(deck_file, &serde_json::to_string_pretty(&deck)?)?;
    keep_device(&moved)?;
    settings[MARKER] = json!(true);
    atomic_write_text(settings_file, &serde_json::to_string_pretty(&settings)?)?;
    Ok(Some(moved))
}

fn read_json(path: &Path) -> Result<Value> {
    let text = std::fs::read_to_string(path).with_context(|| format!("failed to read {path:?}"))?;
    serde_json::from_str(&text).with_context(|| format!("failed to parse {path:?}"))
}

/// Copy the files the move changes. A copy from an earlier try stays: it is the untouched one.
fn copy_first(dir: &Path) -> Result<()> {
    let to = dir.join(BACKUPS_DIR).join(COPIES_DIR);
    std::fs::create_dir_all(&to).with_context(|| format!("failed to create {to:?}"))?;
    for name in [DECK_PROFILES_FILE, SETTINGS_FILE, PLUGIN_DEVICES_FILE] {
        let (from, copy) = (dir.join(name), to.join(name));
        if from.exists() && !copy.exists() {
            std::fs::copy(&from, &copy).with_context(|| format!("failed to copy {from:?}"))?;
        }
    }
    Ok(())
}

/// `deck` with the overlay profiles `old` (in the order of `index`) added at its end as rings.
pub fn convert(index: &Value, old: &[Value], mut deck: Vec<Value>) -> (Vec<Value>, Moved) {
    let mut moved = Moved::default();
    // Every profile's id first: a link may point at a profile further down the list.
    let types: HashMap<String, String> =
        deck.iter().filter_map(|p| Some((p["id"].as_str()?.to_owned(), profile_type(p).to_owned()))).collect();
    let mut taken: HashSet<String> = types.keys().cloned().collect();
    let mut ids: HashMap<&str, String> = HashMap::new();
    for id in old.iter().filter_map(|p| p["id"].as_str()) {
        // Free, or a ring already: that one is this profile, moved by an earlier try.
        let mine = |c: &String| types.get(c).is_some_and(|t| t == RADIAL_TYPE);
        let new = std::iter::once(id.to_owned())
            .chain((1..).map(|n| if n == 1 { format!("{id}-radial") } else { format!("{id}-radial-{n}") }))
            .find(|c| mine(c) || !taken.contains(c))
            .expect("the names never run out");
        taken.insert(new.clone());
        ids.insert(id, new);
    }

    for p in old {
        let Some(id) = p["id"].as_str().map(|id| ids[id].clone()) else { continue };
        if types.contains_key(&id) {
            continue;
        }
        let name = p["name"].as_str().unwrap_or(&id).to_owned();
        let mut slices = Vec::with_capacity(GRID);
        for (i, item) in list(&p["items"]).iter().enumerate() {
            if i >= RING {
                moved.left_out.push(format!("'{name}': '{}' (a ring has {RING} places)", label(item)));
                continue;
            }
            slices.push(cell(item, &id, &name, &ids, &mut moved.left_out));
        }
        fill(&mut slices, &id);
        deck.push(json!({
            "id": id, "name": name, "icon": p["icon"], "type": RADIAL_TYPE, "tags": [], "show_labels": true,
            "keybind": p["keybind"], "auto_open": p["auto_open"], "assistant": p["assistant"], "slices": slices,
        }));
        moved.profiles.push(name);
    }
    moved.default_profile = index["default_profile"].as_str().and_then(|d| ids.get(d)).cloned();
    moved.keybind = Some(&index["global_keybind"]).filter(|k| k["inputs"].as_array().is_some_and(|i| !i.is_empty())).cloned();
    (deck, moved)
}

fn list(items: &Value) -> &[Value] {
    items.as_array().map(Vec::as_slice).unwrap_or(&[])
}

fn label(item: &Value) -> &str {
    item["label"].as_str().filter(|l| !l.is_empty()).or_else(|| item["id"].as_str()).unwrap_or("?")
}

fn is_folder(item: &Value) -> bool {
    item["kind"]["type"] == "folder"
}

/// An overlay item as a cell of the ring: the same, without its own key and locked angle, a folder's
/// items as its cells and a link to the profile's new id.
fn cell(item: &Value, profile: &str, name: &str, ids: &HashMap<&str, String>, left_out: &mut Vec<String>) -> Value {
    let mut c = item.clone();
    if let Some(o) = c.as_object_mut() {
        o.remove("key");
        o.remove("angle");
    }
    if let Some(new) = item["kind"]["profile_id"].as_str().filter(|_| item["kind"]["type"] == "link").and_then(|to| ids.get(to)) {
        c["kind"]["profile_id"] = json!(new);
    }
    if is_folder(item) {
        let at = format!("{profile}-{}", item["id"].as_str().unwrap_or("folder"));
        let mut slices = vec![json!({ "id": format!("{at}-back"), "label": "Back", "icon": "arrow-left", "show_title": true, "kind": { "type": "back" } })];
        for inner in list(&item["kind"]["items"]) {
            let why = if is_folder(inner) {
                "a folder can't hold a folder".to_owned()
            } else if slices.len() > IN_FOLDER {
                format!("a folder has {IN_FOLDER} places")
            } else {
                slices.push(cell(inner, profile, name, ids, left_out));
                continue;
            };
            left_out.push(format!("'{name}', folder '{}': '{}' ({why})", label(item), label(inner)));
        }
        fill(&mut slices, &at);
        c["kind"] = json!({ "type": "folder", "slices": slices });
    }
    c
}

/// Empty cells up to a whole grid, as every profile holds.
fn fill(slices: &mut Vec<Value>, at: &str) {
    for n in slices.len()..GRID {
        slices.push(json!({ "id": format!("{at}-empty-{n}"), "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::{check_folder_depth, walk_slices};

    fn key(id: &str) -> Value {
        json!({ "id": id, "label": id.to_uppercase(), "icon": "x", "kind": { "type": "key", "plugin": "p", "action_type": "a", "inputs": { "n": 1 } } })
    }

    fn profile(id: &str, items: Vec<Value>) -> Value {
        json!({ "id": id, "name": id.to_uppercase(), "icon": "sparkles", "keybind": null, "auto_open": null,
                "placement": { "mode": "cursor" }, "anchored": false, "hover_mode": false, "items": items })
    }

    fn index(profiles: &[Value], default: &str) -> Value {
        json!({ "default_profile": default, "global_keybind": { "inputs": ["k:17", "k:32"], "mode": "hold" },
                "profiles": profiles.iter().map(|p| json!({ "id": p["id"] })).collect::<Vec<_>>() })
    }

    fn grid_profile(id: &str) -> Value {
        json!({ "id": id, "name": "Deck", "type": "grid", "slices": [] })
    }

    /// Every id of a profile, checked to be there once.
    fn ids_of(p: &Value) -> HashSet<String> {
        let mut all = Vec::new();
        walk_slices(&p["slices"], &mut all);
        let ids: HashSet<String> = all.iter().map(|s| s["id"].as_str().unwrap().to_owned()).collect();
        assert_eq!(ids.len(), all.len(), "an id is there twice");
        ids
    }

    fn slot(p: &Value, n: usize) -> &str {
        p["slices"][n]["id"].as_str().unwrap()
    }

    /// The two profiles of the owner: one key; five keys and two dials.
    #[test]
    fn keys_and_dials_keep_their_ids_and_order() {
        let dial = |id: &str| json!({ "id": id, "label": id, "icon": "x", "kind": { "type": "dial", "plugin": "p", "action_type": "v", "inputs": {}, "min": 0, "max": 100, "unit": "%" } });
        let mut one = profile("one", vec![key("only")]);
        one["keybind"] = json!({ "inputs": ["m:x1"], "mode": "toggle" });
        one["assistant"] = json!(true);
        one["auto_open"] = json!({ "match": "code", "match_mode": "process" });
        let seven = profile("seven", vec![dial("d1"), key("k1"), key("k2"), key("k3"), key("k4"), key("k5"), dial("d2")]);
        let old = [one.clone(), seven.clone()];
        let (deck, moved) = convert(&index(&old, "seven"), &old, vec![grid_profile("g")]);

        assert_eq!(deck.len(), 3);
        assert_eq!(deck[0], grid_profile("g"), "the deck's own profiles are not touched");
        let (a, b) = (&deck[1], &deck[2]);
        assert_eq!((a["id"].as_str(), a["type"].as_str(), a["show_labels"].as_bool()), (Some("one"), Some("radial"), Some(true)));
        for field in ["name", "icon", "keybind", "assistant", "auto_open"] {
            assert_eq!(a[field], one[field], "{field}");
        }
        assert_eq!(a["slices"][0], one["items"][0], "an item is the same as before");
        let order: Vec<&str> = (0..7).map(|n| slot(b, n)).collect();
        assert_eq!(order, ["d1", "k1", "k2", "k3", "k4", "k5", "d2"]);
        assert_eq!(b["slices"][6], seven["items"][6]);
        for p in [a, b] {
            assert_eq!(p["slices"].as_array().unwrap().len(), GRID);
            ids_of(p);
        }
        assert_eq!(moved.default_profile.as_deref(), Some("seven"));
        assert_eq!(moved.keybind.unwrap()["mode"], "hold");
        assert_eq!(moved.profiles, ["ONE", "SEVEN"]);
        assert!(moved.left_out.is_empty());

        // What is stored is what the resolver shows: the dial, not an empty place.
        let shown = crate::deck_view::process_profile(b, &|_| None);
        assert_eq!(shown.pages[""].tiles.iter().map(|t| t.kind.as_str()).collect::<Vec<_>>(), ["dial", "key", "key", "key", "key", "key", "dial", "empty"]);
    }

    #[test]
    fn what_does_not_fit_is_left_out_and_named() {
        let inner = json!({ "id": "f2", "label": "Inner", "kind": { "type": "folder", "items": [key("deep")] } });
        let mut in_folder: Vec<Value> = (0..8).map(|n| key(&format!("in{n}"))).collect();
        in_folder.insert(1, inner);
        let mut items = vec![json!({ "id": "f1", "label": "Outer", "angle": 90, "key": "k:65", "kind": { "type": "folder", "items": in_folder } })];
        items.extend((0..8).map(|n| key(&format!("k{n}"))));
        let old = [profile("p", items)];
        let (deck, moved) = convert(&index(&old, "p"), &old, vec![]);
        let p = &deck[0];
        assert_eq!(moved.left_out, [
            "'P', folder 'Outer': 'Inner' (a folder can't hold a folder)",
            "'P', folder 'Outer': 'IN7' (a folder has 7 places)",
            "'P': 'K7' (a ring has 8 places)",
        ]);
        let folder = &p["slices"][0];
        assert!(folder.get("angle").is_none() && folder.get("key").is_none());
        assert_eq!(folder["kind"]["slices"][0]["kind"]["type"], "back");
        assert_eq!((slot(&folder["kind"], 1), slot(&folder["kind"], 7)), ("in0", "in6"));
        assert_eq!(folder["kind"]["slices"].as_array().unwrap().len(), GRID);
        assert!(folder["kind"].get("items").is_none());
        check_folder_depth(p).unwrap();
        ids_of(p);
        // A folder shows Back and its seven items.
        let page = &crate::deck_view::process_profile(p, &|_| None).pages["f1"];
        assert_eq!((page.tiles[0].kind.as_str(), page.tiles[1].id.as_str(), page.tiles[7].id.as_str()), ("back", "in0", "in6"));
    }

    #[test]
    fn a_clashing_profile_gets_another_id_and_links_and_the_default_follow() {
        let link = |id: &str, to: &str| json!({ "id": id, "label": id, "kind": { "type": "link", "profile_id": to } });
        let folder = json!({ "id": "f", "label": "F", "kind": { "type": "folder", "items": [link("l3", "a")] } });
        let old = [profile("a", vec![link("l1", "b")]), profile("b", vec![link("l2", "a"), folder, link("l4", "gone")])];
        let deck = vec![grid_profile("a"), grid_profile("a-radial")];
        let (once, moved) = convert(&index(&old, "a"), &old, deck);
        assert_eq!(once.iter().map(|p| p["id"].as_str().unwrap()).collect::<Vec<_>>(), ["a", "a-radial", "a-radial-2", "b"]);
        assert_eq!(moved.default_profile.as_deref(), Some("a-radial-2"));
        assert_eq!(once[2]["slices"][0]["kind"]["profile_id"], "b");
        let b = &once[3]["slices"];
        assert_eq!(b[0]["kind"]["profile_id"], "a-radial-2");
        assert_eq!(b[1]["kind"]["slices"][1]["kind"]["profile_id"], "a-radial-2");
        assert_eq!(b[2]["kind"]["profile_id"], "gone", "a link to nothing stays one");

        // Again, over what the first time made: nothing is added, and the default is the same.
        let (twice, again) = convert(&index(&old, "a"), &old, once.clone());
        assert_eq!(twice, once);
        assert_eq!((again.profiles.len(), again.default_profile.as_deref()), (0, Some("a-radial-2")));
    }

    fn write(dir: &Path, name: &str, v: &Value) {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_string_pretty(v).unwrap()).unwrap();
    }

    fn read(dir: &Path, name: &str) -> Value {
        read_json(&dir.join(name)).unwrap()
    }

    /// A data folder with two overlay profiles and one deck profile.
    fn data() -> tempfile::TempDir {
        let tmp = tempfile::tempdir().unwrap();
        let old = [profile("one", vec![key("a")]), profile("two", vec![key("b")])];
        write(tmp.path(), "overlay/index.json", &index(&old, "one"));
        for p in &old {
            write(tmp.path(), &format!("overlay/profiles/{}.json", p["id"].as_str().unwrap()), p);
        }
        write(tmp.path(), DECK_PROFILES_FILE, &json!([grid_profile("g")]));
        write(tmp.path(), SETTINGS_FILE, &json!({ "language": "en" }));
        write(tmp.path(), PLUGIN_DEVICES_FILE, &json!([]));
        tmp
    }

    #[test]
    fn the_move_copies_first_runs_once_and_leaves_the_old_files() {
        let tmp = data();
        let dir = tmp.path();
        let before = (read(dir, DECK_PROFILES_FILE), read(dir, SETTINGS_FILE), read(dir, "overlay/index.json"), read(dir, "overlay/profiles/one.json"));
        let moved = run(dir, |m| {
            assert_eq!(m.default_profile.as_deref(), Some("one"));
            Ok(())
        });
        assert_eq!(moved.unwrap().unwrap().profiles, ["ONE", "TWO"]);
        assert_eq!(read(dir, DECK_PROFILES_FILE).as_array().unwrap().len(), 3);
        assert_eq!(read(dir, SETTINGS_FILE), json!({ "language": "en", "overlay_moved": true }));
        assert_eq!(read(dir, "backups/before-0.7.0/deck_profiles.json"), before.0);
        assert_eq!(read(dir, "backups/before-0.7.0/settings.json"), before.1);
        assert!(dir.join("backups/before-0.7.0/plugin-devices.json").exists());
        assert_eq!((read(dir, "overlay/index.json"), read(dir, "overlay/profiles/one.json")), (before.2, before.3));

        // A profile deleted afterwards does not come back.
        write(dir, DECK_PROFILES_FILE, &json!([grid_profile("g")]));
        assert_eq!(run(dir, |_| panic!("not again")).unwrap(), None);
        assert_eq!(read(dir, DECK_PROFILES_FILE).as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_move_that_failed_half_way_is_finished_the_next_time() {
        let tmp = data();
        let dir = tmp.path();
        assert!(run(dir, |_| anyhow::bail!("the disk is full")).is_err());
        assert!(read(dir, SETTINGS_FILE).get(MARKER).is_none());
        let moved = run(dir, |_| Ok(())).unwrap().unwrap();
        assert!(moved.keybind.is_some() && moved.default_profile.as_deref() == Some("one"));
        assert_eq!(read(dir, DECK_PROFILES_FILE).as_array().unwrap().len(), 3, "each profile is there once");
        assert_eq!(read(dir, "backups/before-0.7.0/deck_profiles.json").as_array().unwrap().len(), 1, "the copy is the untouched file");
    }

    #[test]
    fn a_damaged_overlay_profile_is_left_out_and_a_damaged_store_stops_the_move() {
        let tmp = data();
        let dir = tmp.path();
        std::fs::write(dir.join("overlay/profiles/one.json"), "{ not json").unwrap();
        let moved = run(dir, |_| Ok(())).unwrap().unwrap();
        assert_eq!(moved.profiles, ["TWO"]);
        assert!(moved.left_out[0].starts_with("profile 'one'"), "{:?}", moved.left_out);
        assert_eq!(moved.default_profile, None);

        for name in [DECK_PROFILES_FILE, SETTINGS_FILE, "overlay/index.json"] {
            let tmp = data();
            let dir = tmp.path();
            std::fs::write(dir.join(name), "[ not json").unwrap();
            let files = || [DECK_PROFILES_FILE, SETTINGS_FILE].map(|f| std::fs::read_to_string(dir.join(f)).unwrap());
            let before = files();
            assert!(run(dir, |_| Ok(())).is_err(), "{name}");
            assert_eq!(files(), before, "{name}: nothing was written");
        }
    }

    #[test]
    fn a_new_install_has_nothing_to_move() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(run(tmp.path(), |_| Ok(())).unwrap(), None);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }
}
