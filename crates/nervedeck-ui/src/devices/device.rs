//! A device that shows profiles: a phone, or what a plugin brings, like a Stream Deck or a menu. What there is to
//! see and to set of it, and what the engine has to do for each change.

use std::net::SocketAddr;
use std::path::PathBuf;

use chrono::{Local, TimeZone as _};
use gpui_kit::SharedString;
use nervedeck_api::{Phone, PluginDevice, ProfileEntry, Request, Size};
use nervedeck_core::profile_types::ProfileType;
use serde_json::{json, Value};

use crate::canvas::profile_name;
use crate::form::{line, row, Choice, Control, Row};
use crate::shortcut::{self, Menu};

#[derive(Debug, Clone, PartialEq)]
pub enum Device {
    Phone(Phone),
    Plugin(PluginDevice),
}

/// Which one it is. A phone and a device of a plugin may have the same id.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Id {
    Phone(String),
    Plugin(String),
}

/// What there is to choose from.
#[derive(Default)]
pub struct Known {
    pub profiles: Vec<ProfileEntry>,
    pub layouts: Vec<ProfileType>,
    pub menus: Vec<Menu>,
}

/// Where a picture of the user's can be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Behind {
    /// Everything on a phone.
    Phone,
    /// Everything on the display of a device.
    Screen,
    /// The part of it that belongs to the dials.
    Strip,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    pub behind: Behind,
    pub size: Size,
    /// The hash of the picture that is there now.
    pub now: Option<String>,
}

impl Device {
    pub fn id(&self) -> Id {
        match self {
            Self::Phone(phone) => Id::Phone(phone.id.clone()),
            Self::Plugin(device) => Id::Plugin(device.id.clone()),
        }
    }

