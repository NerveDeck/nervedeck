//! The first run: the steps someone new goes through, and the license again when it changed.

use super::*;
use crate::first_run::RADIAL;

fn terms(accepted: bool) -> Value {
    json!({ "terms_version": "2026-12-19", "terms_ok": accepted })
}

fn radial() -> Value {
    json!({ "id": RADIAL, "uuid": "u-radial", "name": "Radial Menu", "summary": "Eight actions round your pointer.", "version": "0.1.0", "platforms": ["linux", "windows", "macos"] })
}

/// A window that starts with the first run.
fn first(cx: &mut TestAppContext, settings: Value, more: Fake) -> Opened {
    let permits = json!({ "accessibility": true, "input_monitoring": true });
    let terms = if more.terms.is_null() { terms(false) } else { more.terms.clone() };
    let open = with(cx, settings, Fake { doc: json!({ "deck_profiles": profiles() }), terms, permits, ..more });
    open.fake.borrow_mut().asked.clear();
    open
}

impl Opened {
    /// The heading of the step that is shown.
    fn step(&self, cx: &mut TestAppContext) -> String {
        self.label_of("first-run-step", cx).unwrap()
    }

    /// What was asked of the engine since the last time, but for what it is asked to show.
    fn done(&self) -> Vec<Request> {
        let all = std::mem::take(&mut self.fake.borrow_mut().asked);
        let shows = |request: &Request| {
            matches!(
                request,
                Request::GetAutostart {}
                    | Request::GetInputPermissions {}
                    | Request::ListWebClients {}
                    | Request::GetGatewayInfo {}
                    | Request::GetPlugins {}
                    | Request::FetchPluginRegistry {}
                    | Request::ListPluginDevices {}
                    | Request::GetPluginStatuses {}
                    | Request::GetDeckIndex {}
                    | Request::GetProfileTypes {}
                    | Request::GetDeckProfile { .. }
                    | Request::DeckPreviewOpen { .. }
                    | Request::DeckPreviewClose { .. }
                    | Request::GetSettings {}
                    | Request::ListSignals {}
                    | Request::GetUpdateStatus {}
            )
        };
        all.into_iter().filter(|request| !shows(request)).collect()
    }

    fn kept(&self, step: &str) -> Request {
        Request::ChangeSettings { changes: json!({ "first_run_step": step }) }
    }

    /// The pages are there.
    fn has_pages(&self, cx: &mut TestAppContext) -> bool {
        self.shows("settings", cx)
    }
}

#[gpui_kit::test]
fn someone_new_goes_through_every_step(cx: &mut TestAppContext) {
    let open = first(cx, json!({}), Fake { offers: vec![radial()], ..Default::default() });
    assert_eq!((open.step(cx).as_str(), open.has_pages(cx)), ("Welcome to NerveDeck", false));
    assert_eq!(open.label_of("step-welcome", cx).as_deref(), Some("Welcome"));
    open.click("next", cx);
    assert_eq!(open.step(cx), "License and privacy");
    assert_eq!(open.done(), [open.kept("terms")]);
    assert_eq!(open.label_of("step-welcome", cx).as_deref(), Some("Welcome, done"));

    // Not without reading it.
    open.click("accept", cx);
    assert_eq!((open.step(cx).as_str(), open.done()), ("License and privacy", vec![]));
    open.click("agree", cx);
    open.click("accept", cx);
    let done = open.done();
    assert!(matches!(&done[0], Request::ChangeSettings { changes } if changes["terms_accepted"]["version"] == "2026-12-19" && changes["terms_accepted"]["at"].as_u64().unwrap() > 0));
    assert_eq!(done[1], Request::StartAfterTerms {});
    if cfg!(target_os = "linux") {
        assert_eq!((open.step(cx).as_str(), &done[2..]), ("Allow input access", &[open.kept("permissions")][..]));
        assert_eq!(open.label_of("keyboard", cx).as_deref(), Some("Virtual keyboard: Allowed"));
        assert!(!open.shows("back", cx), "not back to the license");
        open.click("next", cx);
        open.done();
    }

    assert_eq!(open.step(cx), "Start when you sign in");
    open.click("autostart", cx);
    assert_eq!(open.done(), [Request::SetAutostart { enabled: true }]);
    open.click("next", cx);
    assert_eq!((open.step(cx).as_str(), open.shows("code", cx)), ("Use your phone as a deck", true));
    open.click("later", cx);

    assert_eq!(open.step(cx), "Add the Radial Menu");
    open.done();
    open.click("add-radial", cx);
    assert_eq!(open.done(), [Request::InstallRegistryPlugin { uuid: "u-radial".into() }]);
    assert!(open.shows("radial-added", cx));
    open.click("next", cx);
    assert_eq!(open.step(cx), "Pick the menu's shortcut");
    assert_eq!(open.label_of("next", cx).as_deref(), Some("Finish"));

    open.click("keybind", cx);
    let then = open.fake.borrow_mut().listening.pop().unwrap();
    then(Ok(json!({ "device": "hid", "inputs": ["k:120"], "label": "F9" })));
    open.doing(cx, |_, _| {});
    let keybind = json!({ "device": "hid", "inputs": ["k:120"], "label": "F9", "mode": "toggle" });
    let done = open.done();
    assert_eq!(done.last(), Some(&Request::SetPluginDeviceKeybind { device: "ring".into(), keybind: Some(keybind) }));
    assert_eq!(open.label_of("keybind", cx).as_deref(), Some("Shortcut: F9"));
    assert!(open.shows("keybind.remove", cx));

    // Back to the menu, which is added already.
    open.click("back", cx);
    assert_eq!((open.step(cx).as_str(), open.shows("radial-added", cx)), ("Add the Radial Menu", true));
    open.click("next", cx);
    open.click("next", cx);
    assert!(open.done().contains(&Request::ChangeSettings { changes: json!({ "first_run_done": true, "first_run_step": null }) }));
    assert!(open.has_pages(cx) && !open.shows("first-run", cx));
}

