//! Profile types, and the item kinds each one supports.
//!
//! A profile has a `type` (decks: `deck::profile_type`, grid when absent) and the type decides which
//! item kinds can sit in it. The editor's palette, the resolver that draws a device's tiles and the
//! intents a device may send all ask this one table, so "what does this profile support" has one
//! answer. An item of a kind the type doesn't support stays in the file and shows as an empty,
//! disabled tile: switching a profile's type never deletes anything.
//!
//! Item kinds (`kind.type`) are the Stream Deck contract's three things. A **key** is an action
//! with `Controllers: Keypad` (any number of states), a **dial** is one with `Encoder`; both are
//! provided by plugins or by the host's built-in actions. The rest are **layouts**, which the host
//! owns: a `folder` (a page of keys), a `link` (switch profile), a `multi` (several keys run in
//! order) and a `dial_slot` (where a hardware dial's dials sit). There is no button, toggle, hold
//! or slider: a press is `keyDown` then `keyUp`, a held key is a longer gap between them, a state
//! is the key's state, and a slider is a dial turned by the mouse wheel.
//! Types that come with hardware are provided by the device plugin; the host knows these.

use std::sync::RwLock;

use serde::{Deserialize, Serialize};

pub const KEY: &str = "key";
pub const DIAL: &str = "dial";
pub const MULTI: &str = "multi";
pub const FOLDER: &str = "folder";
pub const LINK: &str = "link";
/// One hardware dial's place: a layout (single, stack, wheel, trigger) and its dials.
pub const DIAL_SLOT: &str = "dial_slot";

/// The overlay's one profile type (the radial menu on the PC's screen).
pub const OVERLAY_TYPE: &str = "overlay";
/// The deck's default type: an 8×8 grid that smaller devices show the corner of.
pub const GRID_TYPE: &str = "grid";
/// A ring of 8 keys on the PC's screen, the first at the top and the others clockwise. The host's own
/// type, so a profile of it belongs to no plugin and any plugin that draws a ring can show it.
pub const RADIAL_TYPE: &str = "radial";
const RADIAL_KEYS: usize = 8;
/// Every kind a region may list (a plugin's declaration is cut to these).
pub const ALL_KINDS: &[&str] = &[KEY, DIAL, MULTI, FOLDER, LINK, DIAL_SLOT];

/// Where a profile type is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// The radial overlay on the PC.
    Overlay,
    /// Remote surfaces: a phone, a hardware deck.
    Deck,
}

pub use nervedeck_protocol::device::{places, Control, LayoutDecl, Size};

/// The item kinds a key of a device layout takes, and a dial of one.
const LAYOUT_KEY_KINDS: &[&str] = &[KEY, MULTI, FOLDER, LINK];
const LAYOUT_DIAL_KINDS: &[&str] = &["dial_slot"];
/// A ring's key also takes a dial: the mouse wheel turns it, so it needs no hardware dial of its own.
const RING_KEY_KINDS: &[&str] = &[KEY, DIAL, MULTI, FOLDER, LINK];
/// The most controls a layout can have: the cells a profile holds.
const MAX_CONTROLS: usize = crate::deck::GRID;

/// How a layout's controls are arranged when the rows of its matrix are not the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// The keys sit on a circle, the first at the top, then clockwise.
    Ring,
}

/// One profile type.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfileType {
    pub id: String,
    pub label: String,
    pub surface: Surface,
    /// The item kinds (`kind.type`) it can hold (a device layout: those of any control).
    pub kinds: Vec<String>,
    /// A fixed grid `[cols, rows]` a host type is laid out in, or none for the free 8×8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grid: Option<[u8; 2]>,
    /// A layout's controls and where they are: a device's as its plugin declared them, or the host's
    /// ring; empty for the types that are no layout.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub matrix: Vec<Vec<Control>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<Shape>,
    /// The device's whole display and its strip alone, in px (what a background is cut to).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<Size>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strip: Option<Size>,
    /// The plugin that provides the type (None = the host's own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plugin: Option<String>,
}

