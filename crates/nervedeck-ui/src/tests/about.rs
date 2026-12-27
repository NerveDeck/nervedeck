//! The settings of a profile itself, as the engine gets them.

use super::*;

impl Opened {
    fn has(&self, id: &str, field: &str) -> Value {
        self.fake.borrow().profile(id)[field].clone()
    }

    fn is_there(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        self.doing(cx, |window, _| window.try_find(id).is_some())
    }

    fn is_about(&self, cx: &mut TestAppContext) -> bool {
        self.heading(cx) == "Profile settings"
    }

    /// The tags as they are on the page.
    fn tags(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.doing(cx, |window, _| {
            let chip = |n: usize| window.try_find(gpui_kit::SharedString::from(format!("tags.{n}")))?.label().map(|label| label.trim_start_matches("Remove tag ").to_owned());
            (0..).map_while(chip).collect()
        })
    }

    /// Choose another layout by its name.
    fn lay_out(&self, name: &str, cx: &mut TestAppContext) {
        self.click("type", cx);
        self.pause(cx);
        self.type_in(name, cx);
        self.pause(cx);
        self.press("down enter", cx);
        self.pause(cx);
    }
}

#[gpui_kit::test]
fn the_settings_of_a_profile_are_opened_and_left(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let before = open.fake.borrow().doc.clone();
    open.click(("cell", 1usize), cx);
    open.click("about", cx);
    assert!(open.is_about(cx));
    assert_eq!(open.canvas(cx).1, None, "no tile is selected");
    // What is about a tile has none.
    for keys in ["delete", "enter"] {
        open.press(keys, cx);
    }
    open.press(&ctrl("x v d"), cx);
    assert!(open.is_about(cx));
    open.press("left", cx);
    assert_eq!((open.is_about(cx), open.canvas(cx).1), (false, Some(1)), "back where it was");
    open.click("about", cx);
    open.press("escape", cx);
    assert_eq!((open.is_about(cx), open.canvas(cx).1), (false, Some(1)));
    open.click("about", cx);
    open.click(("cell", 9usize), cx);
    assert_eq!((open.is_about(cx), open.canvas(cx).1), (false, Some(9)));

    // Of the profile under the mouse, and of every other one until a tile is selected.
    open.doing(cx, |window, cx| window.right_click("code", cx));
    open.press("down enter", cx);
    assert!(open.is_about(cx));
    assert_eq!(open.text("name", cx).as_deref(), Some("Coding"));
    for (id, name) in [("gone", "Hardware"), ("plus", "Studio")] {
        open.click(id, cx);
        assert_eq!((open.is_about(cx), open.text("name", cx).as_deref()), (true, Some(name)));
    }
    open.pause(cx);
    assert_eq!((open.saves(), open.fake.borrow().doc == before), (0, true), "looking changes nothing");
}

#[gpui_kit::test]
fn the_name_is_typed_in_the_settings_too(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("day", cx);
    open.click("about", cx);
    open.click("name", cx);
    open.press("end", cx);
    for letter in ["!", "?"] {
        open.type_in(letter, cx);
    }
    assert_eq!((open.saves(), open.list(cx)[0].as_str()), (0, "> Everyday!?"), "the list has it already");
    open.pause(cx);
    assert_eq!((open.saves(), open.has("day", "name")), (1, json!("Everyday!?")));
    open.type_in(".", cx);
    // Off to another profile at once.
    open.click("code", cx);
    assert_eq!((open.has("day", "name"), open.has("code", "name")), (json!("Everyday!?."), json!("Coding")));
    open.click("day", cx);
    open.click(("cell", 0usize), cx);
    open.press("delete", cx);
    open.click("about", cx);
    open.press(&ctrl("z"), cx);
    assert_eq!((open.is_about(cx), open.canvas(cx).1), (false, Some(0)), "that was about the tile");
    open.click("about", cx);
    open.press(&ctrl("z"), cx);
    assert_eq!((open.has("day", "name"), open.is_about(cx)), (json!("Everyday"), true), "all of what was typed, and what is shown stays");
    assert_eq!(open.text("name", cx).as_deref(), Some("Everyday"));
    open.click("show_labels", cx);
    assert_eq!(open.has("day", "show_labels"), false);
    open.press(&ctrl("z"), cx);
    assert_eq!(open.has("day", "show_labels"), true);
}

