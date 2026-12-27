//! The shortcut of a menu's profile, recorded by the engine.

use super::*;

fn f(n: u32) -> Value {
    json!({ "device": "hid", "inputs": [format!("k:{}", 111 + n)], "label": format!("F{n}") })
}

impl Opened {
    fn ring(&self) -> Value {
        self.fake.borrow().profile("ring")["keybind"].clone()
    }

    /// The engine answers the oldest recording that still waits.
    fn answer(&self, outcome: Outcome, cx: &mut TestAppContext) {
        let then = self.fake.borrow_mut().listening.remove(0);
        then(outcome);
        self.doing(cx, |_, _| {});
    }

    /// How often a recording was begun, and how often one was ended from here.
    fn recordings(&self) -> (usize, usize) {
        let asked = &self.fake.borrow().asked;
        let count = |what: Request| asked.iter().filter(|request| **request == what).count();
        (count(Request::CaptureBinding {}), count(Request::CancelCaptureBinding {}))
    }

    /// What the button says.
    fn says(&self, cx: &mut TestAppContext) -> String {
        self.doing(cx, |window, _| window.find("keybind").label().unwrap().to_string())
    }

    /// What is said under it.
    fn hint(&self, cx: &mut TestAppContext) -> Option<String> {
        self.doing(cx, |window, _| Some(window.try_find("keybind.hint")?.label()?.to_string()))
    }

    fn has_it(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        self.doing(cx, |window, _| window.try_find(id).is_some())
    }
}

/// The settings of a profile that menus show.
fn ring(cx: &mut TestAppContext) -> Opened {
    let mut all = profiles();
    all.push(profile("late", "Late", "radial", &[], Vec::new()));
    let open = window(cx, json!({}), all);
    open.click("ring", cx);
    open.click("about", cx);
    open
}

const NONE: &str = "Shortcut: Click to record a shortcut";
const LISTENS: &str = "Shortcut: Press the shortcut…";

#[gpui_kit::test]
fn a_shortcut_for_every_app_is_recorded_and_removed(cx: &mut TestAppContext) {
    let open = ring(cx);
    assert_eq!((open.says(cx).as_str(), open.has_it("keybind.remove", cx), open.has_it("keybind.mode", cx)), (NONE, false, false));
    open.click("keybind", cx);
    assert_eq!((open.says(cx).as_str(), open.recordings()), (LISTENS, (1, 0)));
    open.answer(Ok(json!({ "device": "hid", "inputs": ["k:17", "k:82"], "label": "Ctrl + R" })), cx);
    assert_eq!((open.says(cx).as_str(), open.recordings()), ("Shortcut: Ctrl R", (1, 0)), "it is over by itself");
    assert_eq!(open.ring(), json!({ "device": "hid", "inputs": ["k:17", "k:82"], "label": "Ctrl + R", "mode": "toggle" }));

    // How it opens stays with other keys.
    open.fake.borrow_mut().doc["deck_profiles"].as_array_mut().unwrap().iter_mut().find(|p| p["id"] == "ring").unwrap()["keybind"]["mode"] = json!("hold");
    open.hear(Event::ProfilesChanged, cx);
    open.click("keybind", cx);
    open.answer(Ok(f(2)), cx);
    assert_eq!(open.ring(), json!({ "device": "hid", "inputs": ["k:113"], "label": "F2", "mode": "hold" }));

    open.click("keybind.remove", cx);
    assert_eq!((open.ring(), open.says(cx).as_str(), open.has_it("keybind.mode", cx)), (Value::Null, NONE, false));
    open.press(&ctrl("z"), cx);
    assert_eq!((open.ring()["label"].as_str(), open.says(cx).as_str()), (Some("F2"), "Shortcut: F2"));
    open.press(&ctrl("z"), cx);
    assert_eq!((open.ring()["label"].as_str(), open.ring()["mode"].as_str()), (Some("Ctrl + R"), Some("hold")));
    open.click("keybind.remove", cx);

    // Nothing was pressed, and what can't be heard.
    open.click("keybind", cx);
    open.answer(Ok(Value::Null), cx);
    assert_eq!((open.ring(), open.says(cx).as_str()), (Value::Null, NONE));
    open.click("keybind", cx);
    open.answer(Err("Not allowed yet".into()), cx);
    assert_eq!((open.ring(), open.says(cx).as_str(), open.recordings().1), (Value::Null, NONE, 0));
    assert_eq!(open.hint(cx).as_deref(), Some("Not allowed yet"));
    open.press(&ctrl("z"), cx);
    assert_eq!((open.ring()["label"].as_str(), open.hint(cx)), (Some("Ctrl + R"), None), "that is over");
}

