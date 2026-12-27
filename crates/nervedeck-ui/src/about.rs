//! The settings of a profile itself, not of what is in it: the fields, and what each one changes.

use nervedeck_core::deck;
use nervedeck_core::profile_types::RADIAL_TYPE;
use serde_json::{json, Value};

use crate::form::{line, row, Choice, Control, Row};
use crate::inspector::Known;
use crate::profiles::MISSING;
use crate::rules;
use crate::shortcut;

pub fn rows(profile: &Value, known: &Known) -> Vec<Row> {
    let tags = deck::clean_tags(&profile["tags"]);
    let what_for = if tags.is_empty() { "Search the list for a tag to see the profiles that have it." } else { "" };
    let layouts = known.layouts.iter().map(|layout| Choice { value: layout.id.clone(), label: layout.label.clone().into() }).collect();
    let mut rows = vec![
        row("icon", "Icon", Control::Icon, profile["icon"].clone()),
        row("name", "Name", line("Unnamed"), json!(profile["name"].as_str().unwrap_or_default())),
        row("type", "Layout", Control::Choice { groups: vec![(Default::default(), layouts)], instead: MISSING.into() }, json!(deck::profile_type(profile))),
        row("show_labels", "Show titles", Control::Switch, json!(profile["show_labels"] == true)),
        Row { hint: what_for.into(), ..row("tags", "Tags", Control::Tags { others: others(profile, known) }, json!(tags)) },
    ];
    // It does nothing without the control API.
    if known.assistants || profile["assistant"] == true {
        let hint = "Assistants connected over MCP can see this profile and run what is in it.";
        rows.push(Row { hint: hint.into(), ..row("assistant", "AI assistants", Control::Switch, json!(profile["assistant"] == true)) });
    }
    let menu = deck::profile_type(profile) == RADIAL_TYPE;
    if menu {
        let taken = shortcut::taken(profile, &known.profiles, &known.menus);
        rows.extend(shortcut::rows(&profile["keybind"], taken, "Opens the menu with this profile, whichever app is in front."));
    }
    rows.extend(rules::rows(&profile["auto_open"], menu, known));
    rows
}

/// Set what the field `key` stands for.
pub fn put(profile: &mut Value, key: &str, value: Value, known: &Known) {
    if let Some(key) = key.strip_prefix("auto_open.") {
        return rules::put(&mut profile["auto_open"], key, value, known);
    }
    if let Some(key) = key.strip_prefix("keybind") {
        return shortcut::put(&mut profile["keybind"], key.trim_start_matches('.'), value);
    }
    match key {
        "icon" | "name" | "type" | "show_labels" | "tags" | "assistant" => profile[key] = value,
        _ => log::error!("There is no field {key}"),
    }
}

/// The tags other profiles have and this one doesn't, in one spelling each.
fn others(profile: &Value, known: &Known) -> Vec<String> {
    let has: Vec<_> = deck::clean_tags(&profile["tags"]).iter().map(|tag| tag.to_lowercase()).collect();
    let all: Vec<_> = known.profiles.iter().filter(|other| profile["id"] != *other.id).flat_map(|other| &other.tags).collect();
    let mut others = deck::clean_tags(&json!(all));
    others.retain(|tag| !has.contains(&tag.to_lowercase()));
    others.sort_by_key(|tag| tag.to_lowercase());
    others
}

#[cfg(test)]
mod tests {
    use nervedeck_core::profile_types;
    use serde_json::{json, Value};

    use super::{put, rows, Control, Known};

    fn known(assistants: bool) -> Known {
        let profile = |id: &str, tags: &[&str]| serde_json::from_value(json!({ "id": id, "type": "grid", "tags": tags })).unwrap();
        let layouts = [profile_types::GRID_TYPE, profile_types::RADIAL_TYPE].into_iter().filter_map(profile_types::get).collect();
        Known { layouts, assistants, profiles: vec![profile("p", &["Own"]), profile("q", &["work", "Video"]), profile("r", &["Work", "own", "audio"])], ..Default::default() }
    }

    #[test]
    fn a_profile_shows_what_it_has() {
        let shown = |profile: &Value, assistants| rows(profile, &known(assistants)).into_iter().filter(|row| !row.key.starts_with("auto_open")).map(|row| (row.key, row.value)).collect::<Vec<_>>();
        let is = |fields: &[(&str, Value)]| fields.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect::<Vec<_>>();
        let bare = json!({ "id": "p" });
        assert_eq!(shown(&bare, false), is(&[("icon", Value::Null), ("name", json!("")), ("type", json!("grid")), ("show_labels", json!(false)), ("tags", json!([]))]));
        assert_eq!(shown(&bare, true).last(), Some(&("assistant".to_owned(), json!(false))));
        assert_eq!(shown(&json!({ "id": "p", "assistant": true }), false).last(), Some(&("assistant".to_owned(), json!(true))), "what is on can be switched off");
    }

    #[test]
    fn the_tags_of_the_others_are_offered_once() {
        let rows = rows(&json!({ "id": "p", "tags": ["Own"] }), &known(false));
        let Control::Tags { others } = &rows[4].control else { panic!("{rows:?}") };
        assert_eq!(*others, ["audio", "Video", "work"]);
    }

    #[test]
    fn a_field_is_all_that_changes() {
        let mut profile = json!({ "id": "p", "name": "P", "other": 1 });
        put(&mut profile, "name", json!("Q"), &known(false));
        put(&mut profile, "other", json!(2), &known(false));
        put(&mut profile, "auto_open.add", Value::Null, &known(false));
        assert_eq!(profile, json!({ "id": "p", "name": "Q", "other": 1, "auto_open": { "combine": "all", "conditions": [{ "kind": "app", "value": "" }] } }));
    }
}
