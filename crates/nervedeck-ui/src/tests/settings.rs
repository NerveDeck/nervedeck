//! The settings: what the page shows of them, and what is changed.

use super::*;

/// The window on its settings.
fn opened(cx: &mut TestAppContext, settings: Value, more: Fake) -> Opened {
    let open = with(cx, settings, Fake { doc: json!({ "deck_profiles": profiles() }), ..more });
    open.press(&ctrl(","), cx);
    open.fake.borrow_mut().asked.clear();
    open
}

impl Opened {
    fn changes(&self) -> Vec<Request> {
        let all = std::mem::take(&mut self.fake.borrow_mut().asked);
        all.into_iter().filter(|request| matches!(request, Request::ChangeSettings { .. } | Request::SetAutostart { .. })).collect()
    }

    fn is_on(&self, id: &'static str, cx: &mut TestAppContext) -> bool {
        self.doing(cx, |window, _| window.find(id).checked().unwrap())
    }
}

#[gpui_kit::test]
fn a_setting_is_switched(cx: &mut TestAppContext) {
    let open = opened(cx, json!({ "start_minimized": true }), Fake::default());
    assert_eq!(["start_minimized", "private_context", "developer_mode"].map(|key| open.is_on(key, cx)), [true, false, false]);
    open.click("private_context", cx);
    open.click("start_minimized", cx);
    let change = |changes| Request::ChangeSettings { changes };
    assert_eq!(open.changes(), [change(json!({ "private_context": true })), change(json!({ "start_minimized": false }))]);
    assert_eq!(["start_minimized", "private_context", "developer_mode"].map(|key| open.is_on(key, cx)), [false, true, false]);

    // One that can't be saved is as it was.
    open.fake.borrow_mut().refuses = Some("no".into());
    open.click("developer_mode", cx);
    assert_eq!((open.is_on("developer_mode", cx), open.is_on("private_context", cx), open.notices(cx)), (false, true, 1));
}

#[gpui_kit::test]
fn nervedeck_starts_by_itself_or_not(cx: &mut TestAppContext) {
    let open = opened(cx, json!({}), Fake { starts: true, ..Default::default() });
    assert!(open.is_on("autostart", cx));
    open.click("autostart", cx);
    assert_eq!((open.changes(), open.is_on("autostart", cx)), (vec![Request::SetAutostart { enabled: false }], false));
    // It is the system's: what it says counts.
    open.fake.borrow_mut().refuses = Some("no".into());
    open.click("autostart", cx);
    assert_eq!((open.is_on("autostart", cx), open.notices(cx)), (false, 1));
    open.fake.borrow_mut().starts = true;
    open.go(1, cx);
    open.press(&ctrl(","), cx);
    assert!(open.is_on("autostart", cx), "changed elsewhere meanwhile");
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn access_to_keyboards_is_given(cx: &mut TestAppContext) {
    let permits = |input, keyboard| json!({ "accessibility": input, "input_monitoring": keyboard });
    let open = opened(cx, json!({}), Fake { permits: permits(true, false), ..Default::default() });
    let looks = |open: &Opened| std::mem::take(&mut open.fake.borrow_mut().asked).iter().filter(|request| **request == Request::GetInputPermissions {}).count();
    open.later(10, cx);
    assert_eq!(looks(&open), 0, "nobody sees them");
    open.click("section-permissions", cx);
    let says = |open: &Opened, cx: &mut TestAppContext| ["input", "keyboard"].map(|id| open.label_of(id, cx).unwrap());
    assert_eq!(says(&open, cx), ["Keyboards, mice and macro pads: Allowed", "Virtual keyboard: Not allowed"]);

    // The question for the password: closed, and one that can't be shown.
    open.fake.borrow_mut().password = Some(Err("cancelled".into()));
    open.click("allow", cx);
    assert_eq!((open.notices(cx), open.shows("allow", cx)), (0, true));
    open.fake.borrow_mut().password = Some(Err("no agent".into()));
    open.click("allow", cx);
    assert_eq!(open.notices(cx), 1);
    open.fake.borrow_mut().password = Some(Ok(permits(true, true)));
    open.click("allow", cx);
    assert_eq!(says(&open, cx)[1], "Virtual keyboard: Allowed");
    assert!(!open.shows("allow", cx) && !open.shows("copy-command", cx), "nothing is missing");
    looks(&open);
    open.later(10, cx);
    assert_eq!(looks(&open), 0);
}

#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn access_that_is_given_in_a_terminal_shows(cx: &mut TestAppContext) {
    let open = opened(cx, json!({}), Fake { permits: json!({ "accessibility": false, "input_monitoring": false }), ..Default::default() });
    open.click("section-permissions", cx);
    open.click("copy-command", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
    assert!(copied.contains("60-nervedeck-input.rules") && copied.contains("60-nervedeck-uinput.rules"), "{copied}");
    open.fake.borrow_mut().permits = json!({ "accessibility": true, "input_monitoring": true });
    open.later(3, cx);
    assert_eq!(open.label_of("input", cx).as_deref(), Some("Keyboards, mice and macro pads: Allowed"));
    assert!(!open.shows("allow", cx));
}

/// What the engine says of updates.
fn stands(phase: &str, more: Value) -> Value {
    let mut status = json!({ "phase": phase, "current": "0.6.0", "version": "0.7.0", "notes": "- New *things*", "action": "package", "error": null, "supported": true });
    status.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    status
}

#[gpui_kit::test]
fn an_update_is_told_of_once(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), ..Default::default() });
    let hear = |phase, cx: &mut TestAppContext| open.hear(Event::UpdateStatus(stands(phase, json!({}))), cx);
    assert_eq!(open.label_of("settings", cx).as_deref(), Some("Settings"));
    ["checking", "available", "checking"].into_iter().for_each(|phase| hear(phase, cx));
    assert_eq!((open.notices(cx), open.label_of("settings", cx).as_deref()), (1, Some("Settings, NerveDeck 0.7.0 is available")));
    open.later(1, cx);
    open.click("show-update", cx);
    assert_eq!(open.label_of("open-section", cx).as_deref(), Some("Updates"));
    assert_eq!(open.label_of("section-updates", cx).as_deref(), Some("Updates, 0.7.0 is available"));
    // It looks again every few hours, also while the user is elsewhere.
    open.go(1, cx);
    open.later(20, cx);
    ["checking", "available"].into_iter().for_each(|phase| hear(phase, cx));
    assert_eq!(open.notices(cx), 0);
    open.hear(Event::UpdateStatus(stands("available", json!({ "version": "0.8.0" }))), cx);
    assert_eq!(open.notices(cx), 1, "another one");
    open.hear(Event::UpdateStatus(stands("up_to_date", json!({}))), cx);
    assert_eq!(open.label_of("settings", cx).as_deref(), Some("Settings"));
}

