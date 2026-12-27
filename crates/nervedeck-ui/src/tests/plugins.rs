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
    open.click("plugin-lights", cx);
    open.later(2, cx);
    open.fake.borrow_mut().asked.clear();
    open
}

/// What the registry says of a plugin. The UUID of "music" is "com.music".
fn offer(id: &str, name: &str, version: &str, more: Value) -> Value {
    let mut offer = json!({ "id": id, "uuid": format!("com.{id}"), "name": name, "summary": format!("About {name}"), "version": version, "platforms": [std::env::consts::OS] });
    offer.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    offer
}

/// The window on the store, with OBS Studio installed, of which the registry has a newer version.
fn store(cx: &mut TestAppContext, more: Fake) -> Opened {
    let offers = vec![
        offer("music", "Music", "1.0.0", json!({ "tags": ["Audio"], "readmeUrl": "https://registry/music" })),
        offer("mixer", "Mixer", "1.2.0", json!({ "tags": ["Audio", "Studio"], "author": "Ada" })),
        offer("obs", "OBS Studio", "2.1.0", json!({ "tags": ["Studio"], "featured": true })),
        offer("other", "Of another system", "1.0.0", json!({ "platforms": ["amiga"] })),
    ];
    let foreign = |id: &str, name: &str| json!({ "id": id, "uuid": format!("com.{id}"), "name": name, "author": "Someone", "description": format!("What {name} is"), "repository": "https://example.com" });
    let community = vec![foreign("counter", "Counter"), foreign("music", "Music")];
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), plugins: vec![obs()], offers, community, ..more });
    open.go(3, cx);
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

    /// The cards of the store, as they are read out.
    fn cards(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.doing(cx, |window, _| {
            let cards = ["music", "mixer", "obs", "other", "lights", "counter"].into_iter().filter_map(|id| window.try_find(SharedString::from(format!("card-{id}"))));
            let mut cards: Vec<_> = cards.map(|card| ((card.bounds().top(), card.bounds().left()), format!("{}{}", if card.selected() == Some(true) { "> " } else { "" }, card.label().unwrap()))).collect();
            cards.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            cards.into_iter().map(|(_, says)| says).collect()
        })
    }

    /// What was asked for since the last time, without the lists.
    fn wanted(&self) -> Vec<Request> {
        let all = std::mem::take(&mut self.fake.borrow_mut().asked);
        all.into_iter().filter(|request| !matches!(request, Request::GetPlugins {} | Request::GetPluginStatuses {} | Request::GetIconImage { .. } | Request::GetRegistryIcon { .. } | Request::GetProfileTypes {} | Request::GetDeckIndex {} | Request::GetDeckProfile { .. })).collect()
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
    assert!(!open.fake.borrow().asked.iter().any(|request| matches!(request, Request::GetPluginStatuses {} | Request::FetchPluginRegistry {} | Request::GetPluginReadme { .. })));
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
    open.click("plugin-lights", cx);
    open.press("down", cx);
    open.wanted();
    open.click("remove", cx);
    open.press("enter", cx);
    assert_eq!(open.wanted(), [], "Cancel is what Enter means there");
    open.later(1, cx);
    open.press("up", cx);
    assert_eq!(open.installed(cx), ["> Lights", "OBS Studio"], "the keyboard is where it was");
    open.press("down", cx);
    open.wanted();
    open.click("remove", cx);
    open.click("ok", cx);
    assert_eq!(open.wanted()[0], Request::RemovePlugin { id: "obs".into() });
    assert_eq!(open.installed(cx), ["Lights"]);
    assert_eq!(open.label_of("Discover", cx).as_deref(), Some("Discover"));
    assert!(!open.shows("open-plugin", cx), "the store takes its place");
}

#[gpui_kit::test]
fn what_a_plugin_says_is_shown_and_leads_to_it(cx: &mut TestAppContext) {
    let open = with(cx, json!({}), Fake { doc: json!({ "deck_profiles": profiles() }), plugins: vec![obs()], ..Default::default() });
    open.hear(Event::PluginNotice { level: "error".into(), plugin: "obs".into(), message: "OBS Studio stopped working.".into(), action: Some("restart".into()) }, cx);
    open.later(1, cx);
    assert_eq!(open.notices(cx), 1);
    open.click("show-plugin", cx);
    open.later(1, cx);
    assert_eq!(open.notices(cx), 0);
    open.later(1, cx);
    assert_eq!(open.installed(cx), ["Lights", "> OBS Studio"]);
    assert!(open.shows(SharedString::from("start"), cx));
}