fn builtin(id: &str, label: &str, surface: Surface, kinds: &[&str], grid: Option<[u8; 2]>) -> ProfileType {
    ProfileType { id: id.into(), label: label.into(), surface, kinds: kinds.iter().map(|k| (*k).into()).collect(), grid, matrix: Vec::new(), shape: None, screen: None, strip: None, plugin: None }
}

fn builtins() -> Vec<ProfileType> {
    vec![
        builtin(OVERLAY_TYPE, "Overlay", Surface::Overlay, &[KEY, DIAL, MULTI, FOLDER, LINK], None),
        builtin(GRID_TYPE, "Grid", Surface::Deck, &[KEY, MULTI, FOLDER, LINK], None),
        ProfileType {
            matrix: vec![vec![Control::Key; RADIAL_KEYS]],
            shape: Some(Shape::Ring),
            ..builtin(RADIAL_TYPE, "Radial", Surface::Deck, RING_KEY_KINDS, None)
        },
    ]
}

/// The types plugins provide, replaced per plugin by [`set_plugin_types`].
static PLUGIN_TYPES: RwLock<Vec<ProfileType>> = RwLock::new(Vec::new());

/// The id of the type a plugin's layout becomes.
pub fn plugin_type_id(plugin: &str, layout: &str) -> String {
    format!("{plugin}:{layout}")
}

fn clean_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 48 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}

/// Make `plugin`'s layouts the types it provides (None or empty removes them). A layout that is
/// malformed (bad id, no label, no key and no dial, more controls than a profile holds, a strip
/// section without a dial) is skipped.
pub fn set_plugin_types(plugin: &str, layouts: &[LayoutDecl]) {
    let mut types: Vec<ProfileType> = Vec::new();
    for l in layouts {
        let (keys, dials) = (places(&l.matrix, Control::Key).len(), places(&l.matrix, Control::Dial).len());
        let ok = clean_id(&l.id)
            && !l.label.is_empty()
            && (1..=MAX_CONTROLS).contains(&(keys + dials))
            && places(&l.matrix, Control::Strip).len() <= dials;
        if !ok || types.iter().any(|t| t.id == plugin_type_id(plugin, &l.id)) {
            continue;
        }
        let mut kinds: Vec<String> = Vec::new();
        for (count, of) in [(keys, LAYOUT_KEY_KINDS), (dials, LAYOUT_DIAL_KINDS)] {
            if count > 0 {
                kinds.extend(of.iter().map(|k| (*k).to_owned()));
            }
        }
        types.push(ProfileType {
            id: plugin_type_id(plugin, &l.id),
            label: l.label.clone(),
            surface: Surface::Deck,
            kinds,
            grid: None,
            matrix: l.matrix.clone(),
            shape: None,
            screen: l.screen,
            strip: l.strip,
            plugin: Some(plugin.to_owned()),
        });
    }
    let mut all = PLUGIN_TYPES.write().unwrap();
    all.retain(|t| t.plugin.as_deref() != Some(plugin));
    all.extend(types);
}

/// Every type: the host's, then the plugins'.
pub fn all() -> Vec<ProfileType> {
    let mut v = builtins();
    v.extend(PLUGIN_TYPES.read().unwrap().iter().cloned());
    v
}

/// A type by id. An unknown id (a plugin that is gone, or a typo) is none.
pub fn get(id: &str) -> Option<ProfileType> {
    builtins().into_iter().find(|t| t.id == id).or_else(|| PLUGIN_TYPES.read().unwrap().iter().find(|t| t.id == id).cloned())
}

/// Whether a profile of type `type_id` can hold an item of `kind`. Cells that aren't items of
/// their own (empty, back, the cells a resized key covers) fit everywhere. An unknown type supports the
/// kinds of the grid type, so a profile whose device plugin is gone still shows.
pub fn supports(type_id: &str, kind: &str) -> bool {
    if matches!(kind, "" | "empty" | "back") {
        return true;
    }
    let t = get(type_id).or_else(|| get(GRID_TYPE)).expect("the grid type exists");
    t.kinds.iter().any(|k| k == kind)
}

