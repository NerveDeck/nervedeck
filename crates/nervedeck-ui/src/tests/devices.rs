//! The devices: what the page shows of them, and what becomes of each change.

use super::*;
use gpui_kit::SharedString;

fn phone(id: &str, name: &str, connected: bool) -> Value {
    json!({ "id": id, "label": name, "approved_at": "1766836800", "connected": connected, "profile_type": "grid" })
}

fn asking(id: &str, name: &str, code: Option<&str>) -> Value {
    json!({ "id": id, "label": name, "addr": "192.168.1.7:51324", "code": code })
}

fn deck() -> Value {
    json!({ "id": "sd", "plugin": "decks", "plugin_name": "Decks", "label": "Stream Deck", "enabled": false, "connected": true, "on_demand": false, "profile_type": "test:plus", "profile_type_label": "Plus", "screen": { "w": 800, "h": 480 }, "strip": { "w": 800, "h": 100 } })
}

/// The window on its page for devices, with two phones and a Stream Deck.
fn opened(cx: &mut TestAppContext, pending: Vec<Value>) -> Opened {
    let phones = json!({ "approved": [phone("p1", "Pixel", true), phone("p2", "Old phone", false)], "pending": pending });
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), phones, devices: vec![deck()], ..Default::default() });
    open.go(2, cx);
    open.later(2, cx);
    open.fake.borrow_mut().asked.clear();
    open
}

impl Opened {
    fn later(&self, seconds: u64, cx: &mut TestAppContext) {
        cx.executor().advance_clock(std::time::Duration::from_secs(seconds));
        cx.run_until_parked();
    }

    /// Show the page with this number.
    fn go(&self, number: usize, cx: &mut TestAppContext) {
        self.press(&format!("{}-{number}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" }), cx);
    }

    /// The list, and what is open is marked.
    fn devices(&self, cx: &mut TestAppContext) -> Vec<String> {
        let mut ids = vec!["pair".to_owned()];
        ids.extend(self.fake.borrow().phones["approved"].as_array().unwrap().iter().map(|phone| format!("phone-{}", phone["id"].as_str().unwrap())));
        ids.extend(self.fake.borrow().devices.iter().map(|device| format!("device-{}", device["id"].as_str().unwrap())));
        self.doing(cx, |window, _| {
            let entries = ids.into_iter().filter_map(|id| window.try_find(SharedString::from(id)));
            entries.map(|entry| format!("{}{}", if entry.selected() == Some(true) { "> " } else { "" }, entry.label().unwrap())).collect()
        })
    }

    fn label_of(&self, id: &'static str, cx: &mut TestAppContext) -> Option<String> {
        self.doing(cx, |window, _| Some(window.try_find(id)?.label()?.to_string()))
    }

    fn shows(&self, id: impl Into<SharedString>, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        self.doing(cx, |window, _| window.try_find(id).is_some())
    }

    /// What was asked for since the last time, without what is only read.
    fn did(&self) -> Vec<Request> {
        let all = std::mem::take(&mut self.fake.borrow_mut().asked);
        let reads = |request: &Request| {
            matches!(request, Request::ListWebClients {} | Request::ListPluginDevices {} | Request::GetGatewayInfo {} | Request::GetDeviceBackground { .. } | Request::GetPluginDeviceBackground { .. })
                || matches!(request, Request::DeckPreviewOpen { .. } | Request::DeckPreviewClose { .. } | Request::GetDeckProfile { .. })
        };
        all.into_iter().filter(|request| !reads(request)).collect()
    }

    fn notices(&self, cx: &mut TestAppContext) -> usize {
        self.doing(cx, |window, cx| gpui_kit::component::WindowExt::notifications(window, cx).len())
    }
}

#[gpui_kit::test]
fn the_devices_are_listed_and_opened(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    assert_eq!(open.devices(cx), ["Pair a phone", "> Pixel, Connected", "Old phone, Offline", "Stream Deck, Off", "Radial Menu, Ready"], "the first phone is open");
    for (key, name) in [("down", "Old phone"), ("down", "Stream Deck"), ("end", "Radial Menu"), ("down", "Radial Menu"), ("home", "")] {
        if key == "down" && name == "Old phone" {
            open.click("phone-p1", cx);
        }
        open.press(key, cx);
        assert_eq!(open.label_of("open-device", cx).unwrap_or_default(), name, "{key}");
    }
    assert!(open.shows("code", cx), "that is where phones are paired");
    assert_eq!(open.did(), [], "to look at it changes nothing");
}

