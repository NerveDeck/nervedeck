//! The notices that were shown, as the bell in the title bar lists them.

use super::*;

fn kept() -> String {
    let old = |n: u32, level: &str, message: &str| json!({ "id": format!("notif-{n}"), "level": level, "message": message, "timestamp": format!("2026-12-0{n}T10:00:00.000Z") });
    json!([old(2, "success", "Imported “Day”"), old(1, "error", "OBS Studio can't be started")]).to_string()
}

impl Opened {
    /// What the list says, newest first.
    fn notices_listed(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.doing(cx, |window, _| (0..20usize).filter_map(|n| Some(window.try_find(("notice", n))?.label()?.to_string())).collect())
    }

    fn kept_messages(&self) -> Vec<String> {
        let kept: Vec<Value> = serde_json::from_str(&self.fake.borrow().notices).unwrap();
        kept.iter().map(|notice| notice["message"].as_str().unwrap().to_owned()).collect()
    }
}

#[gpui_kit::test]
fn what_was_said_is_listed_until_it_is_cleared(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), notices: kept(), ..Default::default() });
    assert_eq!(open.label_of("notices-button", cx).as_deref(), Some("Notifications"), "what was seen before counts as seen");

    open.hear(Event::AppLog { level: "error".into(), message: "The profiles can't be saved".into() }, cx);
    open.hear(Event::AppLog { level: "warning".into(), message: "A plugin is slow".into() }, cx);
    assert_eq!(open.label_of("notices-button", cx).as_deref(), Some("Notifications, 1 new error"));
    assert_eq!(open.kept_messages(), ["A plugin is slow", "The profiles can't be saved", "Imported “Day”", "OBS Studio can't be started"], "kept as they come");

    open.click("notices-button", cx);
    let listed = open.notices_listed(cx);
    assert_eq!(listed, ["Warning: A plugin is slow", "Error: The profiles can't be saved", "Done: Imported “Day”", "Error: OBS Studio can't be started"]);
    assert_eq!(open.label_of("notices-button", cx).as_deref(), Some("Notifications"), "they are seen");

    open.click("clear-notices", cx);
    assert!(open.notices_listed(cx).is_empty());
    assert!(open.shows("no-notices", cx));
    assert!(open.kept_messages().is_empty(), "nor are they kept");
}

#[gpui_kit::test]
fn a_list_that_cant_be_read_is_started_again(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), notices: "not json".into(), ..Default::default() });
    open.hear(Event::AppLog { level: "error".into(), message: "Something broke".into() }, cx);
    assert_eq!(open.kept_messages(), ["Something broke"]);
}