#[gpui_kit::test]
fn without_the_menu_there_is_no_shortcut_to_pick(cx: &mut TestAppContext) {
    let open = first(cx, json!({ "first_run_step": "phone" }), Fake { terms: terms(true), ..Default::default() });
    assert_eq!(open.step(cx), "Use your phone as a deck", "where it was left");
    open.click("next", cx);
    assert_eq!(open.step(cx), "Add the Radial Menu");
    assert_eq!(open.label_of("next", cx).as_deref(), Some("Finish"), "the registry doesn't have it");
    assert!(!open.shows("add-radial", cx));
    open.click("next", cx);
    assert!(open.has_pages(cx));

    // The store can't be reached: it can be tried again, or left.
    let open = first(cx, json!({ "first_run_step": "menu" }), Fake { terms: terms(true), offline: true, ..Default::default() });
    assert!(open.shows("look-again", cx));
    open.fake.borrow_mut().offline = false;
    open.fake.borrow_mut().offers = vec![radial()];
    open.click("look-again", cx);
    assert!(open.shows("add-radial", cx));
    assert_eq!(open.label_of("next", cx).as_deref(), Some("Finish"), "not added yet");
}

#[gpui_kit::test]
fn a_menu_that_is_there_is_not_offered_again(cx: &mut TestAppContext) {
    let mut fake = Fake { terms: terms(true), offers: vec![radial()], ..Default::default() };
    fake.install(&radial(), false);
    fake.news.clear();
    let open = first(cx, json!({ "first_run_step": "menu" }), fake);
    assert!(open.shows("radial-added", cx) && !open.shows("add-radial", cx));
    assert_eq!(open.label_of("next", cx).as_deref(), Some("Continue"));
    open.click("next", cx);
    assert_eq!(open.step(cx), "Pick the menu's shortcut");
}

#[gpui_kit::test]
fn a_new_license_is_read_again_by_someone_who_was_here(cx: &mut TestAppContext) {
    let open = first(cx, json!({ "first_run_done": true, "first_run_step": "phone" }), Fake::default());
    assert_eq!(open.step(cx), "License and privacy");
    assert!(!open.shows("steps", cx), "no other steps");
    open.click("agree", cx);
    open.click("accept", cx);
    let done = open.done();
    assert_eq!((done.len(), &done[1]), (2, &Request::StartAfterTerms {}), "nothing else is kept");
    assert!(open.has_pages(cx));
}

#[gpui_kit::test]
fn someone_who_was_here_and_has_the_license_sees_the_pages(cx: &mut TestAppContext) {
    let open = first(cx, json!({ "onboarding_done": true }), Fake { terms: terms(true), ..Default::default() });
    assert!(open.has_pages(cx) && !open.shows("first-run", cx));
}