/// Whether `id` is a layout of the host's own, which a plugin's device can show (`Devices.HostLayouts`).
pub fn is_host_layout(id: &str) -> bool {
    builtins().iter().any(|t| t.id == id && t.is_layout())
}

/// Whether a new profile of type `type_id` starts with its titles on. A ring has room for them next to
/// its keys; on a key they would cover the icon.
pub fn starts_with_titles(type_id: &str) -> bool {
    type_id == RADIAL_TYPE
}

impl ProfileType {
    /// Whether this is a layout: a list of controls (a device's, or the host's ring), not a free grid.
    pub fn is_layout(&self) -> bool {
        !self.matrix.is_empty()
    }

    /// The matrix places of the layout's keys, in the order a profile holds them.
    pub fn keys(&self) -> Vec<(usize, usize)> {
        places(&self.matrix, Control::Key)
    }

    pub fn dials(&self) -> usize {
        places(&self.matrix, Control::Dial).len()
    }

    /// What control the profile's item `slot` is on: the keys come first, then the dials.
    pub fn control(&self, slot: usize) -> Option<Control> {
        let keys = self.keys().len();
        if slot < keys {
            Some(Control::Key)
        } else {
            (slot < keys + self.dials()).then_some(Control::Dial)
        }
    }

    /// Whether a `control` of this layout can hold an item of `kind` (the filler kinds fit everywhere).
    pub fn takes(&self, control: Control, kind: &str) -> bool {
        let of = match control {
            Control::Key if self.shape == Some(Shape::Ring) => RING_KEY_KINDS,
            Control::Key => LAYOUT_KEY_KINDS,
            Control::Dial => LAYOUT_DIAL_KINDS,
            Control::Strip | Control::Gap => &[],
        };
        matches!(kind, "" | "empty" | "back") || of.contains(&kind)
    }

