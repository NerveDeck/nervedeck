//! Auto-open rules: which profile a menu's shortcut or the focused app (every other device)
//! picks. Modelled on Kando's menu conditions.
//!
//! ```json
//! "auto_open": {
//!   "combine": "all",                        // or "any"
//!   "conditions": [
//!     { "kind": "app",   "value": "code" },  // the app in front (signal core.window.app)
//!     { "kind": "title", "value": "/\\.rs\\b/i", "not": true },
//!     { "kind": "screen", "x0": 0, "y0": 0, "x1": 0.5, "y1": 1 },
//!     { "kind": "signal", "signal": "files.extension", "op": "in", "value": ["png", "pdf"] }
//!   ]
//! }
//! ```
//!
//! `app` and `title` are the OS signals `core.window.app` and `core.window.title` under their
//! older names. `signal` tests any signal (a plugin's too) with
//! an `op` (`match` for text, `in`: every reported value is one of the operand's, `any`, `eq`,
//! `gt`, `lt`); without one a text is matched, and a list, on either side, tests `in`. See
//! `nervedeck_events::matching`. A signal with no value never holds, negated or not.
//!
//! A text value matches as a case-insensitive substring, or as a regular expression when
//! written `/pattern/flags` (flags `i m s x U`, as in Kando). `screen` is the pointer's
//! position as a fraction of the display it's on (0..1, top-left origin); only a menu opens
//! at the pointer, so on any other device it never matches.
//!
//! The older `{ "match": "code.exe", "match_mode": "process" | "title" }` is still read,
//! as one condition.

use nervedeck_events::matching::{self, default_op, Op};
use nervedeck_events::sources::{WINDOW_APP, WINDOW_TITLE};
use nervedeck_events::Snapshot;
use serde_json::Value;
use std::collections::HashSet;

pub use nervedeck_events::matching::pattern_error;

/// What a rule is tested against when a device chooses its profile.
#[derive(Debug, Default, Clone)]
pub struct Context<'a> {
    /// The signals' values now (unset ones are absent).
    pub signals: Option<&'a Snapshot>,
    /// Pointer as a fraction of its display's work area, when there is one (a menu that is opening).
    pub pointer: Option<(f64, f64)>,
}

#[derive(Debug, Clone, PartialEq)]
enum Test {
    Signal { id: String, op: Option<Op>, operand: Value },
    Screen { x0: f64, y0: f64, x1: f64, y1: f64 },
}

