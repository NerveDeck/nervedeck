//! The shortcut of a menu, or of one of its profiles: `{ device, inputs, label, mode }`. The engine watches for it
//! in every app, so it is also the engine that records it.

use nervedeck_api::{PluginDevice, ProfileEntry};
use gpui_kit::SharedString;
use nervedeck_core::deck;
use serde_json::{json, Value};

use crate::canvas::profile_name;
use crate::form::{row, Choice, Control, Place, Row};

/// A menu that opens with a shortcut of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    /// Its device.
    pub id: String,
    pub name: String,
    pub layout: String,
    pub shortcut: Value,
}

/// Those among the devices of the plugins whose shortcut works now.
pub fn menus(devices: &[PluginDevice]) -> Vec<Menu> {
    let menus = devices.iter().filter(|device| device.on_demand && device.enabled && device.connected);
    let menu = |device: &PluginDevice| {
        let shortcut = device.keybind.clone().filter(has_keys)?;
        let name = device.name.as_ref().filter(|name| !name.is_empty()).unwrap_or(&device.label).clone();
        Some(Menu { id: device.id.clone(), name, layout: device.profile_type.clone(), shortcut })
    };
    menus.filter_map(menu).collect()
}

fn has_keys(shortcut: &Value) -> bool {
    deck::shortcut(shortcut).is_some()
}

/// Whether they are the same keys, in any order: only one of them can work.
fn same(a: &Value, b: &Value) -> bool {
    let keys = |shortcut| deck::shortcut(shortcut).map(|(mut keys, _)| {
        keys.sort();
        keys
    });
    keys(a).is_some_and(|a| Some(a) == keys(b))
}

/// The fields for `shortcut`, under the key `keybind`. `wrong`: why it doesn't work. `what_for`: what it does.
pub fn rows(shortcut: &Value, wrong: Option<String>, what_for: &'static str) -> Vec<Row> {
    let set = has_keys(shortcut);
    let hint = wrong.clone().unwrap_or_else(|| if set { String::new() } else { what_for.to_owned() });
    let mut rows = vec![Row { hint: hint.into(), wrong: wrong.is_some(), removes: set, ..row("keybind", "Shortcut", Control::Binding, shortcut.clone()) }];
    if set {
        let choices = [("toggle", "Press to open"), ("hold", "Hold to open")].map(|(value, label)| Choice { value: value.into(), label: label.into() }).into();
        let mode = if deck::shortcut(shortcut).is_some_and(|(_, hold)| hold) { "hold" } else { "toggle" };
        rows.push(Row { place: Place::Under, ..row("keybind.mode", "How it opens", Control::Segments { choices }, json!(mode)) });
    }
    rows
}

/// Set what the field `keybind` and those under it stand for. `key`: nothing for itself, else what comes after it.
pub fn put(shortcut: &mut Value, key: &str, value: Value) {
    match key {
        "" => *shortcut = value,
        "remove" => *shortcut = Value::Null,
        "mode" if shortcut.is_object() => shortcut["mode"] = value,
        "mode" => {}
        _ => log::error!("There is no field keybind.{key}"),
    }
}

/// `shortcut` with other keys, `heard` by the engine. How it opens stays as it is.
pub fn with(shortcut: &Value, heard: Value) -> Value {
    let mut all = shortcut.as_object().cloned().unwrap_or_default();
    all.entry("mode").or_insert_with(|| json!("toggle"));
    if let Value::Object(heard) = heard {
        all.extend(heard);
    }
    Value::Object(all)
}

/// What else opens with the keys of this profile.
pub fn taken(profile: &Value, profiles: &[ProfileEntry], menus: &[Menu]) -> Option<String> {
    let (shortcut, layout) = (&profile["keybind"], deck::profile_type(profile));
    // The engine asks in this order.
    if let Some(menu) = menus.iter().find(|menu| menu.layout == layout && same(&menu.shortcut, shortcut)) {
        return Some(format!("{} itself has this shortcut, so it doesn't open this profile.", menu.name));
    }
    let name = profile_with(shortcut, layout, profile["id"].as_str(), profiles)?;
    Some(format!("“{name}” has the same shortcut. It opens the one that is higher in the list."))
}

/// What else opens with the keys of this menu.
pub fn taken_from(menu: &PluginDevice, profiles: &[ProfileEntry], menus: &[Menu]) -> Option<String> {
    let shortcut = menu.keybind.as_ref()?;
    if let Some(other) = menus.iter().find(|other| other.id != menu.id && same(&other.shortcut, shortcut)) {
        return Some(format!("“{}” has the same shortcut, and only one of them can open.", other.name));
    }
    let name = profile_with(shortcut, &menu.profile_type, None, profiles)?;
    Some(format!("The profile “{name}” has the same shortcut. It opens the menu, but not with that profile."))
}

/// The name of a profile of `layout` with this shortcut, other than `but`.
fn profile_with(shortcut: &Value, layout: &str, but: Option<&str>, profiles: &[ProfileEntry]) -> Option<SharedString> {
    let has = |profile: &&ProfileEntry| but != Some(&profile.id) && profile.layout == layout && profile.keybind.as_ref().is_some_and(|keybind| same(keybind, shortcut));
    profiles.iter().find(has).map(|profile| profile_name(profile.name.as_deref().unwrap_or_default()))
}

