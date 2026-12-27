//! What is chosen to go in an empty place.

use super::*;

/// A key, a folder and a dial, and one that lost its action.
fn some() -> Vec<Value> {
    let plus = vec![(0, key("Mute", "mic")), (1, folder("more", vec![(1, key("Mail", "mail"))])), (8, dial("sound", "single", &["Volume"])), (9, dial("none", "single", &[]))];
    vec![profile("plus", "Plus", "test:plus", &[], plus), profile("ring", "Ring", "radial", &[], Vec::new()), profile("grid", "Grid", "grid", &[], Vec::new())]
}

fn opened(cx: &mut TestAppContext) -> Opened {
    let open = window(cx, json!({}), some());
    open.click("plus", cx);
    open
}

impl Opened {
    /// The rows of the list that are in view: their ids and names. None when it isn't there.
    fn rows(&self, cx: &mut TestAppContext) -> Vec<(gpui_kit::SharedString, String)> {
        self.doing(cx, |window, _| {
            let ids = (0..6).flat_map(|section| (0..40).map(move |row| gpui_kit::SharedString::from(format!("list-item-IndexPath(section: {section}, row: {row}, column: 0)"))));
            ids.filter_map(|id| Some((id.clone(), window.try_find(id)?.label()?.to_string()))).collect()
        })
    }

    fn offers(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.rows(cx).into_iter().map(|(_, name)| name).collect()
    }

    fn row(&self, name: &str, cx: &mut TestAppContext) -> gpui_kit::SharedString {
        let rows = self.rows(cx);
        rows.iter().find(|(_, is)| is == name).unwrap_or_else(|| panic!("no {name} in {rows:?}")).0.clone()
    }

    fn choose_row(&self, name: &str, cx: &mut TestAppContext) {
        let row = self.row(name, cx);
        self.click(row, cx);
    }
}

#[gpui_kit::test]
fn an_empty_place_gets_what_is_clicked(cx: &mut TestAppContext) {
    let open = opened(cx);
    assert_eq!(open.offers(cx), [""; 0], "a key is selected, and that has settings");
    open.click(("cell", 5usize), cx);
    assert_eq!(open.offers(cx)[..5], ["Multi action", "Folder", "Link", "Launch App", if cfg!(windows) { "Windows Settings" } else { "System Settings" }]);
    open.choose_row("Launch App", cx);
    assert_eq!(open.saved("plus", None), named(&[(0, "Mute"), (1, "more"), (5, "Launch App"), (8, ""), (9, "")]));
    let item = open.fake.borrow().profile("plus")["slices"][5].clone();
    assert_eq!((&item["icon"], &item["kind"]["plugin"], &item["kind"]["action_type"]), (&json!("rocket"), &json!("nervedeck-actions"), &json!("launch")));
    assert_eq!((open.canvas(cx).1, open.offers(cx).len()), (Some(5), 0));
    assert_eq!(open.heading(cx), "Launch App", "its settings are next");
    open.press(&ctrl("z"), cx);
    assert_eq!(open.saved("plus", None), named(&[(0, "Mute"), (1, "more"), (8, ""), (9, "")]));

    // What holds others.
    open.click(("cell", 6usize), cx);
    open.choose_row("Folder", cx);
    open.press("enter", cx);
    assert_eq!(open.offers(cx)[..3], ["Multi action", "Link", "Launch App"], "no folder in a folder");
    open.choose_row("Multi action", cx);
    assert_eq!(open.saved("plus", Some(6)), named(&[(1, "Multi action")]));
    let step = &open.fake.borrow().profile("plus")["slices"][6]["kind"]["slices"][1]["kind"]["actions"][0].clone();
    assert!(step["action_type"] == "keybind" && step["cid"] != "", "{step}");
}

#[gpui_kit::test]
fn a_dial_gets_dials(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click(("cell", 10usize), cx);
    assert_eq!(open.offers(cx), ["Stack", "Wheel", "Trigger", "Volume"]);
    open.choose_row("Volume", cx);
    assert_eq!(open.heading(cx), "Volume");
    let is = |cell: usize| open.fake.borrow().profile("plus")["slices"][cell]["kind"].clone();
    assert_eq!((&is(10)["layout"], &is(10)["slices"][0]["kind"]["action_type"], &is(10)["slices"][0]["kind"]["max"]), (&json!("single"), &json!("volume-dial"), &json!(100)));
    // One that lost its only action can have another.
    open.click(("cell", 9usize), cx);
    open.choose_row("Wheel", cx);
    assert_eq!(is(9)["layout"], "wheel");
    open.press("enter", cx);
    assert_eq!(open.offers(cx)[0], "Launch App", "keys go on a wheel, and nothing that holds others");
    open.choose_row("Launch App", cx);
    assert_eq!(open.saved("plus", Some(9)), named(&[(0, "Launch App")]));
}

