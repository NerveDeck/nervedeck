//! The one resolver: what a tile shows right now, and what a device's deck
//! screen holds (plans/DUMB_TERMINAL_PLAN.md). Every screen renders this output: the phone gets
//! it as a `deck_view` over the link, a plugin's device as the same event, the editor's canvas through
//! `deck_preview_open`. Nothing else decides what a tile shows.
//!
//!   slice + live runtime          → [`SliceView`] (icon, label, error, a dial's bar and number)
//!   grid + runtime + view state   → [`Tile`]s for the size the device reports
//!   view state + an intent        → an [`Effect`] the app carries out (run, open a wheel, …)
//!
//! Runtime state is owned by the plugin; this only maps what it reported onto what the user
//! declared. It never computes a next state.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Profiles and folders store a fixed 8 × 8 grid (row-major, stride 8).
pub const DECK_COLS: usize = 8;
pub const DECK_ROWS: usize = 8;

// ── One slice ────────────────────────────────────────────────────────────────

/// Runtime state for one instance: owned by the plugin, held only in memory. `label`/`icon` are
/// ephemeral plugin-pushed content overrides.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SliceRuntime {
    pub state: Option<String>,
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Often a `data:` image (album art): shared, so fan-out and every copy are reference
    /// counts instead of copies of the image.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Arc<str>>,
    /// `showOk` / `showAlert`: shown for a moment, then cleared by the host. It is not an error, so
    /// the next press runs as usual.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flash: Option<Flash>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Flash {
    Ok,
    Alert,
}

impl Flash {
    /// The corner badge a tile carries while it shows.
    pub fn badge(self) -> &'static str {
        match self {
            Flash::Ok => "check",
            Flash::Alert => "triangle-alert",
        }
    }
}

/// What a screen says about an alert where it has no badge to draw.
pub const ALERT_MESSAGE: &str = "The plugin reported a problem";

/// The most characters a title shows; a longer one ends in an ellipsis. Screens shrink the font
/// until a title this long fits, and never cut or wrap it themselves.
pub const TITLE_CHARS: usize = 10;

/// The one title rule: a single line (a plugin's line breaks become spaces) of at most
/// [`TITLE_CHARS`] characters.
pub fn fit_title(label: &str) -> String {
    let line = label.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= TITLE_CHARS {
        return line;
    }
    let cut: String = line.chars().take(TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// What a slice shows right now.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct SliceView {
    pub icon: Option<Arc<str>>,
    pub label: String,
    pub error: Option<String>,
    /// A dial's bar and number, as on a hardware dial's display ([`DialItem`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<DialBar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_text: Option<String>,
}

fn is_image_file(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    [".svg", ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico"].iter().any(|e| lower.ends_with(e))
}

fn is_lucide_name(s: &str) -> bool {
    !s.is_empty()
        && s.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
}

/// An icon value: a Lucide name, a custom image path or a `data:` URI.
pub fn is_icon_ref(s: &str) -> bool {
    s.starts_with("data:") || is_lucide_name(s) || is_image_file(s)
}

/// An icon a plugin names: `icon:lucide/<name>` is that Lucide icon, a bare image file is one it
/// ships (`<plugin>/<file>`), other `icon:` values are unknown (None).
pub fn qualify_icon(plugin: Option<&str>, icon: &str) -> Option<String> {
    if icon.is_empty() {
        return None;
    }
    if let Some(name) = icon.strip_prefix("icon:lucide/") {
        return Some(name.to_owned());
    }
    if icon.starts_with("icon:") {
        return None;
    }
    match plugin {
        Some(p) if !p.is_empty() && is_image_file(icon) && !icon.contains('/') => Some(format!("{p}/{icon}")),
        _ => Some(icon.to_owned()),
    }
}

fn str_of<'a>(v: &'a Value) -> Option<&'a str> {
    v.as_str()
}

fn icon_of(v: &Value) -> Option<Arc<str>> {
    v.as_str().filter(|s| !s.is_empty()).map(Arc::from)
}

/// What `slice` shows now, given its runtime. A key shows the declared state (`kind.states`, an
/// entry per state of the action) its reported state number selects, falling back to its own
/// icon and label; a runtime label/icon push (`setTitle` / `setImage`) always wins (a bare image
/// file a plugin pushes is one it ships).
pub fn resolve_slice_view(slice: &Value, rt: Option<&SliceRuntime>) -> SliceView {
    let kind = &slice["kind"];
    let mut icon = icon_of(&slice["icon"]);
    let mut label = str_of(&slice["label"]).unwrap_or("").to_owned();

    if str_of(&kind["type"]) == Some("key") {
        let n = rt.and_then(|r| r.state.as_deref()).and_then(|s| s.trim().parse::<usize>().ok()).unwrap_or(0);
        if let Some(st) = kind["states"].as_array().and_then(|a| a.get(n)) {
            if let Some(i) = icon_of(&st["icon"]) {
                icon = Some(i);
            }
            if let Some(l) = st["label"].as_str() {
                label = l.to_owned();
            }
        }
    }

    if let Some(rt) = rt {
        if let Some(pushed) = rt.icon.as_deref() {
            icon = match kind["plugin"].as_str() {
                Some(p) => qualify_icon(Some(p), pushed).map(Arc::from),
                None => Some(Arc::from(pushed)),
            };
        }
        if let Some(l) = &rt.label {
            label = l.clone();
        }
    }
    let (bar, value_text) = if str_of(&kind["type"]) == Some("dial") { dial_value(slice, rt) } else { (None, None) };
    SliceView { icon, label: fit_title(&label), error:rt.and_then(|r| r.error.clone()), bar, value_text }
}

/// A dial's value: the reported feedback as a number, else its `min` (0).
pub fn resolve_dial_value(slice: &Value, rt: Option<&SliceRuntime>) -> f64 {
    let min = slice["kind"]["min"].as_f64().unwrap_or(0.0);
    rt.and_then(|r| r.state.as_deref())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite())
        .unwrap_or(min)
}

/// The corner badge a kind carries where it would otherwise look like a plain button.
pub fn type_badge(kind_type: &str) -> Option<&'static str> {
    match kind_type {
        "folder" => Some("folder"),
        "link" => Some("link"),
        _ => None,
    }
}

// ── Tiles ────────────────────────────────────────────────────────────────────

/// A dial's bar: its feedback value in its range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DialBar {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub vertical: bool,
}

/// One tile as a device draws it: where it sits in the grid it reported, how many cells it
/// covers, and its content. `title` is empty when hidden, `icon` None when not shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tile {
    pub id: String,
    pub col: u8,
    pub row: u8,
    /// The slice's kind (`key`, `dial`, `folder`, `link`, `multi`, `dial_slot`, `back`) or `empty`.
    /// Devices draw by it.
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<DialBar>,
    /// A dial slot's number as text (`42%`), when its current action has a range: drawn beside the bar.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_text: Option<String>,
    /// Its own work is running (a dynamic action being fetched).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub busy: bool,
    /// The region of the device layout the tile is in (`keys`, `dials`, …); `col` / `row` are then
    /// the position inside that region. None on a plain grid.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// A dial slot: what its display shows besides the title and icon.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dial: Option<DialInfo>,
    /// A preview's tiles only: the cell of the grid being shown (an index of the 8-wide profile
    /// grid, or of the open slot's) the tile is, so an editor can tell which cell was meant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell: Option<usize>,
}

/// A dial slot's display: its layout, which of its items is current and how many it has.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DialInfo {
    pub layout: String,
    pub index: usize,
    pub count: usize,
    /// The current item's id: its state pushes refresh the slot's tile.
    pub item: String,
    /// A wheel or a trigger shows several of its actions at once, each with its own title and icon:
    /// the one before, the one that runs on a press and the one after for a wheel; the left turn,
    /// the press and the right turn for a trigger. `focus` is the one that runs on a press (the
    /// middle one). A place with no action is None. Empty for a single or a stack.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<Option<DialItem>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub focus: Vec<u8>,
    /// Every action of the slot as it shows, in role order (a trigger's empty places are None). The
    /// processed profile holds this and no selection: which one is in front is the client's own state
    /// (a device keeps it, and turning a wheel never reaches the host). An editor's canvas gets the
    /// first one in front through [`apply_pos`] instead.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub all: Vec<Option<DialItem>>,
}