#[gpui_kit::test]
fn an_update_from_before_the_window_was_there_shows(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), updates: stands("available", json!({})), ..Default::default() });
    assert_eq!((open.notices(cx), open.label_of("settings", cx).as_deref()), (0, Some("Settings, NerveDeck 0.7.0 is available")));
}

#[gpui_kit::test]
fn an_update_is_installed(cx: &mut TestAppContext) {
    let open = opened(cx, json!({}), Fake { applied: Some(Ok(Value::Null)), ..Default::default() });
    open.click("section-updates", cx);
    let says = |cx: &mut TestAppContext| open.label_of("updates", cx).unwrap();
    let asked = || open.fake.borrow().asked.last().cloned().unwrap();
    assert!(says(cx).starts_with("NerveDeck 0.6.0. NerveDeck looks for"), "{}", says(cx));
    assert!(!open.shows("apply-update", cx));
    open.click("look-for-updates", cx);
    assert_eq!(asked(), Request::CheckForUpdate {});
    open.hear(Event::UpdateStatus(stands("available", json!({}))), cx);
    assert_eq!(open.notices(cx), 0, "the page says so");
    assert!(says(cx).starts_with("NerveDeck 0.7.0 is available. You have 0.6.0. Your desktop asks for your password"), "{}", says(cx));

    // The question for the password: closed, and one that can't be shown. That stays to be read.
    open.fake.borrow_mut().applied = Some(Err("cancelled".into()));
    open.click("apply-update", cx);
    assert_eq!((asked(), open.shows("copy-trouble", cx)), (Request::ApplyUpdate {}, false));
    open.fake.borrow_mut().applied = Some(Err("Install it yourself: sudo pacman -U it".into()));
    open.click("apply-update", cx);
    open.click("copy-trouble", cx);
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("Install it yourself: sudo pacman -U it"));

    open.hear(Event::UpdateStatus(stands("error", json!({ "error": "offline" }))), cx);
    assert_eq!(says(cx), "NerveDeck 0.6.0. NerveDeck couldn't look for a newer version: offline");
    open.hear(Event::UpdateStatus(stands("idle", json!({ "supported": false }))), cx);
    assert!(says(cx).contains("test build") && !open.shows("look-for-updates", cx));
}

