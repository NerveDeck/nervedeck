//! When a profile opens by itself, as fields: a line for each condition, and what it is compared with under it.
//! What a rule means is decided by `nervedeck_core::auto_open`. What isn't known here is left as it is.

use nervedeck_core::auto_open::pattern_error;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::form::{line, row, Choice, Control, Place, Row, Suggest};
use crate::inspector::Known;

/// The parts of a display, as `[x0, y0, x1, y1]` of it.
const AREAS: [(&str, &str, [f64; 4]); 9] = [
    ("left", "Left half", [0., 0., 0.5, 1.]),
    ("right", "Right half", [0.5, 0., 1., 1.]),
    ("top", "Top half", [0., 0., 1., 0.5]),
    ("bottom", "Bottom half", [0., 0.5, 1., 1.]),
    ("top_left", "Top left quarter", [0., 0., 0.5, 0.5]),
    ("top_right", "Top right quarter", [0.5, 0., 1., 0.5]),
    ("bottom_left", "Bottom left quarter", [0., 0.5, 0.5, 1.]),
    ("bottom_right", "Bottom right quarter", [0.5, 0.5, 1., 1.]),
    ("center", "Middle", [0.25, 0.25, 0.75, 0.75]),
];
const OWN_AREA: (&str, &str, [f64; 4]) = ("custom", "Another area", [0.1, 0.1, 0.9, 0.9]);
const EDGES: [&str; 4] = ["x0", "y0", "x1", "y1"];

/// Something plugins or the system report, as the engine lists it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Signal {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub options: Vec<Opt>,
    /// The plugin that reports it.
    pub owner_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Opt {
    pub value: String,
    pub label: Option<String>,
}

fn known_signal<'a>(id: &Value, known: &'a Known) -> Option<&'a Signal> {
    known.signals.iter().flatten().find(|signal| *id == signal.id)
}

/// The rule in the form that has conditions, which it gets for good with the first change.
fn read(rule: &Value) -> Value {
    if let Some(text) = rule["match"].as_str().map(str::trim) {
        let kind = if rule["match_mode"] == "title" { "title" } else { "app" };
        let conditions = if text.is_empty() { json!([]) } else { json!([{ "kind": kind, "value": text }]) };
        return json!({ "combine": "all", "conditions": conditions });
    }
    let mut rule = if rule.is_object() { rule.clone() } else { json!({ "combine": "all" }) };
    if !rule["conditions"].is_array() {
        rule["conditions"] = json!([]);
    }
    rule
}

/// What a condition is about: `app`, `title`, `screen`, `signal:…`.
fn subject(condition: &Value) -> String {
    match condition["kind"].as_str().unwrap_or_default() {
        "signal" => format!("signal:{}", condition["signal"].as_str().unwrap_or_default()),
        kind => kind.to_owned(),
    }
}

/// That, with a `!` when it must not be so.
fn choice_of(condition: &Value) -> String {
    format!("{}{}", subject(condition), if condition["not"] == true { "!" } else { "" })
}

/// What a condition can be about. `pointer`: also where the mouse is.
fn choices(pointer: bool, known: &Known) -> Vec<(gpui_kit::SharedString, Vec<Choice>)> {
    let both = |id: &str, is: String, not: String| [Choice { value: id.into(), label: is.into() }, Choice { value: format!("{id}!"), label: not.into() }];
    let signal = |signal: &Signal| both(&format!("signal:{}", signal.id), format!("{} is", signal.label), format!("{} isn't", signal.label));
    let mut own = Vec::new();
    own.extend(both("app", "App is".into(), "App isn't".into()));
    own.extend(both("title", "Window title has".into(), "Window title doesn't have".into()));
    if pointer {
        own.extend(both("screen", "Pointer is in".into(), "Pointer isn't in".into()));
    }
    // The app and the title go by their own names.
    own.extend(known.signals.iter().flatten().filter(|signal| signal.id == "core.window.state").flat_map(signal));
    let mut groups = vec![("Window".into(), own)];
    for one in known.signals.iter().flatten().filter(|signal| !signal.id.starts_with("core.")) {
        let name = gpui_kit::SharedString::from(one.owner_name.clone().unwrap_or_else(|| "Plugins".into()));
        let at = groups.iter().position(|(group, _)| *group == name).unwrap_or_else(|| {
            groups.push((name, Vec::new()));
            groups.len() - 1
        });
        groups[at].1.extend(signal(one));
    }
    groups
}