#[gpui_kit::test]
fn it_goes_without_the_mouse(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click(("cell", 4usize), cx);
    open.press("enter", cx);
    open.type_in("command ner", cx);
    assert_eq!(open.offers(cx), ["Run Command"], "every word counts, that of the group too");
    open.press("enter", cx);
    assert_eq!(open.saved("plus", None)[2], (4, "Run Command".into()));
    // The canvas has the keyboard again.
    open.press("right enter", cx);
    assert_eq!((open.canvas(cx).1, open.offers(cx)[0].as_str()), (Some(5), "Multi action"), "what was searched before is gone");
    open.press("enter", cx);
    open.type_in("nothing like it", cx);
    assert_eq!(open.offers(cx).len(), 0);
    open.press("enter", cx);
    open.press("escape", cx);
    open.press("left", cx);
    assert_eq!((open.canvas(cx).1, open.saved("plus", None).len()), (Some(4), 5));
}

#[gpui_kit::test]
fn a_ring_has_a_page_for_keys_and_one_for_dials(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click("ring", cx);
    assert!(open.offers(cx).contains(&"Launch App".to_owned()));
    let turn = |to: usize, cx: &mut TestAppContext| open.doing(cx, |window, cx| window.within("kinds").click(to, cx));
    turn(1, cx);
    assert_eq!(open.offers(cx), ["Volume"], "the mouse wheel turns it, so it needs no dial around it");
    // It stays there, but a place without dials has keys.
    open.click("grid", cx);
    assert!(open.offers(cx).contains(&"Launch App".to_owned()));
    open.click("ring", cx);
    open.choose_row("Volume", cx);
    assert_eq!(open.fake.borrow().profile("ring")["slices"][0]["kind"]["type"], "dial");
}

#[gpui_kit::test]
fn one_is_dragged_to_where_it_should_be(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click(("cell", 7usize), cx);
    let drag = |name: &str, to: usize, cx: &mut TestAppContext| {
        open.press("enter", cx);
        open.type_in(name, cx);
        let row = open.row(name, cx);
        open.drag(row, ("cell", to), cx);
        let at = open.canvas(cx).1;
        open.click(("cell", 7usize), cx);
        at
    };
    assert_eq!(drag("Launch App", 5, cx), Some(5), "it is selected there");
    assert_eq!(open.offers(cx)[0], "Multi action", "what was searched for it is gone");
    assert_eq!(open.saved("plus", None)[2], (5, "Launch App".into()));
    drag("Run Command", 0, cx);
    assert_eq!(open.saved("plus", None)[0], (0, "Run Command".into()), "in place of the action that was there");
    // Not what holds others, and no key on a dial.
    let before = open.saved("plus", None);
    assert_eq!((drag("Folder", 0, cx), drag("Run Command", 8, cx)), (Some(7), Some(7)));
    assert_eq!(open.saved("plus", None), before);
    // Let go on its row, it goes nowhere.
    open.press("enter", cx);
    let row = open.row("Link", cx);
    open.doing(cx, |window, cx| {
        let at = window.find(row).bounds().center();
        window.drag(at, at + gpui_kit::point(gpui_kit::px(40.), gpui_kit::px(0.)), cx);
    });
    assert_eq!(open.saved("plus", None), before);
}

#[gpui_kit::test]
fn what_is_not_set_up_yet_cannot_be_chosen(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.fake.borrow_mut().needs_setup = true;
    open.hear(Event::PluginCatalogChanged, cx);
    open.click(("cell", 5usize), cx);
    open.press("enter", cx);
    open.type_in("light", cx);
    assert_eq!(open.offers(cx), ["Light"]);
    open.press("enter", cx);
    open.choose_row("Light", cx);
    assert_eq!(open.saved("plus", None).len(), 4);
}
