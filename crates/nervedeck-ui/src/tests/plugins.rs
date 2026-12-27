//! The plugins: what the page shows of them, and what becomes of each button.

use super::*;
use gpui_kit::SharedString;

fn obs() -> Value {
    let action = json!({ "id": "obs.record", "label": "Record", "type": "key" });
    json!({ "manifest": { "id": "obs", "name": "OBS Studio", "version": "2.0.0.0", "author": "NerveDeck", "description": "Control OBS" }, "actions": { "actions": [action] } })
}

/// The window on its page for plugins, with Lights and OBS Studio, which runs.
fn opened(cx: &mut TestAppContext) -> Opened {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), plugins: vec![obs()], runs: json!({ "lights": "stopped", "obs": "running" }), ..Default::default() });
    open.go(3, cx);
    open.later(2, cx);
    open.fake.borrow_mut().asked.clear();
    open
}

impl Opened {
    /// The installed ones, and what is open is marked.
    fn installed(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.doing(cx, |window, _| {
            let entries = ["plugin-lights", "plugin-obs"].into_iter().filter_map(|id| window.try_find(id));
            entries.map(|entry| format!("{}{}", if entry.selected() == Some(true) { "> " } else { "" }, entry.label().unwrap())).collect()
        })
    }

    /// What was asked for since the last time, without the lists.
    fn wanted(&self) -> Vec<Request> {
        let all = std::mem::take(&mut self.fake.borrow_mut().asked);
        all.into_iter().filter(|request| !matches!(request, Request::GetPlugins {} | Request::GetPluginStatuses {} | Request::GetProfileTypes {} | Request::GetDeckIndex {} | Request::GetDeckProfile { .. })).collect()
    }
}

#[gpui_kit::test]
fn the_plugins_are_listed_and_opened(cx: &mut TestAppContext) {
    let open = opened(cx);
    assert_eq!(open.installed(cx), ["> Lights", "OBS Studio"]);
    open.click("plugin-obs", cx);
    assert_eq!(open.wanted(), [Request::GetPluginReadme { plugin_id: "obs".into() }]);
    assert_eq!(["Status", "Version", "Made by"].map(|fact| open.label_of(fact, cx).unwrap()), ["Status: Running", "Version: 2.0.0", "Made by: NerveDeck"]);
    open.press("up", cx);
    assert_eq!(open.installed(cx), ["> Lights", "OBS Studio"]);
    assert_eq!(open.label_of("Status", cx).as_deref(), Some("Status: Not running"));
    assert!(!open.shows("Version", cx), "it says none");
}

#[gpui_kit::test]
fn nothing_is_wanted_before_the_page_is_seen(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), ..Default::default() });
    open.hear(Event::PluginStatuses(json!({ "lights": "running" })), cx);
    assert!(!open.fake.borrow().asked.iter().any(|request| matches!(request, Request::GetPluginStatuses {} | Request::GetPluginReadme { .. })));
}

#[gpui_kit::test]
fn a_plugin_is_stopped_and_started(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click("plugin-obs", cx);
    open.wanted();
    open.click("stop", cx);
    assert_eq!(open.wanted(), [Request::StopPluginProcess { id: "obs".into() }]);
    assert_eq!(open.label_of("Status", cx).as_deref(), Some("Status: Not running"));
    open.hear(Event::PluginStatuses(json!({ "obs": "crashed" })), cx);
    assert_eq!(open.installed(cx), ["Lights", "> OBS Studio, Crashed"]);
    open.fake.borrow_mut().refuses = Some("no".into());
    open.click("start", cx);
    assert_eq!((open.wanted(), open.notices(cx)), (vec![Request::RestartPluginProcess { id: "obs".into() }], 1));
}

#[gpui_kit::test]
fn a_plugin_is_removed_after_a_question(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click("plugin-obs", cx);
    open.wanted();
    open.click("remove", cx);
    open.press("enter", cx);
    assert_eq!(open.wanted(), [], "Cancel is what Enter means there");
    open.later(1, cx);
    open.click("remove", cx);
    open.click("ok", cx);
    assert_eq!(open.wanted()[0], Request::RemovePlugin { id: "obs".into() });
    assert_eq!(open.installed(cx), ["> Lights"]);
}

#[gpui_kit::test]
fn what_a_plugin_says_is_shown_and_leads_to_it(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), plugins: vec![obs()], ..Default::default() });
    open.hear(Event::PluginNotice { level: "error".into(), plugin: "obs".into(), message: "OBS Studio stopped working.".into(), action: Some("restart".into()) }, cx);
    open.later(1, cx);
    assert_eq!(open.notices(cx), 1);
    open.click("show-plugin", cx);
    open.later(1, cx);
    assert_eq!(open.installed(cx), ["Lights", "> OBS Studio"]);
    assert!(open.shows(SharedString::from("start"), cx));
}
