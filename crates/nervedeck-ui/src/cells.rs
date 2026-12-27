//! What editing does to the cells of a profile: what each place takes, and which cells change. The profile is the
//! document as it is saved; everything in it that isn't known here stays as it is.

use std::hash::{BuildHasher as _, Hasher as _, RandomState};

use nervedeck_api::TileCopy;
use nervedeck_core::deck::GRID;
use nervedeck_core::deck_view::slot_cells;
use nervedeck_core::profile_types::{ProfileType, ALL_KINDS, DIAL, DIAL_SLOT, FOLDER, KEY, LINK, MULTI};
use serde_json::{json, Value};

/// Why an edit isn't done, for the user.
pub type Refused = &'static str;
pub const BACK: Refused = "The Back key stays where it is.";
pub const NOT_THERE: Refused = "That doesn't fit there.";
pub const NOT_HERE: Refused = "Nothing here can hold that.";
pub const FULL: Refused = "There is no free place for it here.";
pub const FOLDER_IN_FOLDER: Refused = "A folder can't hold another folder.";
pub const TAKEN: Refused = "Something is there already.";

/// A folder or a dial that is open, and the cell it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct Inside {
    pub id: String,
    pub cell: usize,
}

/// Cells and what is in each of them from now on.
pub type Change = Vec<(usize, Value)>;

/// The cells that are open and what they take: those of the profile, of a folder or of a dial.
pub struct Place<'a> {
    layout: &'a ProfileType,
    /// The folder's or the dial's `kind`.
    of: Option<&'a Value>,
    cells: &'a [Value],
}

impl<'a> Place<'a> {
    /// None when what `path` leads to isn't there.
    pub fn at(profile: &'a Value, path: &[Inside], layout: &'a ProfileType) -> Option<Self> {
        let containers = along(profile, path)?;
        let of = containers.last().map(|cell| &cell["kind"]);
        Some(Self { layout, of, cells: of.unwrap_or(profile)["slices"].as_array()? })
    }

    /// In a layout's folder the first key is Back, whatever the document has there.
    fn is_fixed(&self, cell: usize) -> bool {
        cell == 0 && self.layout.is_layout() && self.of.is_some_and(|of| of["type"] == FOLDER)
    }

    pub fn is_back(&self, cell: usize) -> bool {
        self.is_fixed(cell) || self.cells.get(cell).is_some_and(|cell| kind(cell) == "back")
    }

