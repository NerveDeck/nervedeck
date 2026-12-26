//! A profile that is being edited: how it is now, the way back, and whether the engine has it. Every edit is sent
//! to the engine at once; it takes requests in their order, so the last one counts.

use nervedeck_core::deck;
use serde_json::Value;

use crate::cells::{self, Change, Inside};

const MOST_STEPS: usize = 100;

/// An edit that can be undone, or done again.
struct Step {
    path: Vec<Inside>,
    change: Change,
    /// The cells that were selected before and after the edit.
    was: usize,
    is: usize,
}

pub struct Document {
    profile: Value,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// How often it was sent, and the last of those that was answered.
    sent: usize,
    answered: usize,
    /// Why the engine doesn't have it as it is now.
    problem: Option<String>,
}

impl Document {
    pub fn new(profile: Value) -> Self {
        Self { profile: ready(profile), undo: Vec::new(), redo: Vec::new(), sent: 0, answered: 0, problem: None }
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

    /// Do `change` to the cells `path` leads to. `was` is selected now, `is` will be.
    pub fn edit(&mut self, path: &[Inside], change: Change, was: usize, is: usize) {
        let Some(change) = cells::apply(&mut self.profile, path, change) else { return };
        self.redo.clear();
        self.undo.push(Step { path: path.to_vec(), change, was, is });
        if self.undo.len() > MOST_STEPS {
            self.undo.remove(0);
        }
    }

    /// Undo the last edit: where it was, and the cell that was selected.
    pub fn undo(&mut self) -> Option<(Vec<Inside>, usize)> {
        let step = self.undo.pop()?;
        let step = self.go(step)?;
        let at = (step.path.clone(), step.was);
        self.redo.push(step);
        Some(at)
    }

    pub fn redo(&mut self) -> Option<(Vec<Inside>, usize)> {
        let step = self.redo.pop()?;
        let step = self.go(step)?;
        let at = (step.path.clone(), step.is);
        self.undo.push(step);
        Some(at)
    }

    /// Take the step. What it is then takes it back.
    fn go(&mut self, step: Step) -> Option<Step> {
        let change = cells::apply(&mut self.profile, &step.path, step.change)?;
        Some(Step { change, ..step })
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

    fn is_saved(&self) -> bool {
        self.answered == self.sent && self.problem.is_none()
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
        document.edit(&[], vec![(1, cells[0].clone()), (0, cells[1].clone())], 0, 1);
    }

    #[test]
    fn an_edit_is_undone_and_done_again() {
        let mut document = document();
        assert!(!document.can_undo() && document.undo().is_none());
        swap(&mut document);
        assert_eq!(ids(&document), ["b", "a"]);
        assert_eq!((document.undo(), ids(&document)), (Some((vec![], 0)), ["a", "b"]));
        assert_eq!((document.redo(), ids(&document)), (Some((vec![], 1)), ["b", "a"]));
        document.undo();
        document.edit(&[], vec![(0, key("c"))], 0, 0);
        assert!(!document.can_redo(), "another way was taken");
        for _ in 0..150 {
            document.edit(&[], vec![(0, key("d"))], 0, 0);
        }
        assert_eq!(std::iter::from_fn(|| document.undo()).count(), 100);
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
