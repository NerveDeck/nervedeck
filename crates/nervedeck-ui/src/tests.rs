//! The window with a made-up engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, WindowOptions};
use nervedeck_api::{Event, Outcome, ProfileEntry, Request};
use nervedeck_core::deck;
use nervedeck_core::deck_view::ViewState;
use nervedeck_core::profile_types::{self, Control, LayoutDecl, ProfileType};
use serde_json::{json, Value};

use crate::frame::{self, Frame};
use crate::profiles::{lines, Line};

/// The engine's own layouts and one with keys, a display strip and dials.
fn layouts() -> Vec<ProfileType> {
    let matrix = vec![vec![Control::Key; 4], vec![Control::Key; 4], vec![Control::Strip; 4], vec![Control::Dial; 4]];
    profile_types::set_plugin_types("test", &[LayoutDecl { id: "plus".into(), label: "Plus".into(), matrix, screen: None, strip: None }]);
    profile_types::all()
}

fn key(id: &str, icon: &str) -> Value {
    json!({ "id": id, "label": id, "icon": icon, "kind": { "type": "key" } })
}

/// Something that holds cells: the profile's `slices`, or those of a folder or a dial.
fn cells(filled: Vec<(usize, Value)>) -> Value {
    let mut cells: Vec<Value> = (0..filled.iter().map(|(n, _)| n + 1).max().unwrap_or(0)).map(|_| json!({ "id": "", "kind": { "type": "empty" } })).collect();
    filled.into_iter().for_each(|(n, cell)| cells[n] = cell);
    json!(cells)
}

fn folder(id: &str, mut filled: Vec<(usize, Value)>) -> Value {
    filled.push((0, json!({ "id": format!("{id}-back"), "label": "Back", "icon": "arrow-left", "kind": { "type": "back" } })));
    json!({ "id": id, "label": id, "icon": "folder", "kind": { "type": "folder", "slices": cells(filled) } })
}

fn dial(id: &str, layout: &str, actions: &[&str]) -> Value {
    let action = |(n, id): (usize, &&str)| (n, json!({ "id": id, "label": id, "icon": "sun", "kind": { "type": "dial", "min": 0, "max": 10 } }));
    json!({ "id": id, "label": "", "kind": { "type": "dial_slot", "layout": layout, "slices": cells(actions.iter().enumerate().map(action).collect()) } })
}

fn profile(id: &str, name: &str, layout: &str, tags: &[&str], filled: Vec<(usize, Value)>) -> Value {
    json!({ "id": id, "name": name, "icon": "mic", "type": layout, "tags": tags, "show_labels": true, "slices": cells(filled) })
}

fn profiles() -> Vec<Value> {
    let plus = vec![(1, key("Lock", "lock")), (2, folder("Lights", vec![(9, dial("Lamps", "stack", &["Desk", "Wall"]))])), (8, dial("Sound", "single", &["Volume"])), (10, dial("Rooms", "stack", &["Hall", "Attic"]))];
    vec![
        profile("ring", "Quick actions", "radial", &["Work"], vec![(0, key("Play", "play")), (2, folder("Files", vec![(1, key("Home", "house"))]))]),
        profile("day", "Everyday", "grid", &[], vec![(0, key("Mute", "mic-off")), (1, folder("More", vec![(1, key("Mail", "mail")), (9, key("Chat", "message-circle"))])), (9, key("Clip", "scissors"))]),
        profile("gone", "Hardware", "com.example.gone:keys", &[], Vec::new()),
        profile("code", "Coding", "grid", &["work"], vec![(3, key("Build", "hammer"))]),
        profile("plus", "Studio", "test:plus", &[], plus),
    ]
}

fn index(profiles: &[Value]) -> Value {
    deck::deck_index(&json!({ "deck_profiles": profiles }))
}

fn shown(search: &str) -> Vec<String> {
    let list: Vec<ProfileEntry> = serde_json::from_value(index(&profiles())["profiles"].take()).unwrap();
    let types = layouts();
    let line = |line| match line {
        Line::Layout(name) => format!("# {name}"),
        Line::Profile(profile) => profile.id.clone(),
    };
    lines(&types, &list, search).into_iter().map(line).collect()
}

#[test]
fn profiles_are_listed_under_their_layouts() {
    assert_eq!(shown(""), ["# Grid", "day", "code", "# Radial", "ring", "# Plus", "plus", "# Plugin missing", "gone"]);
    assert_eq!(shown("WORK"), ["# Grid", "code", "# Radial", "ring"], "by tag");
    assert_eq!(shown(" work  cod "), ["# Grid", "code"], "every word");
    assert_eq!(shown("radial"), ["# Radial", "ring"], "by layout");
    assert_eq!(shown("nothing"), Vec::<String>::new());
}