/// One action shown on a dial's display besides the current one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DialItem {
    /// The action's id: what a device names when it runs it.
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Arc<str>>,
    /// Its live error (the slot's tile shows it while this one is in front).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// A dial action that declares a range (`min`, `max`) and reports a number as its state: the
    /// bar a hardware display draws, and the number as text (`42%`) beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bar: Option<DialBar>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_text: Option<String>,
}

/// A dial item's bar and its number as text, when its action declares a range and its state is a number.
/// Without a range there is no bar; a state that is not a number is a plugin's own text
/// (`setFeedback`'s `value`, such as a time) and is shown as it is.
fn dial_value(item: &Value, rt: Option<&SliceRuntime>) -> (Option<DialBar>, Option<String>) {
    let kind = &item["kind"];
    let (Some(min), Some(max)) = (kind["min"].as_f64(), kind["max"].as_f64()) else {
        return (None, rt.and_then(|r| r.state.clone()).filter(|s| !s.is_empty() && s.trim().parse::<f64>().is_err()));
    };
    let value = rt
        .and_then(|r| r.state.as_deref())
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|n| n.is_finite());
    let (Some(value), true) = (value, max > min) else { return (None, None) };
    let unit = kind["unit"].as_str().unwrap_or("");
    let n = if value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value:.1}") };
    let text = match unit {
        "" => n,
        "%" | "°" => format!("{n}{unit}"),
        u => format!("{n} {u}"),
    };
    (Some(DialBar { value, min, max, vertical: false }), Some(text))
}

/// Put a dial slot's tile at the selection `pos` of one client: the current action (a stack's dial,
/// a wheel's selected tile, a trigger's press), and the ones around it for a wheel or a trigger. The
/// processed profile holds every action; this only picks, nothing is resolved here.
pub fn apply_pos(tile: &mut Tile, pos: usize) {
    let Some(mut d) = tile.dial.take() else { return };
    let n = d.all.len();
    let pos = if n == 0 { 0 } else { pos % n };
    let current = match d.layout.as_str() {
        "wheel" | "stack" => d.all.get(pos),
        "trigger" => d.all.get(1),
        _ => d.all.first(),
    }
    .and_then(Option::as_ref);
    (d.index, d.count) = (pos, n);
    d.item = current.map(|c| c.id.clone()).unwrap_or_default();
    tile.title = current.map(|c| c.title.clone()).unwrap_or_default();
    tile.icon = current.and_then(|c| c.icon.clone());
    tile.error = current.and_then(|c| c.error.clone());
    tile.bar = current.and_then(|c| c.bar.clone());
    tile.value_text = current.and_then(|c| c.value_text.clone());
    d.items = match d.layout.as_str() {
        "wheel" if n >= 1 => vec![
            if n >= 2 { d.all[(pos + n - 1) % n].clone() } else { None },
            d.all[pos].clone(),
            if n >= 2 { d.all[(pos + 1) % n].clone() } else { None },
        ],
        "trigger" => (0..3).map(|i| d.all.get(i).cloned().flatten()).collect(),
        _ => Vec::new(),
    };
    d.focus = if d.items.is_empty() { Vec::new() } else { vec![1] };
    tile.dial = Some(d);
}

impl Tile {
    fn empty(id: String, col: usize, row: usize) -> Tile {
        Tile {
            id,
            col: col as u8,
            row: row as u8,
            kind: "empty".into(),
            title: String::new(),
            icon: None,
            badge: None,
            error: None,
            bar: None,
            value_text: None,
            busy: false,
            region: None,
            dial: None,
            cell: None,
        }
    }
}

/// The most ticks one `dial_turn` counts (a faster spin arrives as several intents).
const MAX_DIAL_TICKS: i64 = 100;