#[gpui_kit::test]
fn the_store_shows_what_can_be_installed(cx: &mut TestAppContext) {
    let open = store(cx, Fake::default());
    let all = ["OBS Studio, update available", "Music", "Mixer"];
    assert_eq!(open.cards(cx), all, "what the registry recommends first, and nothing for another system");
    open.doing(cx, |window, _| {
        let widths = ["obs", "music", "mixer"].map(|id| window.find(SharedString::from(format!("card-{id}"))).bounds().size.width);
        assert!(widths.iter().all(|width| (*width - widths[0]).abs() < gpui_kit::px(1.) && *width > gpui_kit::px(290.)), "{widths:?}");
    });
    let kinds: Vec<_> = open.doing(cx, |window, _| (0..4usize).filter_map(|n| Some(window.try_find(("kind", n))?.label()?.to_string())).collect());
    assert_eq!(kinds, ["All", "Audio", "Studio"], "those there are several of");
    open.click(("kind", 1usize), cx);
    assert_eq!(open.cards(cx), ["Music", "Mixer"]);
    open.click(("kind", 0usize), cx);
    open.click("search-plugins", cx);
    open.type_in("ada", cx);
    assert_eq!(open.cards(cx), ["Mixer"]);
    open.press("enter", cx);
    assert_eq!(open.label_of("open-plugin", cx).as_deref(), Some("Mixer"), "the first that was found");
    open.click("back", cx);
    assert_eq!(open.cards(cx), ["Mixer"], "it still shows what was looked for");
}

#[gpui_kit::test]
fn the_keyboard_goes_through_the_store(cx: &mut TestAppContext) {
    let open = store(cx, Fake::default());
    open.click("search-plugins", cx);
    open.press("down right", cx);
    assert_eq!(open.cards(cx), ["OBS Studio, update available", "> Music", "Mixer"]);
    open.press("enter", cx);
    assert_eq!(open.label_of("open-plugin", cx).as_deref(), Some("Music"));
    open.press("escape", cx);
    assert_eq!(open.cards(cx), ["OBS Studio, update available", "> Music", "Mixer"], "back where it was");
    open.press("up", cx);
    open.type_in("mix", cx);
    assert_eq!(open.cards(cx), ["Mixer"], "up from the first row leads to the search");
}

#[gpui_kit::test]
fn a_plugin_is_installed_from_the_store(cx: &mut TestAppContext) {
    let open = store(cx, Fake::default());
    open.click("card-music", cx);
    assert!(open.wanted().contains(&Request::FetchRegistryReadme { url: "https://registry/music".into() }));
    assert!(!open.shows("start", cx) && !open.shows("remove", cx) && !open.shows("Status", cx), "it isn't here");
    open.click("get", cx);
    let own = Request::GetPluginReadme { plugin_id: "music".into() };
    assert_eq!(open.wanted(), [Request::InstallRegistryPlugin { uuid: "com.music".into() }, own]);
    assert!(open.shows("start", cx) && open.shows("remove", cx) && !open.shows("get", cx));
    assert!(open.shows("plugin-music", cx), "it is in the list");
    open.click("remove", cx);
    open.click("ok", cx);
    assert!(open.shows("get", cx), "it can be had again");
}

#[gpui_kit::test]
fn a_card_has_a_button_of_its_own(cx: &mut TestAppContext) {
    let open = store(cx, Fake { broken: vec!["com.mixer".into()], ..Default::default() });
    open.click("get-music", cx);
    assert_eq!(open.wanted().last(), Some(&Request::InstallRegistryPlugin { uuid: "com.music".into() }));
    assert_eq!(open.cards(cx), ["OBS Studio, update available", "Music, installed", "Mixer"], "the click opens nothing");
    open.click("get-mixer", cx);
    assert_eq!((open.notices(cx), open.cards(cx).last().map(|card| &**card)), (1, Some("Mixer")));
    assert!(open.shows("get-mixer", cx));
}

