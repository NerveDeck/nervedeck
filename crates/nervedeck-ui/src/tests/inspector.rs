//! What is changed in the inspector, as the engine gets it.

use std::time::Duration;

use super::*;

fn action(id: &str, icon: &str, action: &str, inputs: Value) -> Value {
    json!({ "id": id, "label": id, "icon": icon, "kind": { "type": "key", "action_type": action, "inputs": inputs } })
}

/// One of everything there is to select.
pub(super) fn everything() -> Vec<Value> {
    let turn = json!({ "id": "turn", "label": "Volume", "icon": "volume-2", "kind": { "type": "dial", "action_type": "volume-dial", "inputs": { "step": "2" } } });
    let sound = json!({ "id": "sound", "label": "", "kind": { "type": "dial_slot", "layout": "single", "slices": [turn] } });
    let step = |cid: &str, action: &str| json!({ "cid": cid, "action_type": action, "inputs": {} });
    let morning = json!({ "id": "morning", "label": "Morning", "icon": "sun", "kind": { "type": "multi", "actions": [step("one", "lock"), step("two", "delay")] } });
    let mut mic = action("mic", "mic", "light", json!({}));
    mic["kind"]["states"] = json!([{ "label": "On", "icon": "mic" }, { "label": "Off", "icon": "mic-off" }]);
    let filled = vec![
        (0, action("app", "rocket", "launch", json!({}))),
        (1, action("page", "globe", "open-url", json!({}))),
        (2, action("keys", "keyboard", "keybind", json!({ "preset": "__custom__", "keys": "ctrl k" }))),
        (3, action("say", "square-terminal", "run", json!({ "command": "echo" }))),
        (4, morning),
        (5, mic),
        (6, json!({ "id": "to", "label": "To", "icon": "link", "kind": { "type": "link", "profile_id": "" } })),
        (7, folder("more", vec![(1, key("Mail", "mail"))])),
        (8, sound),
        (9, dial("rooms", "stack", &["Hall", "Attic"])),
    ];
    vec![profile("all", "Everything", "test:plus", &[], filled), profile("other", "Other", "test:plus", &[], Vec::new())]
}

impl Opened {
    fn at(&self, cell: usize) -> Value {
        self.fake.borrow().profile("all")["slices"][cell].clone()
    }

    pub(super) fn saves(&self) -> usize {
        self.fake.borrow().asked.iter().filter(|request| matches!(request, Request::SaveDeckProfile { .. })).count()
    }

    pub(super) fn pause(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_millis(400));
        self.doing(cx, |_, _| ());
    }

    pub(super) fn heading(&self, cx: &mut TestAppContext) -> String {
        self.doing(cx, |window, _| window.find("settings-of").label().unwrap().to_owned())
    }

    pub(super) fn text(&self, id: &'static str, cx: &mut TestAppContext) -> Option<String> {
        self.doing(cx, |window, _| window.try_find(id).map(|field| field.value().unwrap_or_default().to_owned()))
    }

    /// Put `text` in place of what is in a field.
    fn fill(&self, id: &'static str, text: &str, cx: &mut TestAppContext) {
        self.click(id, cx);
        self.press(&ctrl("a"), cx);
        self.type_in(text, cx);
    }

    /// Open a list and choose what is found first.
    pub(super) fn choose(&self, id: &'static str, search: &str, cx: &mut TestAppContext) {
        self.click(id, cx);
        self.pause(cx);
        self.type_in(search, cx);
        self.pause(cx);
        self.press("down enter", cx);
        self.pause(cx);
    }
}

#[gpui_kit::test]
fn looking_changes_nothing(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    let before = open.fake.borrow().doc.clone();
    let names = ["Launch app", "Open URL", "Keyboard shortcut", "Run command", "Multi action", "Light", "Link", "Folder", "Volume", "Dial"];
    for (cell, name) in names.into_iter().enumerate() {
        open.click(("cell", cell), cx);
        assert_eq!(open.heading(cx).to_lowercase(), name.to_lowercase(), "{cell}");
        open.pause(cx);
    }
    open.click(("cell", 4usize), cx);
    open.click(("step", 1usize), cx);
    open.click(("cell", 5usize), cx);
    open.click(("state", 1usize), cx);
    assert_eq!(open.text("title", cx).as_deref(), Some("Off"));
    open.hear(Event::PluginCatalogChanged, cx);
    open.pause(cx);
    assert_eq!((open.saves(), open.fake.borrow().doc == before), (0, true));
}