/// A slice as the type shows it: one it doesn't support is an empty cell, so it is drawn and run as nothing.
fn disable_unsupported(slice: &Value, profile_type: &str) -> Value {
    if crate::profile_types::supports(profile_type, slice["kind"]["type"].as_str().unwrap_or("")) {
        return slice.clone();
    }
    serde_json::json!({ "id": slice["id"], "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } })
}

/// Clamp a device's grid size to 1..=8.
pub fn clamp_dim(n: u64) -> usize {
    (n as usize).clamp(1, DECK_COLS)
}

fn slot_id(idx: usize) -> String {
    format!("@{idx}")
}

/// A dial slot's tile: every action of the slot resolved (title already filtered by the slot's
/// Show title and the action's own, live icon and state), set to its first as a start. A client puts
/// it at its own selection with [`apply_pos`].
fn dial_slot_tile(s: &Value, id: &str, col: usize, row: usize, show_labels: bool, runtime: &dyn Fn(&str) -> Option<SliceRuntime>) -> Tile {
    // A single slot is only a holder for its action: it has no title switch of its own, the action's decides.
    let slot_shows = s["kind"]["layout"].as_str() == Some("single") || s["show_title"].as_bool().unwrap_or(show_labels);
    let all: Vec<Option<DialItem>> = s["kind"]["all"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|e| {
                    e["label"].is_string().then(|| {
                        let item = e["id"].as_str().unwrap_or_default().to_owned();
                        let live = runtime(&item);
                        let v = resolve_slice_view(e, live.as_ref());
                        let shows = slot_shows && e["show_title"].as_bool().unwrap_or(show_labels);
                        let (bar, value_text) = dial_value(e, live.as_ref());
                        let alert = || live.as_ref().and_then(|r| r.flash).filter(|f| *f == Flash::Alert).map(|_| ALERT_MESSAGE.to_owned());
                        DialItem { id: item, title: if shows { v.label } else { String::new() }, icon: v.icon.filter(|i| !i.is_empty()), error: v.error.or_else(alert), bar, value_text }
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let mut tile = Tile::empty(id.to_owned(), col, row);
    tile.kind = "dial_slot".into();
    tile.dial = Some(DialInfo { layout: s["kind"]["layout"].as_str().unwrap_or("single").to_owned(), index: 0, count: 0, item: String::new(), items: Vec::new(), focus: Vec::new(), all });
    apply_pos(&mut tile, 0);
    tile
}

/// The tiles of a `rows` × `cols` crop (top left) of an 8 × 8 grid. Every tile is one cell, as on a
/// Stream Deck: keys cannot be joined into bigger ones.
pub fn grid_tiles(
    slices: &[Value],
    rows: usize,
    cols: usize,
    show_labels: bool,
    runtime: &dyn Fn(&str) -> Option<SliceRuntime>,
    busy: Option<&str>,
) -> Vec<Tile> {
    tiles_of(slices, DECK_COLS, rows.clamp(1, DECK_ROWS), cols.clamp(1, DECK_COLS), show_labels, runtime, busy)
}

/// The tiles of `r` × `c` cells of a list laid out `stride` to a row.
fn tiles_of(
    slices: &[Value],
    stride: usize,
    r: usize,
    c: usize,
    show_labels: bool,
    runtime: &dyn Fn(&str) -> Option<SliceRuntime>,
    busy: Option<&str>,
) -> Vec<Tile> {
    let at = |row: usize, col: usize| slices.get(row * stride + col);

    let mut out = Vec::with_capacity(r * c);
    for row in 0..r {
        for col in 0..c {
            let idx = row * stride + col;
            let Some(s) = at(row, col) else {
                out.push(Tile::empty(slot_id(idx), col, row));
                continue;
            };
            let t = s["kind"]["type"].as_str().unwrap_or("");
            let id = s["id"].as_str().map(str::to_owned).unwrap_or_else(|| slot_id(idx));
            if t.is_empty() || t == "empty" {
                out.push(Tile::empty(if t == "empty" { id } else { slot_id(idx) }, col, row));
                continue;
            }
            if t == "dial_slot" {
                out.push(dial_slot_tile(s, &id, col, row, show_labels, runtime));
                continue;
            }
            let rt = runtime(&id);
            let view = resolve_slice_view(s, rt.as_ref());
            let shows_title = s["show_title"].as_bool().unwrap_or(show_labels);
            let dial = t == "dial";
            out.push(Tile {
                id: id.clone(),
                col: col as u8,
                row: row as u8,
                kind: t.to_owned(),
                title: if shows_title { view.label } else { String::new() },
                icon: view.icon,
                // A dial is a bar already.
                badge: rt.as_ref().and_then(|r| r.flash).map(Flash::badge).or(if dial { None } else { type_badge(t) }),
                error: view.error,
                bar: dial.then(|| DialBar {
                    value: resolve_dial_value(s, rt.as_ref()),
                    min: s["kind"]["min"].as_f64().unwrap_or(0.0),
                    max: s["kind"]["max"].as_f64().unwrap_or(100.0),
                    vertical: false,
                }),
                value_text: None,
                busy: busy == Some(id.as_str()),
                region: None,
                cell: None,
                dial: None,
            });
        }
    }
    out
}

/// `slices` with every dial slot replaced by its layout and all its actions (`kind.all`, each with
/// its own kind, so its live view resolves like a key's). Which one is current is not decided here.
pub fn show_slots(slices: Vec<Value>) -> Vec<Value> {
    slices
        .into_iter()
        .map(|s| {
            if s["kind"]["type"].as_str() != Some("dial_slot") {
                return s;
            }
            let (layout, items) = slot_parts(&s);
            let all: Vec<Value> = items
                .iter()
                .map(|c| if c.is_null() { Value::Null } else { serde_json::json!({ "id": c["cid"], "label": c["label"], "icon": c["icon"], "show_title": c["show_title"], "kind": c }) })
                .collect();
            serde_json::json!({ "id": s["id"], "show_title": s["show_title"], "kind": { "type": "dial_slot", "layout": layout, "all": all } })
        })
        .collect()
}

/// A device layout's tiles, one per control, in the order the profile holds them: each key with its
/// place in the matrix (region `keys`), each dial with its number as the column (region `dials`). An
/// item the control doesn't take is an empty tile. In a folder the first key is Back, always.
pub fn layout_tiles(
    ty: &crate::profile_types::ProfileType,
    slices: &[Value],
    show_labels: bool,
    runtime: &dyn Fn(&str) -> Option<SliceRuntime>,
    busy: Option<&str>,
    in_folder: bool,
) -> Vec<Tile> {
    use crate::profile_types::Control;
    let keys = ty.keys();
    let total = keys.len() + ty.dials();
    let mut cells: Vec<Value> = (0..total)
        .map(|i| {
            let (Some(s), Some(control)) = (slices.get(i), ty.control(i)) else { return Value::Null };
            if ty.takes(control, s["kind"]["type"].as_str().unwrap_or("")) {
                s.clone()
            } else {
                serde_json::json!({ "id": s["id"], "label": "", "icon": null, "show_title": false, "kind": { "type": "empty" } })
            }
        })
        .collect();
    if in_folder && !keys.is_empty() {
        cells[0] = serde_json::json!({ "id": "@back", "label": "Back", "icon": "arrow-left", "show_title": true, "kind": { "type": "back" } });
    }
    let cells = show_slots(cells);
    let mut out = tiles_of(&cells, total, 1, total, show_labels, runtime, busy);
    for (i, t) in out.iter_mut().enumerate() {
        let (region, index, (col, row)) = match ty.control(i) {
            Some(Control::Dial) => ("dials", i - keys.len(), (i - keys.len(), 0)),
            _ => ("keys", i, keys[i]),
        };
        (t.col, t.row) = (col as u8, row as u8);
        if t.id.starts_with('@') && t.id != "@back" {
            t.id = format!("@{region}:{index}");
        }
        t.region = Some(region.into());
        // A dial on a key (a ring's): its bar and number, as a hardware dial shows them.
        if t.kind == "dial" {
            (t.bar, t.value_text) = dial_value(&cells[i], runtime(&t.id).as_ref());
        }
    }
    out
}

/// The cells of a dial slot's own grid that hold its actions, in role order (indexes of its 8-wide
/// grid, like a folder's): a stack's four dials, a wheel's 4 x 2 tiles, a trigger's left / press /
/// right, a single's one.
pub fn slot_cells(layout: &str) -> &'static [usize] {
    match layout {
        "stack" => &[0, 1, 2, 3],
        "wheel" => &[0, 1, 2, 3, 8, 9, 10, 11],
        "trigger" => &[0, 1, 2],
        _ => &[0],
    }
}

/// The trigger a dial's contract event runs its action with.
fn dial_trigger(event: &str) -> &'static str {
    match event {
        "dialDown" => "down",
        "dialUp" => "up",
        _ => "tap",
    }
}

/// The ids plugins know the actions of `slice` by: its own for a key or a dial, its steps' for a
/// multi-action, its actions' for a dial slot. A folder or link holds none of its own.
pub fn action_ids(slice: &Value, out: &mut std::collections::HashSet<String>) {
    let kind = &slice["kind"];
    let mut add = |v: &Value| {
        if let Some(id) = v.as_str() {
            out.insert(id.to_owned());
        }
    };
    match kind["type"].as_str().unwrap_or("") {
        "key" | "dial" => add(&slice["id"]),
        "multi" => kind["actions"].as_array().into_iter().flatten().for_each(|c| add(&c["cid"])),
        "dial_slot" => slot_parts(slice).1.iter().for_each(|c| add(&c["cid"])),
        _ => {}
    }
}

/// A dial slot's layout and its actions, each as the old `items` shape: the cell's kind with its
/// `cid` (the cell's id), `label` and `icon`. A trigger always has three places (None = Null); the
/// others list the cells that hold an action, in order. A slot is a container like a folder: its
/// cells are in `kind.slices`. DEPRECATED: a slot from before that kept `kind.items` is still read.
fn slot_parts(slice: &Value) -> (&str, Vec<Value>) {
    let kind = &slice["kind"];
    let layout = kind["layout"].as_str().unwrap_or("single");
    if !kind["slices"].is_array() {
        return (layout, kind["items"].as_array().cloned().unwrap_or_default());
    }
    let cells = kind["slices"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let item_of = |idx: usize| -> Option<Value> {
        let c = cells.get(idx)?;
        if matches!(c["kind"]["type"].as_str().unwrap_or("empty"), "empty" | "back" | "") {
            return None;
        }
        let mut it = c["kind"].clone();
        it["cid"] = c["id"].clone();
        it["label"] = c["label"].clone();
        it["icon"] = c["icon"].clone();
        it["show_title"] = c["show_title"].clone();
        Some(it)
    };
    let places = slot_cells(layout);
    let items = if layout == "trigger" {
        places.iter().map(|&i| item_of(i).unwrap_or(Value::Null)).collect()
    } else {
        places.iter().filter_map(|&i| item_of(i)).collect()
    };
    (layout, items)
}

// ── A device's deck screen ───────────────────────────────────────────────────

/// Where one device's deck is: the host keeps it, the device only sends intents.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ViewState {
    pub profile: Option<String>,
    pub folder: Option<String>,
    pub locked: bool,
    pub cols: usize,
    pub rows: usize,
    /// The PC's auto-open pick when this view last followed it: a device coming back keeps its
    /// profile unless the pick moved since.
    pub auto_seen: Option<String>,
    /// A preview (the editors' canvases) is a client like a device, with two differences: the
    /// profile and the open container (a folder or a dial slot) are what the editor says, not what
    /// a device did, and its tiles are the whole 8 × 8 with the profile cell each one is.
    pub preview: bool,
    /// Which action of each dial slot (by tile id) is in front: a wheel's selection, a stack's current
    /// dial. A hardware deck sends raw dial events, the host owns what they select; a phone has no dials.
    pub dial_sel: std::collections::HashMap<String, usize>,
}

/// A profile in the device's switcher.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfileCard {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// What a device's deck screen shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DeckView {
    /// Grows with every view sent; a tile patch names the one it applies to.
    pub rev: u64,
    pub profiles: Vec<ProfileCard>,
    /// The profile on screen (None: the PC has no deck profiles).
    pub profile: Option<String>,
    pub index: usize,
    pub locked: bool,
    /// Always `grid`: a profile, a folder or a dial slot.
    pub page: &'static str,
    /// The profile's type when it is a device layout: the tiles then carry their region.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// The open folder, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// There is somewhere to go back to (inside a folder).
    pub back: bool,
    pub cols: usize,
    pub rows: usize,
    pub tiles: Vec<Tile>,
    /// A preview's: the controls the tiles are drawn in (the type's matrix, or a stack's four dials).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub matrix: Vec<Vec<crate::profile_types::Control>>,
    /// A preview's: the layout of the dial slot that is open (its cells are the tiles).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot: Option<String>,
}

/// What a device did.
#[derive(Debug, Clone, PartialEq)]
pub enum Intent {
    /// An input of the Stream Deck contract as a device sends it: `keyDown`, `keyUp`, `dialRotate`,
    /// `dialDown`, `dialUp` or `touchTap` at the `column` / `row` of its `region` (a device layout's
    /// `keys` or `dials`; none on a plain grid), a dial turn with its signed `ticks`. The host finds
    /// the cell and decides what it means.
    Input { event: String, region: Option<String>, column: usize, row: usize, ticks: i32 },
    /// A tap: `keyDown` then `keyUp`.
    Press(String),
    /// `keyDown` alone (a hardware key pressed, a finger down on a phone key).
    KeyDown(String),
    /// `keyUp` alone.
    KeyUp(String),
    /// A dial action placed on a dial directly turned: signed ticks, positive is right (clockwise).
    /// (A device's dial slots take [`Intent::Input`]; this is what it becomes on a plain dial.)
    DialTurn(String, i32),
    /// Hardware back / the page's Back.
    Back,
    /// A swipe in the profile strip: -1 = finger moved right (back, else previous), 1 = next.
    Swipe(i32),
    SelectProfile(String),
    SetLock(bool),
    SetSize { cols: usize, rows: usize },
}

impl Intent {
    /// From a `deck_view_intent` command's params.
    pub fn from_params(p: &Value) -> Result<Intent, String> {
        // The contract's own events: what a Stream Deck or a phone key sends.
        if let Some(event) = p["event"].as_str() {
            if !["keyDown", "keyUp", "dialRotate", "dialDown", "dialUp", "touchTap"].contains(&event) {
                return Err(format!("unknown event '{event}'"));
            }
            let at = &p["payload"]["coordinates"];
            let (column, row) = (at["column"].as_u64().ok_or("missing coordinates.column")?, at["row"].as_u64().ok_or("missing coordinates.row")?);
            let ticks = p["payload"]["ticks"].as_i64().unwrap_or(0).clamp(-MAX_DIAL_TICKS, MAX_DIAL_TICKS) as i32;
            return Ok(Intent::Input { event: event.to_owned(), region: p["payload"]["region"].as_str().map(str::to_owned), column: column as usize, row: row as usize, ticks });
        }
        Ok(match p["intent"].as_str().unwrap_or_default() {
            "back" => Intent::Back,
            "swipe" => Intent::Swipe(if p["dir"].as_i64().unwrap_or(1) < 0 { -1 } else { 1 }),
            "select_profile" => Intent::SelectProfile(p["profile"].as_str().ok_or("missing param 'profile'")?.to_owned()),
            "lock" => Intent::SetLock(true),
            "unlock" => Intent::SetLock(false),
            "set_size" => Intent::SetSize {
                cols: clamp_dim(p["cols"].as_u64().unwrap_or(4)),
                rows: clamp_dim(p["rows"].as_u64().unwrap_or(4)),
            },
            other => return Err(format!("unknown intent '{other}'")),
        })
    }
}

/// What the app has to do for an intent. The view state is already updated.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Nothing happened.
    None,
    /// The view changed (navigation); send it.
    Changed,
    /// Not allowed right now (the profile is locked); `tile` = the tile that asked.
    Refused { reason: &'static str, tile: Option<String> },
    ClearError(String),
    /// Run a deck slice (`profile` is the root profile the slice is in, folders included).
    Execute { profile: String, slice: String, trigger: &'static str, value: Option<f64> },
    /// Run one item of a dial slot: `slice` is the item as a slice of its own (its `cid` is its id).
    ExecuteItem { slice: Value, trigger: &'static str, value: Option<f64> },
}

fn profiles(doc: &Value) -> &[Value] {
    doc["deck_profiles"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// The ids of the deck profiles of `doc`.
pub fn profile_ids(doc: &Value) -> Vec<String> {
    profiles(doc).iter().filter_map(|p| p["id"].as_str().map(str::to_owned)).collect()
}

pub fn profile_by_id<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    profiles(doc).iter().find(|p| p["id"].as_str() == Some(id))
}

/// The profiles one client may see, in the deck's order, and the client's own default: borrowed
/// from the deck document, never copied (plans/DECK_CLEANUP_PLAN.md, phase 5). A device sees the
/// profiles of its type, narrowed to the list it was given; a phone and a hardware deck each get
/// their own.
#[derive(Clone)]
pub struct Deck<'a> {
    list: std::borrow::Cow<'a, [&'a Value]>,
    default: Option<&'a str>,
}

impl<'a> Deck<'a> {
    /// The deck as one device sees it: only the profiles in `allowed` (None: every profile of
    /// `device_type`; Some: those of the list that exist and have that type), and `default` as its
    /// default when that is one of them (else the first profile is).
    pub fn of(doc: &'a Value, device_type: &str, allowed: Option<&[String]>, default: Option<&'a str>) -> Deck<'a> {
        let list: Vec<&'a Value> = profiles(doc)
            .iter()
            .filter(|p| crate::deck::profile_type(p) == device_type)
            .filter(|p| allowed.is_none_or(|list| p["id"].as_str().is_some_and(|id| list.iter().any(|a| a == id))))
            .collect();
        let default = default.filter(|d| list.iter().any(|p| p["id"].as_str() == Some(d)));
        Deck { list: std::borrow::Cow::Owned(list), default }
    }

    /// The profiles, in order.
    pub fn profiles(&self) -> impl Iterator<Item = &'a Value> + '_ {
        self.list.iter().copied()
    }

    fn list(&self) -> &[&'a Value] {
        &self.list
    }

    pub fn by_id(&self, id: &str) -> Option<&'a Value> {
        self.profiles().find(|p| p["id"].as_str() == Some(id))
    }

    /// The device's default, else its first profile.
    pub fn default_id(&self) -> Option<&'a str> {
        self.default.filter(|id| self.by_id(id).is_some()).or_else(|| self.list.first().and_then(|p| p["id"].as_str()))
    }
}

/// What a client's deck can be read from: a whole deck document (`deck_profiles`, and the
/// `device_default` that `Deck::of` would have given it), or a [`Deck`] already scoped to a device.
pub trait AsDeck {
    fn deck(&self) -> Deck<'_>;
}

impl AsDeck for Value {
    fn deck(&self) -> Deck<'_> {
        Deck { list: std::borrow::Cow::Owned(profiles(self).iter().collect()), default: self["device_default"].as_str() }
    }
}

