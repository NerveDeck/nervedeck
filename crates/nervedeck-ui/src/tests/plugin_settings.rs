//! A plugin's own settings, drawn here as fields: what the window tells the plugin, and what it hears.

use super::inspector::everything;
use super::*;

/// The light's settings page, as the engine reads it.
fn page() -> Value {
    let text = |name: &str, label: &str, global: bool, value: &str| {
        json!({ "kind": "text", "name": name, "label": label, "global": global, "value": value, "placeholder": "", "numeric": false, "source": null, "suggestions": [], "fill": null, "show_if": null })
    };
    let fields = json!([
        { "kind": "choice", "name": "light", "label": "Light", "global": false, "options": [], "value": "__all__", "source": "lights", "default": "__all__", "depends": [], "show_if": null },
        text("step", "Step", false, "10"),
        { "kind": "check", "name": "fade", "label": "Fade", "global": false, "checked": false, "show_if": null },
        { "kind": "hint", "text": "It fades over a second.", "show_if": { "name": "fade", "values": null } },
        { "kind": "button", "send": "pair", "label": "Pair bridge", "show_if": null },
        { "kind": "group", "title": "Connection", "fields": [
            text("host", "Bridge", true, ""),
            { "kind": "secret", "secret": "token", "label": "Token", "placeholder": "Leave empty to keep it", "show_if": null },
            { "kind": "status", "show_if": null },
        ] },
    ]);
    json!({ "id": "F1", "settings": { "step": "12" }, "form": { "fields": fields }, "why": null })
}

impl Opened {
    /// What was said to the plugin since the last time.
    fn said(&self) -> Vec<Value> {
        let all = std::mem::take(&mut self.fake.borrow_mut().asked);
        all.into_iter().filter_map(|request| if let Request::PluginFormSend { id, message } = request { assert_eq!(id, "F1"); Some(message) } else { None }).collect()
    }

    fn count_asked(&self, what: impl Fn(&Request) -> bool) -> usize {
        self.fake.borrow().asked.iter().filter(|request| what(request)).count()
    }

    fn plugin_says(&self, message: Value, cx: &mut TestAppContext) {
        self.hear(Event::PluginForm { id: "F1".into(), message }, cx);
    }
}

fn to_plugin(payload: Value) -> Value {
    json!({ "event": "sendToPlugin", "payload": payload })
}

/// The light: it has the plugin's settings.
fn light(cx: &mut TestAppContext, form: Value) -> Opened {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": everything() }), form, ..Default::default() });
    open.click(("cell", 5usize), cx);
    open.pause(cx);
    open
}

#[gpui_kit::test]
fn the_window_speaks_for_the_plugins_page(cx: &mut TestAppContext) {
    let open = light(cx, page());
    let opened = |request: &Request| matches!(request, Request::OpenPluginForm { plugin_id, action_id, instance_id } if plugin_id == "lights" && action_id.as_deref() == Some("light") && instance_id.as_deref() == Some("mic"));
    assert_eq!(open.count_asked(opened), 1);
    // What the page asks for when it opens.
    assert_eq!(open.said(), [json!({ "event": "getGlobalSettings" }), to_plugin(json!({ "event": "lights" })), to_plugin(json!({ "event": "status" }))]);
    assert_eq!(open.text("s.step", cx).as_deref(), Some("12"), "what is saved");
    assert!(!open.shows("status", cx) && !open.shows("hint.3", cx), "nothing to say yet, and the hint is only there while it fades");

    // The connection is folded away, as on the page.
    assert!(!open.shows("g.host", cx));
    open.click("group.0", cx);

    // The plugin answers.
    open.plugin_says(json!({ "event": "didReceiveGlobalSettings", "payload": { "settings": { "host": "10.0.0.2" } } }), cx);
    open.plugin_says(json!({ "event": "sendToPropertyInspector", "payload": { "event": "lights", "items": [{ "value": "1", "label": "Desk" }, { "value": "2", "label": "Wall" }] } }), cx);
    open.plugin_says(json!({ "event": "sendToPropertyInspector", "payload": { "event": "status", "text": "Connected to the bridge" } }), cx);
    assert_eq!(open.text("g.host", cx).as_deref(), Some("10.0.0.2"));
    assert_eq!(open.label_of("status", cx).as_deref(), Some("Connected to the bridge"));

    // Every setting of the action goes with each change, each as it is shown.
    open.choose("s.light", "Wall", cx);
    assert_eq!(open.said(), [json!({ "event": "setSettings", "payload": { "step": "12", "light": "2", "fade": false } })]);
    open.click("s.fade", cx);
    assert_eq!(open.said(), [json!({ "event": "setSettings", "payload": { "step": "12", "light": "2", "fade": true } })]);
    assert!(open.shows("hint.3", cx));
    open.click("send.pair", cx);
    assert_eq!(open.said(), [to_plugin(json!({ "event": "pair" }))]);

    // A secret goes to the plugin when typing is over, and is gone from the field.
    open.click("secret.0.token", cx);
    open.type_in("hunter2", cx);
    assert_eq!(open.said(), Vec::<Value>::new(), "not while typing");
    open.press("enter", cx);
    assert_eq!(open.said(), [to_plugin(json!({ "event": "setSecret", "name": "token", "value": "hunter2" }))]);
    assert_eq!((open.shows("secret.0.token", cx), open.text("secret.1.token", cx).as_deref()), (false, Some("")));

    // What the engine saves elsewhere comes back.
    open.plugin_says(json!({ "event": "didReceiveSettings", "payload": { "settings": { "step": "5" } } }), cx);
    assert_eq!(open.text("s.step", cx).as_deref(), Some("5"));

    // Another item: the page is closed.
    open.click(("cell", 0usize), cx);
    open.pause(cx);
    assert_eq!(open.count_asked(|request| *request == Request::ClosePluginForm { id: "F1".into() }), 1);
    assert!(!open.shows("plugin-settings", cx));
}

#[gpui_kit::test]
fn a_page_whose_plugin_started_again_is_opened_again(cx: &mut TestAppContext) {
    let open = light(cx, page());
    open.hear(Event::PluginFormClosed { id: "F1".into() }, cx);
    open.pause(cx);
    assert_eq!(open.count_asked(|request| matches!(request, Request::OpenPluginForm { .. })), 2);
    assert!(open.shows("s.step", cx));
}

#[gpui_kit::test]
fn a_page_that_cant_be_drawn_opens_in_the_browser(cx: &mut TestAppContext) {
    let open = light(cx, json!({ "id": "T", "settings": {}, "form": null, "why": "<canvas> isn't known" }));
    assert!(!open.shows("s.step", cx));
    open.click("open-plugin-settings", cx);
    assert_eq!(open.count_asked(|request| matches!(request, Request::OpenExternal { url } if url == "http://127.0.0.1:1/pi/T/ui/a.html")), 1);
}

#[gpui_kit::test]
fn a_page_that_cant_be_opened_says_why(cx: &mut TestAppContext) {
    let open = light(cx, Value::Null);
    assert!(!open.shows("open-plugin-settings", cx) && open.shows("plugin-settings", cx));
}