#[gpui_kit::test]
fn the_page_asks_for_addresses_only_while_they_are_seen(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    let looks = |open: &Opened| std::mem::take(&mut open.fake.borrow_mut().asked).iter().filter(|request| **request == Request::GetGatewayInfo {}).count();
    assert_eq!(looks(&open), 0);
    open.click("pair", cx);
    assert_eq!(looks(&open), 1);
    open.later(6, cx);
    assert_eq!(looks(&open), 1, "this PC may be on another network now");
    open.fake.borrow_mut().gateway["urls"] = json!([]);
    open.fake.borrow_mut().gateway["qr"] = Value::Null;
    open.later(6, cx);
    assert_eq!(open.label_of("nothing", cx).as_deref(), Some("This PC is on no network"));
    open.go(1, cx);
    looks(&open);
    open.later(6, cx);
    assert_eq!(looks(&open), 0);
}

#[gpui_kit::test]
fn a_name_is_kept_while_the_engine_talks_and_sent_when_it_is_done(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    let name = |label: &str| Request::RenameWebClient { client_id: "p1".into(), label: label.into() };
    let all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    let typed = |text: &str, cx: &mut TestAppContext| {
        open.click("name", cx);
        open.press(all, cx);
        open.type_in(text, cx);
    };
    typed("My ph", cx);
    open.fake.borrow_mut().phones["approved"][1]["connected"] = json!(true);
    open.hear(Event::DevicesChanged, cx);
    open.type_in("one", cx);
    assert_eq!(open.did(), [], "not while it is typed");
    assert_eq!(open.devices(cx)[1..3], ["> Pixel, Connected", "Old phone, Connected"]);
    open.press("enter", cx);
    assert_eq!(open.did(), [name("My phone")]);
    assert_eq!(open.devices(cx)[1], "> My phone, Connected");

    typed("Other", cx);
    open.click("phone-p2", cx);
    assert_eq!(open.did(), [name("Other")], "another device is open now");
    assert_eq!(open.label_of("open-device", cx).as_deref(), Some("Old phone"));
    open.click("phone-p1", cx);
    typed("Third", cx);
    open.go(1, cx);
    assert_eq!(open.did(), [name("Third")], "another page is");
    open.go(2, cx);
    typed("Last", cx);
    open.doing(cx, |window, cx| open.frame.update(cx, |frame, cx| frame.finish(window, cx)));
    assert_eq!(open.did(), [name("Last")], "the window closes");

    typed(" ", cx);
    open.press("enter", cx);
    assert_eq!((open.did(), open.devices(cx)[1].as_str()), (Vec::new(), "> Last, Connected"), "it needs one");
    typed("No", cx);
    open.fake.borrow_mut().phones["approved"].as_array_mut().unwrap().remove(0);
    open.hear(Event::DevicesChanged, cx);
    assert_eq!((open.did(), open.devices(cx)[1].as_str()), (Vec::new(), "> Old phone, Connected"), "it was forgotten elsewhere");
}

#[gpui_kit::test]
fn a_device_may_use_some_of_the_profiles(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    let deck = |profiles: Option<&[&str]>, default: Option<&str>| {
        Request::SetWebClientDeck { client_id: "p1".into(), profiles: profiles.map(|ids| ids.iter().map(|id| (*id).to_owned()).collect()), default_profile: default.map(str::to_owned) }
    };
    assert!(!open.shows("profiles", cx));
    open.click("all", cx);
    assert_eq!(open.did(), [deck(Some(&["day", "code"]), None)], "those of its layout");
    open.click(SharedString::from("profiles.0"), cx);
    assert_eq!(open.did(), [deck(Some(&["code"]), None)]);
    open.click(SharedString::from("profiles.1"), cx);
    assert_eq!(open.did(), [], "the last one stays");
    open.click(SharedString::from("profiles.0"), cx);
    assert_eq!(open.did(), [deck(Some(&["day", "code"]), None)]);
    open.click("default", cx);
    open.type_in("cod", cx);
    open.press("enter", cx);
    assert_eq!(open.did(), [deck(Some(&["day", "code"]), Some("code"))]);
    open.click("all", cx);
    assert_eq!(open.did(), [deck(None, Some("code"))]);
}