impl AsDeck for Arc<Value> {
    fn deck(&self) -> Deck<'_> {
        self.as_ref().deck()
    }
}

impl<'a> AsDeck for Deck<'a> {
    fn deck(&self) -> Deck<'_> {
        Deck { list: std::borrow::Cow::Borrowed(self.list.as_ref()), default: self.default }
    }
}

/// Where the PC's auto-open pick sends a device: the pick when the device can open it, else (no
/// rule matches, or it matches a profile this device doesn't have) the device's own default.
fn auto_target<'a>(deck: &Deck<'a>, auto: Option<&'a str>) -> Option<&'a str> {
    auto.filter(|id| deck.by_id(id).is_some()).or_else(|| deck.default_id())
}

/// The folders of `profile`, its dial slots and those in its folders: all hold their own grid of cells.
fn containers(profile: &Value) -> impl Iterator<Item = &Value> {
    fn cells(of: &Value) -> &[Value] {
        of["slices"].as_array().map_or(&[], Vec::as_slice)
    }
    let is = |s: &Value, kind: &str| s["kind"]["type"].as_str() == Some(kind);
    cells(profile).iter().filter(move |s| is(s, "folder") || is(s, "dial_slot")).flat_map(move |s| {
        let inside = if is(s, "folder") { cells(&s["kind"]) } else { &[] };
        std::iter::once(s).chain(inside.iter().filter(move |s| is(s, "dial_slot")))
    })
}

