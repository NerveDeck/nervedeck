//! Testing a signal's value against what a rule says.
//!
//! A text value matches as a case-insensitive substring, or as a regular expression when written
//! `/pattern/flags` (flags `i m s x U`, as in Kando). Sets and options compare as lists.

use regex::RegexBuilder;
use serde_json::Value;

/// How a rule compares a signal's value with its operand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Text: substring or `/regex/`.
    Match,
    /// Every reported value is one of the operand's, and at least one is reported ("all the
    /// selected files are images").
    In,
    /// At least one reported value is one of the operand's.
    Any,
    /// Equal (bool, number, or one text).
    Eq,
    Gt,
    Lt,
}

impl Op {
    pub fn parse(s: &str) -> Option<Op> {
        Some(match s {
            "match" => Op::Match,
            "in" => Op::In,
            "any" => Op::Any,
            "eq" => Op::Eq,
            "gt" => Op::Gt,
            "lt" => Op::Lt,
            _ => return None,
        })
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Op::Match => "match",
            Op::In => "in",
            Op::Any => "any",
            Op::Eq => "eq",
            Op::Gt => "gt",
            Op::Lt => "lt",
        }
    }
}

/// `/pattern/flags` → (pattern, flags); anything else is plain text.
fn as_regex(value: &str) -> Option<(&str, &str)> {
    let rest = value.strip_prefix('/')?;
    let end = rest.rfind('/')?;
    let (pattern, flags) = (&rest[..end], &rest[end + 1..]);
    (!pattern.is_empty() && flags.chars().all(|c| "imsxU".contains(c))).then_some((pattern, flags))
}

fn build(pattern: &str, flags: &str) -> Result<regex::Regex, regex::Error> {
    RegexBuilder::new(pattern)
        .case_insensitive(flags.contains('i'))
        .multi_line(flags.contains('m'))
        .dot_matches_new_line(flags.contains('s'))
        .ignore_whitespace(flags.contains('x'))
        .swap_greed(flags.contains('U'))
        .size_limit(1 << 20)
        .build()
}

/// Whether `value` is written as `/pattern/flags`.
pub fn is_regex(value: &str) -> bool {
    as_regex(value.trim()).is_some()
}

/// Why `value` won't work as a pattern, for the editors; `None` when it's fine (plain text is
/// always fine).
pub fn pattern_error(value: &str) -> Option<String> {
    let (pattern, flags) = as_regex(value.trim())?;
    build(pattern, flags).err().map(|e| match e {
        regex::Error::Syntax(s) => s.lines().last().unwrap_or(&s).trim_start_matches("error: ").to_owned(),
        other => other.to_string(),
    })
}

/// `value` (a substring or `/regex/`) against `haystack`.
pub fn text_matches(value: &str, haystack: &str) -> bool {
    match as_regex(value) {
        // An invalid pattern matches nothing (the editor shows why).
        Some((pattern, flags)) => build(pattern, flags).is_ok_and(|re| re.is_match(haystack)),
        None => haystack.to_lowercase().contains(&value.to_lowercase()),
    }
}

/// The value's items: an array's elements, or the scalar alone.
fn items(v: &Value) -> Vec<&Value> {
    match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::String(a), Value::String(b)) => a.eq_ignore_ascii_case(b),
        _ => a == b,
    }
}

/// The operand's allowed values: an array, or text split at `,` `;` and spaces (`png, .jpg`).
fn operand_set(operand: &Value) -> Vec<Value> {
    match operand {
        Value::Array(a) => a.iter().map(norm).collect(),
        Value::String(s) => s.split([',', ';', ' ']).map(|t| t.trim()).filter(|t| !t.is_empty()).map(|t| norm(&Value::from(t))).collect(),
        other => vec![other.clone()],
    }
}

/// Text compares without a leading dot (`.png` is `png`).
fn norm(v: &Value) -> Value {
    match v {
        Value::String(s) => Value::from(s.trim().trim_start_matches('.').to_owned()),
        other => other.clone(),
    }
}