    /// What is in the cell and can be worked with. Something its control doesn't take is in the document but isn't
    /// shown: that is nothing here, and [`Place::is_free`] says no.
    pub fn item(&self, cell: usize) -> Option<&'a Value> {
        let item = self.cells.get(cell)?;
        (is_item(item) && self.takes(cell, kind(item)).is_ok()).then_some(item)
    }

    /// The document's Back tile, when it is one that can be moved.
    pub fn back(&self, cell: usize) -> Option<&'a Value> {
        self.cells.get(cell).filter(|back| kind(back) == "back" && !self.is_fixed(cell))
    }

    fn is_free(&self, cell: usize) -> bool {
        self.cells.get(cell).is_some_and(is_empty) && self.takes(cell, "empty").is_ok()
    }

    /// The cell to start at: the first with something in it.
    pub fn first(&self) -> Option<usize> {
        let mut all = (0..self.cells.len()).filter(|cell| !self.is_back(*cell) && self.takes(*cell, "empty").is_ok());
        let first = all.clone().find(|cell| self.item(*cell).is_some());
        first.or_else(|| all.next())
    }

    fn takes(&self, cell: usize, kind: &str) -> Result<(), Refused> {
        let filler = matches!(kind, "" | "empty" | "back");
        let slot = self.of.filter(|of| of["type"] == DIAL_SLOT).map(slot_layout);
        let fits = match slot {
            Some(slot) => slot_cells(slot).contains(&cell) && (filler || kind == held_by(slot)),
            None if self.is_fixed(cell) => return Err(BACK),
            None if self.of.is_some() && kind == FOLDER => return Err(FOLDER_IN_FOLDER),
            None if self.layout.is_layout() => self.layout.control(cell).is_some_and(|control| self.layout.takes(control, kind)),
            None => cell < GRID && (filler || self.layout.kinds.iter().any(|k| k == kind)),
        };
        if fits { Ok(()) } else { Err(NOT_THERE) }
    }

    /// Whether the two cells can change places.
    pub fn fits(&self, from: usize, to: usize) -> Result<(), Refused> {
        let kind_in = |cell: usize| self.cells.get(cell).map(kind).ok_or(NOT_THERE);
        self.takes(to, kind_in(from)?)?;
        self.takes(from, kind_in(to)?)
    }

    /// What is in `from` goes to `to`, and the other way round.
    pub fn swap(&self, from: usize, to: usize) -> Result<Change, Refused> {
        self.fits(from, to)?;
        Ok(vec![(to, self.cells[from].clone()), (from, self.cells[to].clone())])
    }

    /// A copy of `item`: in `at` if that is free, else in the first free cell that takes it.
    pub fn put(&self, at: usize, item: &Value) -> Result<(usize, Change), Refused> {
        let there = self.is_free(at);
        let forms = forms(item);
        let form_for = |cell: usize| self.form(cell, &forms);
        let mut cells = if there { at..at + 1 } else { 0..self.cells.len() };
        let Some((cell, form)) = cells.clone().filter(|cell| self.is_free(*cell)).find_map(|cell| Some((cell, form_for(cell)?))) else {
            return Err(match () {
                _ if kind(item) == FOLDER && self.of.is_some_and(|of| of["type"] == FOLDER) => FOLDER_IN_FOLDER,
                _ if there => NOT_THERE,
                _ if cells.any(|cell| form_for(cell).is_some()) => FULL,
                _ => NOT_HERE,
            });
        };
        Ok((cell, vec![(cell, copy_of(form))]))
    }

    /// The form that can be in the cell.
    fn form<'f>(&self, cell: usize, forms: &'f [Value]) -> Option<&'f Value> {
        forms.iter().find(|form| self.takes(cell, kind(form)).is_ok())
    }

    /// Whether a new tile can go in the cell. An action takes the place of what is there; what holds others doesn't.
    pub fn can_set(&self, cell: usize, item: &Value) -> Result<(), Refused> {
        self.takes_new(cell, kind(item))?;
        match self.is_free(cell) || self.item(cell).is_some() && matches!(kind(item), KEY | DIAL) {
            true => Ok(()),
            false => Err(if self.is_back(cell) { BACK } else { TAKEN }),
        }
    }

    /// A copy of a new tile, in this cell and no other.
    pub fn set(&self, cell: usize, item: &Value) -> Result<Change, Refused> {
        self.can_set(cell, item)?;
        let forms = forms(item);
        Ok(vec![(cell, copy_of(self.form(cell, &forms).ok_or(NOT_THERE)?))])
    }

    fn takes_new(&self, cell: usize, kind: &str) -> Result<(), Refused> {
        self.takes(cell, kind).or_else(|why| if kind == DIAL { self.takes(cell, DIAL_SLOT).or(Err(why)) } else { Err(why) })
    }

    /// The kinds of tile that can go in the cell, if it is free.
    pub fn offers(&self, cell: usize) -> Option<Vec<&'static str>> {
        self.is_free(cell).then(|| ALL_KINDS.iter().copied().filter(|kind| self.takes_new(cell, kind).is_ok()).collect())
    }
}

/// A new folder, with the way back in it.
pub fn new_folder() -> Value {
    let back = json!({ "id": "", "label": "Back", "icon": "arrow-left", "show_title": true, "kind": { "type": "back" } });
    let mut slices = json!([back]);
    fill(&mut slices);
    json!({ "id": "", "label": "Folder", "icon": "folder", "kind": { "type": FOLDER, "slices": slices } })
}

pub fn new_multi(step: Value) -> Value {
    json!({ "id": "", "label": "Multi action", "icon": "workflow", "kind": { "type": MULTI, "actions": [step] } })
}

/// It leads nowhere until a profile is chosen.
pub fn new_link() -> Value {
    json!({ "id": "", "label": "Link", "icon": "link", "kind": { "type": LINK, "profile_id": null } })
}

/// A dial with room for several actions. It goes by the first one's name.
pub fn new_dial(layout: &str) -> Value {
    let mut slices = json!([]);
    fill(&mut slices);
    json!({ "id": "", "label": "", "icon": null, "kind": { "type": DIAL_SLOT, "layout": layout, "slices": slices } })
}

/// The containers `path` leads through. None when one isn't there any more.
pub fn along<'a>(profile: &'a Value, path: &[Inside]) -> Option<Vec<&'a Value>> {
    let mut containers: Vec<&Value> = Vec::new();
    for inside in path {
        let holder = containers.last().map_or(profile, |cell| &cell["kind"]);
        containers.push(holder["slices"].as_array()?.iter().find(|cell| cell["id"] == *inside.id && is_container(cell))?);
    }
    Some(containers)
}

/// Do the change. What was in those cells is the change that undoes it.
pub fn apply(profile: &mut Value, path: &[Inside], change: Change) -> Option<Change> {
    let holder = path.iter().try_fold(profile, |holder, inside| holder["slices"].as_array_mut()?.iter_mut().find(|cell| cell["id"] == *inside.id).map(|cell| &mut cell["kind"]))?;
    let cells = holder["slices"].as_array_mut()?;
    change.into_iter().map(|(cell, to)| Some((cell, std::mem::replace(cells.get_mut(cell)?, to)))).collect()
}

