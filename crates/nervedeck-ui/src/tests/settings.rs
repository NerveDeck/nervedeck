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

#[gpui_kit::test]
fn the_look_is_chosen(cx: &mut TestAppContext) {
    let open = opened(cx, json!({ "appearance": "light" }), Fake::default());
    let mode = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mode);
    assert_eq!(mode(cx), ThemeMode::Light);
    open.doing(cx, |window, cx| window.within("appearance").click(2usize, cx));
    assert_eq!(open.changes(), [Request::ChangeSettings { changes: json!({ "appearance": "dark" }) }]);
    assert_eq!(mode(cx), ThemeMode::Dark);
}
