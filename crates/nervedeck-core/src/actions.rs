//! The actions a key or a dial can have: NerveDeck's own, listed in `actions.json`, and those of the plugins.
//! What an action does is not here (`native_compiler` in the engine, or the plugin); this is what an editor
//! shows: its name, its icon and the fields of its settings.
//!
//! In `actions.json`, `platforms` says on which systems an action or a choice exists (all of them without it) and
//! `overrides` what is different on one. Skipping in a track is missing on macOS, which doesn't let an app do that
//! since 15.4. Shortcuts for the whole desktop differ between Linux desktops, so only the common ones are listed.

use serde::{Deserialize, Deserializer};
use serde_json::{json, Value};

use crate::profile_types::{DIAL, KEY};

/// The id under which NerveDeck's own actions are kept in a profile.
pub const OWN: &str = "nervedeck-actions";
/// The choice that stands for a value typed into another field.
pub const CUSTOM: &str = "__custom__";

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Action {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// The icon a new tile gets, when that is another one.
    #[serde(rename = "itemIcon", default)]
    pub item_icon: Option<String>,
    /// The item kind it is for: a key or a dial.
    #[serde(rename = "type", default)]
    pub kind: String,
    #[serde(default, deserialize_with = "or_default")]
    pub inputs: Vec<Input>,
    #[serde(default, deserialize_with = "or_default")]
    pub platforms: Vec<String>,
    /// Why it can't be used here.
    #[serde(default)]
    pub disabled: Option<String>,
    /// The look (`label`, `icon`) of each state a key has, by the number the plugin reports.
    #[serde(default, deserialize_with = "or_default")]
    pub states: Vec<Value>,
    /// What a dial's state runs from and to, and its unit.
    #[serde(default)]
    pub min: Value,
    #[serde(default)]
    pub max: Value,
    #[serde(default)]
    pub unit: Value,
}

/// A field of an action's settings. What is entered is kept in the item's `inputs` under `key`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Input {
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(rename = "type", default)]
    pub kind: InputKind,
    #[serde(default)]
    pub default: Value,
    #[serde(default)]
    pub placeholder: Option<String>,
    /// Whether `{selection}` and the like are filled in when the action runs.
    #[serde(default)]
    pub placeholders: bool,
    #[serde(default)]
    pub options: Vec<Choice>,
    /// Another field that has to have a value for this one to be there.
    #[serde(rename = "showIf", default)]
    pub show_if: Option<ShowIf>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputKind {
    #[default]
    Text,
    Textarea,
    Select,
    Checkbox,
    /// A key combination, recorded.
    Keybind,
    /// An installed app, or a path that is typed.
    Combobox,
    File,
    /// Worked out from the other fields.
    Readonly,
    /// The plugin's own settings page.
    #[serde(rename = "plugin_settings")]
    Page,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default)]
    pub platforms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ShowIf {
    pub key: String,
    pub equals: Value,
}

/// The actions of one plugin, or NerveDeck's own.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    /// Nothing of it works before the user has set it up.
    pub needs_setup: bool,
    pub actions: Vec<Action>,
}

/// Every action there is, NerveDeck's own first.
#[derive(Debug, Clone, PartialEq)]
pub struct Actions(Vec<Provider>);

impl Default for Actions {
    /// Without any plugin.
    fn default() -> Self {
        Self::new(&Value::Null)
    }
}

impl Actions {
    /// `catalog`: the plugins, as the engine lists them (`GetPlugins`).
    pub fn new(catalog: &Value) -> Self {
        let own = Provider { id: OWN.into(), name: "NerveDeck Actions".into(), icon: Some("rocket".into()), needs_setup: false, actions: own(std::env::consts::OS) };
        let plugins = catalog["plugins"].as_array().into_iter().flatten().filter_map(|plugin| {
            let of = &plugin["manifest"];
            let id = of["id"].as_str()?;
            let actions = plugin["actions"]["actions"].as_array().into_iter().flatten().filter_map(|action| {
                let action = serde_json::from_value(action.clone());
                action.inspect_err(|e| log::warn!("{id}: an action can't be read: {e}")).ok()
            });
            Some(Provider {
                id: id.to_owned(),
                name: of["name"].as_str().unwrap_or(id).to_owned(),
                icon: of["icon"].as_str().map(str::to_owned),
                needs_setup: of["setup_required"] == true,
                actions: actions.collect(),
            })
        });
        Self(std::iter::once(own).chain(plugins).collect())
    }

    /// The action an item names (`action_type`). Like the engine: the first one with that id, whatever plugin the
    /// item says it is of.
    pub fn find(&self, id: &str) -> Option<(&Provider, &Action)> {
        self.0.iter().find_map(|provider| Some((provider, provider.actions.iter().find(|action| action.id == id)?)))
    }