#[gpui_kit::test]
fn a_device_of_a_plugin_is_switched_on_and_forgotten(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    open.click("device-sd", cx);
    open.click("enabled", cx);
    assert_eq!(open.did(), [Request::SetPluginDeviceEnabled { device: "sd".into(), enabled: true }]);
    assert_eq!(open.devices(cx)[3], "> Stream Deck, Connected");
    open.click("forget", cx);
    open.press("tab enter", cx);
    assert_eq!(open.did(), [], "it is plugged in");
    open.fake.borrow_mut().devices[0]["connected"] = json!(false);
    open.hear(Event::DevicesChanged, cx);
    open.click("forget", cx);
    open.press("enter", cx);
    assert_eq!(open.did(), [], "Cancel is what Enter means there");
    open.later(1, cx);
    open.click("forget", cx);
    open.click("ok", cx);
    assert_eq!(open.did(), [Request::ForgetPluginDevice { device: "sd".into() }]);
    assert_eq!(open.devices(cx), ["Pair a phone", "> Pixel, Connected", "Old phone, Offline", "Radial Menu, Ready"]);
}

#[gpui_kit::test]
fn a_menu_gets_another_shortcut(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    open.click("device-radial", cx);
    open.click(SharedString::from("keybind"), cx);
    let then = open.fake.borrow_mut().listening.pop().unwrap();
    then(Ok(json!({ "device": "hid", "inputs": ["k:113"], "label": "F2" })));
    cx.run_until_parked();
    let keybind = json!({ "device": "hid", "inputs": ["k:113"], "label": "F2", "mode": "toggle" });
    assert_eq!(open.did(), [Request::CaptureBinding {}, Request::SetPluginDeviceKeybind { device: "radial".into(), keybind: Some(keybind) }]);
}

#[gpui_kit::test]
fn a_phone_is_let_in_and_its_page_opens(cx: &mut TestAppContext) {
    let open = opened(cx, vec![asking("new", "Galaxy", Some("123456"))]);
    assert_eq!(open.devices(cx)[0], "> Pair a phone, 1 phone wants to connect", "that comes first");
    assert!(open.shows("asking-new", cx));
    assert_eq!(open.notices(cx), 0, "it is on the page");
    // Another one asks: the first stays where it is.
    let top = |cx: &mut TestAppContext| open.doing(cx, |window, _| window.find(SharedString::from("Approve-new")).bounds().top() < window.try_find(SharedString::from("Approve-two")).map_or(gpui_kit::px(1e6), |two| two.bounds().top()));
    open.fake.borrow_mut().phones["pending"].as_array_mut().unwrap().push(asking("two", "", None));
    open.hear(Event::DevicesChanged, cx);
    assert!(top(cx));

    open.click(SharedString::from("Approve-new"), cx);
    assert_eq!(open.did(), [Request::ApproveWebClient { client_id: "new".into() }]);
    let list = |phone: Value| open.fake.borrow_mut().phones["approved"].as_array_mut().unwrap().push(phone);
    list(phone("new", "Galaxy", true));
    open.hear(Event::DevicesChanged, cx);
    assert_eq!(open.devices(cx)[0], "> Pair a phone, 1 phone wants to connect", "the other one still waits");
    open.click(SharedString::from("Approve-two"), cx);
    assert_eq!(open.devices(cx)[0], "> Pair a phone", "it is on its way");
    list(phone("two", "Fold", true));
    open.hear(Event::DevicesChanged, cx);
    assert_eq!(open.label_of("open-device", cx).as_deref(), Some("Fold"));
}