#[gpui_kit::test]
fn a_title_is_saved_when_typing_pauses_and_undone_at_once(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 3usize), cx);
    open.click("title", cx);
    open.press("end", cx);
    for letter in ["s", "o", "m", "e"] {
        open.type_in(letter, cx);
    }
    assert_eq!((open.saves(), open.at(3)["label"].as_str()), (0, Some("say")));
    // What the engine says meanwhile is of before.
    open.hear(Event::ProfilesChanged, cx);
    assert_eq!(open.text("title", cx).as_deref(), Some("saysome"));
    open.pause(cx);
    assert_eq!((open.saves(), open.at(3)["label"].as_str()), (1, Some("saysome")));
    assert_eq!(open.text("title", cx).as_deref(), Some("saysome"), "and the cursor stays");
    open.type_in("!", cx);
    // Off to another one at once.
    open.click(("cell", 2usize), cx);
    open.pause(cx);
    assert_eq!((open.at(3)["label"].as_str(), open.at(2)["label"].as_str()), (Some("saysome!"), Some("keys")));
    open.press(&ctrl("z"), cx);
    assert_eq!((open.at(3)["label"].as_str(), open.canvas(cx).1), (Some("say"), Some(3)), "all of what was typed there");
    assert_eq!(open.text("title", cx).as_deref(), Some("say"));
    open.press(&ctrl("z"), cx);
    assert_eq!(open.at(3)["label"], "say", "there is nothing before it");
}

#[gpui_kit::test]
fn what_was_typed_is_saved_before_the_window_closes(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 3usize), cx);
    open.fill("title", "Last", cx);
    assert_eq!(open.saves(), 0);
    assert!(gpui_kit::VisualTestContext::from_window(open.window, cx).simulate_close());
    assert_eq!(open.at(3)["label"], "Last");
    #[cfg(target_os = "linux")]
    {
        open.type_in("!", cx);
        let ours = gpui_kit::Decorations::Client { tiling: gpui_kit::Tiling::default() };
        gpui_kit::VisualTestContext::from_window(open.window, cx).simulate_window_decorations_change(open.window, ours);
        cx.update_window(open.window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
        cx.update_window(open.window, |_, window, cx| window.click("close", cx)).unwrap();
        assert_eq!(open.at(3)["label"], "Last!", "by the button in the title bar");
    }
}

#[gpui_kit::test]
fn a_shortcut_is_recorded_whatever_its_keys_do(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 2usize), cx);
    let keys = |open: &Opened| open.at(2)["kind"]["inputs"]["keys"].as_str().unwrap().to_owned();
    // Undo, another page, Escape, and the key that clicks the button.
    let (undo, page) = (if cfg!(target_os = "macos") { ("cmd-z", "cmd z") } else { ("ctrl-z", "ctrl z") }, if cfg!(target_os = "macos") { ("cmd-2", "cmd 2") } else { ("ctrl-2", "ctrl 2") });
    for (pressed, saved) in [undo, page, ("escape", "esc"), ("enter", "enter"), ("ctrl-alt-shift-f5", "ctrl alt shift f5"), ("delete", "del")] {
        open.click("inputs.keys", cx);
        open.press(pressed, cx);
        assert_eq!((keys(&open), open.canvas(cx).1), (saved.to_owned(), Some(2)));
    }
    // Then they do what they do again.
    open.press(undo.0, cx);
    assert_eq!(keys(&open), "ctrl alt shift f5");

    let before = open.saves();
    open.click("inputs.keys", cx);
    open.press("back", cx);
    let says = |cx: &mut TestAppContext| open.doing(cx, |window, _| window.find("inputs.keys").label().unwrap().to_owned());
    assert!(says(cx).ends_with("can't press that one"), "{}", says(cx));
    open.click("title", cx);
    assert!(says(cx).contains(if cfg!(target_os = "macos") { "⌃ ⌥ ⇧ F5" } else { "Ctrl Alt Shift F5" }), "a click elsewhere ends it: {}", says(cx));
    open.type_in("x", cx);
    open.pause(cx);
    assert_eq!((keys(&open), open.saves()), ("ctrl alt shift f5".to_owned(), before + 1));
}