type Then = Box<dyn FnOnce(Outcome) + Send>;

/// The engine's side. It keeps to the rules of the real one, which are the core's.
#[derive(Default)]
struct Fake {
    doc: Value,
    /// Every request, oldest first.
    asked: Vec<Request>,
    /// Keep the answers back until they are let go.
    hold: bool,
    held: Vec<(Then, Outcome)>,
    /// The canvases: what each shows, and how often that was said.
    views: HashMap<String, (ViewState, u64)>,
}

impl Fake {
    fn view(&mut self, client: &str) -> Value {
        let (state, rev) = self.views.get_mut(client).unwrap();
        *rev += 1;
        let mut view = json!(state.view(&self.doc, *rev, &|_| None));
        for tile in view["tiles"].as_array_mut().unwrap() {
            if let Some(icon) = tile["icon"].as_str() {
                tile["icon"] = json!({ "id": icon, "w": 1, "h": 1, "frames": 1 });
            }
        }
        view
    }

    fn answer(&mut self, request: Request) -> Outcome {
        Ok(match request {
            Request::GetProfileTypes {} => json!(layouts()),
            Request::GetDeckIndex {} => deck::deck_index(&self.doc),
            Request::DeckPreviewOpen { client, profile, container, .. } => {
                let rev = self.views.get(&client).map_or(0, |(_, rev)| *rev);
                self.views.insert(client.clone(), (ViewState::open_preview(&self.doc, &profile, container.as_deref()), rev));
                self.view(&client)
            }
            Request::DeckPreviewClose { client } => {
                self.views.remove(&client);
                Value::Null
            }
            Request::GetIconImage { .. } => json!({ "mime": "image/png", "base64": "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "forever": true }),
            other => return Err(format!("not in this test: {other:?}")),
        })
    }
}

struct Opened {
    window: AnyWindowHandle,
    frame: Entity<Frame>,
    fake: Rc<RefCell<Fake>>,
}

fn window(cx: &mut TestAppContext, settings: Value, profiles: Vec<Value>) -> Opened {
    let fake = Rc::new(RefCell::new(Fake { doc: json!({ "deck_profiles": profiles }), ..Default::default() }));
    layouts();
    let opened = cx.update(|cx| {
        gpui_kit::init(cx);
        frame::init(cx);
        let fake = fake.clone();
        crate::engine::connect(cx, move |request, then| {
            let mut engine = fake.borrow_mut();
            engine.asked.push(request.clone());
            let outcome = engine.answer(request);
            if engine.hold {
                return engine.held.push((then, outcome));
            }
            drop(engine);
            then(outcome);
        });
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| cx.new(|cx| Frame::new(&settings, window, cx)))
    });
    cx.run_until_parked();
    let (window, frame) = cx.foreground_executor().block_test(opened).unwrap();
    cx.run_until_parked();
    Opened { window, frame, fake }
}

impl Opened {
    fn click(&self, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
        self.doing(cx, |window, cx| window.click(id, cx));
    }