fn kind(cell: &Value) -> &str {
    cell["kind"]["type"].as_str().unwrap_or("")
}

/// Also a dial for one action that has none: there is nothing to work with, but something can go there.
fn is_empty(cell: &Value) -> bool {
    match kind(cell) {
        "" | "empty" => true,
        DIAL_SLOT => slot_layout(&cell["kind"]) == "single" && held(cell).is_empty(),
        _ => false,
    }
}

fn is_item(cell: &Value) -> bool {
    !is_empty(cell) && kind(cell) != "back"
}

fn is_container(cell: &Value) -> bool {
    matches!(kind(cell), FOLDER | DIAL_SLOT)
}

/// Whether there is something inside to open. A dial with one action isn't opened: that action is the dial's.
pub fn opens(item: &Value) -> bool {
    kind(item) == FOLDER || kind(item) == DIAL_SLOT && slot_layout(&item["kind"]) != "single"
}

/// The name it has, which isn't cut to what fits on a key. A dial that has none goes by its first action.
pub fn name(item: &Value) -> &str {
    fn label(cell: &Value) -> Option<&str> {
        cell["label"].as_str().map(str::trim).filter(|label| !label.is_empty())
    }
    let action = || item["kind"]["slices"].as_array()?.iter().filter(|cell| is_item(cell)).find_map(label);
    let name = match kind(item) {
        DIAL_SLOT if slot_layout(&item["kind"]) == "single" => action().or_else(|| label(item)),
        DIAL_SLOT => label(item).or_else(action),
        _ => label(item),
    };
    name.unwrap_or("")
}

pub fn kind_name(kind: &str) -> &'static str {
    match kind {
        "multi" => "Multi action",
        "folder" => "Folder",
        "link" => "Link",
        "dial" | "dial_slot" => "Dial",
        "back" => "Back",
        "key" => "Key",
        _ => "Empty",
    }
}

pub fn kind_name_of(item: &Value) -> &'static str {
    kind_name(kind(item))
}

/// What is worked with when `item` is selected: a dial with one action is only its holder.
pub fn subject(item: &Value) -> &Value {
    holds_one(item).then(|| &item["kind"]["slices"][0]).unwrap_or(item)
}

pub fn subject_mut(item: &mut Value) -> &mut Value {
    if holds_one(item) { &mut item["kind"]["slices"][0] } else { item }
}

fn holds_one(item: &Value) -> bool {
    kind(item) == DIAL_SLOT && slot_layout(&item["kind"]) == "single" && kind(&item["kind"]["slices"][0]) == DIAL
}

/// The items in a folder, or the actions of a dial that its layout uses.
pub fn held(item: &Value) -> Vec<&Value> {
    let kind_of = &item["kind"];
    let cells = kind_of["slices"].as_array().into_iter().flatten().enumerate();
    let slot = (kind(item) == DIAL_SLOT).then(|| slot_layout(kind_of));
    cells.filter(|(n, cell)| is_item(cell) && slot.is_none_or(|slot| slot_cells(slot).contains(n) && kind(cell) == held_by(slot))).map(|(_, cell)| cell).collect()
}

/// Give a dial another layout. Its actions stay in their order, as far as they fit.
pub fn set_layout(item: &mut Value, layout: &str) {
    let fitting = |cell: &&Value| kind(cell) == held_by(layout);
    let kept: Vec<Value> = held(item).into_iter().filter(fitting).cloned().collect();
    let mut cells: Vec<Value> = std::iter::repeat_with(empty).take(GRID).collect();
    slot_cells(layout).iter().zip(kept).for_each(|(at, action)| cells[*at] = action);
    item["kind"]["layout"] = json!(layout);
    item["kind"]["slices"] = Value::Array(cells);
}

/// An id for a new step of a multi action.
pub fn step_id() -> String {
    fresh("step")
}

pub fn slot_layout(kind: &Value) -> &str {
    kind["layout"].as_str().unwrap_or("single")
}

/// The kind of action a dial with this layout holds.
fn held_by(slot: &str) -> &'static str {
    if matches!(slot, "wheel" | "trigger") { KEY } else { DIAL }
}

/// What an item can be put down as: a dial's action stands on a dial in a holder of its own.
fn forms(item: &Value) -> Vec<Value> {
    std::iter::once(item.clone()).chain(other_form(item)).collect()
}