#[gpui_kit::test]
fn a_choice_shows_the_fields_that_go_with_it(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 1usize), cx);
    assert_eq!(open.text("inputs.url", cx), None);
    open.choose("inputs.preset", "custom", cx);
    assert_eq!(open.at(1)["kind"]["inputs"], json!({ "preset": "__custom__" }));
    assert!(open.text("inputs.url", cx).is_some());
    open.fill("inputs.url", "example.com", cx);
    open.press("enter", cx);
    open.pause(cx);
    assert_eq!((open.at(1)["kind"]["inputs"]["url"].as_str(), open.at(1)["icon"].as_str()), (Some("example.com"), Some("globe")), "no address to look for an icon at");
    open.fill("inputs.url", "https://example.com", cx);
    open.press("enter", cx);
    open.pause(cx);
    assert_eq!(open.at(1)["icon"], "site.png");
    open.press("escape", cx);
    open.press(&ctrl("z"), cx);
    let now = open.at(1);
    assert_eq!((now["kind"]["inputs"]["url"].as_str(), now["icon"].as_str()), (Some("example.com"), Some("globe")), "the icon came with the address");
}

#[gpui_kit::test]
fn an_app_brings_its_icon_and_its_folder(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 0usize), cx);
    open.click("inputs.path", cx);
    open.type_in("stu", cx);
    open.pause(cx);
    open.press("down enter", cx);
    open.pause(cx);
    let inputs = json!({ "path": { "label": "Studio", "value": app_file("studio"), "working_dir": "/opt/studio" }, "auto_icon": "studio.png", "cwd": "/opt/studio" });
    assert_eq!((open.at(0)["icon"].as_str(), &open.at(0)["kind"]["inputs"]), (Some("studio.png"), &inputs));
    assert_eq!(open.text("inputs.path", cx).as_deref(), Some("Studio"));
    // It is still that app when its name is typed again.
    open.type_in("s", cx);
    open.pause(cx);
    assert_eq!(open.at(0)["kind"]["inputs"]["path"], json!({ "label": "Studios", "value": "Studios" }));
    open.press("backspace", cx);
    open.click(("cell", 3usize), cx);
    open.pause(cx);
    assert_eq!(open.at(0)["kind"]["inputs"], inputs);
    open.click(("cell", 0usize), cx);
    // Another one, typed; the icon that came with the first goes with it, and so does the folder.
    open.fill("inputs.path", &app_file("gimp"), cx);
    open.click(("cell", 3usize), cx);
    open.pause(cx);
    let inputs = json!({ "path": { "label": app_file("gimp"), "value": app_file("gimp") }, "auto_icon": "gimp.png", "cwd": null });
    assert_eq!((open.at(0)["icon"].as_str(), &open.at(0)["kind"]["inputs"]), (Some("gimp.png"), &inputs));
}

#[gpui_kit::test]
fn an_icon_that_comes_late_is_for_what_was_asked(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    let answer = |cx: &mut TestAppContext| {
        open.fake.borrow_mut().hold = false;
        let held = std::mem::take(&mut open.fake.borrow_mut().held);
        held.into_iter().for_each(|(then, outcome)| then(outcome));
        open.doing(cx, |_, _| ());
    };
    // Known already, so only the icon is late.
    open.click(("cell", 0usize), cx);
    open.click("inputs.path", cx);
    open.type_in("x", cx);
    open.pause(cx);
    let ask = |cx: &mut TestAppContext| {
        open.click(("cell", 0usize), cx);
        open.fill("inputs.path", &app_file("gimp"), cx);
        open.pause(cx);
        open.fake.borrow_mut().hold = true;
        open.press("enter escape", cx);
    };
    ask(cx);
    open.drag(("cell", 0usize), ("cell", 3usize), cx);
    answer(cx);
    assert_eq!((open.at(3)["icon"].as_str(), open.at(0)["icon"].as_str()), (Some("gimp.png"), Some("square-terminal")), "it went with the key");
    open.drag(("cell", 3usize), ("cell", 0usize), cx);
    open.fill("inputs.path", "x", cx);
    open.press("enter escape", cx);
    ask(cx);
    open.press("delete", cx);
    answer(cx);
    assert_eq!(open.at(0)["kind"]["type"], "empty");
}