/// What is on the caps of its keys.
pub fn caps(shortcut: &Value) -> Vec<String> {
    match (deck::shortcut(shortcut), shortcut["label"].as_str()) {
        (None, _) => Vec::new(),
        (_, Some(label)) if !label.is_empty() => label.split(" + ").map(str::to_owned).collect(),
        (Some((inputs, _)), _) => inputs.iter().map(|input| cap(input)).collect(),
    }
}

/// For one that came without a label. `k:` is a key, by its number on Windows.
fn cap(input: &str) -> String {
    let key = input.strip_prefix("k:").and_then(|key| key.parse::<u8>().ok());
    match key {
        Some(16) => "Shift".into(),
        Some(17) => "Ctrl".into(),
        Some(18) => "Alt".into(),
        Some(32) => "Space".into(),
        Some(91) if cfg!(target_os = "macos") => "Cmd".into(),
        Some(91) => if cfg!(windows) { "Win" } else { "Super" }.into(),
        Some(key @ (b'0'..=b'9' | b'A'..=b'Z')) => char::from(key).into(),
        Some(key @ 112..=135) => format!("F{}", key - 111),
        Some(key) => format!("Key {key}"),
        None => input.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(inputs: &[&str]) -> Value {
        json!({ "inputs": inputs })
    }

    #[test]
    fn a_shortcut_has_its_caps_with_and_without_a_label() {
        assert_eq!(caps(&json!({ "inputs": ["k:17", "k:32"], "label": "Ctrl + Space" })), ["Ctrl", "Space"]);
        assert_eq!(caps(&json!({ "inputs": ["k:18", "k:82", "k:113", "k:187", "m:x1"], "label": "" })), ["Alt", "R", "F2", "Key 187", "m:x1"]);
        assert!(caps(&json!({ "inputs": [], "label": "Ctrl" })).is_empty());
        assert!(caps(&Value::Null).is_empty());
    }

    #[test]
    fn other_keys_are_all_that_changes() {
        let heard = json!({ "device": "hid", "inputs": ["k:113"], "label": "F2" });
        assert_eq!(with(&Value::Null, heard.clone()), json!({ "device": "hid", "inputs": ["k:113"], "label": "F2", "mode": "toggle" }));
        let before = json!({ "inputs": ["k:114"], "label": "F3", "mode": "hold", "later": 1 });
        assert_eq!(with(&before, heard), json!({ "device": "hid", "inputs": ["k:113"], "label": "F2", "mode": "hold", "later": 1 }));
    }

    #[test]
    fn how_it_opens_belongs_to_a_shortcut() {
        assert_eq!(rows(&Value::Null, None, "x").len(), 1);
        let mut shortcut = Value::Null;
        put(&mut shortcut, "mode", json!("hold"));
        assert_eq!(shortcut, Value::Null);
        shortcut = keys(&["k:113"]);
        let rows = rows(&shortcut, None, "x");
        assert_eq!((rows[0].removes, rows[0].hint.as_ref(), &rows[1].value), (true, "", &json!("toggle")), "as the engine takes it");
        put(&mut shortcut, "mode", json!("hold"));
        assert_eq!(shortcut, json!({ "inputs": ["k:113"], "mode": "hold" }));
        put(&mut shortcut, "remove", Value::Null);
        assert_eq!(shortcut, Value::Null);
    }

    #[test]
    fn the_same_keys_are_noticed_where_they_clash() {
        let other = |id: &str, layout: &str, inputs: &[&str]| serde_json::from_value(json!({ "id": id, "name": id, "type": layout, "tags": [], "keybind": keys(inputs) })).unwrap();
        let profiles = [other("me", "radial", &["k:17", "k:32"]), other("deck", "grid", &["k:17", "k:32"]), other("ring", "radial", &["k:32", "k:17"])];
        let device = |id: &str, on: bool, inputs: &[&str]| -> PluginDevice {
            let all = json!({ "id": id, "plugin": "p", "plugin_name": "P", "label": id, "name": "", "enabled": on, "connected": id != "Gone", "on_demand": id != "Keys", "profile_type": "radial" });
            PluginDevice { keybind: Some(keys(inputs)), ..serde_json::from_value(all).unwrap() }
        };
        let radial = device("Radial Menu", true, &["k:114"]);
        let menus = menus(&[device("Off", false, &["k:113"]), radial.clone(), device("Gone", true, &["k:113"]), device("Keys", true, &["k:113"]), device("None", true, &[])]);
        assert_eq!(menus.iter().map(|menu| &*menu.name).collect::<Vec<_>>(), ["Radial Menu"]);
        let taken = |inputs: &[&str]| taken(&json!({ "id": "me", "type": "radial", "keybind": keys(inputs) }), &profiles, &menus);
        assert!(taken(&["k:17", "k:32"]).unwrap().starts_with("“ring”"), "not itself, and not one that no menu shows");
        assert!(taken(&["k:114"]).unwrap().starts_with("Radial Menu"));
        for free in [&["k:113"][..], &["k:17"], &[]] {
            assert_eq!(taken(free), None, "{free:?}");
        }

        assert_eq!(taken_from(&radial, &profiles, &menus), None, "not from itself");
        assert!(taken_from(&device("Other", true, &["k:114"]), &profiles, &menus).unwrap().starts_with("“Radial Menu”"));
        assert!(taken_from(&device("Other", true, &["k:32", "k:17"]), &profiles, &menus).unwrap().contains("“me”"), "the first of them");
        assert_eq!(taken_from(&PluginDevice { keybind: None, ..radial }, &profiles, &menus), None);
    }
}