#[gpui_kit::test]
fn the_second_click_isnt_for_the_next_phone(cx: &mut TestAppContext) {
    let open = opened(cx, vec![asking("a", "A", None), asking("b", "B", None)]);
    open.did();
    open.doing(cx, |window, cx| window.double_click(SharedString::from("Deny-a"), cx));
    open.fake.borrow_mut().hold = true;
    open.click(SharedString::from("Approve-b"), cx);
    open.click(SharedString::from("Deny-b"), cx);
    let done = open.did();
    assert_eq!(done, [Request::DenyWebClient { client_id: "a".into() }, Request::ApproveWebClient { client_id: "b".into() }], "one answer each");
}

#[gpui_kit::test]
fn a_phone_that_asks_is_seen_on_every_page(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    open.go(1, cx);
    open.fake.borrow_mut().phones["pending"] = json!([asking("new", "Galaxy", Some("123456"))]);
    open.hear(Event::DevicesChanged, cx);
    open.hear(Event::DevicesChanged, cx);
    assert_eq!(open.notices(cx), 1, "said once");
    // It went away by itself.
    open.fake.borrow_mut().phones["pending"] = json!([]);
    open.hear(Event::DevicesChanged, cx);
    open.later(2, cx);
    assert_eq!(open.notices(cx), 0);
    // It asks again.
    open.fake.borrow_mut().phones["pending"] = json!([asking("new", "Galaxy", None)]);
    open.hear(Event::DevicesChanged, cx);
    open.later(1, cx);
    open.click("review", cx);
    assert!(open.shows("asking-new", cx));
    open.later(2, cx);
    assert_eq!(open.notices(cx), 0);
}

#[gpui_kit::test]
fn the_phone_remote_is_switched_off_and_on(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    open.click("pair", cx);
    let set = |on: bool| Request::ChangeSettings { changes: json!({ "lanGateway": { "enabled": on } }) };
    open.click("remote", cx);
    assert_eq!(open.did(), [set(false)]);
    assert_eq!(open.label_of("nothing", cx).as_deref(), Some("Phone remote is off"));
    open.click("turn-on", cx);
    assert_eq!(open.did(), [set(true)]);
    assert!(open.shows("code", cx));
    open.fake.borrow_mut().refuses = Some("The disk is full".into());
    open.click("remote", cx);
    assert!(open.shows("code", cx), "nothing has changed");
    assert_eq!(open.notices(cx), 1);
    // It is switched on, and doesn't run.
    open.fake.borrow_mut().gateway["enabled"] = json!(false);
    open.go(1, cx);
    open.go(2, cx);
    assert_eq!(open.label_of("nothing", cx).as_deref(), Some("Phone remote couldn't start"));
}

#[gpui_kit::test]
fn pictures_are_fetched_for_what_is_seen(cx: &mut TestAppContext) {
    let open = opened(cx, Vec::new());
    let fetched = || std::mem::take(&mut open.fake.borrow_mut().asked).into_iter().filter(|request| matches!(request, Request::GetDeviceBackground { .. } | Request::GetPluginDeviceBackground { .. })).collect::<Vec<_>>();
    assert_eq!((fetched(), open.label_of("phone", cx).as_deref()), (Vec::new(), Some("Background: none")));
    let has = |hash: &str| open.fake.borrow_mut().phones["approved"][0]["background"] = json!(hash);
    has("aa");
    open.hear(Event::DevicesChanged, cx);
    open.hear(Event::DevicesChanged, cx);
    let one = [Request::GetDeviceBackground { client_id: "p1".into() }];
    assert_eq!((fetched(), open.label_of("phone", cx).as_deref()), (one.to_vec(), Some("Background: your picture")));
    has("bb");
    open.hear(Event::DevicesChanged, cx);
    assert_eq!(fetched(), one, "another one");
    open.click("device-sd", cx);
    assert_eq!(open.label_of("strip", cx).as_deref(), Some("Background: none"));
    open.fake.borrow_mut().devices[0]["strip_background"] = json!("cc");
    open.hear(Event::DevicesChanged, cx);
    assert_eq!(fetched(), [Request::GetPluginDeviceBackground { device: "sd".into(), which: "strip".into() }]);
    open.click("phone-p1", cx);
    open.click((SharedString::from("phone"), 1), cx);
    assert_eq!(open.did(), [Request::SetDeviceBackground { client_id: "p1".into(), data: None }]);
    assert_eq!(open.label_of("phone", cx).as_deref(), Some("Background: none"));
}