    fn double_click(&self, id: (&'static str, usize), cx: &mut TestAppContext) {
        self.click(id, cx);
        self.doing(cx, |window, cx| window.double_click(id, cx));
    }

    fn press(&self, keys: &str, cx: &mut TestAppContext) {
        keys.split(' ').for_each(|key| self.doing(cx, |window, cx| window.press(key, cx)));
    }

    /// Do it with everything drawn, and let what follows from it happen.
    fn doing<T>(&self, cx: &mut TestAppContext, what: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> T) -> T {
        let done = cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                what(window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        done
    }

    fn hear(&self, event: Event, cx: &mut TestAppContext) {
        self.doing(cx, |window, cx| self.frame.update(cx, |frame, cx| frame.hear(event, window, cx)));
    }

    /// The canvas: the filled cells by what is said of them, and the selected one.
    fn canvas(&self, cx: &mut TestAppContext) -> (Vec<(usize, String)>, Option<usize>) {
        self.doing(cx, |window, _| {
            let cells = (0..64).filter_map(|cell| Some((cell, window.try_find(("cell", cell))?)));
            let (mut filled, mut on) = (Vec::new(), Vec::new());
            for (cell, control) in cells {
                on.extend((control.selected() == Some(true)).then_some(cell));
                filled.extend(control.label().filter(|label| *label != "Empty").map(|label| (cell, label.to_string())));
            }
            assert!(on.len() < 2, "{on:?}");
            (filled, on.pop())
        })
    }

    /// What the canvas was asked to show: profile and container.
    fn asked_to_show(&self) -> Vec<(String, Option<String>)> {
        let asked = &mut self.fake.borrow_mut().asked;
        asked.drain(..).filter_map(|request| if let Request::DeckPreviewOpen { profile, container, .. } = request { Some((profile, container)) } else { None }).collect()
    }
}

fn named(cells: &[(usize, &str)]) -> Vec<(usize, String)> {
    cells.iter().map(|(n, name)| (*n, (*name).to_owned())).collect()
}

#[gpui_kit::test]
fn a_profile_is_opened_with_the_mouse_and_the_keyboard(cx: &mut TestAppContext) {
    let Opened { window, .. } = window(cx, json!({}), profiles());
    let open = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            ["day", "code", "ring", "plus", "gone"].into_iter().filter(|id| window.try_find(*id).is_some_and(|row| row.selected() == Some(true))).collect::<Vec<_>>()
        })
        .unwrap()
    };
    assert_eq!(open(cx), ["day"], "the first in the list");
    cx.update_window(window, |_, window, cx| window.click("code", cx)).unwrap();
    assert_eq!(open(cx), ["code"]);
    for (key, opens) in [("down", "ring"), ("down", "plus"), ("down", "gone"), ("down", "gone"), ("home", "day"), ("up", "day"), ("end", "gone"), ("up", "plus")] {
        cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
        assert_eq!(open(cx), [opens], "{key}");
    }
    cx.update_window(window, |_, window, cx| {
        window.click("search", cx);
        window.input("work", cx);
    })
    .unwrap();
    assert_eq!(open(cx), Vec::<&str>::new(), "it isn't in the list");
    cx.update_window(window, |_, window, _| assert!(window.try_find("day").is_none())).unwrap();
}

#[gpui_kit::test]
fn the_open_profile_stays_in_view(cx: &mut TestAppContext) {
    let many: Vec<_> = (0..100).map(|n| profile(&format!("p{n}"), "One of many", "grid", &[], Vec::new())).collect();
    let Opened { window, .. } = window(cx, json!({}), many);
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
    let open = window(cx, json!({ "appearance": "light" }), profiles());
    let mode = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mode);
    let ink = || match open.fake.borrow().asked.iter().rev().find(|request| matches!(request, Request::DeckPreviewOpen { .. })) {
        Some(Request::DeckPreviewOpen { ink, .. }) => u32::from_str_radix(&ink[1..3], 16).unwrap(),
        _ => panic!("nothing is shown"),
    };
    assert_eq!(mode(cx), ThemeMode::Light);
    assert!(ink() < 0x40, "dark icons");
    open.hear(Event::SettingsChanged(json!({ "appearance": "dark" })), cx);
    assert_eq!(mode(cx), ThemeMode::Dark);
    assert!(ink() > 0xc0, "light icons");

    open.fake.borrow_mut().asked.clear();
    open.hear(Event::PluginCatalogChanged, cx);
    assert_eq!(open.fake.borrow().asked, [Request::GetProfileTypes {}, Request::GetDeckIndex {}], "a plugin may have brought a layout");
}