/// The folder, or in a preview a dial slot, that is open.
fn container_of<'a>(profile: &'a Value, id: &str, preview: bool) -> Option<&'a Value> {
    containers(profile).find(|s| s["id"].as_str() == Some(id) && (preview || s["kind"]["type"] == "folder"))
}

/// The grid a dial slot's cells are shown in: columns, rows (the cells are those of [`slot_cells`]).
pub fn slot_grid(layout: &str) -> (usize, usize) {
    match layout {
        "stack" => (4, 1),
        "wheel" => (4, 2),
        "trigger" => (3, 1),
        _ => (1, 1),
    }
}

impl ViewState {
    /// A device opens its deck. `remembered`: where it was left (this run); `lock`: the profile
    /// it is locked to (kept on the PC); `auto`: the PC's auto-open pick now.
    pub fn open(doc: &impl AsDeck, remembered: Option<ViewState>, lock: Option<&str>, auto: Option<&str>, cols: usize, rows: usize) -> ViewState {
        let doc = &doc.deck();
        let mut s = remembered.unwrap_or_default();
        s.cols = cols.clamp(1, DECK_COLS);
        s.rows = rows.clamp(1, DECK_ROWS);
        match lock.filter(|id| doc.by_id(id).is_some()) {
            Some(id) => {
                if s.profile.as_deref() != Some(id) {
                    s.go_to(id);
                }
                s.locked = true;
            }
            None => {
                s.locked = false;
                // Back to where it was, unless the PC's pick moved since (then the new pick).
                if s.profile.is_none() || s.auto_seen.as_deref() != auto {
                    if let Some(id) = auto_target(doc, auto) {
                        if s.profile.as_deref() != Some(id) {
                            s.go_to(id);
                        }
                    }
                }
            }
        }
        s.auto_seen = auto.map(str::to_owned);
        s.reconcile(doc);
        s
    }

    /// A preview client's pointer: `profile`, and the folder or dial slot `container` that is open in
    /// it. What the editor says, not what a device did; its page is the whole profile grid.
    pub fn open_preview(doc: &impl AsDeck, profile: &str, container: Option<&str>) -> ViewState {
        let doc = &doc.deck();
        let mut s = ViewState { preview: true, cols: DECK_COLS, rows: DECK_ROWS, ..Default::default() };
        if doc.by_id(profile).is_some() {
            s.profile = Some(profile.to_owned());
            s.folder = container.map(str::to_owned);
        }
        s.reconcile(doc);
        s
    }

    fn go_to(&mut self, id: &str) {
        self.profile = Some(id.to_owned());
        self.folder = None;
    }