#[gpui_kit::test]
fn automation_is_there_for_who_wants_it(cx: &mut TestAppContext) {
    let open = opened(cx, json!({}), Fake::default());
    assert!(!open.shows("section-automation", cx));
    open.click("developer_mode", cx);
    open.click("section-automation", cx);
    assert_eq!((open.is_on("control-api", cx), open.doing(cx, |window, _| window.find("copy-config").disabled())), (false, Some(true)));
    open.changes();
    open.click("control-api", cx);
    assert_eq!(open.changes(), [Request::ChangeSettings { changes: json!({ "controlApi": { "enabled": true } }) }]);
    open.click("copy-claude-code", cx);
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("claude mcp add nervedeck"));

    // What is on can be switched off, and doesn't vanish by that.
    let only = json!({ "controlApi": { "enabled": true } });
    open.fake.borrow_mut().settings = only.clone();
    open.hear(Event::SettingsChanged(only), cx);
    open.click("control-api", cx);
    assert!(!open.is_on("control-api", cx));
    open.click("section-general", cx);
    assert!(!open.shows("section-automation", cx));
}

#[gpui_kit::test]
fn there_is_something_to_read(cx: &mut TestAppContext) {
    let open = opened(cx, json!({}), Fake::default());
    open.click("section-about", cx);
    let heading = |cx: &mut TestAppContext| open.label_of("open-section", cx).unwrap();
    open.click("privacy", cx);
    assert_eq!(heading(cx), "Privacy");
    open.click("back", cx);
    assert_eq!(heading(cx), "About");
    open.click("notices", cx);
    open.click("section-about", cx);
    assert_eq!(heading(cx), "About", "the list leads out of it too");

    open.click("copy-diagnostics", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
    assert!(copied.starts_with("NerveDeck 0.6.0\nSome Linux\nPlugins: Lights\n") && copied.ends_with("the end"), "{copied}");
    open.click("problems", cx);
    let asked = open.fake.borrow().asked.last().cloned();
    assert_eq!(asked, Some(Request::OpenExternal { url: "https://github.com/NerveDeck/nervedeck/issues".into() }));
}

#[gpui_kit::test]
fn the_log_is_looked_through(cx: &mut TestAppContext) {
    let line = |n: usize| format!("[2026-11-27T06:46:07Z {}  nervedeck_host] number {n}\n", if n % 100 == 0 { "WARN" } else { "INFO" });
    let log: String = (1..=5000).map(line).collect();
    let open = opened(cx, json!({}), Fake { log: log.clone(), ..Default::default() });
    open.click("section-log", cx);
    let says = |cx: &mut TestAppContext| open.label_of("journal", cx).unwrap();
    assert_eq!(says(cx), "Log, 5000 entries");
    open.click("problems", cx);
    assert_eq!(says(cx), "Log, 50 entries");
    open.click("copy-log", cx);
    assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()), Some(log), "all of it");
    open.click("save-log", cx);
    cx.simulate_new_path_selection(|_| Some("/home/me/today.log".into()));
    cx.run_until_parked();
    let asked = open.fake.borrow().asked.last().cloned();
    assert_eq!(asked, Some(Request::SaveAppLog { path: "/home/me/today.log".into() }));

    // Read again, also when it is opened again.
    open.fake.borrow_mut().log = line(1);
    open.click("read-again", cx);
    assert_eq!(says(cx), "Log, 0 entries");
    open.click("problems", cx);
    assert_eq!(says(cx), "Log, 1 entries");
    open.go(1, cx);
    open.fake.borrow_mut().log.clear();
    open.press(&ctrl(","), cx);
    assert_eq!(says(cx), "Log, 0 entries");
    open.fake.borrow_mut().offline = true;
    open.click("read-again", cx);
    assert_eq!(says(cx), "Log, 0 entries");
}

#[gpui_kit::test]
fn the_sections_are_reached_with_the_keyboard(cx: &mut TestAppContext) {
    let open = opened(cx, json!({ "developer_mode": true }), Fake::default());
    let heading = |cx: &mut TestAppContext| open.label_of("open-section", cx).unwrap();
    open.click("section-general", cx);
    open.press("end", cx);
    assert_eq!(heading(cx), "About");
    open.press("up up up", cx);
    assert_eq!(heading(cx), "Automation");
    open.press("home", cx);
    assert_eq!(heading(cx), "General");
}

#[gpui_kit::test]
fn the_look_is_chosen(cx: &mut TestAppContext) {
    let open = opened(cx, json!({ "appearance": "light" }), Fake::default());
    let mode = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mode);
    assert_eq!(mode(cx), ThemeMode::Light);
    open.doing(cx, |window, cx| window.within("appearance").click(2usize, cx));
    assert_eq!(open.changes(), [Request::ChangeSettings { changes: json!({ "appearance": "dark" }) }]);
    assert_eq!(mode(cx), ThemeMode::Dark);
}
