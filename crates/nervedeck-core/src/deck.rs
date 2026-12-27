//! Deck profile trees. A deck profile holds a fixed 64-cell `slices` grid; a
//! folder cell holds its own grid in `kind.slices`, one level deep (a folder
//! can't hold a folder). Link cells (`kind.profile_id`) switch the device to
//! another profile and run nothing on the PC.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Every slice in a grid, folder contents included.
pub fn walk_slices<'a>(slices: &'a Value, out: &mut Vec<&'a Value>) {
    for slice in slices.as_array().into_iter().flatten() {
        out.push(slice);
        walk_slices(&slice["kind"]["slices"], out);
    }
}

/// The slice with `id` anywhere in a grid, folders included.
pub fn find_slice<'a>(slices: &'a Value, id: &str) -> Option<&'a Value> {
    slices.as_array()?.iter().find_map(|s| {
        if s["id"].as_str() == Some(id) {
            Some(s)
        } else {
            find_slice(&s["kind"]["slices"], id)
        }
    })
}

fn is_folder(slice: &Value) -> bool {
    slice["kind"]["type"].as_str() == Some("folder")
}

/// A profile is valid when no folder holds a folder.
pub fn check_folder_depth(profile: &Value) -> Result<(), String> {
    for folder in profile["slices"].as_array().into_iter().flatten().filter(|s| is_folder(s)) {
        if folder["kind"]["slices"].as_array().into_iter().flatten().any(is_folder) {
            return Err(format!("folder '{}' holds a folder", folder["id"].as_str().unwrap_or("")));
        }
    }
    Ok(())
}

/// The deck's default type: an 8×8 grid that smaller devices show the corner of. The types the host
/// provides, and what each supports, are in [`crate::profile_types`]; plugins that bring devices
/// bring their own (their profiles carry `type`).
pub use crate::profile_types::GRID_TYPE;

/// A profile's type: its `type`, `grid` when it has none (profiles from before types).
pub fn profile_type(profile: &Value) -> &str {
    profile["type"].as_str().filter(|t| !t.is_empty()).unwrap_or(GRID_TYPE)
}

const MAX_TAG_LEN: usize = 32;

/// Tags as stored: trimmed, no empties, no duplicates (case-insensitive, first spelling wins),
/// long ones cut. Order is kept.
pub fn clean_tags(tags: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for tag in tags.as_array().into_iter().flatten().filter_map(Value::as_str) {
        let tag: String = tag.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_TAG_LEN).collect();
        if !tag.is_empty() && !out.iter().any(|t| t.to_lowercase() == tag.to_lowercase()) {
            out.push(tag);
        }
    }
    out
}

/// The index: `{ profiles: [{ id, name, icon, auto_open, keybind, assistant, type, tags }] }` in list
/// order (also the auto-open priority). There is no default: that is each device's own.
pub fn deck_index(doc: &Value) -> Value {
    let profiles: Vec<Value> = doc["deck_profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            json!({ "id": p["id"], "name": p["name"], "icon": p["icon"], "auto_open": p["auto_open"],
                    "keybind": p["keybind"], "assistant": p["assistant"] == true, "type": profile_type(p), "tags": clean_tags(&p["tags"]) })
        })
        .collect();
    json!({ "profiles": profiles })
}