    /// The profile on screen.
    pub fn current<'a>(&self, doc: &'a impl AsDeck) -> Option<&'a Value> {
        self.current_in(&doc.deck())
    }

    fn current_in<'a>(&self, deck: &Deck<'a>) -> Option<&'a Value> {
        self.profile.as_deref().and_then(|id| deck.by_id(id))
    }

    /// Make the state fit the document (a profile, folder or action was removed or changed).
    pub fn reconcile(&mut self, doc: &impl AsDeck) {
        let doc = &doc.deck();
        if self.current_in(doc).is_none() {
            let next = doc.default_id().map(str::to_owned);
            // The locked profile is gone: nothing to stay locked to.
            self.locked = false;
            match next {
                Some(id) => self.go_to(&id),
                None => *self = ViewState { cols: self.cols, rows: self.rows, auto_seen: self.auto_seen.clone(), ..Default::default() },
            }
        }
        let Some(profile) = self.current_in(doc) else { return };
        if self.folder.as_deref().is_some_and(|f| container_of(profile, f, self.preview).is_none()) {
            self.folder = None;
        }
    }

    /// The PC's auto-open pick changed: follow it unless locked. True when the view changed.
    pub fn follow_auto(&mut self, doc: &impl AsDeck, auto: Option<&str>) -> bool {
        let doc = &doc.deck();
        if self.auto_seen.as_deref() == auto {
            return false;
        }
        self.auto_seen = auto.map(str::to_owned);
        if self.locked {
            return false;
        }
        match auto_target(doc, auto) {
            Some(id) if self.profile.as_deref() != Some(id) => {
                let id = id.to_owned();
                self.go_to(&id);
                true
            }
            _ => false,
        }
    }

    /// Switch profile (a link, swipe, the switcher). Refused while locked.
    fn switch(&mut self, doc: &Deck<'_>, id: &str, tile: Option<String>) -> Effect {
        if doc.by_id(id).is_none() {
            return Effect::None; // a deleted link target does nothing
        }
        if self.locked {
            return Effect::Refused { reason: "locked", tile };
        }
        if self.profile.as_deref() == Some(id) {
            return Effect::None;
        }
        self.go_to(id);
        Effect::Changed
    }

    fn grid<'a>(&self, doc: &Deck<'a>) -> &'a [Value] {
        let Some(profile) = self.current_in(doc) else { return &[] };
        let slices = match self.folder.as_deref().and_then(|f| container_of(profile, f, self.preview)) {
            Some(folder) => &folder["kind"]["slices"],
            None => &profile["slices"],
        };
        slices.as_array().map(Vec::as_slice).unwrap_or(&[])
    }

    /// Carry out an intent. `error_of`: the live error of an instance.
    pub fn apply(&mut self, doc: &impl AsDeck, intent: Intent, error_of: &dyn Fn(&str) -> bool) -> Effect {
        let doc = &doc.deck();
        let profile_id = self.profile.clone().unwrap_or_default();
        match intent {
            Intent::Input { event, region, column, row, ticks } => self.input(doc, &event, region.as_deref(), column, row, ticks, error_of),
            Intent::SetSize { cols, rows } => {
                if (cols, rows) == (self.cols, self.rows) {
                    return Effect::None;
                }
                (self.cols, self.rows) = (cols, rows);
                Effect::Changed
            }
            Intent::SetLock(on) => {
                if self.locked == on || self.profile.is_none() {
                    return Effect::None;
                }
                self.locked = on;
                Effect::Changed
            }
            Intent::SelectProfile(id) => self.switch(doc, &id, None),
            Intent::Back => self.back(),
            Intent::Swipe(dir) => {
                if dir < 0 {
                    if let e @ Effect::Changed = self.back() {
                        return e;
                    }
                }
                let list = doc.list();
                if list.len() < 2 {
                    return Effect::None;
                }
                let at = list.iter().position(|p| p["id"].as_str() == self.profile.as_deref()).unwrap_or(0) as i64;
                let next = (at + dir as i64).rem_euclid(list.len() as i64) as usize;
                let id = list[next]["id"].as_str().unwrap_or_default().to_owned();
                self.switch(doc, &id, None)
            }
            Intent::Press(tile) => {
                // A device layout's first key is Back inside a folder (it is not an item of the profile).
                if tile == "@back" && self.folder.is_some() {
                    return self.back();
                }
                let Some(slice) = self.grid(doc).iter().find(|s| s["id"].as_str() == Some(tile.as_str())) else { return Effect::None };
                let t = slice["kind"]["type"].as_str().unwrap_or("empty");
                if t == "empty" || !self.allows_tile(doc, &tile, t) {
                    return Effect::None;
                }
                // A dial slot takes dial events (`Intent::Input`), not a press on its tile.
                if t == "dial_slot" {
                    return Effect::None;
                }
                // A tile showing an error: the tap clears it instead of running.
                if t != "folder" && t != "back" && error_of(&tile) {
                    return Effect::ClearError(tile);
                }
                match t {
                    "back" => self.back(),
                    "folder" => {
                        self.folder = Some(tile);
                        Effect::Changed
                    }
                    "link" => {
                        let target = slice["kind"]["profile_id"].as_str().unwrap_or_default().to_owned();
                        self.switch(doc, &target, Some(tile))
                    }
                    _ => Effect::Execute { profile: profile_id, slice: tile, trigger: "press", value: None },
                }
            }
            Intent::KeyDown(tile) => match self.kind_of(doc, &tile) {
                // A touch on a key showing an error only clears it, as a tap does.
                Some("key") if error_of(&tile) => Effect::ClearError(tile),
                Some("key") if self.allows_tile(doc, &tile, "key") => Effect::Execute { profile: profile_id, slice: tile, trigger: "down", value: None },
                _ => Effect::None,
            },
            Intent::KeyUp(tile) => match self.kind_of(doc, &tile) {
                Some("key") if self.allows_tile(doc, &tile, "key") => Effect::Execute { profile: profile_id, slice: tile, trigger: "up", value: None },
                _ => Effect::None,
            },
                        Intent::DialTurn(tile, ticks) => match self.kind_of(doc, &tile) {
                Some("dial") if self.allows_tile(doc, &tile, "dial") && !error_of(&tile) => Effect::Execute {
                    profile: profile_id,
                    slice: tile,
                    trigger: if ticks < 0 { "left" } else { "right" },
                    value: Some(f64::from(ticks.unsigned_abs())),
                },
                _ => Effect::None,
            },
        }
    }

    /// Whether the cell `tile` can hold an item of `kind`: the type's, and for a device layout the
    /// kinds of the region the cell is in.
    fn allows_tile(&self, doc: &Deck<'_>, tile: &str, kind: &str) -> bool {
        let Some(p) = self.current_in(doc) else { return false };
        let ty = crate::deck::profile_type(p);
        match crate::profile_types::get(ty).filter(|t| t.is_layout()) {
            Some(t) => self
                .grid(doc)
                .iter()
                .position(|s| s["id"].as_str() == Some(tile))
                .and_then(|i| t.control(i))
                .is_some_and(|c| t.takes(c, kind)),
            None => crate::profile_types::supports(ty, kind),
        }
    }

    /// The cell a device input at `column` / `row` of `region` lands on.
    fn cell_at<'a>(&self, doc: &Deck<'a>, region: Option<&str>, column: usize, row: usize) -> Option<&'a Value> {
        let p = self.current_in(doc)?;
        let at = match crate::profile_types::get(crate::deck::profile_type(p)).filter(|t| t.is_layout()) {
            Some(t) => t.slot_at(region?, column, row)?,
            None => row * DECK_COLS + column,
        };
        self.grid(doc).get(at)
    }

    /// A contract input from a device: what the cell it lands on does with it.
    fn input(&mut self, doc: &Deck<'_>, event: &str, region: Option<&str>, column: usize, row: usize, ticks: i32, error_of: &dyn Fn(&str) -> bool) -> Effect {
        // Inside a folder a device layout's first key is Back (it is not an item of the profile).
        let first_key = self.current_in(doc).and_then(|p| crate::profile_types::get(crate::deck::profile_type(p))).and_then(|t| t.keys().first().copied());
        if self.folder.is_some() && region == Some("keys") && first_key == Some((column, row)) {
            return if event == "keyDown" { self.back() } else { Effect::None };
        }
        let Some(slice) = self.cell_at(doc, region, column, row) else { return Effect::None };
        let id = slice["id"].as_str().unwrap_or_default().to_owned();
        let kind = slice["kind"]["type"].as_str().unwrap_or("empty");
        match (event, kind) {
            ("keyDown", "key") => self.apply(doc, Intent::KeyDown(id), error_of),
            ("keyUp", "key") => self.apply(doc, Intent::KeyUp(id), error_of),
            // The layouts the host owns act when the key goes down.
            ("keyDown", "folder" | "link" | "multi" | "back") => self.apply(doc, Intent::Press(id), error_of),
            ("dialRotate", "dial") if ticks != 0 => self.apply(doc, Intent::DialTurn(id, ticks), error_of),
            // Down, up and a strip tap stay what they are: the plugin hears `dialDown`, `dialUp`, `touchTap`.
            ("dialDown" | "dialUp" | "touchTap", "dial") if self.allows_tile(doc, &id, "dial") => {
                let trigger = dial_trigger(event);
                if error_of(&id) {
                    return if trigger == "up" { Effect::None } else { Effect::ClearError(id) };
                }
                Effect::Execute { profile: self.profile.clone().unwrap_or_default(), slice: id, trigger, value: None }
            }
            ("dialRotate", "dial_slot") if ticks != 0 && self.allows_tile(doc, &id, "dial_slot") => self.slot_turn(slice, ticks, error_of),
            // Pressing the dial and tapping its strip section are the same thing, except on a stack,
            // whose dial press switches: the tap is then how the dial in front is pressed.
            ("dialDown", "dial_slot") if self.allows_tile(doc, &id, "dial_slot") && slot_parts(slice).0 == "stack" => self.slot_switch(slice),
            ("dialUp", "dial_slot") if slot_parts(slice).0 == "stack" => Effect::None,
            ("dialDown" | "dialUp" | "touchTap", "dial_slot") if self.allows_tile(doc, &id, "dial_slot") => self.slot_press(slice, dial_trigger(event), error_of),
            _ => Effect::None,
        }
    }

    /// Which action of a slot is in front (`n` actions).
    fn slot_pos(&self, id: &str, n: usize) -> usize {
        if n == 0 { 0 } else { self.dial_sel.get(id).copied().unwrap_or(0) % n }
    }

    /// A dial slot's dial turned: a wheel moves its selection, a trigger runs its left or right action,
    /// a single or a stack turns the action in front.
    fn slot_turn(&mut self, slot: &Value, ticks: i32, error_of: &dyn Fn(&str) -> bool) -> Effect {
        let id = slot["id"].as_str().unwrap_or_default().to_owned();
        let (layout, items) = slot_parts(slot);
        let n = items.len();
        match layout {
            "wheel" => {
                if n < 2 {
                    return Effect::None;
                }
                let pos = self.slot_pos(&id, n);
                let next = (pos as i64 + i64::from(ticks)).rem_euclid(n as i64) as usize;
                if next == pos {
                    return Effect::None;
                }
                self.dial_sel.insert(id, next);
                Effect::Changed
            }
            "trigger" => match items.get(if ticks < 0 { 0 } else { 2 }).filter(|i| i["type"] == "key") {
                Some(it) => Self::run_item(it, "press", None, error_of),
                None => Effect::None,
            },
            _ => match items.get(self.slot_pos(&id, n)).filter(|i| i["type"] == "dial") {
                Some(it) => Self::run_item(it, if ticks < 0 { "left" } else { "right" }, Some(f64::from(ticks.unsigned_abs())), error_of),
                None => Effect::None,
            },
        }
    }

    /// A stack's dial pressed: its next dial comes to the front.
    fn slot_switch(&mut self, slot: &Value) -> Effect {
        let id = slot["id"].as_str().unwrap_or_default().to_owned();
        let n = slot_parts(slot).1.len();
        if n < 2 {
            return Effect::None;
        }
        let next = (self.slot_pos(&id, n) + 1) % n;
        self.dial_sel.insert(id, next);
        Effect::Changed
    }

    /// A dial slot pressed (by its dial, or a tap on its strip): the action in front runs.
    fn slot_press(&mut self, slot: &Value, trigger: &'static str, error_of: &dyn Fn(&str) -> bool) -> Effect {
        let id = slot["id"].as_str().unwrap_or_default().to_owned();
        let (layout, items) = slot_parts(slot);
        let n = items.len();
        let run = |it: Option<&Value>| match it.filter(|i| i["type"].is_string()) {
            // A tap on the strip is a press to a key; only a dial action hears `touchTap`.
            Some(it) => Self::run_item(it, if trigger == "tap" && it["type"] != "dial" { "press" } else { trigger }, None, error_of),
            None => Effect::None,
        };
        match layout {
            "stack" | "wheel" => run(items.get(self.slot_pos(&id, n))),
            "trigger" => run(items.get(1)),
            _ => run(items.first()),
        }
    }

    fn kind_of<'a>(&self, doc: &Deck<'a>, tile: &str) -> Option<&'a str> {
        self.grid(doc).iter().find(|s| s["id"].as_str() == Some(tile)).and_then(|s| s["kind"]["type"].as_str())
    }


    /// An item of a dial slot as a slice of its own, so it runs like any other.
    fn item_slice(item: &Value) -> Value {
        serde_json::json!({ "id": item["cid"], "label": item["label"], "icon": item["icon"], "kind": item })
    }

    fn run_item(item: &Value, trigger: &'static str, value: Option<f64>, error_of: &dyn Fn(&str) -> bool) -> Effect {
        let cid = item["cid"].as_str().unwrap_or_default();
        if error_of(cid) {
            return if trigger == "up" { Effect::None } else { Effect::ClearError(cid.to_owned()) };
        }
        Effect::ExecuteItem { slice: Self::item_slice(item), trigger, value }
    }

    fn back(&mut self) -> Effect {
        if self.folder.take().is_some() {
            return Effect::Changed;
        }
        Effect::None
    }

    /// Every instance id the view shows now (to know which state pushes concern it).
    pub fn shows(&self, view: &DeckView, instance: &str) -> bool {
        view.tiles.iter().any(|t| t.id == instance)
    }

    /// The view to send. Processes the open profile on the spot, for a caller with no snapshot of
    /// its own (the host keeps one: [`process_profile`], then [`ViewState::view_of`]).
    pub fn view(&self, doc: &impl AsDeck, rev: u64, runtime: &dyn Fn(&str) -> Option<SliceRuntime>) -> DeckView {
        let doc = &doc.deck();
        let processed = self.current_in(doc).map(|p| process_profile(p, runtime));
        self.view_of(doc, rev, processed.as_ref())
    }

    /// The view to send, read from the processed snapshot of the open profile: this client's page
    /// of it (its folder or slot), cut to the grid it reported. Nothing is resolved here.
    pub fn view_of(&self, doc: &impl AsDeck, rev: u64, processed: Option<&ProcessedProfile>) -> DeckView {
        let doc = &doc.deck();
        let list = doc.list();
        let cards = list
            .iter()
            .map(|p| ProfileCard {
                id: p["id"].as_str().unwrap_or_default().to_owned(),
                name: p["name"].as_str().unwrap_or_default().to_owned(),
                icon: p["icon"].as_str().filter(|i| is_icon_ref(i)).map(str::to_owned),
            })
            .collect();
        let profile = self.current_in(doc);
        let index = list.iter().position(|p| p["id"].as_str() == self.profile.as_deref()).unwrap_or(0);
        let (mut cols, mut rows) = (self.cols, self.rows);
        let (mut matrix, mut slot, mut layout) = (Vec::new(), None, None);
        let (page, tiles) = match profile {
            Some(p) => {
                let key = self.folder.as_deref().unwrap_or("");
                let page = processed.and_then(|pp| pp.pages.get(key)).or_else(|| processed.and_then(|pp| pp.pages.get("")));
                let mut tiles = Vec::new();
                if let Some(page) = page {
                    layout = page.layout.clone();
                    let regional = !page.matrix.is_empty() && page.slot.is_none();
                    if self.preview {
                        matrix = page.matrix.clone();
                        slot = page.slot.clone();
                        (cols, rows) = match &page.slot {
                            Some(l) => slot_grid(l),
                            None => crate::profile_types::get(crate::deck::profile_type(p)).and_then(|t| t.grid).map_or((DECK_COLS, DECK_ROWS), |g| (usize::from(g[0]), usize::from(g[1]))),
                        };
                    }
                    tiles = if regional || page.slot.is_some() { page.tiles.clone() } else { crop_tiles(&page.tiles, cols.clamp(1, DECK_COLS), rows.clamp(1, DECK_ROWS)) };
                    for t in &mut tiles {
                        if self.preview {
                            // An editor's canvas shows a dial as it starts (the first action in front),
                            // from the host's own window; a device is sent every action instead and
                            // keeps the selection itself.
                            apply_pos(t, 0);
                            if let Some(d) = t.dial.as_mut() {
                                d.all.clear();
                            }
                        } else if t.dial.is_some() {
                            // A device is sent what is in front of its dials: the host owns the selection.
                            let pos = self.dial_sel.get(&t.id).copied().unwrap_or(0);
                            apply_pos(t, pos);
                        }
                        if !self.preview {
                            t.cell = None;
                        }
                    }
                }
                ("grid", tiles)
            }
            _ => ("grid", Vec::new()),
        };
        DeckView {
            rev,
            profiles: cards,
            profile: profile.and_then(|p| p["id"].as_str()).map(str::to_owned),
            index,
            locked: self.locked,
            page,
            layout,
            folder: self.folder.clone(),
            back: self.folder.is_some(),
            cols,
            rows,
            tiles,
            matrix,
            slot,
        }
    }
}

