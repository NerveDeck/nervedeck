//! The short tour after the first run, and again from the settings.

use std::time::Duration;

use super::*;

impl Opened {
    /// The dialog fades in and out.
    fn wait_for_dialog(&self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(400));
            self.doing(cx, |window, _| window.refresh());
        }
    }

    fn tour_step(&self, cx: &mut TestAppContext) -> Option<String> {
        self.wait_for_dialog(cx);
        self.label_of("tour-heading", cx)
    }

    fn times_toured(&self) -> usize {
        let asked = &self.fake.borrow().asked;
        asked.iter().filter(|request| matches!(request, Request::ChangeSettings { changes } if changes.get("onboarding_done").is_some())).count()
    }
}

fn first_run_at_its_end(cx: &mut TestAppContext, settings: Value) -> Opened {
    let terms = json!({ "terms_version": "2026-12-19", "terms_ok": true });
    let permits = json!({ "accessibility": true, "input_monitoring": true });
    with(cx, settings, Fake { doc: json!({ "deck_profiles": profiles() }), terms, permits, ..Default::default() })
}

#[gpui_kit::test]
fn someone_new_is_shown_around_once(cx: &mut TestAppContext) {
    let open = first_run_at_its_end(cx, json!({ "first_run_step": "menu" }));
    assert_eq!(open.tour_step(cx), None);
    open.click("next", cx);
    assert_eq!(open.tour_step(cx).as_deref(), Some("Welcome to NerveDeck"));
    open.press("enter", cx);
    assert_eq!(open.tour_step(cx).as_deref(), Some("Profiles, devices and plugins"), "Enter is Next");
    open.click("tour-back", cx);
    assert_eq!(open.tour_step(cx).as_deref(), Some("Welcome to NerveDeck"));
    for _ in 1..crate::tour::STEPS.len() {
        open.click("tour-next", cx);
    }
    assert_eq!(open.label_of("tour-next", cx).as_deref(), Some("Get started"));
    assert!(!open.shows("tour-skip", cx), "nothing is left to skip");
    open.click("tour-next", cx);
    assert_eq!(open.tour_step(cx), None);
    assert_eq!(open.times_toured(), 1);
    assert_eq!(open.fake.borrow().settings["onboarding_done"], true);

    // Again from the settings, which is kept no more.
    open.press(&ctrl(","), cx);
    open.click("take-tour", cx);
    assert_eq!(open.tour_step(cx).as_deref(), Some("Welcome to NerveDeck"));
    open.press("escape", cx);
    assert_eq!(open.tour_step(cx), None);
    assert_eq!(open.times_toured(), 1);
}

#[gpui_kit::test]
fn the_tour_can_be_skipped(cx: &mut TestAppContext) {
    let open = first_run_at_its_end(cx, json!({ "first_run_step": "menu" }));
    open.click("next", cx);
    open.click("tour-skip", cx);
    assert_eq!(open.tour_step(cx), None);
    assert_eq!(open.times_toured(), 1);
}

#[gpui_kit::test]
fn someone_who_was_here_isnt_shown_around(cx: &mut TestAppContext) {
    let terms = json!({ "terms_version": "2026-12-19", "terms_ok": false });
    let open = with(cx, json!({ "first_run_done": true }), Fake { doc: json!({ "deck_profiles": profiles() }), terms, ..Default::default() });
    open.click("agree", cx);
    open.click("accept", cx);
    assert!(open.shows("settings", cx));
    assert_eq!(open.tour_step(cx), None, "only the license changed");
}