#[gpui_kit::test]
fn a_profile_gets_another_layout_and_keeps_what_is_in_it(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let before = open.saved("plus", None);
    let crumbs = |cx: &mut TestAppContext| open.doing(cx, |window, _| (0..3usize).filter(|n| window.try_find(("crumb", *n)).is_some()).count());
    // From inside a folder, and from inside a dial.
    for (cell, inside) in [(2usize, "Lights"), (10, "Rooms")] {
        open.click("plus", cx);
        open.double_click(("cell", cell), cx);
        assert_eq!(crumbs(cx), 2, "{inside}");
        open.click("about", cx);
        open.lay_out("Grid", cx);
        assert_eq!((open.has("plus", "type"), open.is_about(cx), crumbs(cx)), (json!("grid"), true, 1), "{inside}");
        assert_eq!(open.list(cx)[..3], ["Everyday", "Coding", "> Studio"], "it is with the others of that layout");
        assert_eq!((open.saved("plus", None), open.saved("plus", Some(2))), (before.clone(), named(&[(9, "")])));
        open.press("escape", cx);
        open.press(&ctrl("z"), cx);
        assert_eq!(open.has("plus", "type"), "test:plus");
        assert_eq!(open.list(cx)[2..4], ["Quick actions", "> Studio"]);
        assert_eq!(open.canvas(cx).0.len(), 4, "all of it is there again");
    }
    // One whose plugin is gone is drawn on the grid, and can go on there.
    open.click("gone", cx);
    assert!(open.is_about(cx), "Escape was only out of the field");
    open.lay_out("Radial", cx);
    assert_eq!(open.has("gone", "type"), "radial");
    open.press("escape", cx);
    open.press(&ctrl("z"), cx);
    assert_eq!(open.has("gone", "type"), "com.example.gone:keys");
}

#[gpui_kit::test]
fn tags_are_put_on_and_taken_off(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("day", cx);
    open.click("about", cx);
    assert_eq!(open.tags(cx), Vec::<String>::new());
    open.click("tags", cx);
    for typed in ["  At   home ", "WORK", "at home", " "] {
        open.type_in(typed, cx);
        open.press("enter", cx);
        assert_eq!(open.text("tags", cx).as_deref(), Some(""), "for the next one");
    }
    assert_eq!(open.has("day", "tags"), json!(["At home", "Work"]), "spelled like the other profile's");
    assert_eq!(open.tags(cx), ["At home", "Work"]);
    open.click("tags.0", cx);
    assert_eq!(open.has("day", "tags"), json!(["Work"]));
    // Out of the text, which has its own.
    open.press("escape", cx);
    open.press(&ctrl("z"), cx);
    assert_eq!(open.tags(cx), ["At home", "Work"]);

    // One that is there already is chosen from under the field.
    open.click("plus", cx);
    open.click("tags", cx);
    open.type_in("ho", cx);
    open.pause(cx);
    open.press("down enter", cx);
    open.pause(cx);
    assert_eq!((open.has("plus", "tags"), open.text("tags", cx).as_deref()), (json!(["At home"]), Some("")));
    open.type_in("next", cx);
    open.hear(Event::ProfilesChanged, cx);
    assert_eq!(open.text("tags", cx).as_deref(), Some("next"), "what is being typed stays");
}

#[gpui_kit::test]
fn assistants_are_a_setting_where_they_can_connect(cx: &mut TestAppContext) {
    let open = window(cx, json!({ "controlApi": { "enabled": false } }), profiles());
    open.click("about", cx);
    assert!(!open.is_there("assistant", cx));
    for settings in [json!({ "developer_mode": true }), json!({ "controlApi": { "enabled": true } })] {
        open.hear(Event::SettingsChanged(settings), cx);
        assert!(open.is_there("assistant", cx));
        open.hear(Event::SettingsChanged(json!({})), cx);
        assert!(!open.is_there("assistant", cx));
    }
    open.hear(Event::SettingsChanged(json!({ "developer_mode": true })), cx);
    open.click("assistant", cx);
    assert_eq!(open.has("day", "assistant"), true);
    open.hear(Event::SettingsChanged(json!({})), cx);
    open.click("assistant", cx);
    assert_eq!((open.has("day", "assistant"), open.is_there("assistant", cx)), (json!(false), false), "it can be switched off, and is gone then");
}

#[gpui_kit::test]
fn the_profile_is_deleted_from_its_settings(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles().split_off(3));
    open.click("about", cx);
    open.click("delete-profile", cx);
    open.click("ok", cx);
    assert_eq!(open.names(), ["Studio"]);
    open.pause(cx);
    open.click("delete-profile", cx);
    assert!(!open.is_there("ok", cx), "not the last one");
}