    /// Those one can choose for a `kind` of item, by who brings them: NerveDeck, the plugins by their names, and
    /// then those that have to be set up first.
    pub fn choices(&self, kind: &str) -> impl Iterator<Item = (&Provider, Vec<&Action>)> {
        let fits = |action: &&Action| action.kind == kind && action.disabled.is_none() && is_here(&action.platforms, std::env::consts::OS);
        let mut all: Vec<_> = self.0.iter().map(|provider| (provider, provider.actions.iter().filter(fits).collect::<Vec<_>>())).filter(|(_, actions)| !actions.is_empty()).collect();
        all.sort_by_key(|(provider, _)| (provider.id != OWN, provider.needs_setup, provider.name.to_lowercase()));
        all.into_iter()
    }
}

impl Action {
    /// The settings an item has, with what a field starts with where it has none.
    pub fn filled_in(&self, inputs: &Value) -> Value {
        let mut all = if inputs.is_object() { inputs.clone() } else { json!({}) };
        for input in self.inputs.iter().filter(|input| !input.default.is_null()) {
            if all.get(&input.key).is_none() {
                all[&input.key] = input.default.clone();
            }
        }
        all
    }

    /// A new tile with this action of `provider`. It gets its id where it is put.
    pub fn item(&self, provider: &Provider) -> Value {
        let mut kind = json!({ "type": self.kind, "plugin": provider.id, "action_type": self.id, "inputs": self.filled_in(&Value::Null) });
        if self.kind == KEY && self.states.len() > 1 {
            kind["states"] = json!(self.states);
        }
        if self.kind == DIAL && self.min.as_f64().zip(self.max.as_f64()).is_some_and(|(min, max)| max > min) {
            (kind["min"], kind["max"], kind["unit"]) = (self.min.clone(), self.max.clone(), self.unit.clone());
        }
        json!({ "id": "", "label": self.label, "icon": self.item_icon.as_ref().or(self.icon.as_ref()), "kind": kind })
    }

    /// A step of a multi action. `cid` is the id it is known by.
    pub fn step(&self, cid: &str) -> Value {
        json!({ "cid": cid, "action_type": self.id, "inputs": self.filled_in(&Value::Null) })
    }
}

impl Input {
    /// Whether the field is there, with these settings.
    pub fn is_shown(&self, inputs: &Value) -> bool {
        self.show_if.as_ref().is_none_or(|if_| inputs[&if_.key] == if_.equals)
    }
}

fn is_here(platforms: &[String], os: &str) -> bool {
    platforms.is_empty() || platforms.iter().any(|platform| platform == os)
}

/// NerveDeck's own actions as they are on a system.
fn own(os: &str) -> Vec<Action> {
    let list: Vec<Value> = serde_json::from_str(include_str!("actions.json")).expect("actions.json is a list");
    let here = |mut value: Value| {
        let there = value["overrides"][os].take();
        there.as_object().into_iter().flatten().for_each(|(field, is)| value[field] = is.clone());
        value
    };
    let action = |value| {
        let mut value = here(value);
        for input in value.get_mut("inputs").and_then(Value::as_array_mut).into_iter().flatten() {
            *input = here(input.take());
        }
        let mut action: Action = serde_json::from_value(value).expect("actions.json has actions");
        action.inputs.iter_mut().for_each(|input| input.options.retain(|choice| is_here(&choice.platforms, os)));
        action
    };
    list.into_iter().map(action).collect()
}