/// The fields of a rule. `menu`: of a profile that a menu shows, which opens at the pointer.
pub fn rows(rule: &Value, menu: bool, known: &Known) -> Vec<Row> {
    let rule = read(rule);
    let conditions = rule["conditions"].as_array().map_or(&[][..], Vec::as_slice);
    let hint = match (conditions.len(), menu) {
        (0, true) => "The menu opens with this profile when the window in front fits. It has no conditions yet.",
        (0, false) => "Devices go to this profile when the window in front fits. It has no conditions yet.",
        _ => "If several profiles fit, the one with the most conditions wins, then the one higher in the list.",
    };
    let mut rows = vec![Row { hint: hint.into(), ..row("auto_open", "Opens by itself", Control::Heading, Value::Null) }];
    if conditions.len() > 1 {
        let choices = [("all", "All of these"), ("any", "Any of these")].map(|(value, label)| Choice { value: value.into(), label: label.into() }).to_vec();
        let combine = if rule["combine"] == "any" { "any" } else { "all" };
        rows.push(Row { place: Place::Quiet, ..row("auto_open.combine", "Conditions that have to hold", Control::Segments { choices }, json!(combine)) });
    }
    for (n, condition) in conditions.iter().enumerate() {
        // One that is here already can be changed, though it does nothing for a device.
        let groups = choices(menu || condition["kind"] == "screen", known);
        let of = choice_of(condition);
        let is_known = groups.iter().any(|(_, choices)| choices.iter().any(|choice| choice.value == of));
        let is_signal = condition["kind"] == "signal";
        let (instead, hint) = match () {
            _ if is_known || (is_signal && known.signals.is_none()) => ("", ""),
            _ if is_signal => (condition["signal"].as_str().unwrap_or_default(), "The plugin that reports this isn't installed or isn't running, so it never holds."),
            _ => ("Unknown", "This NerveDeck doesn't know this condition, so it is left out."),
        };
        let what = Control::Choice { groups, instead: instead.to_owned().into() };
        rows.push(Row { place: Place::Quiet, removes: true, hint: hint.into(), ..row(format!("auto_open.{n}.kind"), format!("Condition {}", n + 1), what, json!(of)) });
        rows.extend(values(condition, known).into_iter().map(|row| Row { key: format!("auto_open.{n}.{}", row.key), ..row }));
    }
    rows.push(row("auto_open.add", "Add condition", Control::Press { icon: "plus" }, Value::Null));
    rows
}

/// The fields for what a condition compares with.
fn values(condition: &Value, known: &Known) -> Vec<Row> {
    let value = &condition["value"];
    let under = |key: &str, label: &str, control: Control, value: Value| Row { place: Place::Under, ..row(key, label.to_owned(), control, value) };
    let text = |label: &str, control: Control| {
        let wrong = value.as_str().is_some_and(|text| pattern_error(text).is_some());
        let hint = if wrong { "That pattern isn't valid. Check brackets and special characters." } else { "" };
        vec![Row { hint: hint.into(), wrong, ..under("value", label, control, json!(value.as_str().unwrap_or_default())) }]
    };
    match condition["kind"].as_str() {
        Some("app") => text("App", Control::Text { placeholder: "Part of its name, or /regex/".into(), tokens: false, offers: known.open_apps.clone(), suggest: Suggest::OpenApps }),
        Some("title") => text("Window title", line("Part of the title, or /regex/")),
        Some("screen") => area(condition),
        Some("signal") => {
            let Some(signal) = known_signal(&condition["signal"], known) else { return Vec::new() };
            match &*signal.kind {
                "enum" => {
                    let choices = signal.options.iter().map(|option| Choice { value: option.value.clone(), label: option.label.clone().unwrap_or_else(|| option.value.clone()).into() }).collect();
                    let value = if value.as_str().is_some_and(|one| !one.is_empty()) { json!([value]) } else { value.clone() };
                    vec![under("value", &signal.label, Control::Several { choices, instead: "Choose".into() }, value)]
                }
                "bool" => {
                    let choices = [("true", "Yes"), ("false", "No")].map(|(value, label)| Choice { value: value.into(), label: label.into() }).to_vec();
                    vec![under("is", &signal.label, Control::Segments { choices }, json!((value == true).to_string()))]
                }
                "number" => {
                    let ops = [("eq", "exactly"), ("gt", "more than"), ("lt", "less than")].map(|(value, label)| Choice { value: value.into(), label: label.into() }).to_vec();
                    let op = Control::Choice { groups: vec![(Default::default(), ops)], instead: "Choose".into() };
                    let op = under("op", "Compare", op, json!(condition["op"].as_str().unwrap_or("eq")));
                    [op, under("value", &signal.label, Control::Number, value.clone())].map(|row| Row { half: true, ..row }).into()
                }
                _ => text(&signal.label, line("Part of it, or /regex/")),
            }
        }
        _ => Vec::new(),
    }
}