    pub fn name(&self) -> SharedString {
        let (name, else_) = match self {
            Self::Phone(phone) => (Some(&phone.label), "Phone"),
            Self::Plugin(device) => (device.name.as_ref().filter(|name| !name.is_empty()).or(Some(&device.label)), "Device"),
        };
        name.filter(|name| !name.is_empty()).map_or(else_.into(), |name| name.clone().into())
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Self::Phone(_) => "smartphone",
            Self::Plugin(device) if device.on_demand => "chart-pie",
            Self::Plugin(_) => "cpu",
        }
    }

    pub fn is_connected(&self) -> bool {
        match self {
            Self::Phone(phone) => phone.connected,
            Self::Plugin(device) => device.connected,
        }
    }

    /// Whether it can be used now, and what to call that.
    pub fn status(&self) -> (bool, &'static str) {
        match self {
            Self::Plugin(device) if device.connected && !device.enabled => (false, "Off"),
            Self::Plugin(device) if device.on_demand => (device.connected, if device.connected { "Ready" } else { "Not running" }),
            _ if self.is_connected() => (true, "Connected"),
            _ => (false, "Offline"),
        }
    }

    /// What there is to know about it: a name for it, and what it is.
    pub fn facts(&self) -> Vec<(&'static str, String)> {
        let mut facts = vec![("Status", self.status().1.to_owned())];
        match self {
            Self::Phone(phone) => {
                facts.extend(phone.addr.as_deref().filter(|_| phone.connected).map(|addr| ("Address", host(addr))));
                facts.extend(phone.screen.map(|screen| ("Screen", format!("{} × {} dp", screen.width, screen.height))));
                facts.extend(day(&phone.approved_at).map(|day| ("Paired", day)));
            }
            Self::Plugin(device) => {
                facts.push(("Layout", device.profile_type_label.clone().unwrap_or_else(|| device.profile_type.clone())));
                facts.push(("Provided by", device.plugin_name.clone()));
            }
        }
        facts
    }

    /// The id of its layout, the profiles it may use if not all, and the one it starts with.
    fn deck(&self) -> (&str, Option<&Vec<String>>, Option<&String>) {
        match self {
            Self::Phone(phone) => (&phone.profile_type, phone.deck_profiles.as_ref(), phone.deck_default.as_ref()),
            Self::Plugin(device) => (&device.profile_type, device.deck_profiles.as_ref(), device.deck_default.as_ref()),
        }
    }

    /// The profiles that fit it.
    fn fitting<'a>(&'a self, known: &'a Known) -> impl Iterator<Item = &'a ProfileEntry> {
        let (layout, ..) = self.deck();
        known.profiles.iter().filter(move |profile| profile.layout == layout)
    }

    /// Its fields. `name`: what is being typed for it.
    pub fn rows(&self, name: Option<&str>, known: &Known) -> Vec<Row> {
        let mut rows = Vec::new();
        if let Self::Plugin(device) = self {
            let what = if device.on_demand { "Use this menu" } else { "Use this device" };
            let hint = match device.on_demand {
                _ if device.enabled => "",
                true => "It is off: its shortcut opens nothing.",
                false => "It is off: it shows nothing and runs nothing.",
            };
            rows.push(Row { hint: hint.into(), ..row("enabled", what, Control::Switch, json!(device.enabled)) });
        }
        let (named, instead) = match self {
            Self::Phone(phone) => (&*phone.label, SharedString::default()),
            Self::Plugin(device) => (device.name.as_deref().unwrap_or_default(), device.label.clone().into()),
        };
        rows.push(row("name", "Name", line(instead), json!(name.unwrap_or(named))));
        if let Self::Plugin(device) = self {
            if device.on_demand {
                let taken = shortcut::taken_from(device, &known.profiles, &known.menus);
                rows.extend(shortcut::rows(device.keybind.as_ref().unwrap_or(&Value::Null), taken, "Opens this menu, whichever app is in front."));
            }
        }
        rows.extend(self.deck_rows(known));
        rows
    }

    /// The fields for the profiles it can show.
    fn deck_rows(&self, known: &Known) -> Vec<Row> {
        let (layout, some, default) = self.deck();
        let layout = known.layouts.iter().find(|known| known.id == layout).map(|known| &*known.label);
        let choice = |profile: &ProfileEntry| Choice { value: profile.id.clone(), label: profile_name(profile.name.as_deref().unwrap_or_default()) };
        let fitting: Vec<_> = self.fitting(known).map(choice).collect();
        if fitting.is_empty() {
            let nothing = layout.map_or("There is no profile for it yet.".to_owned(), |layout| format!("There is no {layout} profile yet."));
            return vec![row("none", "Profiles", Control::Note, json!(nothing))];
        }
        let is_in = |choice: &&Choice| some.is_none_or(|some| some.contains(&choice.value));
        let these: Vec<_> = fitting.iter().filter(is_in).cloned().collect();
        let all = layout.map_or("All its profiles".to_owned(), |layout| format!("All {layout} profiles"));
        let hint = if some.is_none() { "Also those you make later." } else { "" };
        let mut rows = vec![Row { hint: hint.into(), ..row("all", all, Control::Switch, json!(some.is_none())) }];
        if some.is_some() {
            let on: Vec<_> = these.iter().map(|choice| &choice.value).collect();
            let hint = if on.len() == 1 { "It needs at least one." } else { "" };
            rows.push(Row { hint: hint.into(), ..row("profiles", "Profiles it can show", Control::Checks { choices: fitting }, json!(on)) });
        }
        let default = default.filter(|default| these.iter().any(|choice| choice.value == **default));
        let first = Choice { value: String::new(), label: "The first in the list".into() };
        let choices = std::iter::once(first).chain(these).collect();
        rows.push(row("default", "Starts with", Control::Choice { groups: vec![(SharedString::default(), choices)], instead: SharedString::default() }, json!(default.map_or("", |id| id))));
        rows
    }

    /// Set what the field `key` stands for. What the engine has to do for it, or None: it can't be that.
    pub fn put(&mut self, key: &str, value: Value, known: &Known) -> Option<Request> {
        match key {
            "name" => {
                let name = value.as_str().unwrap_or_default().trim();
                match self {
                    Self::Phone(phone) => {
                        if name.is_empty() || name == phone.label {
                            return None;
                        }
                        phone.label = name.to_owned();
                        Some(Request::RenameWebClient { client_id: phone.id.clone(), label: name.to_owned() })
                    }
                    Self::Plugin(device) => {
                        if name == device.name.as_deref().unwrap_or_default() {
                            return None;
                        }
                        device.name = Some(name.to_owned()).filter(|name| !name.is_empty());
                        Some(Request::RenamePluginDevice { device: device.id.clone(), name: name.to_owned() })
                    }
                }
            }
            "enabled" => {
                let Self::Plugin(device) = self else { return None };
                device.enabled = value == true;
                Some(Request::SetPluginDeviceEnabled { device: device.id.clone(), enabled: device.enabled })
            }
            "all" | "profiles" | "default" => {
                let fitting: Vec<String> = self.fitting(known).map(|profile| profile.id.clone()).collect();
                let (_, some, default) = self.deck();
                let (mut some, mut default) = (some.cloned(), default.cloned());
                match key {
                    "all" => some = (value != true).then(|| fitting.clone()),
                    // In the order of the list, and without those that are gone.
                    "profiles" => some = Some(fitting.iter().filter(|id| value.as_array().is_some_and(|on| on.iter().any(|on| *on == **id))).cloned().collect()),
                    _ => default = value.as_str().filter(|id| !id.is_empty()).map(str::to_owned),
                }
                if some.as_ref().is_some_and(Vec::is_empty) {
                    return None;
                }
                default = default.filter(|id| some.as_ref().unwrap_or(&fitting).contains(id));
                Some(self.set_deck(some, default))
            }
            _ => {
                let (Self::Plugin(device), Some(field)) = (self, key.strip_prefix("keybind")) else {
                    log::error!("There is no field {key}");
                    return None;
                };
                let mut keybind = device.keybind.take().unwrap_or_default();
                shortcut::put(&mut keybind, field.trim_start_matches('.'), value);
                device.keybind = Some(keybind).filter(|keybind| !keybind.is_null());
                Some(Request::SetPluginDeviceKeybind { device: device.id.clone(), keybind: device.keybind.clone() })
            }
        }
    }

    fn set_deck(&mut self, profiles: Option<Vec<String>>, default_profile: Option<String>) -> Request {
        match self {
            Self::Phone(phone) => {
                (phone.deck_profiles, phone.deck_default) = (profiles.clone(), default_profile.clone());
                Request::SetWebClientDeck { client_id: phone.id.clone(), profiles, default_profile }
            }
            Self::Plugin(device) => {
                (device.deck_profiles, device.deck_default) = (profiles.clone(), default_profile.clone());
                Request::SetPluginDeviceDeck { device: device.id.clone(), profiles, default_profile }
            }
        }
    }

    /// What the engine has to do so that it is gone.
    pub fn forget(&self) -> Request {
        match self {
            Self::Phone(phone) => Request::RevokeWebClient { client_id: phone.id.clone() },
            Self::Plugin(device) => Request::ForgetPluginDevice { device: device.id.clone() },
        }
    }

    pub fn backgrounds(&self) -> Vec<Background> {
        match self {
            Self::Phone(phone) => {
                // Upright, however it was held when it said so. Like most phones until it has.
                let size = phone.screen.filter(|screen| screen.width > 0 && screen.height > 0).unwrap_or(Size { width: 412, height: 892 });
                let size = Size { width: size.width.min(size.height), height: size.width.max(size.height) };
                vec![Background { behind: Behind::Phone, size, now: phone.background.clone() }]
            }
            Self::Plugin(device) => {
                let screen = device.screen.map(|size| Background { behind: Behind::Screen, size, now: device.background.clone() });
                let strip = device.strip.map(|size| Background { behind: Behind::Strip, size, now: device.strip_background.clone() });
                screen.into_iter().chain(strip).collect()
            }
        }
    }

    /// Ask for the picture itself, as a `data:` URL.
    pub fn picture(&self, behind: Behind) -> Request {
        match self {
            Self::Phone(phone) => Request::GetDeviceBackground { client_id: phone.id.clone() },
            Self::Plugin(device) => Request::GetPluginDeviceBackground { device: device.id.clone(), which: behind.which() },
        }
    }

    /// Take the picture in this file, or none.
    pub fn set_picture(&self, behind: Behind, file: Option<PathBuf>) -> Request {
        match (self, file) {
            (Self::Phone(phone), Some(path)) => Request::SetDeviceBackgroundFile { client_id: phone.id.clone(), path },
            (Self::Phone(phone), None) => Request::SetDeviceBackground { client_id: phone.id.clone(), data: None },
            (Self::Plugin(device), Some(path)) => Request::SetPluginDeviceBackgroundFile { device: device.id.clone(), which: behind.which(), path },
            (Self::Plugin(device), None) => Request::SetPluginDeviceBackground { device: device.id.clone(), which: behind.which(), data: None },
        }
    }
}