#[gpui_kit::test]
fn the_number_keys_change_the_page(cx: &mut TestAppContext) {
    let Opened { window, .. } = window(cx, json!({}), profiles());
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

#[gpui_kit::test]
fn the_canvas_shows_the_profile_and_goes_into_its_folders(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let day = named(&[(0, "Mute, Key"), (1, "More, Folder"), (9, "Clip, Key")]);
    assert_eq!(open.canvas(cx), (day.clone(), Some(0)));
    open.click(("cell", 1usize), cx);
    assert_eq!(open.canvas(cx), (day.clone(), Some(1)), "one click selects");
    open.double_click(("cell", 1), cx);
    let more = named(&[(0, "Back"), (1, "Mail, Key"), (9, "Chat, Key")]);
    assert_eq!(open.canvas(cx), (more.clone(), Some(1)), "the first action, not Back");
    // Out again, and the second click of an impatient hand doesn't go into the next thing.
    open.double_click(("cell", 0), cx);
    assert_eq!(open.canvas(cx), (day.clone(), Some(0)));
    open.double_click(("cell", 1), cx);
    open.click(("crumb", 0usize), cx);
    assert_eq!(open.canvas(cx), (day.clone(), Some(1)), "back on the folder");

    // The keyboard.
    open.press("enter down", cx);
    assert_eq!(open.canvas(cx), (more, Some(9)));
    open.press("escape", cx);
    assert_eq!(open.canvas(cx), (day, Some(1)));
    open.press("escape right down left", cx);
    assert_eq!(open.canvas(cx).1, Some(9));
    open.press("left", cx);
    assert_eq!(open.canvas(cx).1, Some(8), "an empty cell too");
    open.asked_to_show();
    open.click("code", cx);
    assert_eq!((open.canvas(cx), open.asked_to_show()), ((named(&[(3, "Build, Key")]), Some(3)), vec![("code".to_owned(), None)]));
}

#[gpui_kit::test]
fn every_layout_is_drawn_in_the_room_there_is(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    for (id, controls) in [("day", 64), ("ring", 8), ("plus", 12), ("gone", 64)] {
        open.click(id, cx);
        open.doing(cx, |window, _| {
            let room = window.find("canvas").bounds();
            let all: Vec<_> = (0..64usize).filter_map(|cell| window.try_find(("cell", cell))).map(|control| control.bounds()).collect();
            assert_eq!(all.len(), controls, "{id}");
            for (n, control) in all.iter().enumerate() {
                assert!(room.contains(&control.origin) && room.contains(&control.bottom_right()), "{id}: {control:?} of {room:?}");
                assert!(all[n + 1..].iter().all(|other| !control.intersects(other)), "{id}: {control:?} is on another");
            }
        });
    }
}

#[gpui_kit::test]
fn a_dial_with_several_actions_is_opened(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("plus", cx);
    let (all, _) = open.canvas(cx);
    assert_eq!(all, named(&[(1, "Lock, Key"), (2, "Lights, Folder"), (8, "Volume, Dial"), (10, "Hall, Dial")]));
    open.click(("cell", 8usize), cx);
    open.asked_to_show();
    open.press("enter", cx);
    assert_eq!(open.asked_to_show(), [], "a dial with one action has nothing inside");
    // By the display above it.
    open.double_click(("display", 10), cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Hall, Dial"), (1, "Attic, Dial")]), Some(0)));
    open.press("escape", cx);
    assert_eq!(open.canvas(cx), (all, Some(10)));
    // One in a folder.
    open.click(("cell", 2usize), cx);
    open.press("enter enter", cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Desk, Dial"), (1, "Wall, Dial")]), Some(0)));
    open.press("escape escape", cx);
    assert_eq!(open.canvas(cx).1, Some(2));
}

#[gpui_kit::test]
fn what_is_late_or_of_another_place_is_not_shown(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let code = named(&[(3, "Build, Key")]);
    // The answers come in the wrong order.
    open.fake.borrow_mut().hold = true;
    open.click("plus", cx);
    open.click("code", cx);
    let held = std::mem::take(&mut open.fake.borrow_mut().held);
    held.into_iter().rev().for_each(|(then, outcome)| then(outcome));
    cx.run_until_parked();
    open.fake.borrow_mut().hold = false;
    assert_eq!(open.canvas(cx).0, code);

    // A change is heard of before the answer that says how it was.
    open.click("day", cx);
    open.fake.borrow_mut().hold = true;
    open.click("code", cx);
    let client = open.fake.borrow().views.keys().next().unwrap().clone();
    open.fake.borrow_mut().doc["deck_profiles"][3]["slices"][3]["label"] = json!("Test");
    let view = open.fake.borrow_mut().view(&client);
    open.hear(Event::DeckPreview { client: client.clone(), view }, cx);
    let held = std::mem::take(&mut open.fake.borrow_mut().held);
    held.into_iter().for_each(|(then, outcome)| then(outcome));
    cx.run_until_parked();
    open.fake.borrow_mut().hold = false;
    let test = named(&[(3, "Test, Key")]);
    assert_eq!(open.canvas(cx).0, test);

    // On another page there is no canvas, and what was said to it before counts for nothing.
    let old = open.fake.borrow_mut().view(&client);
    let key = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    open.press(&format!("{key}-2"), cx);
    assert!(open.fake.borrow().views.is_empty());
    open.press(&format!("{key}-1"), cx);
    open.fake.borrow_mut().doc["deck_profiles"][3]["slices"][3]["label"] = json!("Ship");
    open.hear(Event::DeckPreview { client: client.clone(), view: old }, cx);
    let client = open.fake.borrow().views.keys().next().unwrap().clone();
    let view = open.fake.borrow_mut().view(&client);
    open.hear(Event::DeckPreview { client, view }, cx);
    assert_eq!(open.canvas(cx).0, named(&[(3, "Ship, Key")]));
}