/// The op a rule uses when it names none: text matches, everything else tests membership.
pub fn default_op(value: &Value, operand: &Value) -> Op {
    match value {
        // One of the options that were ticked.
        _ if operand.is_array() => Op::In,
        Value::String(_) => Op::Match,
        Value::Bool(_) | Value::Number(_) => Op::Eq,
        _ => Op::In,
    }
}

/// Whether `value` satisfies `op` against `operand`. `None` for the value (the signal is unset:
/// never reported, cleared, or its plugin is not running) never holds, so `not` can't flip it.
pub fn holds(value: Option<&Value>, op: Op, operand: &Value, not: bool) -> bool {
    let Some(value) = value else { return false };
    let hit = match op {
        Op::Match => {
            let Some(pat) = operand.as_str().map(str::trim).filter(|s| !s.is_empty()) else { return false };
            items(value).iter().any(|v| v.as_str().is_some_and(|s| text_matches(pat, s)))
        }
        Op::In | Op::Any => {
            let set = operand_set(operand);
            let got: Vec<Value> = items(value).into_iter().map(norm).collect();
            let fits = |v: &Value| set.iter().any(|o| same(v, o));
            if op == Op::In {
                !got.is_empty() && got.iter().all(fits)
            } else {
                got.iter().any(fits)
            }
        }
        Op::Eq => items(value).iter().any(|v| same(&norm(v), &norm(operand))),
        Op::Gt | Op::Lt => match (value.as_f64(), operand.as_f64().or_else(|| operand.as_str().and_then(|s| s.trim().parse().ok()))) {
            (Some(a), Some(b)) => (op == Op::Gt && a > b) || (op == Op::Lt && a < b),
            _ => return false,
        },
    };
    hit != not
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn text_is_a_substring_or_a_regex() {
        assert!(text_matches("code", "Code-Insiders"));
        assert!(text_matches("/^code(-insiders)?$/i", "Code-Insiders"));
        assert!(!text_matches("/^code$/", "vscode"));
        assert!(text_matches("/home", "~/home/me"), "no closing slash: plain text");
        assert!(!text_matches("/(unclosed/", "(unclosed"), "a bad pattern matches nothing");
        assert!(pattern_error("/(unclosed/").is_some());
        assert_eq!(pattern_error("/ok+/i"), None);
        assert_eq!(pattern_error("plain (text"), None);
    }

    #[test]
    fn sets_in_and_any() {
        let pics = json!(["PNG", "pdf"]);
        assert!(holds(Some(&pics), Op::In, &json!("png, .pdf, jpg"), false));
        assert!(!holds(Some(&json!(["png", "docx"])), Op::In, &json!("png, pdf"), false), "every one must fit");
        assert!(holds(Some(&json!(["png", "docx"])), Op::Any, &json!(["png"]), false));
        assert!(!holds(Some(&json!([])), Op::In, &json!("png"), false), "nothing reported");
        assert!(holds(Some(&json!([])), Op::In, &json!("png"), true), "reported nothing: not flips it");
    }

    #[test]
    fn an_unset_signal_never_holds() {
        for not in [false, true] {
            assert!(!holds(None, Op::In, &json!("png"), not));
            assert!(!holds(None, Op::Match, &json!("x"), not));
        }
    }

    #[test]
    fn scalars_and_numbers() {
        assert!(holds(Some(&json!(true)), Op::Eq, &json!(true), false));
        assert!(holds(Some(&json!(3)), Op::Gt, &json!("2"), false));
        assert!(!holds(Some(&json!(3)), Op::Lt, &json!(2), false));
        assert!(holds(Some(&json!("Maximized")), Op::Eq, &json!("maximized"), false));
        assert_eq!(default_op(&json!("x"), &json!("x")), Op::Match);
        assert_eq!(default_op(&json!(["x"]), &json!("x")), Op::In);
        assert_eq!(default_op(&json!("x"), &json!(["x", "y"])), Op::In);
    }
}