#[gpui_kit::test]
fn every_update_is_installed_though_one_fails(cx: &mut TestAppContext) {
    let old = |id: &str, name: &str| json!({ "manifest": { "id": id, "name": name, "version": "0.9.0.0" } });
    let open = store(cx, Fake { broken: vec!["com.mixer".into()], ..Default::default() });
    open.fake.borrow_mut().plugins.extend([old("music", "Music"), old("mixer", "Mixer")]);
    open.hear(Event::PluginCatalogChanged, cx);
    assert_eq!(open.label_of("Updates", cx).as_deref(), Some("Updates, 3"));
    open.click("Updates", cx);
    assert_eq!(open.cards(cx), ["Mixer, update available", "Music, update available", "OBS Studio, update available"]);
    open.wanted();
    open.click("update-all", cx);
    let update = |id: &str| Request::InstallRegistryPlugin { uuid: format!("com.{id}") };
    assert_eq!(open.wanted(), [update("mixer"), update("music"), update("obs")]);
    assert_eq!((open.cards(cx), open.notices(cx)), (vec!["Mixer, update available".to_owned()], 1));
    open.fake.borrow_mut().broken.clear();
    open.click("get-mixer", cx);
    assert_eq!((open.cards(cx), open.label_of("Updates", cx)), (vec![], Some("Updates".into())));
}

#[gpui_kit::test]
fn without_the_registry_the_installed_plugins_are_there(cx: &mut TestAppContext) {
    let open = store(cx, Fake { offline: true, ..Default::default() });
    assert!(open.shows("store-failed", cx));
    assert_eq!(open.installed(cx), ["Lights", "OBS Studio"]);
    open.fake.borrow_mut().offline = false;
    open.click("retry", cx);
    assert!(!open.shows("store-failed", cx) && open.cards(cx).len() == 3);
}

#[gpui_kit::test]
fn a_community_plugin_is_installed_after_a_question(cx: &mut TestAppContext) {
    let open = store(cx, Fake::default());
    assert!(!open.wanted().contains(&Request::FetchOpenactionCatalogue {}), "nobody has looked at it");
    open.click("Community", cx);
    assert_eq!(open.wanted(), [Request::FetchOpenactionCatalogue {}]);
    assert_eq!(open.cards(cx), ["Counter", "Music"]);
    open.click("get-counter", cx);
    open.press("enter", cx);
    assert_eq!(open.wanted(), [], "Cancel is what Enter means there");
    open.later(1, cx);
    open.click("card-counter", cx);
    open.click("get", cx);
    open.click("ok", cx);
    open.later(1, cx);
    let own = Request::GetPluginReadme { plugin_id: "counter".into() };
    assert_eq!(open.wanted(), [Request::InstallOpenactionPlugin { uuid: "com.counter".into() }, own]);
    assert!(open.shows("remove", cx) && !open.shows("get", cx));
    // The question has faded out by then.
    open.later(1, cx);
    open.press("escape", cx);
    assert_eq!(open.cards(cx), ["> Counter, installed", "Music"], "back where it was");
    // The registry has this one too, and what it has was looked at.
    open.click("get-music", cx);
    assert_eq!(open.wanted().last(), Some(&Request::InstallRegistryPlugin { uuid: "com.music".into() }));
    open.press("enter", cx);
    assert_eq!(open.label_of("open-plugin", cx).as_deref(), Some("Music"), "the keyboard is on the card whose button it was");
}

#[gpui_kit::test]
fn who_makes_plugins_can_add_their_own(cx: &mut TestAppContext) {
    let open = store(cx, Fake::default());
    assert!(!open.shows("add-plugin", cx));
    open.hear(Event::SettingsChanged(json!({ "developer_mode": true })), cx);
    let add = |keys: &str, cx: &mut TestAppContext| {
        open.click("add-plugin", cx);
        open.press(keys, cx);
        open.later(1, cx);
    };
    open.wanted();
    add("down enter", cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories);
        Some(vec!["/tmp/mine.ndplugin".into()])
    });
    open.later(1, cx);
    let own = || Request::GetPluginReadme { plugin_id: "mine".into() };
    assert_eq!(open.wanted(), [Request::InstallPlugin { bundle_path: "/tmp/mine.ndplugin".into() }, own()]);
    assert_eq!(open.label_of("open-plugin", cx).as_deref(), Some("/tmp/mine.ndplugin"), "it is shown at once");
    add("down down enter", cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec!["/tmp/mine".into()])
    });
    open.later(1, cx);
    assert_eq!(open.wanted(), [Request::LoadUnpackedPlugin { path: "/tmp/mine".into() }, own()]);
    open.fake.borrow_mut().refuses = Some("it is no plugin".into());
    add("down enter", cx);
    cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/cat.png".into()]));
    open.later(1, cx);
    assert_eq!(open.notices(cx), 1);
    assert!(open.shows("plugin-mine", cx));
}
