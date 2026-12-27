//! A profile that is being edited: how it is now, the way back, and whether the engine has it. Each time it is sent
//! it is sent whole, and the engine takes requests in their order, so the last one counts.

use nervedeck_core::deck;
use serde_json::Value;

use crate::cells::{self, Change, Inside};

const MOST_STEPS: usize = 100;
/// What a profile has besides its cells: what [`Document::set`] may change.
const FIELDS: [&str; 8] = ["name", "icon", "type", "tags", "show_labels", "keybind", "auto_open", "assistant"];

/// An edit that can be undone, or done again.
enum Step {
    /// `was` and `is`: the cells that were selected before and after it.
    Cells { path: Vec<Inside>, change: Change, was: usize, is: usize },
    /// Some of [`FIELDS`], as they were or will be.
    Fields(Vec<(&'static str, Value)>),
}

/// Where a step leads to: a place and the cell that is selected there. None when it is about no place.
pub type Led = Option<(Vec<Inside>, usize)>;

pub struct Document {
    profile: Value,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The turn the last step was made in: see [`Document::edit`].
    turn: Option<usize>,
    /// It was changed since it was sent.
    unsent: bool,
    /// How often it was sent, and the last of those that was answered.
    sent: usize,
    answered: usize,
    /// Why the engine doesn't have it as it is now.
    problem: Option<String>,
}

impl Document {
    pub fn new(profile: Value) -> Self {
        Self { profile: ready(profile), undo: Vec::new(), redo: Vec::new(), turn: None, unsent: false, sent: 0, answered: 0, problem: None }
    }

    pub fn profile(&self) -> &Value {
        &self.profile
    }

    /// The engine's profile, asked for when this had been sent `sent` times. It may have been changed elsewhere, and
    /// then the steps back don't lead anywhere any more. What was edited meanwhile, or isn't saved, stays.
    pub fn refresh(&mut self, profile: Value, sent: usize) {
        if sent != self.sent || !self.is_saved() {
            return;
        }
        let profile = ready(profile);
        if profile != self.profile {
            self.profile = profile;
            self.undo.clear();
            self.redo.clear();
        }
    }

    /// Do `change` to the cells `path` leads to. `was` is selected now, `is` will be. Edits that follow each other in
    /// the same `turn`, like the letters of a title, are of the same cell and undone together.
    pub fn edit(&mut self, path: &[Inside], change: Change, was: usize, is: usize, turn: Option<usize>) {
        let Some(change) = cells::apply(&mut self.profile, path, change) else { return };
        self.unsent = true;
        if turn.is_some() && turn == self.turn {
            return;
        }
        self.turn = turn;
        self.did(Step::Cells { path: path.to_vec(), change, was, is });
    }

    /// Change something of the profile itself, in a `turn` like [`Document::edit`]. False when it stays as it is.
    pub fn set(&mut self, change: impl FnOnce(&mut Value), turn: Option<usize>) -> bool {
        let was = FIELDS.map(|field| (field, self.profile[field].clone()));
        change(&mut self.profile);
        // What goes with it, like the titles with the layout, is part of the step.
        deck::tidy(&mut self.profile);
        let was: Vec<_> = was.into_iter().filter(|(field, was)| self.profile[*field] != *was).collect();
        if was.is_empty() {
            return false;
        }
        self.unsent = true;
        if turn.is_none() || turn != self.turn {
            self.turn = turn;
            self.did(Step::Fields(was));
        }
        true
    }

    fn did(&mut self, step: Step) {
        self.redo.clear();
        self.undo.push(step);
        if self.undo.len() > MOST_STEPS {
            self.undo.remove(0);
        }
    }

    /// Undo the last edit. None when there is none.
    pub fn undo(&mut self) -> Option<Led> {
        let step = self.undo.pop()?;
        let step = self.go(step)?;
        let led = if let Step::Cells { path, was, .. } = &step { Some((path.clone(), *was)) } else { None };
        self.redo.push(step);
        Some(led)
    }

    pub fn redo(&mut self) -> Option<Led> {
        let step = self.redo.pop()?;
        let step = self.go(step)?;
        let led = if let Step::Cells { path, is, .. } = &step { Some((path.clone(), *is)) } else { None };
        self.undo.push(step);
        Some(led)
    }

    /// Take the step. What it is then takes it back.
    fn go(&mut self, step: Step) -> Option<Step> {
        (self.unsent, self.turn) = (true, None);
        Some(match step {
            Step::Cells { path, change, was, is } => {
                let change = cells::apply(&mut self.profile, &path, change)?;
                Step::Cells { path, change, was, is }
            }
            Step::Fields(fields) => Step::Fields(fields.into_iter().map(|(field, value)| (field, std::mem::replace(&mut self.profile[field], value))).collect()),
        })
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// The number of this saving, for [`Document::answer`], and the profile to save.
    pub fn send(&mut self) -> (usize, Value) {
        self.sent += 1;
        self.unsent = false;
        (self.sent, self.profile.clone())
    }

    pub fn sent(&self) -> usize {
        self.sent
    }

    /// What came of saving `number`. Only the last one matters: each has the whole profile. True when that one failed.
    pub fn answer(&mut self, number: usize, outcome: Result<(), String>) -> bool {
        self.answered = self.answered.max(number);
        if number == self.sent {
            self.problem = outcome.err();
        }
        number == self.sent && self.problem.is_some()
    }

    /// Whether the engine has it as it is now.
    pub fn is_saved(&self) -> bool {
        !self.unsent && self.answered == self.sent && self.problem.is_none()
    }

    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

/// The same as the engine makes of it when it is saved, or it would seem to have been changed there.
fn ready(mut profile: Value) -> Value {
    deck::tidy(&mut profile);
    cells::complete(&mut profile);
    profile
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn key(id: &str) -> Value {
        json!({ "id": id, "label": id, "kind": { "type": "key" } })
    }

    fn document() -> Document {
        Document::new(json!({ "id": "p", "slices": [key("a"), key("b")] }))
    }

    fn ids(document: &Document) -> [&str; 2] {
        [0, 1].map(|n| document.profile()["slices"][n]["id"].as_str().unwrap())
    }

    fn swap(document: &mut Document) {
        let cells = document.profile()["slices"].clone();
        document.edit(&[], vec![(1, cells[0].clone()), (0, cells[1].clone())], 0, 1, None);
    }

    fn put(document: &mut Document, id: &str, turn: Option<usize>) {
        document.edit(&[], vec![(0, key(id))], 0, 0, turn);
    }

    #[test]
    fn an_edit_is_undone_and_done_again() {
        let mut document = document();
        assert!(!document.can_undo() && document.undo().is_none());
        swap(&mut document);
        assert_eq!(ids(&document), ["b", "a"]);
        assert_eq!((document.undo(), ids(&document)), (Some(Some((vec![], 0))), ["a", "b"]));
        assert_eq!((document.redo(), ids(&document)), (Some(Some((vec![], 1))), ["b", "a"]));
        document.undo();
        put(&mut document, "c", None);
        assert!(!document.can_redo(), "another way was taken");
        for _ in 0..150 {
            put(&mut document, "d", None);
        }
        assert_eq!(std::iter::from_fn(|| document.undo()).count(), 100);
    }

    #[test]
    fn edits_of_a_turn_are_undone_together() {
        let mut document = document();
        for (id, turn) in [("c", 1), ("d", 1), ("e", 2), ("f", 2)] {
            put(&mut document, id, Some(turn));
        }
        document.undo();
        assert_eq!(ids(&document), ["d", "b"]);
        document.redo();
        assert_eq!(ids(&document), ["f", "b"]);
        // Something else was done meanwhile, so the turn is over.
        put(&mut document, "g", Some(2));
        document.undo();
        assert_eq!(ids(&document), ["f", "b"]);
        document.undo();
        document.undo();
        assert_eq!((ids(&document), document.can_undo()), (["a", "b"], false));
    }

    #[test]
    fn what_was_not_sent_yet_is_not_thrown_away() {
        let mut document = document();
        put(&mut document, "c", Some(1));
        assert!(!document.is_saved());
        document.refresh(json!({ "id": "p", "slices": [] }), document.sent());
        assert_eq!(ids(&document), ["c", "b"]);
        let (n, _) = document.send();
        document.answer(n, Ok(()));
        assert!(document.is_saved());
    }

    #[test]
    fn a_new_name_is_one_of_the_steps() {
        let mut document = document();
        swap(&mut document);
        let name = |document: &mut Document, name: &str, turn| document.set(|profile| profile["name"] = json!(name), turn);
        name(&mut document, "Second", None);
        for typed in ["T", "Third", "Third"] {
            name(&mut document, typed, Some(1));
        }
        swap(&mut document);
        document.undo();
        assert_eq!((document.undo(), &document.profile()["name"]), (Some(None), &json!("Second")), "it leads nowhere else");
        assert_eq!((document.undo(), &document.profile()["name"]), (Some(None), &Value::Null));
        assert_eq!(ids(&document), ["b", "a"]);
        document.redo();
        assert_eq!((document.redo(), &document.profile()["name"]), (Some(None), &json!("Third")));
    }

    #[test]
    fn what_goes_with_a_layout_is_undone_with_it() {
        let mut document = document();
        assert!(!document.set(|profile| profile["tags"] = json!([" "]), None) && document.is_saved(), "that is no tag");
        assert!(document.set(|profile| profile["type"] = json!("radial"), None));
        let has = |document: &Document| ["type", "show_labels"].map(|field| document.profile()[field].clone());
        assert_eq!(has(&document), [json!("radial"), json!(true)]);
        let (n, profile) = document.send();
        document.answer(n, Ok(()));
        document.refresh(profile, document.sent());
        document.undo();
        assert_eq!(has(&document), [json!("grid"), Value::Null]);
    }

    #[test]
    fn what_could_not_be_saved_is_kept_and_sent_again() {
        let mut document = document();
        swap(&mut document);
        let (first, _) = document.send();
        swap(&mut document);
        let (second, _) = document.send();
        assert!(!document.answer(first, Err("full".into())) && document.problem().is_none(), "the next one has it all");
        assert!(document.answer(second, Err("full".into())));
        assert_eq!(document.problem(), Some("full"));
        document.refresh(json!({ "id": "p", "slices": [] }), document.sent());
        assert_eq!(ids(&document), ["a", "b"], "not thrown away for what the engine has");
        let (again, profile) = document.send();
        assert_eq!(profile["slices"][0]["id"], "a");
        assert!(!document.answer(again, Ok(())) && document.problem().is_none());
    }

    #[test]
    fn a_profile_changed_elsewhere_is_taken_unless_it_was_edited_here_since() {
        let mut document = document();
        let theirs = json!({ "id": "p", "slices": [key("x"), key("y")] });
        let asked = document.sent();
        swap(&mut document);
        let (n, profile) = document.send();
        document.refresh(theirs.clone(), asked);
        assert_eq!(ids(&document), ["b", "a"], "asked before the edit");
        document.refresh(theirs.clone(), document.sent());
        assert_eq!(ids(&document), ["b", "a"], "the edit is on its way");
        document.answer(n, Ok(()));
        // What the engine keeps of it is the same, so the way back stays.
        let mut doc = json!({ "deck_profiles": [] });
        deck::put_profile(&mut doc, profile).unwrap();
        document.refresh(doc["deck_profiles"][0].take(), document.sent());
        assert!(document.can_undo());
        document.refresh(theirs, document.sent());
        assert_eq!((ids(&document), document.can_undo()), (["x", "y"], false));
    }
}