/// A null like a field that isn't there.
fn or_default<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(from: D) -> Result<T, D::Error> {
    Ok(Option::deserialize(from)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn find<'a>(list: &'a [Action], id: &str) -> &'a Action {
        list.iter().find(|action| action.id == id).unwrap()
    }

    #[test]
    fn an_action_is_as_the_system_has_it() {
        let [windows, macos, linux] = ["windows", "macos", "linux"].map(own);
        assert_eq!([&windows, &macos, &linux].map(|list| &*find(list, "empty-recycle").label), ["Empty Recycle Bin", "Empty Trash", "Empty Trash"]);
        let keys = |list: &[Action]| {
            let input = &find(list, "keybind").inputs[0];
            let has = |value: &str| input.options.iter().any(|choice| choice.value == value);
            (input.default.as_str().unwrap().to_owned(), has("win e"), has("cmd c"), has("ctrl alt t"), input.options.last().unwrap().value.clone())
        };
        assert_eq!(keys(&windows), ("ctrl c".into(), true, false, false, CUSTOM.into()));
        assert_eq!(keys(&macos), ("cmd c".into(), false, true, false, CUSTOM.into()));
        assert_eq!(keys(&linux), ("ctrl c".into(), false, false, true, CUSTOM.into()));
        assert_eq!(find(&linux, "open-path").inputs[0].placeholder.as_deref(), Some("~/Documents"));
        assert!(find(&macos, "seek-forward").platforms == ["windows", "linux"]);
    }

    #[test]
    fn every_field_is_of_a_kind_that_is_known_and_has_its_default() {
        for os in ["windows", "macos", "linux"] {
            for action in own(os) {
                for input in &action.inputs {
                    assert_ne!(input.kind, InputKind::Unknown, "{} {}", action.id, input.key);
                    let offered = input.options.iter().any(|choice| input.default == choice.value);
                    assert_eq!(offered, input.kind == InputKind::Select, "{} {} on {os}", action.id, input.key);
                }
            }
        }
    }

    #[test]
    fn plugins_come_after_what_is_built_in() {
        let action = |id: &str, more: Value| {
            let mut action = json!({ "id": id, "label": id, "type": "key", "icon": "sun", "inputs": null });
            more.as_object().unwrap().iter().for_each(|(k, v)| action[k] = v.clone());
            action
        };
        let page = json!({ "inputs": [{ "key": "sd_settings", "label": "Settings", "type": "plugin_settings" }], "oa": { "uuid": "x" } });
        let list = json!([action("lamp", page), action("off", json!({ "disabled": "Not supported" })), action("mute", json!({})), { "label": "no id" }]);
        let actions = Actions::new(&json!({ "plugins": [{ "manifest": { "id": "lights", "name": "Lights", "setup_required": true }, "actions": { "actions": list } }] }));
        let (lights, lamp) = actions.find("lamp").unwrap();
        assert_eq!((&*lights.name, lights.needs_setup, lamp.inputs[0].kind), ("Lights", true, InputKind::Page));
        assert_eq!(actions.find("mute").unwrap().0.id, OWN, "the engine runs its own");
        assert!(actions.find("off").is_some() && actions.find("gone").is_none());
        let choices: Vec<_> = actions.choices("key").map(|(provider, actions)| (&*provider.id, actions.len())).collect();
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[1], ("lights", 2));
        assert_eq!(actions.choices("dial").count(), 1);

        let plugin = |id: &str, name: &str, setup: bool| json!({ "manifest": { "id": id, "name": name, "setup_required": setup }, "actions": { "actions": [action(id, json!({}))] } });
        let actions = Actions::new(&json!({ "plugins": [plugin("a", "Audio", true), plugin("z", "Zoom", false), plugin("l", "lights", false)] }));
        assert_eq!(actions.choices("key").map(|(provider, _)| &*provider.name).collect::<Vec<_>>(), ["NerveDeck Actions", "lights", "Zoom", "Audio"], "what can't be used yet comes last");
    }

    #[test]
    fn a_new_tile_starts_as_its_action_says() {
        let states = json!([{ "label": "On", "icon": "mic" }, { "label": "Off", "icon": "mic-off" }]);
        let mute = json!({ "id": "mic", "label": "Mute", "type": "key", "icon": "list", "itemIcon": "mic", "states": states, "inputs": [{ "key": "to", "default": "all" }] });
        let level = json!({ "id": "level", "label": "Level", "type": "dial", "icon": "gauge", "min": 0, "max": 100, "unit": "%" });
        let actions = Actions::new(&json!({ "plugins": [{ "manifest": { "id": "sound", "name": "Sound" }, "actions": { "actions": [mute, level, { "id": "plain", "label": "Plain", "type": "dial", "max": 5, "states": [{ "label": "One" }] }] } }] }));
        let item = |id: &str| actions.find(id).map(|(provider, action)| action.item(provider)).unwrap();
        assert_eq!(item("mic"), json!({ "id": "", "label": "Mute", "icon": "mic", "kind": { "type": "key", "plugin": "sound", "action_type": "mic", "inputs": { "to": "all" }, "states": states } }));
        assert_eq!(item("level")["kind"], json!({ "type": "dial", "plugin": "sound", "action_type": "level", "inputs": {}, "min": 0, "max": 100, "unit": "%" }));
        assert_eq!(item("plain"), json!({ "id": "", "label": "Plain", "icon": null, "kind": { "type": "dial", "plugin": "sound", "action_type": "plain", "inputs": {} } }));
    }

    #[test]
    fn what_a_field_starts_with_is_only_for_what_is_not_set() {
        let list = own("linux");
        let keybind = find(&list, "keybind");
        assert_eq!(keybind.filled_in(&Value::Null), json!({ "preset": "ctrl c" }));
        let set = json!({ "preset": CUSTOM, "keys": "f5", "more": 1 });
        assert_eq!(keybind.filled_in(&set), set);
        assert!(keybind.inputs[1].is_shown(&set) && !keybind.inputs[1].is_shown(&keybind.filled_in(&Value::Null)));
        assert_eq!(find(&list, "delay").step("s1"), json!({ "cid": "s1", "action_type": "delay", "inputs": { "ms": "500" } }));
    }
}
