//! The window with a made-up engine.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, WindowOptions};
use nervedeck_api::{DeckIndex, Event, ProfileEntry, Request};
use nervedeck_core::profile_types::{ProfileType, Shape};
use serde_json::{json, Value};

use crate::frame::{self, Frame};
use crate::profiles::{lines, Line};

fn layout(id: &str, label: &str) -> ProfileType {
    let shape = (id == "radial").then_some(Shape::Ring);
    ProfileType { id: id.into(), label: label.into(), kinds: Vec::new(), grid: None, matrix: Vec::new(), shape, screen: None, strip: None, plugin: None }
}

fn layouts() -> Vec<ProfileType> {
    vec![layout("grid", "Grid"), layout("radial", "Radial")]
}

fn profile(id: &str, name: &str, layout: &str, tags: &[&str]) -> ProfileEntry {
    ProfileEntry { id: id.into(), name: Some(name.into()), icon: Some("mic".into()), layout: layout.into(), tags: tags.iter().map(|t| (*t).into()).collect() }
}

fn profiles() -> Vec<ProfileEntry> {
    vec![
        profile("ring", "Quick actions", "radial", &["Work"]),
        profile("day", "Everyday", "grid", &[]),
        profile("gone", "Hardware", "com.example.gone:keys", &[]),
        profile("code", "Coding", "grid", &["work"]),
    ]
}

fn shown(search: &str) -> Vec<String> {
    let (types, list) = (layouts(), profiles());
    let line = |line| match line {
        Line::Layout(name) => format!("# {name}"),
        Line::Profile(profile) => profile.id.clone(),
    };
    lines(&types, &list, search).into_iter().map(line).collect()
}

#[test]
fn profiles_are_listed_under_their_layouts() {
    assert_eq!(shown(""), ["# Grid", "day", "code", "# Radial", "ring", "# Plugin missing", "gone"]);
    assert_eq!(shown("WORK"), ["# Grid", "code", "# Radial", "ring"], "by tag");
    assert_eq!(shown(" work  cod "), ["# Grid", "code"], "every word");
    assert_eq!(shown("radial"), ["# Radial", "ring"], "by layout");
    assert_eq!(shown("nothing"), Vec::<String>::new());
}

/// The window, and what it asked the engine.
fn window(cx: &mut TestAppContext, settings: Value, profiles: Vec<ProfileEntry>) -> (AnyWindowHandle, Entity<Frame>, Rc<RefCell<Vec<Request>>>) {
    let asked = Rc::new(RefCell::new(Vec::new()));
    let opened = cx.update(|cx| {
        gpui_kit::init(cx);
        frame::init(cx);
        let asked = asked.clone();
        crate::engine::connect(cx, move |request, then| {
            asked.borrow_mut().push(request.clone());
            then(match request {
                Request::GetProfileTypes {} => Ok(json!(layouts())),
                Request::GetDeckIndex {} => Ok(json!(DeckIndex { profiles: profiles.clone() })),
                other => Err(format!("not in this test: {other:?}")),
            });
        });
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| cx.new(|cx| Frame::new(&settings, window, cx)))
    });
    cx.run_until_parked();
    let (window, frame) = cx.foreground_executor().block_test(opened).unwrap();
    cx.run_until_parked();
    (window, frame, asked)
}

#[gpui_kit::test]
fn a_profile_is_opened_with_the_mouse_and_the_keyboard(cx: &mut TestAppContext) {
    let (window, _, _) = window(cx, json!({}), profiles());
    let open = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            ["day", "code", "ring", "gone"].into_iter().filter(|id| window.try_find(*id).is_some_and(|row| row.selected() == Some(true))).collect::<Vec<_>>()
        })
        .unwrap()
    };
    assert_eq!(open(cx), ["day"], "the first in the list");
    cx.update_window(window, |_, window, cx| window.click("code", cx)).unwrap();
    assert_eq!(open(cx), ["code"]);
    for (key, opens) in [("down", "ring"), ("down", "gone"), ("down", "gone"), ("home", "day"), ("up", "day"), ("end", "gone"), ("up", "ring")] {
        cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
        assert_eq!(open(cx), [opens], "{key}");
    }
    cx.update_window(window, |_, window, cx| {
        window.click("search", cx);
        window.input("work", cx);
    })
    .unwrap();
    assert_eq!(open(cx), ["ring"], "it stays open");
    cx.update_window(window, |_, window, _| assert!(window.try_find("day").is_none())).unwrap();
}

#[gpui_kit::test]
fn the_open_profile_stays_in_view(cx: &mut TestAppContext) {
    let many: Vec<_> = (0..100).map(|n| profile(&format!("p{n}"), "One of many", "grid", &[])).collect();
    let (window, _, _) = window(cx, json!({}), many);
    cx.update_window(window, |_, window, cx| window.click("p1", cx)).unwrap();
    let mut press = |key, row: &str| {
        cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let (row, list) = (window.find(row.to_owned()).bounds(), window.viewport_size());
            assert!(row.top() >= gpui_kit::px(0.) && row.bottom() <= list.height, "{key}: {row:?} of {list:?}");
            row.top()
        })
        .unwrap()
    };
    let end = press("end", "p99");
    assert!(press("up", "p98") < end, "the list stays where it is while the profile is in view");
    press("home", "p0");
}

#[gpui_kit::test]
fn the_window_follows_the_engine(cx: &mut TestAppContext) {
    let (window, frame, asked) = window(cx, json!({ "appearance": "light" }), profiles());
    let mode = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mode);
    assert_eq!(mode(cx), ThemeMode::Light);
    let hear = |event, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| frame.update(cx, |frame, cx| frame.hear(event, window, cx))).unwrap();
        cx.run_until_parked();
    };
    hear(Event::SettingsChanged(json!({ "appearance": "dark" })), cx);
    assert_eq!(mode(cx), ThemeMode::Dark);

    asked.borrow_mut().clear();
    hear(Event::PluginCatalogChanged, cx);
    assert_eq!(*asked.borrow(), [Request::GetProfileTypes {}, Request::GetDeckIndex {}], "a plugin may have brought a layout");
}

#[gpui_kit::test]
fn the_number_keys_change_the_page(cx: &mut TestAppContext) {
    let (window, _, _) = window(cx, json!({}), profiles());
    let key = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    for (number, list) in [(2, false), (1, true), (3, false), (3, false), (1, true)] {
        cx.update_window(window, |_, window, cx| {
            window.press(&format!("{key}-{number}"), cx);
            window.render_frame(cx);
            assert_eq!(window.try_find("day").is_some(), list, "{number}");
        })
        .unwrap();
    }
}