// ── The processed profile ────────────────────────────────────────────────────

/// One screen of a processed profile: the profile's own grid, a folder's, or a dial slot's cells.
/// Every tile is final (title already filtered by the Show title switches of the container and the
/// item, icon and error from the live state, a dial slot's window and position).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub tiles: Vec<Tile>,
    /// The controls the tiles sit in (a device layout's matrix, or a stack's four dials); empty for a grid.
    pub matrix: Vec<Vec<crate::profile_types::Control>>,
    /// The profile type's id when it is a device layout.
    pub layout: Option<String>,
    /// A dial slot's page: its layout (the tiles are its cells).
    pub slot: Option<String>,
}

/// A profile as every client shows it: a page per container, `""` being the profile itself. The
/// host keeps one of these per profile, rebuilt when the profile changes; when the live state of an
/// instance changes only the pages made from it are made again ([`ProcessedProfile::reprocess`]).
/// A client only points at a page.
#[derive(Debug, Clone, Default)]
pub struct ProcessedProfile {
    pub pages: std::collections::HashMap<String, Arc<Page>>,
    /// Every instance id in the profile (items, folder and slot cells): the state pushes that concern it.
    pub instances: std::collections::HashSet<String>,
    /// For each page, every instance whose live state the resolver asked for while making it.
    /// Recorded, not worked out: a page that does not ask for an instance does not depend on it.
    deps: std::collections::HashMap<String, std::collections::HashSet<String>>,
}

/// Two processed profiles are equal when they show the same (what the clients see).
impl PartialEq for ProcessedProfile {
    fn eq(&self, other: &Self) -> bool {
        self.pages == other.pages && self.instances == other.instances
    }
}