#[gpui_kit::test]
fn a_dial_holds_more_or_less(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 8usize), cx);
    open.fill("max", "30", cx);
    open.type_in("x", cx);
    open.pause(cx);
    let turn = |open: &Opened| open.at(8)["kind"]["slices"].as_array().unwrap().iter().find(|cell| cell["id"] == "turn").cloned();
    assert_eq!(turn(&open).unwrap()["kind"]["max"], 30, "30x is no number");
    open.click("title", cx);
    assert_eq!(open.text("max", cx).as_deref(), Some("30"));
    let layout = |open: &Opened| open.at(8)["kind"]["layout"].as_str().unwrap().to_owned();
    open.doing(cx, |window, cx| window.within("layout").click(1usize, cx));
    assert_eq!((layout(&open), open.heading(cx)), ("stack".to_owned(), "Dial".to_owned()));
    assert!(turn(&open).is_some(), "it kept its action");
    open.click("open", cx);
    assert_eq!(open.canvas(cx).0, named(&[(0, "Volume, Dial")]));
}

#[gpui_kit::test]
fn the_steps_of_a_multi_action_are_edited(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    let steps = |open: &Opened| open.at(4)["kind"]["actions"].as_array().unwrap().iter().map(|step| step["action_type"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    open.click(("cell", 4usize), cx);
    open.click(("step", 1usize), cx);
    open.fill("step.inputs.ms", "50", cx);
    open.pause(cx);
    assert_eq!(open.at(4)["kind"]["actions"][1], json!({ "cid": "two", "action_type": "delay", "inputs": { "ms": "50" } }));
    open.click(("step-up", 1usize), cx);
    assert_eq!((steps(&open), open.text("step.inputs.ms", cx).as_deref()), (vec!["delay".to_owned(), "lock".into()], Some("50")), "still the one that is edited");
    open.click("add-step", cx);
    assert_eq!(steps(&open), ["delay", "lock", "keybind"]);
    open.choose("step.action", "run command", cx);
    assert_eq!(steps(&open), ["delay", "lock", "run"]);
    let cids: std::collections::HashSet<_> = open.at(4)["kind"]["actions"].as_array().unwrap().iter().map(|step| step["cid"].as_str().unwrap().to_owned()).collect();
    assert_eq!(cids.len(), 3);
    open.drag(("step", 2usize), ("step", 0usize), cx);
    assert_eq!(steps(&open), ["run", "delay", "lock"]);
    for _ in 0..3 {
        open.click(("step-remove", 0usize), cx);
    }
    assert_eq!(steps(&open), Vec::<String>::new());
    open.click("title", cx);
    open.press("escape", cx);
    open.press(&ctrl("z"), cx);
    assert_eq!(steps(&open), ["lock"]);
}

#[gpui_kit::test]
fn a_token_goes_where_the_cursor_is(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 3usize), cx);
    open.fill("inputs.command", "echo ''", cx);
    open.press("left", cx);
    open.click("inputs.command.insert", cx);
    open.pause(cx);
    open.press("down enter", cx);
    open.type_in("!", cx);
    open.pause(cx);
    assert_eq!(open.at(3)["kind"]["inputs"]["command"], "echo '{selection}!'");
}

#[gpui_kit::test]
fn the_rest_of_an_item_is_set_and_it_is_removed(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), everything());
    open.click(("cell", 6usize), cx);
    open.choose("profile_id", "other", cx);
    assert_eq!(open.at(6)["kind"]["profile_id"], "other");
    open.click("show_title", cx);
    assert_eq!(open.at(6)["show_title"], false);
    open.click("show_title", cx);
    assert_eq!(open.at(6)["show_title"], Value::Null);
    open.click(("cell", 5usize), cx);
    open.click(("state", 1usize), cx);
    open.fill("title", "Quiet", cx);
    open.pause(cx);
    assert_eq!((open.at(5)["label"].as_str(), open.at(5)["kind"]["states"][1]["label"].as_str()), (Some("mic"), Some("Quiet")));
    open.click("remove", cx);
    assert_eq!(open.at(5)["kind"]["type"], "empty");
    open.press(&ctrl("z"), cx);
    assert_eq!(open.at(5)["kind"]["states"][1]["label"], "Quiet", "the canvas has the keyboard");
    open.click(("cell", 7usize), cx);
    open.click("open", cx);
    assert_eq!(open.canvas(cx).0, named(&[(0, "Back"), (1, "Mail, Key")]));
}