impl Behind {
    /// What the engine calls it.
    fn which(self) -> String {
        if self == Self::Strip { "strip" } else { "full" }.into()
    }
}

/// Of `192.168.1.7:51324`, the part that says something.
pub fn host(addr: &str) -> String {
    addr.parse::<SocketAddr>().map_or_else(|_| addr.to_owned(), |addr| addr.ip().to_string())
}

/// `seconds` since 1970, as a day here.
fn day(seconds: &str) -> Option<String> {
    let at = Local.timestamp_opt(seconds.parse().ok().filter(|at| *at > 0)?, 0).single()?;
    Some(at.format("%-d %B %Y").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nervedeck_core::profile_types;

    fn known() -> Known {
        let profile = |id: &str, layout: &str| serde_json::from_value(json!({ "id": id, "name": id, "type": layout, "tags": [] })).unwrap();
        Known { profiles: vec![profile("a", "grid"), profile("ring", "radial"), profile("b", "grid"), profile("c", "grid")], layouts: profile_types::all(), menus: Vec::new() }
    }

    fn phone(more: Value) -> Device {
        let mut phone = json!({ "id": "p", "label": "Pixel", "approved_at": "0", "connected": false, "profile_type": "grid" });
        phone.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Device::Phone(serde_json::from_value(phone).unwrap())
    }

    fn plugin(more: Value) -> Device {
        let mut device = json!({ "id": "d", "plugin": "deck", "plugin_name": "Decks", "label": "Stream Deck", "enabled": true, "connected": true, "on_demand": false, "profile_type": "grid" });
        device.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        Device::Plugin(serde_json::from_value(device).unwrap())
    }

    fn shown(device: &Device, known: &Known) -> Vec<(String, Value)> {
        device.rows(None, known).into_iter().map(|row| (row.key, row.value)).collect()
    }

    fn is(fields: &[(&str, Value)]) -> Vec<(String, Value)> {
        fields.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
    }

    #[test]
    fn a_device_shows_all_profiles_of_its_layout_or_some() {
        let known = known();
        let mut device = phone(json!({}));
        assert_eq!(shown(&device, &known), is(&[("name", json!("Pixel")), ("all", json!(true)), ("default", json!(""))]));
        let set = |profiles: Option<&[&str]>, default: Option<&str>| Some(Request::SetWebClientDeck { client_id: "p".into(), profiles: profiles.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect()), default_profile: default.map(str::to_owned) });
        assert_eq!(device.put("default", json!("b"), &known), set(None, Some("b")));
        assert_eq!(device.put("all", json!(false), &known), set(Some(&["a", "b", "c"]), Some("b")), "those there are, to take some away");
        assert_eq!(device.put("profiles", json!(["c", "b"]), &known), set(Some(&["b", "c"]), Some("b")), "in the order of the list");
        assert_eq!(shown(&device, &known)[1..], is(&[("all", json!(false)), ("profiles", json!(["b", "c"])), ("default", json!("b"))]));
        assert_eq!(device.put("profiles", json!(["c"]), &known), set(Some(&["c"]), None), "it can't start with one it doesn't show");
        assert_eq!(device.put("profiles", json!([]), &known), None);
        assert_eq!(shown(&device, &known)[2], ("profiles".into(), json!(["c"])), "nothing has changed");
        assert_eq!(device.put("all", json!(true), &known), set(None, None));

        let gone = phone(json!({ "deck_profiles": ["x", "a"], "deck_default": "x" }));
        assert_eq!(shown(&gone, &known)[2..], is(&[("profiles", json!(["a"])), ("default", json!(""))]), "x was deleted");
        let none = phone(json!({ "profile_type": "none" }));
        assert_eq!(shown(&none, &known)[1], ("none".into(), json!("There is no profile for it yet.")));
    }

    #[test]
    fn a_name_is_never_empty() {
        let known = known();
        let mut device = phone(json!({}));
        assert_eq!((device.put("name", json!("  "), &known), device.name()), (None, "Pixel".into()));
        assert_eq!(device.put("name", json!("Pixel"), &known), None, "it is that already");
        assert_eq!(device.put("name", json!(" Mine "), &known), Some(Request::RenameWebClient { client_id: "p".into(), label: "Mine".into() }));
        assert_eq!(device.rows(Some("Min"), &known)[0].value, "Min", "what is being typed");

        let mut device = plugin(json!({ "name": "Left" }));
        assert_eq!(device.name(), "Left");
        assert_eq!(device.put("name", json!(""), &known), Some(Request::RenamePluginDevice { device: "d".into(), name: String::new() }));
        assert_eq!(device.name(), "Stream Deck", "what its plugin calls it");
    }

    #[test]
    fn a_menu_has_a_shortcut_and_the_others_have_none() {
        let known = known();
        assert_eq!(shown(&plugin(json!({})), &known), is(&[("enabled", json!(true)), ("name", json!("")), ("all", json!(true)), ("default", json!(""))]));
        let mut menu = plugin(json!({ "on_demand": true, "profile_type": "radial" }));
        assert_eq!(shown(&menu, &known)[2], ("keybind".into(), Value::Null));
        let keys = json!({ "device": "hid", "inputs": ["k:113"], "label": "F2", "mode": "toggle" });
        let set = |keybind: Option<Value>| Some(Request::SetPluginDeviceKeybind { device: "d".into(), keybind });
        assert_eq!(menu.put("keybind", keys.clone(), &known), set(Some(keys.clone())));
        let mut hold = keys;
        hold["mode"] = json!("hold");
        assert_eq!(menu.put("keybind.mode", json!("hold"), &known), set(Some(hold)));
        assert_eq!(menu.put("keybind.remove", Value::Null, &known), set(None));
        assert_eq!(menu.put("enabled", json!(false), &known), Some(Request::SetPluginDeviceEnabled { device: "d".into(), enabled: false }));
        assert_eq!(phone(json!({})).put("keybind", Value::Null, &known), None);
    }

    #[test]
    fn what_a_device_is_doing_is_said() {
        let said = |device: Device| device.status().1;
        assert_eq!([phone(json!({ "connected": true })), phone(json!({}))].map(said), ["Connected", "Offline"]);
        let all = [json!({}), json!({ "enabled": false }), json!({ "connected": false }), json!({ "on_demand": true }), json!({ "on_demand": true, "connected": false })];
        assert_eq!(all.map(|device| said(plugin(device))), ["Connected", "Off", "Offline", "Ready", "Not running"]);
        let there = phone(json!({ "connected": true, "addr": "192.168.1.7:51324", "screen": { "width": 412, "height": 915 }, "approved_at": "1766836800" }));
        let facts = there.facts();
        assert_eq!(facts[1..3], [("Address", "192.168.1.7".into()), ("Screen", "412 × 915 dp".into())]);
        assert!(facts[3].1.ends_with("December 2025"), "{facts:?}");
        assert_eq!(phone(json!({ "addr": "192.168.1.7:51324" })).facts().len(), 1, "an old address says nothing");
    }

    #[test]
    fn a_picture_has_the_shape_of_the_display() {
        let size = |device: &Device| device.backgrounds().iter().map(|background| (background.behind, background.size.width, background.size.height)).collect::<Vec<_>>();
        assert_eq!(size(&phone(json!({ "screen": { "width": 900, "height": 400 } }))), [(Behind::Phone, 400, 900)], "held sideways");
        let deck = plugin(json!({ "screen": { "w": 800, "h": 480 }, "strip": { "w": 800, "h": 100 } }));
        assert_eq!(size(&deck), [(Behind::Screen, 800, 480), (Behind::Strip, 800, 100)]);
        assert!(plugin(json!({})).backgrounds().is_empty());
        assert_eq!(deck.set_picture(Behind::Strip, None), Request::SetPluginDeviceBackground { device: "d".into(), which: "strip".into(), data: None });
    }
}
