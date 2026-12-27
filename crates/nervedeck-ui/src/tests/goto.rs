//! Go to (Ctrl+K): where the window goes from it.

use std::time::Duration;

use super::*;

fn opened(cx: &mut TestAppContext) -> Opened {
    let obs = json!({ "manifest": { "id": "obs", "name": "OBS Studio" }, "actions": { "actions": [] } });
    with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), plugins: vec![obs], ..Default::default() })
}

impl Opened {
    /// The dialog fades in and out.
    fn settle(&self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(400));
            self.doing(cx, |window, _| window.refresh());
        }
    }

    fn go_to(&self, cx: &mut TestAppContext) {
        self.press(&ctrl("k"), cx);
        self.settle(cx);
    }

    fn is_going(&self, cx: &mut TestAppContext) -> bool {
        self.settle(cx);
        self.shows("go-to-search", cx)
    }

    /// The lines of the list, the one Enter goes to marked.
    fn places(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.doing(cx, |window, _| {
            let rows = (0..40usize).filter_map(|n| window.try_find(("go-to", n)));
            rows.map(|row| format!("{}{}", if row.selected() == Some(true) { "> " } else { "" }, row.label().unwrap())).collect()
        })
    }

    fn is_chosen(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        self.doing(cx, |window, _| window.try_find(id).and_then(|row| row.selected()) == Some(true))
    }
}

#[gpui_kit::test]
fn a_few_letters_and_enter_go_to_a_profile(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.go(2, cx);
    open.go_to(cx);
    assert!(open.is_going(cx));
    let places = open.places(cx);
    assert_eq!(places.first().map(String::as_str), Some("> Everyday"), "profiles first: {places:?}");
    assert!(places.contains(&"OBS Studio".to_owned()), "the plugins came: {places:?}");
    assert!(places.contains(&"Lights".to_owned()), "{places:?}");

    open.type_in("cod", cx);
    assert_eq!(open.places(cx), ["> Coding"]);
    open.press("enter", cx);
    assert!(!open.is_going(cx));
    assert!(open.list(cx).contains(&"> Coding".to_owned()), "on the page of profiles, with it open");
}

#[gpui_kit::test]
fn the_arrows_choose_what_enter_goes_to(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.go_to(cx);
    open.type_in("settings", cx);
    // The page of the settings, then each section.
    assert_eq!(open.places(cx)[..3], ["> Settings", "General", "Permissions"]);
    open.press("down down down down", cx);
    assert_eq!(open.places(cx)[4], "> Updates");
    open.press("up", cx);
    assert_eq!(open.places(cx)[3], "> Automation");
    open.press("down enter", cx);
    assert!(!open.is_going(cx));
    assert!(open.is_chosen("section-updates", cx), "the settings, at their updates");
}

#[gpui_kit::test]
fn a_plugin_and_a_page_are_gone_to(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.go_to(cx);
    open.type_in("obs", cx);
    open.press("enter", cx);
    assert!(!open.is_going(cx));
    assert!(open.is_chosen("plugin-obs", cx));

    open.go_to(cx);
    open.type_in("devices", cx);
    open.click(("go-to", 0usize), cx);
    assert!(!open.is_going(cx));
    open.later(2, cx);
    assert!(open.shows("pair", cx) && !open.shows("plugin-obs", cx), "the page of devices");
}

#[gpui_kit::test]
fn go_to_is_closed_as_it_was_opened(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.go_to(cx);
    open.type_in("nothing like it", cx);
    assert!(open.places(cx).is_empty());
    assert!(open.shows("go-to-nothing", cx));
    open.press("enter", cx);
    assert!(open.is_going(cx), "there is nowhere to go");

    open.go_to(cx);
    assert!(!open.is_going(cx), "the same keys close it");
    open.go_to(cx);
    open.press("escape", cx);
    assert!(!open.is_going(cx));
    open.go_to(cx);
    assert!(open.is_going(cx), "it knows it was closed");

    // Another dialog comes first.
    open.press("escape", cx);
    open.settle(cx);
    open.click(("cell", 0usize), cx);
    open.click("icon", cx);
    open.settle(cx);
    open.press(&ctrl("k"), cx);
    open.settle(cx);
    assert!(open.shows("no-icon", cx) && !open.shows("go-to-search", cx));
}