    /// The profile item a device's input lands on: a key by its place in the matrix (region
    /// `keys`), a dial by its number as the column (region `dials`).
    pub fn slot_at(&self, region: &str, column: usize, row: usize) -> Option<usize> {
        match region {
            "keys" => self.keys().iter().position(|p| *p == (column, row)),
            "dials" => (row == 0 && column < self.dials()).then(|| self.keys().len() + column),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_overlay_holds_keys_and_dials_and_the_layouts() {
        for k in ["key", "dial", "multi", "folder", "link"] {
            assert!(supports(OVERLAY_TYPE, k), "{k}");
        }
        for k in ["button", "toggle", "hold", "slider", "dynamic_wheel"] {
            assert!(!supports(OVERLAY_TYPE, k), "{k} is gone");
        }
    }

    #[test]
    fn the_grid_has_keys_and_layouts_but_no_dial() {
        for k in ["key", "multi", "folder", "link"] {
            assert!(supports(GRID_TYPE, k), "{k}");
        }
        assert!(!supports(GRID_TYPE, "dial"), "a phone has only keys");
        assert!(!supports(GRID_TYPE, "hold") && !supports(GRID_TYPE, "slider"));
    }

    #[test]
    fn the_filler_fits_everywhere() {
        for t in [OVERLAY_TYPE, GRID_TYPE] {
            for k in ["empty", "back", ""] {
                assert!(supports(t, k), "{t} {k}");
            }
        }
    }

    #[test]
    fn an_unknown_type_acts_like_the_grid() {
        assert!(supports("gone-plugin-type", "key"));
        assert!(!supports("gone-plugin-type", "dial"));
        assert!(get("gone-plugin-type").is_none());
    }

    #[test]
    fn the_ring_is_eight_keys_that_also_take_a_dial() {
        let t = get(RADIAL_TYPE).unwrap();
        assert!(t.is_layout() && t.plugin.is_none());
        assert_eq!((t.keys().len(), t.dials()), (8, 0));
        for k in ["key", "dial", "multi", "folder", "link", "empty"] {
            assert!(t.takes(Control::Key, k) && supports(RADIAL_TYPE, k), "{k}");
        }
        assert!(!t.takes(Control::Key, "dial_slot"), "only a hardware dial has a dial slot");
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!((v["shape"].as_str(), v["matrix"][0].as_array().map(Vec::len)), (Some("ring"), Some(8)));
    }

    fn deck4x2() -> LayoutDecl {
        use Control::{Dial, Key, Strip};
        LayoutDecl { id: "keys4x2-dials4".into(), label: "4 x 2 keys, 4 dials".into(), matrix: vec![vec![Key; 4], vec![Key; 4], vec![Strip; 4], vec![Dial; 4]], screen: None, strip: None }
    }

    #[test]
    fn a_plugins_layout_becomes_its_own_type_with_the_kinds_of_its_controls() {
        set_plugin_types("test-deck-a", &[deck4x2()]);
        let t = get(&plugin_type_id("test-deck-a", "keys4x2-dials4")).unwrap();
        assert!(t.is_layout() && t.plugin.as_deref() == Some("test-deck-a") && t.grid.is_none());
        assert_eq!((t.keys().len(), t.dials()), (8, 4));
        assert_eq!(t.kinds, ["key", "multi", "folder", "link", "dial_slot"]);
        set_plugin_types("test-deck-a", &[]);
        assert!(get(&plugin_type_id("test-deck-a", "keys4x2-dials4")).is_none());
    }

    #[test]
    fn a_profile_holds_one_item_per_control_the_keys_then_the_dials() {
        use Control::{Gap, Key};
        // Rows of different widths, one with a hole.
        let odd = LayoutDecl { id: "odd".into(), label: "Odd".into(), matrix: vec![vec![Key; 9], vec![Key, Gap, Key], vec![Control::Dial; 2]], screen: None, strip: None };
        set_plugin_types("test-deck-d", &[odd]);
        let t = get(&plugin_type_id("test-deck-d", "odd")).unwrap();
        assert_eq!(t.slot_at("keys", 8, 0), Some(8));
        assert_eq!(t.slot_at("keys", 2, 1), Some(10));
        assert_eq!(t.slot_at("keys", 1, 1), None, "a hole is nothing");
        assert_eq!(t.slot_at("dials", 1, 0), Some(12));
        assert_eq!(t.slot_at("dials", 2, 0), None);
        assert_eq!((t.control(10), t.control(11), t.control(13)), (Some(Key), Some(Control::Dial), None));
        assert!(t.takes(Key, "key") && !t.takes(Key, "dial_slot") && !t.takes(Key, "dial"));
        assert!(t.takes(Control::Dial, "dial_slot") && t.takes(Control::Dial, "empty"));
        set_plugin_types("test-deck-d", &[]);
    }

    #[test]
    fn a_malformed_layout_is_skipped() {
        let bad = LayoutDecl { id: "Bad Id".into(), ..deck4x2() };
        let empty = LayoutDecl { id: "empty".into(), matrix: vec![], ..deck4x2() };
        let huge = LayoutDecl { id: "huge".into(), matrix: vec![vec![Control::Key; 13]; 5], ..deck4x2() };
        let strip = LayoutDecl { id: "strip".into(), matrix: vec![vec![Control::Key], vec![Control::Strip]], ..deck4x2() };
        set_plugin_types("test-deck-c", &[bad, empty, huge, strip, deck4x2()]);
        let mine: Vec<String> = all().into_iter().filter(|t| t.plugin.as_deref() == Some("test-deck-c")).map(|t| t.id).collect();
        assert_eq!(mine, vec!["test-deck-c:keys4x2-dials4".to_owned()]);
        set_plugin_types("test-deck-c", &[]);
    }
}