/// Cut a full 8 × 8 page to the top left `cols` × `rows` a device shows.
pub fn crop_tiles(full: &[Tile], cols: usize, rows: usize) -> Vec<Tile> {
    let mut out: Vec<Tile> = full.iter().filter(|t| usize::from(t.col) < cols && usize::from(t.row) < rows).cloned().collect();
    let covered: std::collections::HashSet<(usize, usize)> = out.iter().map(|t| (usize::from(t.row), usize::from(t.col))).collect();
    for row in 0..rows {
        for col in 0..cols {
            if !covered.contains(&(row, col)) {
                let mut e = Tile::empty(slot_id(row * DECK_COLS + col), col, row);
                e.cell = Some(row * DECK_COLS + col);
                out.push(e);
            }
        }
    }
    out.sort_by_key(|t| (t.row, t.col));
    out
}

/// How much work the resolver did, for tests and debug logs: relaxed counters, no locking.
pub mod stats {
    use std::sync::atomic::{AtomicU64, Ordering};

    /// Whole profiles processed ([`super::process_profile`]).
    pub static PROFILES: AtomicU64 = AtomicU64::new(0);
    /// Pages made, by a whole profile or by [`super::ProcessedProfile::reprocess`].
    pub static PAGES: AtomicU64 = AtomicU64::new(0);

    pub fn profiles() -> u64 {
        PROFILES.load(Ordering::Relaxed)
    }

    pub fn pages() -> u64 {
        PAGES.load(Ordering::Relaxed)
    }
}

/// The page of `profile` for container `key` (`""`: the profile itself; else a folder or a dial slot
/// of it) against the live state, and the instances whose state it asked for. None: no such container.
fn process_page(profile: &Value, key: &str, runtime: &dyn Fn(&str) -> Option<SliceRuntime>) -> Option<(Page, std::collections::HashSet<String>)> {
    stats::PAGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let seen = std::cell::RefCell::new(std::collections::HashSet::new());
    let record = |id: &str| {
        seen.borrow_mut().insert(id.to_owned());
        runtime(id)
    };
    let runtime: &dyn Fn(&str) -> Option<SliceRuntime> = &record;
    let ty = crate::deck::profile_type(profile);
    let show_labels = profile["show_labels"].as_bool() == Some(true);
    let ptype = crate::profile_types::get(ty).filter(|t| t.is_layout());

    let cells_of = |container: Option<&Value>| -> Vec<Value> {
        let list = match container {
            Some(c) => &c["kind"]["slices"],
            None => &profile["slices"],
        };
        let mut cells = list.as_array().cloned().unwrap_or_default();
        // A container's Show title and its content's both have to be on.
        if container.is_some_and(|c| !c["show_title"].as_bool().unwrap_or(show_labels)) {
            for c in &mut cells {
                if c.is_object() {
                    c["show_title"] = Value::Bool(false);
                }
            }
        }
        cells
    };
    let page_of = |container: Option<&Value>| -> Page {
        let cells = cells_of(container);
        match &ptype {
            Some(t) => {
                let mut tiles = layout_tiles(t, &cells, show_labels, runtime, None, container.is_some());
                for (i, tile) in tiles.iter_mut().enumerate() {
                    tile.cell = Some(i);
                }
                Page { tiles, matrix: t.matrix.clone(), layout: Some(t.id.clone()), slot: None }
            }
            None => {
                let slices = show_slots(cells.iter().map(|s| disable_unsupported(s, ty)).collect());
                let mut tiles = grid_tiles(&slices, DECK_ROWS, DECK_COLS, show_labels, runtime, None);
                for tile in &mut tiles {
                    tile.cell = Some(usize::from(tile.row) * DECK_COLS + usize::from(tile.col));
                }
                Page { tiles, matrix: Vec::new(), layout: None, slot: None }
            }
        }
    };
    let page = if key.is_empty() {
        page_of(None)
    } else {
        let s = container_of(profile, key, true)?;
        match s["kind"]["type"].as_str() {
            Some("folder") => page_of(Some(s)),
            Some("dial_slot") => {
                // The cells of the slot, as the editors open it: a grid of its own, a stack as the device's dials.
                let layout = s["kind"]["layout"].as_str().unwrap_or("single");
                let (cols, rows) = slot_grid(layout);
                let cells = cells_of(Some(s));
                let mut tiles = grid_tiles(&cells, rows, cols, show_labels, runtime, None);
                let stack = layout == "stack";
                for tile in &mut tiles {
                    tile.cell = Some(usize::from(tile.row) * DECK_COLS + usize::from(tile.col));
                    if stack {
                        tile.region = Some("dials".into());
                        // The same bar and number the slot shows for this action.
                        if let Some(c) = cells.get(tile.cell.unwrap_or_default()).filter(|c| c["kind"]["type"] == "dial") {
                            (tile.bar, tile.value_text) = dial_value(c, runtime(&tile.id).as_ref());
                        }
                    }
                }
                let matrix = if stack {
                    use crate::profile_types::Control;
                    vec![vec![Control::Strip; 4], vec![Control::Dial; 4]]
                } else {
                    Vec::new()
                };
                Page { tiles, matrix, layout: None, slot: Some(layout.to_owned()) }
            }
            _ => return None,
        }
    };
    Some((page, seen.into_inner()))
}

/// Every container of `profile` a client may point at: the profile (`""`) and its [`containers`].
fn page_keys(profile: &Value) -> Vec<String> {
    std::iter::once(String::new()).chain(containers(profile).filter_map(|s| s["id"].as_str().map(str::to_owned))).collect()
}

/// Process `profile` against the live state: every page a client may point at.
pub fn process_profile(profile: &Value, runtime: &dyn Fn(&str) -> Option<SliceRuntime>) -> ProcessedProfile {
    stats::PROFILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut out = ProcessedProfile::default();
    let mut all = Vec::new();
    crate::deck::walk_slices(&profile["slices"], &mut all);
    out.instances = all.iter().filter_map(|s| s["id"].as_str().map(str::to_owned)).collect();
    for key in page_keys(profile) {
        if let Some((page, deps)) = process_page(profile, &key, runtime) {
            out.pages.insert(key.clone(), Arc::new(page));
            out.deps.insert(key, deps);
        }
    }
    out
}

impl ProcessedProfile {
    /// This profile after the live state of `changed` instances changed, the profile itself being
    /// the same as when it was processed: only the pages that were made from one of them are made
    /// again, the others are shared with `self`. Also how many pages that was. None: a page's
    /// container is gone, so the profile is not the one this was made from; process it whole.
    pub fn reprocess(
        &self,
        profile: &Value,
        changed: &std::collections::HashSet<String>,
        runtime: &dyn Fn(&str) -> Option<SliceRuntime>,
    ) -> Option<(ProcessedProfile, usize)> {
        let mut out = self.clone();
        let mut made = 0;
        for (key, deps) in &self.deps {
            if !changed.iter().any(|c| deps.contains(c)) {
                continue;
            }
            let (page, deps) = process_page(profile, key, runtime)?;
            made += 1;
            if *out.pages.get(key)?.as_ref() != page {
                out.pages.insert(key.clone(), Arc::new(page));
            }
            out.deps.insert(key.clone(), deps);
        }
        Some((out, made))
    }
}

/// Whether two views differ only in tile content (same profile, page, layout and tile ids), so
/// a patch of the changed tiles is enough.
pub fn same_layout(a: &DeckView, b: &DeckView) -> bool {
    a.profiles == b.profiles
        && a.profile == b.profile
        && a.locked == b.locked
        && a.page == b.page
        && a.folder == b.folder
        && a.back == b.back
        && (a.cols, a.rows) == (b.cols, b.rows)
        && a.tiles.len() == b.tiles.len()
        && a.tiles.iter().zip(&b.tiles).all(|(x, y)| x.id == y.id && (x.col, x.row) == (y.col, y.row) && x.kind == y.kind)
}

/// The tiles of `new` that differ from `old` (same layout).
pub fn changed_tiles<'a>(old: &DeckView, new: &'a DeckView) -> Vec<&'a Tile> {
    new.tiles.iter().zip(&old.tiles).filter(|(n, o)| n != o).map(|(n, _)| n).collect()
}

#[cfg(test)]
#[path = "deck_view_tests.rs"]
mod tests;