#[gpui_kit::test]
fn a_recording_ends_with_what_it_is_for(cx: &mut TestAppContext) {
    let open = ring(cx);
    // Another click on it.
    open.click("keybind", cx);
    open.click("keybind", cx);
    assert_eq!((open.says(cx).as_str(), open.recordings()), (NONE, (1, 1)));
    // A click elsewhere, on another profile of a menu.
    open.click("keybind", cx);
    open.click("late", cx);
    assert_eq!((open.says(cx).as_str(), open.recordings()), (NONE, (2, 2)));
    // The two that are over have their answers only now, and one listens again.
    open.click("keybind", cx);
    open.answer(Ok(f(2)), cx);
    open.answer(Ok(f(3)), cx);
    assert_eq!((open.says(cx).as_str(), open.ring()), (LISTENS, Value::Null));
    open.answer(Ok(f(4)), cx);
    assert_eq!((open.fake.borrow().profile("late")["keybind"]["label"].as_str(), open.ring()), (Some("F4"), Value::Null));

    // The profile isn't a menu's any more, without a click here.
    open.click("keybind", cx);
    open.fake.borrow_mut().doc["deck_profiles"].as_array_mut().unwrap().iter_mut().find(|p| p["id"] == "late").unwrap()["type"] = json!("grid");
    open.hear(Event::ProfilesChanged, cx);
    assert_eq!((open.has_it("keybind", cx), open.recordings()), (false, (4, 3)));
    open.press("home", cx);
    assert_eq!(open.list(cx).iter().filter(|name| name.starts_with("> ")).count(), 1, "the keys do what they do again");
}

#[gpui_kit::test]
fn the_window_keeps_still_while_the_engine_listens(cx: &mut TestAppContext) {
    let open = ring(cx);
    let before = open.fake.borrow().doc.clone();
    open.click("name", cx);
    open.press("end", cx);
    open.click("keybind", cx);
    open.press(&format!("a {} delete escape enter tab", ctrl("z 2")), cx);
    assert_eq!((open.text("name", cx).as_deref(), open.says(cx).as_str(), open.recordings()), (Some("Quick actions"), LISTENS, (1, 0)));
    // A press can bring another window to the front, and something else can change meanwhile.
    gpui_kit::VisualTestContext::from_window(open.window, cx).deactivate_window();
    open.hear(Event::ProfilesChanged, cx);
    assert_eq!((open.says(cx).as_str(), open.recordings()), (LISTENS, (1, 0)));
    assert!(open.fake.borrow().doc == before);
    open.answer(Ok(f(5)), cx);
    assert_eq!(open.ring()["label"], "F5");
    open.click("name", cx);
    open.press("end", cx);
    open.type_in("!", cx);
    assert_eq!(open.text("name", cx).as_deref(), Some("Quick actions!"));
}

#[gpui_kit::test]
fn only_what_a_menu_shows_has_a_shortcut_and_no_two_the_same(cx: &mut TestAppContext) {
    let open = ring(cx);
    let hint = |says: &str, cx: &mut TestAppContext| open.hint(cx).map(|hint| hint.starts_with(says));
    open.click("keybind", cx);
    open.answer(Ok(json!({ "device": "hid", "inputs": ["k:32", "k:18", "k:17"], "label": "Space + Alt + Ctrl" })), cx);
    assert_eq!(hint("Radial Menu itself", cx), Some(true));
    open.click("keybind", cx);
    open.answer(Ok(f(2)), cx);
    assert_eq!(hint("", cx), None);
    open.click("late", cx);
    open.click("keybind", cx);
    open.answer(Ok(f(2)), cx);
    assert_eq!(hint("“Quick actions”", cx), Some(true));
    open.click("ring", cx);
    assert_eq!(hint("“Late”", cx), Some(true));
    open.click("day", cx);
    assert!(!open.has_it("keybind", cx));
}