#[derive(Debug, Clone, PartialEq)]
struct Condition {
    test: Test,
    not: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Rule {
    any: bool,
    conditions: Vec<Condition>,
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn frac(v: &Value, default: f64) -> f64 {
    v.as_f64().unwrap_or(default).clamp(0.0, 1.0)
}

/// A condition's operand, when it says something: text, a non-empty list, a number or a bool.
fn operand(v: &Value) -> Option<Value> {
    match v {
        Value::String(s) => text(v).map(|_| Value::from(s.trim().to_owned())),
        Value::Array(a) => (!a.is_empty()).then(|| v.clone()),
        Value::Number(_) | Value::Bool(_) => Some(v.clone()),
        _ => None,
    }
}

fn parse(rule: &Value) -> Option<Rule> {
    if !rule.is_object() {
        return None;
    }
    // Legacy single-field rule.
    if let Some(m) = rule["match"].as_str() {
        let value = text(&Value::from(m))?;
        let id = if rule["match_mode"].as_str() == Some("title") { WINDOW_TITLE } else { WINDOW_APP };
        return Some(Rule { any: false, conditions: vec![Condition { test: Test::Signal { id: id.into(), op: Some(Op::Match), operand: value.into() }, not: false }] });
    }
    let conditions: Vec<Condition> = rule["conditions"]
        .as_array()?
        .iter()
        .filter_map(|c| {
            let test = match c["kind"].as_str()? {
                // The OS signals have their own names in saved rules.
                "app" => Test::Signal { id: WINDOW_APP.into(), op: Some(Op::Match), operand: text(&c["value"])?.into() },
                "title" => Test::Signal { id: WINDOW_TITLE.into(), op: Some(Op::Match), operand: text(&c["value"])?.into() },
                // Any signal: `{ kind: "signal", signal, op?, value }`.
                "signal" => Test::Signal { id: text(&c["signal"])?, op: c["op"].as_str().and_then(Op::parse), operand: operand(&c["value"])? },
                "screen" => {
                    let (x0, x1) = (frac(&c["x0"], 0.0), frac(&c["x1"], 1.0));
                    let (y0, y1) = (frac(&c["y0"], 0.0), frac(&c["y1"], 1.0));
                    Test::Screen { x0: x0.min(x1), y0: y0.min(y1), x1: x0.max(x1), y1: y0.max(y1) }
                }
                _ => return None,
            };
            Some(Condition { test, not: c["not"].as_bool().unwrap_or(false) })
        })
        .collect();
    (!conditions.is_empty()).then(|| Rule { any: rule["combine"].as_str() == Some("any"), conditions })
}

fn holds(c: &Condition, ctx: &Context) -> bool {
    match &c.test {
        // An unset signal (never reported, cleared, its plugin not running) can't hold, negated
        // or not; so a profile never switches on something that isn't being reported.
        Test::Signal { id, op, operand } => {
            let value = ctx.signals.and_then(|s| s.get(id));
            let op = op.or_else(|| value.map(|value| default_op(value, operand))).unwrap_or(Op::Match);
            matching::holds(value, op, operand, c.not)
        }
        Test::Screen { x0, y0, x1, y1 } => {
            // No pointer (the deck): the condition can't hold, negated or not.
            let Some((x, y)) = ctx.pointer else { return false };
            let hit = (*x0..=*x1).contains(&x) && (*y0..=*y1).contains(&y);
            hit != c.not
        }
    }
}

/// The signals some profile's rule tests. The host keeps their sources running only for these.
pub fn signals_used<'a>(profiles: impl IntoIterator<Item = &'a Value>) -> HashSet<String> {
    let mut ids = HashSet::new();
    for p in profiles {
        for c in parse(&p["auto_open"]).map(|r| r.conditions).unwrap_or_default() {
            if let Test::Signal { id, .. } = c.test {
                ids.insert(id);
            }
        }
    }
    ids
}

/// Whether `rule` is a usable auto-open rule (at least one condition).
pub fn has_rule(rule: &Value) -> bool {
    parse(rule).is_some_and(|r| !r.conditions.is_empty())
}

/// How well `rule` matches: the number of conditions that hold, or `None` when it
/// doesn't match (or is empty).
pub fn score(rule: &Value, ctx: &Context) -> Option<usize> {
    let rule = parse(rule)?;
    let held = rule.conditions.iter().filter(|c| holds(c, ctx)).count();
    let ok = if rule.any { held > 0 } else { held == rule.conditions.len() };
    ok.then_some(held)
}

/// The profile whose `auto_open` matches best: most conditions held, ties to the earlier
/// profile in list order.
pub fn pick<'a>(profiles: impl IntoIterator<Item = &'a Value>, ctx: &Context) -> Option<&'a Value> {
    let mut best: Option<(usize, &Value)> = None;
    for p in profiles {
        if let Some(s) = score(&p["auto_open"], ctx) {
            if best.is_none_or(|(b, _)| s > b) {
                best = Some((s, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snap(pairs: &[(&str, Value)]) -> Snapshot {
        pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
    }
    fn win(app: &str, title: &str) -> Snapshot {
        snap(&[(WINDOW_APP, json!(app)), (WINDOW_TITLE, json!(title))])
    }
    fn ctx(s: &Snapshot, pointer: Option<(f64, f64)>) -> Context<'_> {
        Context { signals: Some(s), pointer }
    }

    #[test]
    fn plugin_signals() {
        let imgs = json!({ "conditions": [{ "kind": "signal", "signal": "files.extension", "op": "in", "value": "png, .pdf" }] });
        let mut s = win("explorer.exe", "");
        assert!(score(&imgs, &ctx(&s, None)).is_none(), "unset");
        s.insert("files.extension".into(), json!(["png", "pdf"]));
        assert!(score(&imgs, &ctx(&s, None)).is_some());
        s.insert("files.extension".into(), json!(["png", "docx"]));
        assert!(score(&imgs, &ctx(&s, None)).is_none());
        s.insert("files.extension".into(), json!([]));
        assert!(score(&imgs, &ctx(&s, None)).is_none(), "nothing selected");

        let not_img = json!({ "conditions": [{ "kind": "signal", "signal": "files.extension", "value": ["png"], "not": true }] });
        assert_eq!(score(&not_img, &ctx(&s, None)), Some(1), "reported nothing: not flips it");
        s.remove("files.extension");
        assert!(score(&not_img, &ctx(&s, None)).is_none(), "unset: never holds, negated or not");

        // A signal with one value of several, as the editors write it.
        let large = json!({ "conditions": [{ "kind": "signal", "signal": "core.window.state", "value": ["maximized", "fullscreen"] }] });
        s.insert("core.window.state".into(), json!("maximized"));
        assert_eq!(score(&large, &ctx(&s, None)), Some(1));
        s.insert("core.window.state".into(), json!("normal"));
        assert_eq!(score(&large, &ctx(&s, None)), None);

        let profiles = [json!({ "auto_open": imgs }), json!({ "auto_open": { "conditions": [{ "kind": "app", "value": "x" }] } })];
        let used = signals_used(&profiles);
        assert!(used.contains("files.extension") && used.contains(WINDOW_APP) && used.len() == 2);
        assert!(score(&json!({ "conditions": [{ "kind": "signal", "signal": "a.b", "value": " " }] }), &ctx(&s, None)).is_none());
    }

    #[test]
    fn legacy_rules_still_match() {
        let r = json!({ "match": "Code", "match_mode": "process" });
        assert_eq!(score(&r, &ctx(&win("code.exe", ""), None)), Some(1));
        let r = json!({ "match": "youtube", "match_mode": "title" });
        assert_eq!(score(&r, &ctx(&win("firefox", "YouTube — Mozilla Firefox"), None)), Some(1));
        assert_eq!(score(&json!({ "match": "  " }), &ctx(&win("a", "b"), None)), None);
        assert_eq!(score(&Value::Null, &ctx(&win("a", "b"), None)), None);
    }

    #[test]
    fn regex_values_use_their_flags() {
        let r = json!({ "conditions": [{ "kind": "title", "value": "/\\.rs\\b/" }] });
        assert!(score(&r, &ctx(&win("code", "main.rs - nervedeck"), None)).is_some());
        assert!(score(&r, &ctx(&win("code", "main.rsx"), None)).is_none());
        let r = json!({ "conditions": [{ "kind": "app", "value": "/^code(-insiders)?$/i" }] });
        assert!(score(&r, &ctx(&win("Code-Insiders", ""), None)).is_some());
        assert!(score(&r, &ctx(&win("vscode", ""), None)).is_none());
        assert!(score(&json!({ "conditions": [{ "kind": "title", "value": "/(unclosed/" }] }), &ctx(&win("", "(unclosed"), None)).is_none());
    }

    #[test]
    fn all_any_and_not_combine() {
        let all = json!({ "combine": "all", "conditions": [
            { "kind": "app", "value": "firefox" },
            { "kind": "title", "value": "private", "not": true } ] });
        assert_eq!(score(&all, &ctx(&win("firefox", "Docs"), None)), Some(2));
        assert_eq!(score(&all, &ctx(&win("firefox", "Private Browsing"), None)), None);
        let any = json!({ "combine": "any", "conditions": [
            { "kind": "app", "value": "photoshop" },
            { "kind": "app", "value": "illustrator" } ] });
        assert_eq!(score(&any, &ctx(&win("Adobe Illustrator", ""), None)), Some(1));
        assert_eq!(score(&any, &ctx(&win("figma", ""), None)), None);
    }

    #[test]
    fn screen_area_needs_a_pointer() {
        let s = win("", "");
        let left = json!({ "conditions": [{ "kind": "screen", "x0": 0, "y0": 0, "x1": 0.5, "y1": 1 }] });
        assert!(score(&left, &ctx(&s, Some((0.2, 0.9)))).is_some());
        assert!(score(&left, &ctx(&s, Some((0.7, 0.5)))).is_none());
        assert!(score(&left, &ctx(&s, None)).is_none());
        let rev = json!({ "conditions": [{ "kind": "screen", "x0": 1, "y0": 1, "x1": 0.5, "y1": 0, "not": true }] });
        assert!(score(&rev, &ctx(&s, Some((0.2, 0.2)))).is_some());
        assert!(score(&rev, &ctx(&s, None)).is_none());
    }

    #[test]
    fn most_specific_wins_then_list_order() {
        let profiles = [
            json!({ "id": "browser", "auto_open": { "match": "firefox" } }),
            json!({ "id": "docs", "auto_open": { "conditions": [
                { "kind": "app", "value": "firefox" }, { "kind": "title", "value": "docs" } ] } }),
            json!({ "id": "browser2", "auto_open": { "match": "firefox" } }),
        ];
        assert_eq!(pick(&profiles, &ctx(&win("firefox", "Google Docs"), None)).unwrap()["id"], "docs");
        assert_eq!(pick(&profiles, &ctx(&win("firefox", "News"), None)).unwrap()["id"], "browser");
        assert!(pick(&profiles, &ctx(&win("code", ""), None)).is_none());
    }
}