/// The edges of an area, those that aren't said being those of the display.
fn edges(condition: &Value) -> [f64; 4] {
    let edge = |n: usize| condition[EDGES[n]].as_f64().unwrap_or(if n < 2 { 0. } else { 1. });
    [edge(0), edge(1), edge(2), edge(3)]
}

fn area(condition: &Value) -> Vec<Row> {
    let edges = edges(condition);
    let is = |area: &[f64; 4]| area.iter().zip(edges).all(|(a, b)| (a - b).abs() < 0.005);
    let named = AREAS.iter().find(|(.., area)| is(area));
    let choices = AREAS.iter().chain([&OWN_AREA]).map(|(id, label, _)| Choice { value: (*id).into(), label: (*label).into() }).collect();
    let area = Control::Choice { groups: vec![(Default::default(), choices)], instead: Default::default() };
    let mut rows = vec![Row { place: Place::Under, ..row("area", "Area", area, json!(named.map_or(OWN_AREA.0, |(id, ..)| id))) }];
    if named.is_none() {
        let edge = |(n, label): (usize, &'static str)| Row { half: true, ..row(EDGES[n], label, Control::Number, json!((edges[n] * 100.).round() as i64)) };
        rows.extend([(0, "Left edge %"), (2, "Right edge %"), (1, "Top edge %"), (3, "Bottom edge %")].map(edge));
    }
    rows
}

/// Set what the field `key` of a rule stands for. Without a condition there is no rule.
pub fn put(rule: &mut Value, key: &str, value: Value, known: &Known) {
    let mut now = read(rule);
    if key == "combine" {
        now["combine"] = value;
        return *rule = now;
    }
    let Some(conditions) = now["conditions"].as_array_mut() else { return };
    if key == "add" {
        let kind = if conditions.iter().any(|condition| condition["kind"] == "app") { "title" } else { "app" };
        conditions.push(json!({ "kind": kind, "value": "" }));
    } else {
        let Some((n, field)) = key.split_once('.').and_then(|(n, field)| Some((n.parse::<usize>().ok()?, field))) else { return log::error!("There is no field {key}") };
        let Some(condition) = conditions.get_mut(n) else { return };
        match field {
            "remove" => drop(conditions.remove(n)),
            "kind" => choose(condition, value.as_str().unwrap_or_default(), known),
            "value" | "op" => condition[field] = value,
            "is" => condition["value"] = json!(value == "true"),
            "area" => {
                let area = AREAS.iter().find(|(id, ..)| value == *id).unwrap_or(&OWN_AREA).2;
                EDGES.iter().zip(area).for_each(|(edge, at)| condition[*edge] = json!(at));
            }
            edge if EDGES.contains(&edge) => condition[edge] = json!((value.as_f64().unwrap_or_default() / 100.).clamp(0., 1.)),
            _ => log::error!("There is no field {key}"),
        }
    }
    *rule = if conditions.is_empty() { Value::Null } else { now };
}

/// Make the condition about something else, or the opposite.
fn choose(condition: &mut Value, choice: &str, known: &Known) {
    let (of, not) = choice.strip_suffix('!').map_or((choice, false), |of| (of, true));
    if subject(condition) != of {
        *condition = match of.strip_prefix("signal:") {
            Some(id) => {
                let start = match known_signal(&json!(id), known).map(|signal| &*signal.kind) {
                    Some("enum") => json!([]),
                    Some("bool") => json!(true),
                    _ => json!(""),
                };
                json!({ "kind": "signal", "signal": id, "value": start })
            }
            None if of == "screen" => {
                let [x0, y0, x1, y1] = AREAS[0].2;
                json!({ "kind": of, "x0": x0, "y0": y0, "x1": x1, "y1": y1 })
            }
            None => {
                let text = condition["value"].as_str().filter(|_| condition["kind"] != "signal").unwrap_or_default();
                json!({ "kind": of, "value": text })
            }
        };
    }
    if not {
        condition["not"] = json!(true);
    } else if let Some(condition) = condition.as_object_mut() {
        condition.remove("not");
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{put, rows, Control, Known};

    fn known() -> Known {
        let signals = json!([
            { "id": "core.window.app", "label": "App in front", "kind": "text", "owner": "core", "owner_name": null },
            { "id": "core.window.state", "label": "Window state", "kind": "enum", "options": [{ "value": "normal", "label": "Normal" }, { "value": "fullscreen" }], "owner_name": null },
            { "id": "files.extension", "label": "File type", "kind": "enum", "options": [{ "value": "png" }], "owner_name": "Files" },
            { "id": "files.count", "label": "Files", "kind": "number", "owner_name": "Files" },
            { "id": "obs.live", "label": "Live", "kind": "bool", "owner_name": "OBS" },
            { "id": "obs.scene", "label": "Scene", "kind": "text", "owner_name": "OBS" },
        ]);
        Known { signals: Some(serde_json::from_value(signals).unwrap()), ..Default::default() }
    }

    /// The fields by key, with what each shows.
    fn shown(rule: &Value, menu: bool) -> Vec<(String, Value)> {
        rows(rule, menu, &known()).into_iter().filter(|row| !row.value.is_null()).map(|row| (row.key.replace("auto_open.", ""), row.value)).collect()
    }

    fn is(fields: &[(&str, Value)]) -> Vec<(String, Value)> {
        fields.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
    }

    #[test]
    fn a_rule_is_made_and_taken_away() {
        let mut rule = Value::Null;
        let mut set = |key: &str, value: Value| {
            put(&mut rule, key, value, &known());
            rule.clone()
        };
        assert_eq!(set("add", Value::Null), json!({ "combine": "all", "conditions": [{ "kind": "app", "value": "" }] }));
        set("0.value", json!("code"));
        assert_eq!(set("add", Value::Null)["conditions"][1], json!({ "kind": "title", "value": "" }), "one app is enough");
        assert_eq!(set("combine", json!("any"))["combine"], "any");
        assert_eq!(set("0.kind", json!("title!"))["conditions"][0], json!({ "kind": "title", "value": "code", "not": true }), "with the same text");
        assert_eq!(set("0.kind", json!("title"))["conditions"][0], json!({ "kind": "title", "value": "code" }));
        assert_eq!(set("5.value", json!("x"))["conditions"].as_array().unwrap().len(), 2, "that is gone already");
        set("0.remove", Value::Null);
        assert_eq!(set("0.remove", Value::Null), Value::Null, "without a condition there is no rule");
    }

    #[test]
    fn each_kind_starts_with_something_that_fits() {
        let mut rule = json!({ "combine": "all", "conditions": [{ "kind": "app", "value": "code" }] });
        for (choice, is) in [
            ("screen!", json!({ "kind": "screen", "x0": 0., "y0": 0., "x1": 0.5, "y1": 1., "not": true })),
            ("signal:files.extension", json!({ "kind": "signal", "signal": "files.extension", "value": [] })),
            ("signal:files.count", json!({ "kind": "signal", "signal": "files.count", "value": "" })),
            ("signal:obs.live", json!({ "kind": "signal", "signal": "obs.live", "value": true })),
            ("signal:obs.scene!", json!({ "kind": "signal", "signal": "obs.scene", "value": "", "not": true })),
            ("app", json!({ "kind": "app", "value": "" })),
        ] {
            put(&mut rule, "0.kind", json!(choice), &known());
            assert_eq!(rule["conditions"][0], is);
            assert_eq!(shown(&rule, true)[0], ("0.kind".to_owned(), json!(choice)));
        }
    }

    #[test]
    fn what_a_condition_compares_with_has_its_own_fields() {
        let of = |condition: Value| shown(&json!({ "conditions": [condition] }), true).split_off(1);
        assert_eq!(of(json!({ "kind": "signal", "signal": "files.extension", "value": ["png", "old"] })), is(&[("0.value", json!(["png", "old"]))]));
        assert_eq!(of(json!({ "kind": "signal", "signal": "files.extension", "value": "png" })), is(&[("0.value", json!(["png"]))]));
        assert_eq!(of(json!({ "kind": "signal", "signal": "files.count", "op": "gt", "value": 3 })), is(&[("0.op", json!("gt")), ("0.value", json!(3))]));
        assert_eq!(of(json!({ "kind": "signal", "signal": "obs.live", "value": false })), is(&[("0.is", json!("false"))]));
        assert_eq!(of(json!({ "kind": "screen", "x1": 0.5 })), is(&[("0.area", json!("left"))]), "what isn't said is the edge");
        let own = json!({ "kind": "screen", "x0": 0.1, "y0": 0.29, "x1": 0.9, "y1": 1 });
        assert_eq!(of(own.clone()), is(&[("0.area", json!("custom")), ("0.x0", json!(10)), ("0.x1", json!(90)), ("0.y0", json!(29)), ("0.y1", json!(100))]));
        let mut rule = json!({ "conditions": [own] });
        put(&mut rule, "0.y1", json!(250), &known());
        put(&mut rule, "0.x0", json!(5), &known());
        assert_eq!((&rule["conditions"][0]["y1"], &rule["conditions"][0]["x0"]), (&json!(1.), &json!(0.05)));
        put(&mut rule, "0.area", json!("center"), &known());
        assert_eq!(shown(&rule, true)[1..], is(&[("0.area", json!("center"))]));
    }

    #[test]
    fn what_is_unknown_stays_and_can_go() {
        let strange = json!({ "kind": "moon", "phase": "full" });
        let gone = json!({ "kind": "signal", "signal": "gone.thing", "value": [1], "op": "in" });
        let mut rule = json!({ "combine": "all", "note": "mine", "conditions": [strange, gone, { "kind": "title", "value": "/(/" }] });
        let hints: Vec<_> = rows(&rule, false, &known()).into_iter().filter(|row| row.key != "auto_open" && !row.hint.is_empty()).map(|row| (row.key, row.wrong)).collect();
        assert_eq!(hints, [("auto_open.0.kind".into(), false), ("auto_open.1.kind".into(), false), ("auto_open.2.value".into(), true)]);
        put(&mut rule, "2.value", json!("x"), &known());
        assert_eq!(rule, json!({ "combine": "all", "note": "mine", "conditions": [strange, gone, { "kind": "title", "value": "x" }] }));
        put(&mut rule, "0.remove", Value::Null, &known());
        assert_eq!(rule["conditions"][0], gone);
        let waiting = Known { signals: None, ..known() };
        assert_eq!(rows(&rule, false, &waiting)[2].hint, "", "nobody has said yet that it is gone");
    }

    #[test]
    fn an_old_rule_is_rewritten_with_the_first_change() {
        let mut rule = json!({ "match": " Code ", "match_mode": "title" });
        assert_eq!(shown(&rule, false), is(&[("0.kind", json!("title")), ("0.value", json!("Code"))]));
        put(&mut rule, "0.value", json!("Codex"), &known());
        assert_eq!(rule, json!({ "combine": "all", "conditions": [{ "kind": "title", "value": "Codex" }] }));
        assert_eq!(shown(&json!({ "match": "", "match_mode": "process" }), false), []);
    }

    #[test]
    fn only_a_menu_opens_at_the_pointer() {
        let offered = |rule: &Value, menu| {
            let rows = rows(rule, menu, &known());
            let Control::Choice { groups, .. } = &rows[1].control else { panic!("{rows:?}") };
            groups.iter().map(|(name, choices)| (name.to_string(), choices.iter().map(|choice| choice.value.clone()).filter(|choice| !choice.ends_with('!')).collect::<Vec<_>>().join(" "))).collect::<Vec<_>>()
        };
        let app = json!({ "conditions": [{ "kind": "app", "value": "x" }] });
        let of = |name: &str, all: &str| (name.to_owned(), all.to_owned());
        let plugins = [of("Files", "signal:files.extension signal:files.count"), of("OBS", "signal:obs.live signal:obs.scene")];
        assert_eq!(offered(&app, false), [&[of("Window", "app title signal:core.window.state")][..], &plugins].concat());
        assert_eq!(offered(&app, true)[0].1, "app title screen signal:core.window.state");
        assert_eq!(offered(&json!({ "conditions": [{ "kind": "screen" }] }), false)[0].1, "app title screen signal:core.window.state", "one that is there stays");
    }
}