#[gpui_kit::test]
fn a_rule_is_built_one_condition_after_the_other(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let rule = || open.has("day", "auto_open");
    open.click("day", cx);
    open.click("about", cx);
    open.click("auto_open.add", cx);
    assert_eq!(rule(), json!({ "combine": "all", "conditions": [{ "kind": "app", "value": "" }] }));
    assert!(!open.is_there("auto_open.combine", cx), "there is only one");
    // One of the apps that are open.
    open.click("auto_open.0.value.offers", cx);
    open.press("down enter", cx);
    assert_eq!((open.text("auto_open.0.value", cx).as_deref(), &rule()["conditions"][0]["value"]), (Some("org.studio"), &json!("org.studio")));
    open.click("auto_open.0.value", cx);
    open.press("end", cx);
    open.type_in("2", cx);
    open.pause(cx);
    assert_eq!(rule()["conditions"][0]["value"], "org.studio2", "or whatever is typed");

    open.click("auto_open.add", cx);
    open.choose("auto_open.1.kind", "file type isn", cx);
    assert_eq!(rule()["conditions"][1], json!({ "kind": "signal", "signal": "files.kind", "value": [], "not": true }));
    open.click("auto_open.1.value", cx);
    open.pause(cx);
    open.press("down enter down enter", cx);
    open.pause(cx);
    assert_eq!(rule()["conditions"][1]["value"], json!(["png", "pdf"]));
    open.press("escape", cx);
    open.pause(cx);
    open.click("auto_open.0.remove", cx);
    assert_eq!(rule()["conditions"].as_array().unwrap().len(), 1);
    assert_eq!(open.text("auto_open.0.value", cx).as_deref(), Some(""), "it moved up");

    // The field with the keyboard is gone, and the shortcuts work all the same.
    for _ in 0..4 {
        open.press(&ctrl("z"), cx);
    }
    assert_eq!(rule()["conditions"], json!([{ "kind": "app", "value": "org.studio2" }, { "kind": "title", "value": "" }]), "step by step");
    open.press(&ctrl("z z z z"), cx);
    assert_eq!((rule(), open.is_about(cx)), (Value::Null, true));
}

#[gpui_kit::test]
fn the_page_is_as_long_as_what_is_in_it(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("about", cx);
    for _ in 0..6 {
        open.click("auto_open.add", cx);
    }
    let top = |cx: &mut TestAppContext| open.doing(cx, |window, _| window.find("name").bounds().top());
    let turn = |lines: f32, cx: &mut TestAppContext| {
        let at = open.doing(cx, |window, _| window.find("settings-of").bounds().center().x);
        let event = gpui_kit::ScrollEvent { position: gpui_kit::point(at, gpui_kit::px(300.)), delta: gpui_kit::ScrollDelta::Lines(gpui_kit::point(0., lines)), ..Default::default() };
        gpui_kit::VisualTestContext::from_window(open.window, cx).simulate_event(event);
        top(cx)
    };
    let end = top(cx);
    let up = turn(100., cx);
    assert!(up > end, "the last condition was in view");
    assert!(turn(-1., cx) < up, "the wheel turns the page");
    assert_eq!(turn(-100., cx), end);
}

#[gpui_kit::test]
fn a_rule_about_a_plugin_that_is_gone_is_kept(cx: &mut TestAppContext) {
    let mut all = profiles();
    let rule = json!({ "combine": "any", "conditions": [{ "kind": "signal", "signal": "files.kind", "value": ["png", "old"] }, { "kind": "title", "value": "x" }] });
    all[1]["auto_open"] = rule.clone();
    let open = window(cx, json!({}), all);
    open.fake.borrow_mut().no_files = true;
    open.click("day", cx);
    open.click("about", cx);
    assert!(!open.is_there("auto_open.0.value", cx));
    open.click("auto_open.1.value", cx);
    open.press("end", cx);
    open.type_in("y", cx);
    open.pause(cx);
    assert_eq!(open.has("day", "auto_open")["conditions"][0], rule["conditions"][0]);
    // It is back.
    open.fake.borrow_mut().no_files = false;
    open.hear(Event::SignalsChanged, cx);
    assert!(open.is_there("auto_open.0.value", cx));
    open.click("auto_open.0.value", cx);
    open.pause(cx);
    open.press("down down enter", cx);
    open.pause(cx);
    assert_eq!(open.has("day", "auto_open")["conditions"][0]["value"], json!(["old", "png", "pdf"]), "with what it doesn't offer any more");
}