/// The old copy-making scope, kept as the reference `deck_view::Deck::of` is tested against.
#[cfg(test)]
/// The deck as one device sees it: only the profiles in `allowed` (None: every profile of
/// `device_type`; Some: those of the list that exist and have that type), and `device_default`
/// as its default (`nervedeck_core::deck_view` falls back to the first one).
pub fn scoped_doc(doc: &Value, device_type: &str, allowed: Option<&[String]>, device_default: Option<&str>) -> Value {
    let kept: Vec<Value> = doc["deck_profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| profile_type(p) == device_type)
        .filter(|p| allowed.map_or(true, |list| p["id"].as_str().is_some_and(|id| list.iter().any(|a| a == id))))
        .cloned()
        .collect();
    let default = device_default.filter(|d| kept.iter().any(|p| p["id"].as_str() == Some(d)));
    json!({ "deck_profiles": kept, "device_default": default })
}

fn profiles_mut(doc: &mut Value) -> &mut Vec<Value> {
    if !doc["deck_profiles"].is_array() {
        doc["deck_profiles"] = json!([]);
    }
    doc["deck_profiles"].as_array_mut().unwrap()
}

/// As a profile is saved: its type and tags in order, and one that doesn't say whether it shows titles
/// gets its type's start.
pub fn tidy(profile: &mut Value) {
    profile["type"] = json!(profile_type(profile));
    profile["tags"] = json!(clean_tags(&profile["tags"]));
    if profile["show_labels"].is_null() && crate::profile_types::starts_with_titles(profile_type(profile)) {
        profile["show_labels"] = json!(true);
    }
}

/// Replace the profile with the same id, or append it, tidied.
pub fn put_profile(doc: &mut Value, mut profile: Value) -> Result<(), String> {
    let id = profile["id"].as_str().filter(|id| !id.is_empty()).ok_or("deck profile needs an id")?.to_owned();
    check_folder_depth(&profile)?;
    tidy(&mut profile);
    let list = profiles_mut(doc);
    match list.iter_mut().find(|p| p["id"].as_str() == Some(&id)) {
        Some(p) => *p = profile,
        None => list.push(profile),
    }
    Ok(())
}

/// Append an empty profile of a type. Returns its id. `stamp` makes that its own (the caller passes the time).
pub fn new_profile(doc: &mut Value, type_id: &str, stamp: u128) -> Result<String, String> {
    let id = format!("deck-{stamp:x}");
    let mut slices = Vec::new();
    fill_grid(&mut slices, &id);
    let name = free_name(doc, "New profile");
    put_profile(doc, json!({ "id": id, "name": name, "icon": "layout-grid", "type": type_id, "auto_open": null, "slices": slices }))?;
    Ok(id)
}

/// `name`, or the first of `name 2`, `name 3`, … when a profile is called that already.
pub fn free_name(doc: &Value, name: &str) -> String {
    let taken = |name: &String| doc["deck_profiles"].as_array().into_iter().flatten().any(|p| p["name"].as_str() == Some(name));
    let names = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name} {n}")));
    names.into_iter().find(|name| !taken(name)).expect("there is always another number")
}

/// Put a new profile right after the one with `id`.
pub fn put_after(doc: &mut Value, id: &str, mut profile: Value) -> Result<(), String> {
    check_folder_depth(&profile)?;
    tidy(&mut profile);
    let list = profiles_mut(doc);
    let at = list.iter().position(|p| p["id"].as_str() == Some(id)).ok_or_else(|| format!("deck profile '{id}' not found"))?;
    list.insert(at + 1, profile);
    Ok(())
}

/// Apply an index: profile order (unknown ids ignored, unlisted ones kept at the end).
pub fn apply_index(doc: &mut Value, index: &Value) {
    let order: Vec<&str> = index["profiles"].as_array().into_iter().flatten().filter_map(|p| p["id"].as_str()).collect();
    let rank = |p: &Value| p["id"].as_str().and_then(|id| order.iter().position(|o| *o == id)).unwrap_or(usize::MAX);
    profiles_mut(doc).sort_by_key(rank);
}

/// Remove a profile; the last one can't go. (Devices that had it as their default or in their
/// set fall back by themselves: a missing profile is not in any scope.)
pub fn remove_profile(doc: &mut Value, id: &str) -> Result<(), String> {
    let list = profiles_mut(doc);
    if list.len() <= 1 {
        return Err("can't delete the last deck profile".into());
    }
    list.retain(|p| p["id"].as_str() != Some(id));
    Ok(())
}