/// A dial's action as a dial that has only it, and such a dial as its action.
fn other_form(item: &Value) -> Option<Value> {
    let kind_of = &item["kind"];
    match kind(item) {
        DIAL => {
            let mut slices = json!([item]);
            fill(&mut slices);
            Some(json!({ "id": "", "label": item["label"], "icon": item["icon"], "kind": { "type": DIAL_SLOT, "layout": "single", "slices": slices } }))
        }
        DIAL_SLOT if slot_layout(kind_of) == "single" => kind_of["slices"].get(0).filter(|cell| kind(cell) == DIAL).cloned(),
        _ => None,
    }
}

pub fn empty() -> Value {
    json!({ "id": fresh("slice"), "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } })
}

fn fresh(what: &str) -> String {
    format!("{what}-{:016x}", RandomState::new().build_hasher().finish())
}

/// With ids of its own, also in what it holds: a plugin knows a placed action by its id.
fn copy_of(item: &Value) -> Value {
    let mut copy = item.clone();
    copy["id"] = json!(fresh("slice"));
    if is_container(&copy) {
        copy["kind"]["slices"].as_array_mut().into_iter().flatten().for_each(|cell| *cell = copy_of(cell));
    }
    for steps in ["actions", "toggles"] {
        // Not by index: that would add what isn't there.
        let steps = copy["kind"].get_mut(steps).and_then(Value::as_array_mut);
        steps.into_iter().flatten().for_each(|step| step["cid"] = json!(fresh("step")));
    }
    copy
}

/// The actions in `copy` and those of `item` they are copies of. A plugin keeps settings under their ids.
pub fn copied(item: &Value, copy: &Value) -> Vec<TileCopy> {
    let pairs = actions_in(item).into_iter().zip(actions_in(copy));
    pairs.filter(|((action, from), (same, _))| action == same && !from.is_empty()).map(|((action, from), (_, to))| TileCopy { action: action.into(), from: from.into(), to: to.into() }).collect()
}

/// Every action in a tile, its steps and what it holds, with its id. A dial around it doesn't change that.
fn actions_in(cell: &Value) -> Vec<(&str, &str)> {
    let kind = &cell["kind"];
    let own = kind["action_type"].as_str().zip(cell["id"].as_str());
    let steps = ["actions", "toggles"].into_iter().filter_map(|steps| kind[steps].as_array()).flatten();
    let steps = steps.filter_map(|step| step["action_type"].as_str().zip(step["cid"].as_str()));
    let held = kind["slices"].as_array().into_iter().flatten().flat_map(actions_in);
    own.into_iter().chain(steps).chain(held).collect()
}

/// Give every place all of its cells, each with an id, so that all of them can be edited.
pub fn complete(profile: &mut Value) {
    fill(&mut profile["slices"]);
}

fn fill(slices: &mut Value) {
    let mut cells = std::mem::take(slices).as_array_mut().map(std::mem::take).unwrap_or_default();
    cells.resize_with(cells.len().max(GRID), empty);
    for cell in &mut cells {
        if !cell["kind"].is_object() {
            *cell = empty();
        }
        if cell["id"].as_str().is_none_or(str::is_empty) {
            cell["id"] = json!(fresh("slice"));
        }
        if is_container(cell) {
            let kind = &mut cell["kind"];
            if !kind["slices"].is_array() {
                kind["slices"] = from_items(kind);
            }
            fill(&mut kind["slices"]);
        }
    }
    *slices = Value::Array(cells);
}

/// DEPRECATED: a dial from before it held cells has its actions in `items`. Once it has cells the engine reads
/// only those, so they are carried over. More than its layout has places for go where they aren't shown.
fn from_items(kind: &mut Value) -> Value {
    let places = slot_cells(slot_layout(kind));
    let places = places.iter().copied().chain((0..GRID).filter(|cell| !places.contains(cell)));
    let items = kind.as_object_mut().and_then(|kind| kind.remove("items"));
    let mut cells: Vec<Value> = std::iter::repeat_with(empty).take(GRID).collect();
    for (place, mut item) in places.zip(items.as_ref().and_then(Value::as_array).cloned().unwrap_or_default()) {
        let Some(fields) = item.as_object_mut() else { continue };
        let mut take = |field: &str| fields.remove(field).unwrap_or_default();
        let (id, label, icon, show_title) = (take("cid"), take("label"), take("icon"), take("show_title"));
        cells[place] = json!({ "id": id, "label": label.as_str().unwrap_or(""), "icon": icon, "kind": item });
        if !show_title.is_null() {
            cells[place]["show_title"] = show_title;
        }
    }
    Value::Array(cells)
}

#[cfg(test)]
mod tests {
    use nervedeck_core::profile_types::{self, Control};

    use super::*;

    fn grid() -> ProfileType {
        profile_types::get(profile_types::GRID_TYPE).unwrap()
    }

    /// Two keys, and two dials below them.
    fn device() -> ProfileType {
        let kinds = ["key", "multi", "folder", "link", "dial_slot"].map(str::to_owned).to_vec();
        ProfileType { id: "x:plus".into(), kinds, matrix: vec![vec![Control::Key; 2], vec![Control::Dial; 2]], plugin: Some("x".into()), ..grid() }
    }

    fn cell(id: &str, kind: &str) -> Value {
        json!({ "id": id, "label": id, "icon": "gauge", "kind": { "type": kind, "plugin": "p" } })
    }

    fn slot(id: &str, layout: &str, cells: Vec<Value>) -> Value {
        json!({ "id": id, "label": "", "kind": { "type": "dial_slot", "layout": layout, "slices": cells } })
    }

    fn folder(id: &str, cells: Vec<Value>) -> Value {
        json!({ "id": id, "label": id, "kind": { "type": "folder", "slices": cells } })
    }

    fn profile(cells: Vec<Value>) -> Value {
        let mut profile = json!({ "id": "p", "slices": cells });
        complete(&mut profile);
        profile
    }

    fn inside(id: &str, cell: usize) -> Vec<Inside> {
        vec![Inside { id: id.into(), cell }]
    }

    fn done(profile: &mut Value, path: &[Inside], change: Result<Change, Refused>) {
        apply(profile, path, change.unwrap()).unwrap();
    }

    /// The items of a place, by cell.
    fn items(profile: &Value, path: &[Inside], layout: &ProfileType) -> Vec<(usize, String)> {
        let place = Place::at(profile, path, layout).unwrap();
        (0..place.cells.len()).filter_map(|n| Some((n, name(place.item(n)?).to_owned()))).collect()
    }

    fn named(items: &[(usize, &str)]) -> Vec<(usize, String)> {
        items.iter().map(|(n, name)| (*n, (*name).to_owned())).collect()
    }

    #[test]
    fn items_change_places_are_copied_and_cleared() {
        let (grid, mut p) = (grid(), profile(vec![cell("a", "key"), cell("b", "key")]));
        let at = |p: &Value, id: &str| p["slices"].as_array().unwrap().iter().position(|cell| cell["id"] == id);
        let place = Place::at(&p, &[], &grid).unwrap();
        let swapped = place.swap(0, 1);
        done(&mut p, &[], swapped);
        assert_eq!((at(&p, "a"), at(&p, "b")), (Some(1), Some(0)), "with their ids: a plugin's settings are kept by them");

        let place = Place::at(&p, &[], &grid).unwrap();
        assert_eq!(place.put(9, &cell("c", "key")).unwrap().0, 9, "the free cell that is picked");
        let (to, change) = place.put(0, &cell("c", "key")).unwrap();
        assert_eq!((to, change[0].1["label"].as_str()), (2, Some("c")), "the first free one, when the picked one isn't");
        assert_ne!(change[0].1["id"], "c");
        let before = p.clone();
        let back = apply(&mut p, &[], change).unwrap();
        assert_ne!(p, before);
        apply(&mut p, &[], back);
        assert_eq!(p, before);

        let full = profile(vec![cell("a", "key"); GRID]);
        assert_eq!(Place::at(&full, &[], &grid).unwrap().put(0, &cell("c", "key")), Err(FULL));
        assert_eq!(Place::at(&p, &[], &grid).unwrap().put(0, &cell("c", "dial")), Err(NOT_HERE), "a grid has no dial");
        assert_eq!(Place::at(&p, &[], &grid).unwrap().put(5, &cell("c", "dial")), Err(NOT_THERE));
    }

    #[test]
    fn a_dial_keeps_the_actions_that_fit_another_layout() {
        let names = |dial: &Value| held(dial).into_iter().map(|cell| name(cell).to_owned()).collect::<Vec<_>>();
        let mut dial = slot("d", "stack", vec![empty(), cell("a", "dial"), cell("b", "dial"), cell("c", "dial"), cell("hidden", "dial")]);
        fill(&mut dial["kind"]["slices"]);
        assert_eq!(names(&dial), ["a", "b", "c"]);
        assert_eq!(subject(&dial)["id"], "d");
        set_layout(&mut dial, "single");
        assert_eq!((names(&dial), subject(&dial)["id"].as_str()), (vec!["a".to_owned()], Some("a")));
        assert_eq!(subject_mut(&mut dial)["id"], "a");
        assert_eq!(dial["kind"]["slices"].as_array().unwrap().len(), GRID);
        set_layout(&mut dial, "wheel");
        assert_eq!((names(&dial), subject(&dial)["id"].as_str()), (vec![], Some("d")), "a wheel has keys");
        set_layout(&mut dial, "single");
        assert_eq!(subject(&dial)["id"], "d", "nothing is on it");
    }

    #[test]
    fn a_copy_has_ids_of_its_own_all_the_way_down() {
        let multi = json!({ "id": "m", "label": "m", "kind": { "type": "multi", "actions": [{ "cid": "s1", "wait": 5 }, { "cid": "s2" }] } });
        let copy = copy_of(&folder("f", vec![cell("a", "key"), multi]));
        let text = copy.to_string();
        for id in ["f", "a", "m"] {
            assert!(!text.contains(&format!("\"id\":\"{id}\"")), "{id}: {text}");
        }
        let steps = &copy["kind"]["slices"][1]["kind"]["actions"];
        assert!(steps[0]["cid"] != "s1" && steps[0]["cid"] != steps[1]["cid"] && steps[0]["wait"] == 5, "{steps}");
        assert_eq!(copy["kind"]["slices"][0]["label"], "a");
    }

    #[test]
    fn back_can_be_moved_in_a_grid_and_never_taken_away() {
        let (grid, device) = (grid(), device());
        let back = json!({ "id": "back", "kind": { "type": "back" } });
        let p = profile(vec![folder("f", vec![back.clone(), cell("a", "key")])]);
        let path = inside("f", 0);
        let place = Place::at(&p, &path, &grid).unwrap();
        assert!(place.is_back(0) && place.item(0).is_none() && place.first() == Some(1));
        assert!(place.swap(0, 1).is_ok() && place.swap(1, 0).is_ok());
        assert_eq!(place.put(0, &cell("c", "key")).unwrap().0, 2);

        // On a device it is the first key, also when the document has something else there.
        let p = profile(vec![folder("f", vec![empty(), cell("a", "key")]), folder("g", vec![cell("hidden", "key")])]);
        let place = Place::at(&p, &path, &device).unwrap();
        assert!(place.is_back(0));
        assert_eq!((place.swap(0, 1), place.swap(1, 0)), (Err(BACK), Err(BACK)));
        assert_eq!(place.put(0, &cell("c", "key")), Err(FULL), "not under Back");
        let place = Place::at(&p, &inside("g", 1), &device).unwrap();
        assert!(place.item(0).is_none() && place.first() == Some(1));
    }

    #[test]
    fn a_place_takes_what_its_controls_do() {
        let (grid, device) = (grid(), device());
        let p = profile(vec![cell("a", "key"), folder("f", Vec::new()), slot("vol", "single", vec![cell("Volume", "dial")])]);
        let place = Place::at(&p, &[], &device).unwrap();
        assert_eq!(place.swap(0, 2), Err(NOT_THERE), "a key is no dial");
        assert_eq!(place.swap(0, 7), Err(NOT_THERE), "there is no such control");
        assert!(place.swap(0, 1).is_ok() && place.swap(2, 3).is_ok());
        let path = inside("f", 1);
        let place = Place::at(&p, &path, &device).unwrap();
        assert_eq!(place.put(1, &folder("g", Vec::new())), Err(FOLDER_IN_FOLDER));
        assert_eq!(place.put(1, &slot("vol", "single", Vec::new())), Err(NOT_THERE));
        assert_eq!(place.put(0, &slot("vol", "single", Vec::new())).unwrap().0, 2, "the first dial");
        let p = profile(vec![folder("f", Vec::new())]);
        assert_eq!(Place::at(&p, &inside("f", 0), &grid).unwrap().put(0, &folder("g", Vec::new())), Err(FOLDER_IN_FOLDER));
    }

    #[test]
    fn what_a_control_does_not_take_is_kept_and_not_touched() {
        let (device, mut p) = (device(), profile(vec![cell("hidden", "dial"), cell("a", "key")]));
        let place = Place::at(&p, &[], &device).unwrap();
        assert_eq!((place.item(0), place.first()), (None, Some(1)), "it isn't shown");
        assert_eq!(place.put(0, &cell("c", "key")), Err(FULL));
        assert_eq!(place.swap(1, 0), Err(NOT_THERE));
        p["slices"][1] = empty();
        assert_eq!(Place::at(&p, &[], &device).unwrap().put(0, &cell("c", "key")).unwrap().0, 1);
    }

    #[test]
    fn a_dial_holds_the_actions_its_layout_is_for() {
        let device = device();
        let p = profile(vec![empty(), empty(), slot("s", "stack", vec![cell("a", "dial")]), slot("w", "wheel", vec![cell("k", "key")])]);
        let stack = inside("s", 2);
        let place = Place::at(&p, &stack, &device).unwrap();
        assert_eq!(place.put(0, &cell("b", "dial")).unwrap().0, 1);
        assert_eq!(place.put(1, &cell("b", "key")), Err(NOT_THERE));
        assert_eq!((place.swap(0, 3).is_ok(), place.swap(0, 4)), (true, Err(NOT_THERE)), "it has four places");
        let wheel = inside("w", 3);
        let place = Place::at(&p, &wheel, &device).unwrap();
        assert_eq!(place.put(8, &cell("b", "key")).unwrap().0, 8);
        assert_eq!(place.put(4, &cell("b", "key")).unwrap().0, 1, "that is none of its places");
        assert_eq!(place.put(0, &cell("b", "dial")), Err(NOT_HERE));
    }

    #[test]
    fn a_dials_action_and_the_dial_that_holds_it_are_the_same_to_the_user() {
        let device = device();
        let p = profile(vec![empty(), empty(), empty(), slot("s", "stack", Vec::new())]);
        let action = json!({ "id": "x", "label": "Volume", "icon": "volume", "kind": { "type": "dial", "action_type": "vol", "inputs": { "a": 1 } } });
        let place = Place::at(&p, &[], &device).unwrap();
        assert_eq!(place.put(0, &action), Err(NOT_THERE), "on the key that is picked");
        let (cell, change) = place.put(3, &action).unwrap();
        let dial = &change[0].1;
        assert_eq!((cell, name(dial), opens(dial)), (2, "Volume", false));
        assert_eq!((&dial["kind"]["layout"], &dial["kind"]["slices"][0]["kind"]), (&json!("single"), &action["kind"]));
        assert_eq!(dial["kind"]["slices"].as_array().unwrap().len(), GRID);
        // And into a stack.
        let path = inside("s", 3);
        let (cell, change) = Place::at(&p, &path, &device).unwrap().put(0, dial).unwrap();
        assert_eq!((cell, &change[0].1["kind"], &change[0].1["label"]), (0, &action["kind"], &json!("Volume")));
        assert_ne!(change[0].1["id"], "x");
    }

    #[test]
    fn a_copy_says_what_it_is_a_copy_of() {
        let device = device();
        let multi = json!({ "id": "m", "kind": { "type": "multi", "actions": [{ "cid": "one", "action_type": "lamp" }, { "cid": "two" }, { "cid": "three", "action_type": "fan" }] } });
        let mut lamp = cell("a", "key");
        lamp["kind"]["action_type"] = json!("lamp");
        let item = folder("f", vec![empty(), lamp, multi]);
        let copy = copy_of(&item);
        let made = &copy["kind"]["slices"];
        let is = |action: &str, from: &str, to: &Value| TileCopy { action: action.into(), from: from.into(), to: to.as_str().unwrap().into() };
        assert_eq!(copied(&item, &copy), [is("lamp", "a", &made[1]["id"]), is("lamp", "one", &made[2]["kind"]["actions"][0]["cid"]), is("fan", "three", &made[2]["kind"]["actions"][2]["cid"])]);
        // On a dial it gets one around it.
        let mut level = cell("l", "dial");
        level["kind"]["action_type"] = json!("level");
        let p = profile(Vec::new());
        let (_, change) = Place::at(&p, &[], &device).unwrap().put(2, &level).unwrap();
        assert_eq!(copied(&level, &change[0].1), [is("level", "l", &change[0].1["kind"]["slices"][0]["id"])]);
        level["id"] = json!("");
        assert_eq!(copied(&level, &copy_of(&level)), [], "a new one is no copy");
    }

    #[test]
    fn a_new_tile_goes_where_it_is_let_go() {
        let (grid, device) = (grid(), device());
        let p = profile(vec![cell("a", "key"), folder("f", vec![empty(), cell("in", "key")]), slot("vol", "single", vec![cell("Volume", "dial")]), slot("none", "single", Vec::new())]);
        let place = Place::at(&p, &[], &device).unwrap();
        let label = |change: Result<Change, Refused>| change.map(|change| (change[0].0, name(&change[0].1).to_owned()));
        assert_eq!(label(place.set(0, &cell("b", "key"))), Ok((0, "b".into())), "in place of the action that was there");
        assert_eq!(label(place.set(1, &cell("b", "key"))), Ok((1, "b".into())));
        assert_eq!(place.set(0, &new_folder()), Err(TAKEN));
        assert_eq!((place.set(2, &cell("b", "key")), place.set(0, &cell("b", "dial"))), (Err(NOT_THERE), Err(NOT_THERE)));
        assert_eq!(label(place.set(2, &cell("Mic", "dial"))), Ok((2, "Mic".into())));
        assert_eq!(place.set(3, &new_dial("stack")).unwrap()[0].1["kind"]["layout"], "stack", "a dial for one action that has none is free");
        assert!(place.item(3).is_none() && place.set(9, &cell("b", "key")).is_err());

        let path = inside("f", 1);
        let place = Place::at(&p, &path, &device).unwrap();
        assert_eq!((place.set(0, &cell("b", "key")), place.set(1, &new_folder())), (Err(BACK), Err(FOLDER_IN_FOLDER)));
        assert_eq!(place.set(4, &new_link()), Err(NOT_THERE));
        let new = Place::at(&p, &[], &grid).unwrap().set(4, &new_folder()).unwrap().remove(0).1;
        assert_eq!((new["kind"]["slices"].as_array().unwrap().len(), kind(&new["kind"]["slices"][0]), new["id"] != ""), (GRID, "back", true));
    }

    #[test]
    fn a_free_place_offers_what_it_takes() {
        let (grid, device, ring) = (grid(), device(), profile_types::get(profile_types::RADIAL_TYPE).unwrap());
        let p = profile(vec![folder("f", Vec::new()), empty(), slot("s", "stack", Vec::new()), empty(), slot("w", "wheel", Vec::new())]);
        let offers = |path: &[Inside], layout: &ProfileType, cell: usize| Place::at(&p, path, layout).unwrap().offers(cell);
        assert_eq!(offers(&[], &grid, 1).unwrap(), ["key", "multi", "folder", "link"]);
        assert_eq!(offers(&[], &ring, 1).unwrap(), ["key", "dial", "multi", "folder", "link"]);
        assert_eq!(offers(&[], &device, 3).unwrap(), ["dial", "dial_slot"]);
        assert_eq!((offers(&[], &grid, 0), offers(&inside("f", 0), &device, 0)), (None, None), "it is taken, or Back");
        assert_eq!(offers(&inside("f", 0), &grid, 1).unwrap(), ["key", "multi", "link"]);
        assert_eq!((offers(&inside("s", 2), &device, 0).unwrap(), offers(&inside("s", 2), &device, 7)), (vec!["dial"], None));
        assert_eq!(offers(&inside("w", 4), &grid, 0).unwrap(), ["key"]);
    }

    #[test]
    fn a_dial_from_before_it_had_cells_keeps_its_actions() {
        let one = json!({ "cid": "c1", "type": "key", "label": "One", "icon": "rocket", "plugin": "p", "action_type": "launch", "inputs": { "app": "a" } });
        let old = |layout: &str, items: Value| json!({ "id": "s", "label": "", "kind": { "type": "dial_slot", "layout": layout, "items": items } });
        let p = profile(vec![old("trigger", json!([one, null, { "cid": "c2", "type": "key", "label": "Two", "show_title": false }]))]);
        let kind = &p["slices"][0]["kind"];
        assert!(kind.get("items").is_none());
        assert_eq!(kind["slices"][0], json!({ "id": "c1", "label": "One", "icon": "rocket", "kind": { "type": "key", "plugin": "p", "action_type": "launch", "inputs": { "app": "a" } } }));
        assert_eq!((kind["slices"][1]["kind"]["type"].as_str(), &kind["slices"][2]["id"], &kind["slices"][2]["show_title"]), (Some("empty"), &json!("c2"), &json!(false)));
        let p = profile(vec![old("single", json!([one, one]))]);
        assert_eq!(p["slices"][0]["kind"]["slices"][1]["label"], "One", "one too many isn't thrown away");
    }

    #[test]
    fn every_place_gets_all_its_cells_and_nothing_else_changes() {
        let mut p = json!({ "id": "p", "later": { "x": 1 }, "slices": [cell("a", "key"), { "id": "", "kind": { "type": "empty" } }, folder("f", vec![cell("b", "later-kind")])] });
        complete(&mut p);
        let once = p.clone();
        assert_eq!((p["slices"].as_array().unwrap().len(), p["slices"][2]["kind"]["slices"].as_array().unwrap().len()), (GRID, GRID));
        assert_eq!((&p["later"]["x"], &p["slices"][0], &p["slices"][2]["kind"]["slices"][0]), (&json!(1), &cell("a", "key"), &cell("b", "later-kind")));
        let ids: std::collections::HashSet<_> = p["slices"].as_array().unwrap().iter().map(|cell| cell["id"].as_str().unwrap()).collect();
        assert!(ids.len() == GRID && !ids.contains(""));
        complete(&mut p);
        assert_eq!(p, once);
    }

    #[test]
    fn an_item_goes_by_its_name() {
        assert_eq!(name(&cell(" A very long name ", "key")), "A very long name");
        let mut stack = slot("s", "stack", vec![empty(), cell("Desk", "dial"), cell("Wall", "dial")]);
        assert_eq!((name(&stack), opens(&stack)), ("Desk", true));
        stack["label"] = json!("Lamps");
        assert_eq!(name(&stack), "Lamps");
        stack["kind"]["layout"] = json!("single");
        assert_eq!(name(&stack), "Desk", "a dial with one action is that action");
        assert_eq!(items(&profile(vec![cell("a", "key")]), &[], &grid()), named(&[(0, "a")]));
    }
}