/// Rebuild the old split document `{ deck_profiles, deck_menus }` in
/// the folders-inside-profiles shape, in place:
///   - each `folder` link becomes a deep copy of its menu's slices with fresh
///     slice ids and step `cid`s (instance ids are global, so two profiles
///     linking one folder must not share them)
///   - menus no profile links go into "Unlinked folders" profiles, so nothing
///     is lost; a folder link inside a folder is emptied (its menu is then
///     unlinked, unless a profile links it too)
///   - `auto_app`/`match_mode` become `auto_open`
pub fn migrate_split_doc(doc: &mut Value, stamp: u128) {
    let menus: HashMap<String, Value> = doc["deck_menus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| Some((m["id"].as_str()?.to_owned(), m.clone())))
        .collect();
    let mut counter = 0u64;
    let mut fresh = || {
        counter += 1;
        format!("slice-m{stamp:x}-{counter:x}")
    };
    let mut linked = HashSet::new();
    let inline = |kind: &mut Value, fresh: &mut dyn FnMut() -> String| {
        let menu_id = kind["menu_id"].as_str().unwrap_or_default().to_owned();
        let mut slices = menus.get(&menu_id).map(|m| m["slices"].clone()).unwrap_or(json!([]));
        for s in slices.as_array_mut().into_iter().flatten() {
            if is_folder(s) {
                *s = json!({ "id": s["id"], "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } });
            }
            renew_ids(s, fresh);
        }
        *kind = json!({ "type": "folder", "slices": slices });
        menu_id
    };

    let mut profiles = doc["deck_profiles"].as_array().cloned().unwrap_or_default();
    for p in profiles.iter_mut() {
        migrate_auto_open(p);
        for s in p["slices"].as_array_mut().into_iter().flatten() {
            if is_folder(s) && s["kind"].get("menu_id").is_some() {
                linked.insert(inline(&mut s["kind"], &mut fresh));
            }
        }
    }

    let orphans: Vec<Value> = doc["deck_menus"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["id"].as_str().is_some_and(|id| !linked.contains(id)))
        .map(|m| {
            let mut kind = json!({ "type": "folder", "menu_id": m["id"] });
            inline(&mut kind, &mut fresh);
            json!({ "id": fresh(), "label": m["name"], "icon": m["icon"], "show_title": false, "kind": kind })
        })
        .collect();
    for (n, chunk) in orphans.chunks(GRID).enumerate() {
        let mut slices = chunk.to_vec();
        while slices.len() < GRID {
            slices.push(json!({ "id": fresh(), "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } }));
        }
        profiles.push(json!({
            "id": format!("deck-profile-unlinked-{stamp:x}-{n}"),
            "name": "Unlinked folders",
            "icon": "icon:lucide/folder",
            "auto_open": null,
            "show_labels": true,
            "slices": slices,
        }));
    }

    doc["deck_profiles"] = Value::Array(profiles);
    if let Some(obj) = doc.as_object_mut() {
        obj.remove("deck_menus");
    }
}

/// Cells per deck grid (8×8).
pub const GRID: usize = 64;

/// Empty cells up to a whole grid, as every profile and folder holds. `at` names what they are in.
pub fn fill_grid(slices: &mut Vec<Value>, at: &str) {
    for n in slices.len()..GRID {
        slices.push(json!({ "id": format!("{at}-empty-{n}"), "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } }));
    }
}

/// The ring a new menu starts with.
pub fn sample_ring() -> Value {
    let mut ring: Value = serde_json::from_str(&crate::config::localize_seed(crate::config::SAMPLE_RING)).expect("the shipped ring is JSON");
    for cell in ring["slices"].as_array_mut().into_iter().flatten().filter(|c| is_folder(c)) {
        let at = cell["id"].as_str().unwrap_or_default().to_owned();
        if let Some(inner) = cell["kind"]["slices"].as_array_mut() {
            fill_grid(inner, &at);
        }
    }
    let at = ring["id"].as_str().unwrap_or_default().to_owned();
    if let Some(slices) = ring["slices"].as_array_mut() {
        fill_grid(slices, &at);
    }
    ring
}

/// A stored shortcut (`{ inputs, mode, … }`): the input ids that must all be held (`k:<vk>`,
/// `m:<button>` or `h:…`), and whether it is held for as long as what it opens is open. None when
/// nothing is set.
pub fn shortcut(keybind: &Value) -> Option<(Vec<String>, bool)> {
    let inputs: Vec<String> = keybind["inputs"].as_array()?.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect();
    (!inputs.is_empty()).then(|| (inputs, keybind["mode"].as_str() == Some("hold")))
}

fn renew_ids(slice: &mut Value, fresh: &mut dyn FnMut() -> String) {
    let id = fresh();
    slice["id"] = json!(id);
    for key in ["actions", "toggles"] {
        for (i, step) in slice["kind"][key].as_array_mut().into_iter().flatten().enumerate() {
            step["cid"] = json!(format!("{id}:{i}"));
        }
    }
}

fn migrate_auto_open(profile: &mut Value) {
    let Some(obj) = profile.as_object_mut() else { return };
    let app = obj.remove("auto_app");
    let mode = obj.remove("match_mode");
    if obj.contains_key("auto_open") {
        return;
    }
    let rule = app
        .as_ref()
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| {
            let mode = if mode.as_ref().and_then(Value::as_str) == Some("title") { "title" } else { "process" };
            json!({ "match": a, "match_mode": mode })
        });
    obj.insert("auto_open".into(), rule.unwrap_or(Value::Null));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(cells: Vec<Value>) -> Value {
        Value::Array(cells)
    }

    #[test]
    fn migration_inlines_folders_with_unique_ids_and_keeps_orphans() {
        let menu = |id: &str| {
            json!({ "id": id, "name": format!("M {id}"), "icon": "icon:lucide/x", "slices": [
                { "id": format!("{id}-back"), "kind": { "type": "back" } },
                { "id": format!("{id}-wf"), "kind": { "type": "multi", "actions": [
                    { "action_type": "a", "cid": "old:0" }, { "action_type": "b", "cid": "old:1" }] } },
                { "id": format!("{id}-nested"), "label": "N", "kind": { "type": "folder", "menu_id": "orphan" } },
            ] })
        };
        let link = |id: &str, menu: &str| json!({ "id": id, "label": "F", "kind": { "type": "folder", "menu_id": menu } });
        let mut doc = json!({
            "deck_profiles": [
                { "id": "p1", "auto_app": "code.exe", "match_mode": "process", "slices": grid(vec![link("l1", "solo"), link("l2", "shared")]) },
                { "id": "p2", "auto_app": " ", "slices": grid(vec![link("l3", "shared")]) },
            ],
            "deck_menus": [menu("solo"), menu("shared"), menu("orphan")],
        });
        migrate_split_doc(&mut doc, 1);

        assert!(doc.get("deck_menus").is_none());
        let profiles = doc["deck_profiles"].as_array().unwrap();
        assert_eq!(profiles.len(), 3, "orphan goes into its own profile");
        assert_eq!(profiles[0]["auto_open"], json!({ "match": "code.exe", "match_mode": "process" }));
        assert!(profiles[1]["auto_open"].is_null());
        assert!(profiles[0].get("auto_app").is_none());
        assert_eq!(profiles[2]["slices"].as_array().unwrap().len(), GRID);
        assert_eq!(profiles[2]["slices"][0]["label"], "M orphan");

        let mut all = Vec::new();
        for p in profiles {
            walk_slices(&p["slices"], &mut all);
            check_folder_depth(p).unwrap();
        }
        let folder = &profiles[0]["slices"][0];
        assert_eq!(folder["label"], "F", "the cell keeps its own label");
        assert_eq!(folder["kind"]["slices"][0]["kind"]["type"], "back");
        assert_eq!(folder["kind"]["slices"][2]["kind"]["type"], "empty", "nested folder link emptied");
        let mut ids: Vec<&str> = all.iter().map(|s| s["id"].as_str().unwrap()).collect();
        let mut cids: Vec<&str> = all
            .iter()
            .flat_map(|s| s["kind"]["actions"].as_array().into_iter().flatten())
            .map(|c| c["cid"].as_str().unwrap())
            .collect();
        let (n_ids, n_cids) = (ids.len(), cids.len());
        assert_eq!(n_cids, 8, "four folder copies × two steps");
        ids.sort();
        ids.dedup();
        cids.sort();
        cids.dedup();
        assert_eq!((ids.len(), cids.len()), (n_ids, n_cids), "ids are unique");
    }

    #[test]
    fn the_sample_ring_is_a_valid_profile() {
        let ring = sample_ring();
        check_folder_depth(&ring).unwrap();
        assert_eq!((profile_type(&ring), ring["slices"].as_array().unwrap().len()), (crate::profile_types::RADIAL_TYPE, GRID));
        let mut all = Vec::new();
        walk_slices(&ring["slices"], &mut all);
        let ids: HashSet<&str> = all.iter().map(|s| s["id"].as_str().unwrap()).collect();
        assert_eq!(ids.len(), all.len(), "an id is there twice");
        let used = |cells: &Value| cells.as_array().unwrap().iter().filter(|c| c["kind"]["type"] != "empty").count();
        let folder = ring["slices"].as_array().unwrap().iter().find(|c| is_folder(c)).unwrap();
        assert!(used(&ring["slices"]) <= 8 && used(&folder["kind"]["slices"]) <= 8, "it fits a ring");
        assert_eq!(folder["kind"]["slices"][0]["kind"]["type"], "back");
    }

    #[test]
    fn a_new_profile_is_empty_and_has_a_name_of_its_own() {
        let mut doc = json!({ "deck_profiles": [{ "id": "a", "name": "New profile" }] });
        let id = new_profile(&mut doc, "radial", 1).unwrap();
        new_profile(&mut doc, GRID_TYPE, 2).unwrap();
        let [_, ring, grid] = &doc["deck_profiles"].as_array().unwrap()[..] else { panic!("{doc}") };
        assert_eq!((&ring["id"], &ring["name"], &ring["type"]), (&json!(id), &json!("New profile 2"), &json!("radial")));
        assert_eq!((&ring["show_labels"], &grid["show_labels"]), (&json!(true), &Value::Null), "a ring starts with titles");
        assert_eq!(grid["name"], "New profile 3");
        let cells = grid["slices"].as_array().unwrap();
        assert!(cells.len() == GRID && cells.iter().all(|cell| cell["kind"]["type"] == "empty"));
    }

    #[test]
    fn a_copy_goes_after_its_original() {
        let mut doc = json!({ "deck_profiles": [{ "id": "a" }, { "id": "b" }] });
        put_after(&mut doc, "a", json!({ "id": "c", "tags": [" x "] })).unwrap();
        let ids: Vec<_> = doc["deck_profiles"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["a", "c", "b"]);
        assert_eq!(doc["deck_profiles"][1]["tags"], json!(["x"]));
        assert!(put_after(&mut doc, "gone", json!({ "id": "d" })).is_err());
    }

    #[test]
    fn a_shortcut_needs_inputs_and_toggles_unless_it_says_hold() {
        assert_eq!(shortcut(&json!({ "inputs": ["k:17", "k:32"], "mode": "toggle" })), Some((vec!["k:17".into(), "k:32".into()], false)));
        assert_eq!(shortcut(&json!({ "inputs": ["m:x1"], "mode": "hold" })), Some((vec!["m:x1".into()], true)));
        assert!(shortcut(&json!({ "inputs": [] })).is_none() && shortcut(&Value::Null).is_none());
    }

    #[test]
    fn the_index_says_what_opens_a_profile_and_who_may_run_it() {
        let idx = deck_index(&json!({ "deck_profiles": [
            { "id": "a", "keybind": { "inputs": ["k:113"] }, "assistant": true },
            { "id": "b" },
        ] }));
        assert_eq!((idx["profiles"][0]["keybind"]["inputs"][0].as_str(), idx["profiles"][0]["assistant"].as_bool()), (Some("k:113"), Some(true)));
        assert_eq!((idx["profiles"][1]["keybind"].is_null(), idx["profiles"][1]["assistant"].as_bool()), (true, Some(false)), "not said is not allowed");
    }

    #[test]
    fn index_round_trip() {
        let mut doc = json!({ "deck_profiles": [] });
        put_profile(&mut doc, json!({ "id": "a", "name": "A", "slices": [] })).unwrap();
        put_profile(&mut doc, json!({ "id": "b", "name": "B", "slices": [] })).unwrap();
        put_profile(&mut doc, json!({ "id": "a", "name": "A2", "slices": [] })).unwrap();
        let idx = deck_index(&doc);
        assert!(idx.get("default_profile").is_none(), "the default is each device's own");
        assert_eq!(idx["profiles"][0]["name"], "A2");
        assert_eq!(idx["profiles"][0]["type"], "grid", "no type = grid");
        apply_index(&mut doc, &json!({ "profiles": [{ "id": "b" }] }));
        assert_eq!(deck_index(&doc)["profiles"][0]["id"], "b");
        remove_profile(&mut doc, "b").unwrap();
        assert_eq!(deck_index(&doc)["profiles"][0]["id"], "a");
        assert!(remove_profile(&mut doc, "a").is_err(), "last profile stays");
        let nested = json!({ "id": "c", "slices": [{ "id": "f", "kind": { "type": "folder", "slices": [{ "id": "g", "kind": { "type": "folder" } }] } }] });
        assert!(put_profile(&mut doc, nested).is_err());
    }

    #[test]
    fn a_new_ring_starts_with_its_titles_on_and_keeps_the_users_choice() {
        let mut doc = json!({});
        put_profile(&mut doc, json!({ "id": "r", "type": "radial", "slices": [] })).unwrap();
        put_profile(&mut doc, json!({ "id": "g", "slices": [] })).unwrap();
        put_profile(&mut doc, json!({ "id": "off", "type": "radial", "show_labels": false, "slices": [] })).unwrap();
        let shows: Vec<Option<bool>> = doc["deck_profiles"].as_array().unwrap().iter().map(|p| p["show_labels"].as_bool()).collect();
        assert_eq!(shows, [Some(true), None, Some(false)]);
    }

    #[test]
    fn tags_are_trimmed_deduplicated_and_kept_in_order() {
        assert_eq!(clean_tags(&json!([" Work ", "work", "", "Live  stream", 3, "Work"])), vec!["Work", "Live stream"]);
        assert!(clean_tags(&Value::Null).is_empty());
        assert_eq!(clean_tags(&json!(["x".repeat(50)]))[0].len(), MAX_TAG_LEN);
        let mut doc = json!({});
        put_profile(&mut doc, json!({ "id": "a", "tags": ["A", "a"], "slices": [] })).unwrap();
        assert_eq!((doc["deck_profiles"][0]["type"].as_str(), doc["deck_profiles"][0]["tags"].clone()), (Some("grid"), json!(["A"])));
    }

    #[test]
    fn a_device_sees_its_type_and_its_set_and_its_default() {
        let doc = json!({ "deck_profiles": [
            { "id": "a" }, { "id": "b", "type": "grid" }, { "id": "c" }, { "id": "x", "type": "other" } ] });
        let ids = |d: &Value| d["deck_profiles"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        assert_eq!(ids(&scoped_doc(&doc, "grid", None, None)), ["a", "b", "c"], "all of its type by default");
        assert_eq!(ids(&scoped_doc(&doc, "other", None, None)), ["x"]);
        let set = vec!["c".to_owned(), "x".to_owned(), "gone".to_owned()];
        let scoped = scoped_doc(&doc, "grid", Some(&set), Some("c"));
        assert_eq!(ids(&scoped), ["c"], "the set, minus other types and deleted profiles");
        assert_eq!(scoped["device_default"], "c");
        assert!(scoped_doc(&doc, "grid", Some(&set), Some("a"))["device_default"].is_null(), "a default outside the set is none");
    }

    #[test]
    fn folder_depth_is_one_level() {
        let ok = json!({ "slices": [{ "id": "f", "kind": { "type": "folder", "slices": [{ "id": "b", "kind": { "type": "key" } }] } }] });
        assert!(check_folder_depth(&ok).is_ok());
        assert_eq!(find_slice(&ok["slices"], "b").unwrap()["id"], "b");
        let bad = json!({ "slices": [{ "id": "f", "kind": { "type": "folder", "slices": [{ "id": "g", "kind": { "type": "folder", "slices": [] } }] } }] });
        assert!(check_folder_depth(&bad).is_err());
    }
}
