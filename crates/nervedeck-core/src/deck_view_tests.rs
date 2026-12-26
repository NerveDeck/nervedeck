//! The cases of the JS copies this replaces (host `actions.js` / `deck.js` / `soleAction.js` /
//! `typeBadge.js`, phone `sliceView.js` / `deck.js` / `profiles.js`) plus the view rules.

use super::*;
use serde_json::json;

fn rt(state: Option<&str>) -> SliceRuntime {
    SliceRuntime { state: state.map(str::to_owned), ..Default::default() }
}

fn none(_: &str) -> Option<SliceRuntime> {
    None
}

fn no_error(_: &str) -> bool {
    false
}

fn empty(id: &str) -> Value {
    json!({ "id": id, "label": "", "kind": { "type": "empty" } })
}

/// A 64-cell grid with `placed` at their indices.
fn grid(prefix: &str, placed: &[(usize, Value)]) -> Vec<Value> {
    let mut g: Vec<Value> = (0..64).map(|i| empty(&format!("{prefix}-e{i}"))).collect();
    for (i, v) in placed {
        g[*i] = v.clone();
    }
    g
}

fn slider(id: &str, axis: &str, length: u64) -> Value {
    json!({ "id": id, "label": "Vol", "icon": "volume-2", "kind": { "type": "slider", "min": 0, "max": 100, "span": { "axis": axis, "length": length } } })
}

#[test]
fn a_runtime_push_wins_and_a_bare_file_is_the_plugins() {
    let b = json!({ "id": "b", "label": "Song", "icon": "music", "kind": { "type": "key", "plugin": "spotify" } });
    let push = SliceRuntime { label: Some("Now".into()), icon: Some(Arc::from("cover.png")), error: Some("x".into()), ..Default::default() };
    let v = resolve_slice_view(&b, Some(&push));
    assert_eq!((v.label.as_str(), v.icon.as_deref(), v.error.as_deref()), ("Now", Some("spotify/cover.png"), Some("x")));
    let data = SliceRuntime { icon: Some(Arc::from("data:image/png;base64,AA")), ..Default::default() };
    assert_eq!(resolve_slice_view(&b, Some(&data)).icon.as_deref(), Some("data:image/png;base64,AA"));
    assert_eq!(qualify_icon(Some("p"), "icon:lucide/mic").as_deref(), Some("mic"));
    assert_eq!(qualify_icon(Some("p"), "icon:other"), None);
}

#[test]
fn badges_mark_only_what_does_not_read_as_a_key() {
    for t in ["key", "dial", "multi", "empty", "back", ""] {
        assert_eq!(type_badge(t), None);
    }
    for t in ["folder", "link"] {
        assert_eq!(type_badge(t), Some(t));
    }
}

#[test]
fn titles_follow_the_tile_switch_else_show_labels() {
    let g = grid("p", &[
        (0, json!({ "id": "a", "label": "A", "kind": { "type": "key" } })),
        (1, json!({ "id": "b", "label": "B", "show_title": true, "kind": { "type": "key" } })),
        (2, json!({ "id": "c", "label": "C", "show_title": false, "kind": { "type": "folder", "slices": [] } })),
    ]);
    let off = grid_tiles(&g, 1, 3, false, &none, None);
    assert_eq!(off.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["", "B", ""]);
    let on = grid_tiles(&g, 1, 3, true, &none, None);
    assert_eq!(on.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["A", "B", ""]);
    assert_eq!(on[2].badge, Some("folder"));
}

#[test]
fn a_title_is_shown_as_written_or_as_the_plugin_pushed_it() {
    let b = json!({ "id": "b", "label": "5 Hour {0}", "kind": { "type": "key" } });
    assert_eq!(resolve_slice_view(&b, None).label, "5 Hour {0}", "the host does not process a title");
    let push = SliceRuntime { label: Some("5H 80%".into()), ..Default::default() };
    assert_eq!(resolve_slice_view(&b, Some(&push)).label, "5H 80%");
    let number = SliceRuntime { state: Some("42".into()), ..Default::default() };
    assert_eq!(resolve_slice_view(&b, Some(&number)).label, "5 Hour {0}", "a state is never put in a title");
}

// ── The view state ───────────────────────────────────────────────────────────

fn doc() -> Value {
    let folder = json!({ "id": "f", "label": "Folder", "kind": { "type": "folder", "slices": grid("f", &[
        (0, json!({ "id": "f-back", "label": "Back", "icon": "arrow-left", "kind": { "type": "back" } })),
        (1, json!({ "id": "f-b", "label": "In", "kind": { "type": "key" } })),
    ]) } });
    json!({
        "device_default": "p2",
        "deck_profiles": [
            { "id": "p1", "name": "One", "icon": "star", "slices": grid("p1", &[
                (0, json!({ "id": "b", "label": "Run", "kind": { "type": "key" } })),
                (1, folder),
                (2, json!({ "id": "l", "label": "Go", "kind": { "type": "link", "profile_id": "p2" } })),
                (3, json!({ "id": "h", "label": "Hold", "kind": { "type": "key" } })),
            ]) },
            { "id": "p2", "name": "Two", "slices": grid("p2", &[]) },
            { "id": "p3", "name": "Inline", "slices": grid("p3", &[]) },
        ],
    })
}

#[test]
fn opening_picks_lock_then_memory_then_auto_then_default() {
    let d = doc();
    assert_eq!(ViewState::open(&d, None, None, None, 4, 4).profile.as_deref(), Some("p2"));
    assert_eq!(ViewState::open(&d, None, None, Some("p1"), 4, 4).profile.as_deref(), Some("p1"));
    let left = ViewState { profile: Some("p2".into()), auto_seen: Some("p1".into()), ..Default::default() };
    // The pick hasn't moved since it was left: where it was.
    assert_eq!(ViewState::open(&d, Some(left.clone()), None, Some("p1"), 4, 4).profile.as_deref(), Some("p2"));
    // It moved: the new pick.
    assert_eq!(ViewState::open(&d, Some(left), None, Some("p3"), 4, 4).profile.as_deref(), Some("p3"));
    let locked = ViewState::open(&d, None, Some("p1"), Some("p3"), 4, 4);
    assert!(locked.locked);
    assert_eq!(locked.profile.as_deref(), Some("p1"));
    assert!(!ViewState::open(&d, None, Some("gone"), None, 4, 4).locked);
}

#[test]
fn presses_run_open_folders_follow_links_and_clear_errors() {
    let d = doc();
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&d, Intent::Press("b".into()), &no_error),
        Effect::Execute { profile: "p1".into(), slice: "b".into(), trigger: "press", value: None });
    assert_eq!(s.apply(&d, Intent::Press("b".into()), &|id| id == "b"), Effect::ClearError("b".into()));
    // A key can be pressed and released on its own: the plugin hears `keyDown` and `keyUp`.
    assert!(matches!(s.apply(&d, Intent::KeyDown("h".into()), &no_error), Effect::Execute { trigger: "down", .. }));
    assert_eq!(s.apply(&d, Intent::KeyDown("h".into()), &|_| true), Effect::ClearError("h".into()));
    assert!(matches!(s.apply(&d, Intent::KeyUp("h".into()), &|_| true), Effect::Execute { trigger: "up", .. }));

    assert_eq!(s.apply(&d, Intent::Press("f".into()), &no_error), Effect::Changed);
    let v = s.view(&d, 1, &none);
    assert!(v.back);
    assert_eq!(v.folder.as_deref(), Some("f"));
    assert_eq!(v.tiles[1].title, "");
    // Inside the folder its button runs against the root profile.
    assert!(matches!(s.apply(&d, Intent::Press("f-b".into()), &no_error), Effect::Execute { ref profile, .. } if profile == "p1"));
    assert_eq!(s.apply(&d, Intent::Press("f-back".into()), &no_error), Effect::Changed);
    assert!(s.folder.is_none());

    assert_eq!(s.apply(&d, Intent::Press("l".into()), &no_error), Effect::Changed);
    assert_eq!(s.profile.as_deref(), Some("p2"));
}

#[test]
fn a_lock_refuses_every_profile_change() {
    let d = doc();
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&d, Intent::SetLock(true), &no_error), Effect::Changed);
    assert_eq!(s.apply(&d, Intent::Press("l".into()), &no_error), Effect::Refused { reason: "locked", tile: Some("l".into()) });
    assert_eq!(s.apply(&d, Intent::Swipe(1), &no_error), Effect::Refused { reason: "locked", tile: None });
    assert_eq!(s.apply(&d, Intent::SelectProfile("p3".into()), &no_error), Effect::Refused { reason: "locked", tile: None });
    assert!(!s.follow_auto(&d, Some("p2")));
    assert_eq!(s.profile.as_deref(), Some("p1"));
    s.apply(&d, Intent::SetLock(false), &no_error);
    assert!(s.follow_auto(&d, Some("p3")));
    assert_eq!(s.profile.as_deref(), Some("p3"));
}

#[test]
fn swipes_go_back_first_then_page_through_profiles() {
    let d = doc();
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    s.apply(&d, Intent::Press("f".into()), &no_error);
    assert_eq!(s.apply(&d, Intent::Swipe(-1), &no_error), Effect::Changed);
    assert!(s.folder.is_none());
    assert_eq!(s.profile.as_deref(), Some("p1"));
    s.apply(&d, Intent::Swipe(-1), &no_error);
    assert_eq!(s.profile.as_deref(), Some("p3"), "wraps around");
    s.apply(&d, Intent::Swipe(1), &no_error);
    assert_eq!(s.profile.as_deref(), Some("p1"));
}

#[test]
fn reconcile_follows_removed_profiles_and_folders() {
    let mut d = doc();
    let mut s = ViewState::open(&d, None, Some("p1"), None, 4, 4);
    s.apply(&d, Intent::Press("f".into()), &no_error);
    d["deck_profiles"][0]["slices"][1] = empty("gone");
    s.reconcile(&d);
    assert!(s.folder.is_none());
    d["deck_profiles"].as_array_mut().unwrap().remove(0);
    s.reconcile(&d);
    assert_eq!(s.profile.as_deref(), Some("p2"));
    assert!(!s.locked);
}

#[test]
fn a_patch_only_when_the_layout_holds() {
    let d = doc();
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let a = s.view(&d, 1, &none);
    let b = s.view(&d, 2, &|id: &str| (id == "b").then(|| SliceRuntime { error: Some("boom".into()), ..Default::default() }));
    assert!(same_layout(&a, &b));
    assert_eq!(changed_tiles(&a, &b).iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["b"]);
    let mut moved = s.clone();
    moved.apply(&d, Intent::Swipe(1), &no_error);
    assert!(!same_layout(&a, &moved.view(&d, 3, &none)));
}

#[test]
fn intents_from_params() {
    assert_eq!(Intent::from_params(&json!({ "intent": "swipe", "dir": -1 })).unwrap(), Intent::Swipe(-1));
    assert_eq!(Intent::from_params(&json!({ "intent": "set_size", "cols": 20, "rows": 0 })).unwrap(), Intent::SetSize { cols: 8, rows: 1 });
    assert!(Intent::from_params(&json!({ "intent": "slider_set", "tile": "x" })).is_err());
    assert!(Intent::from_params(&json!({ "intent": "?" })).is_err());
}

#[test]
fn leaving_the_auto_pick_goes_back_to_the_device_default() {
    let d = doc(); // the device default is p2
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.profile.as_deref(), Some("p1"));
    // The window changed to one no rule matches: back to the default.
    assert!(s.follow_auto(&d, None));
    assert_eq!(s.profile.as_deref(), Some("p2"));
    assert!(!s.follow_auto(&d, None), "nothing moved");
    // A pick this device doesn't have counts as no pick.
    assert!(s.follow_auto(&d, Some("p1")));
    assert_eq!(s.profile.as_deref(), Some("p1"));
    assert!(s.follow_auto(&d, Some("nope")), "a pick this device lacks sends it to its default");
    assert_eq!(s.profile.as_deref(), Some("p2"));
    // A locked view stays.
    let mut l = ViewState::open(&d, None, Some("p1"), None, 4, 4);
    assert!(!l.follow_auto(&d, Some("p3")));
    assert_eq!(l.profile.as_deref(), Some("p1"));
    // Coming back after the pick moved to nothing: the default, not where it was left.
    let left = ViewState { profile: Some("p1".into()), auto_seen: Some("p1".into()), ..Default::default() };
    assert_eq!(ViewState::open(&d, Some(left), None, None, 4, 4).profile.as_deref(), Some("p2"));
}

// ── Profile types: what a type supports, and dials ──────────────────────────

fn dial(id: &str) -> Value {
    json!({ "id": id, "label": "Counter", "icon": "gauge", "kind": { "type": "dial", "plugin": "p", "action_type": "counter" } })
}

fn typed_doc(profile_type: &str, placed: &[(usize, Value)]) -> Value {
    json!({ "deck_profiles": [{ "id": "p1", "name": "P", "type": profile_type, "slices": grid("p1", placed) }] })
}

#[test]
fn a_dial_turn_runs_left_or_right_with_its_ticks_and_the_press_runs() {
    let d = typed_doc("radial", &[(0, dial("d0")), (1, dial("d1"))]);
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&d, Intent::DialTurn("d0".into(), 3), &no_error),
        Effect::Execute { profile: "p1".into(), slice: "d0".into(), trigger: "right", value: Some(3.0) });
    assert_eq!(s.apply(&d, Intent::DialTurn("d1".into(), -2), &no_error),
        Effect::Execute { profile: "p1".into(), slice: "d1".into(), trigger: "left", value: Some(2.0) });
    assert_eq!(s.apply(&d, Intent::Press("d0".into()), &no_error),
        Effect::Execute { profile: "p1".into(), slice: "d0".into(), trigger: "press", value: None });
    // A dial with an error shows it; a turn doesn't run over it.
    assert_eq!(s.apply(&d, Intent::DialTurn("d0".into(), 1), &|_| true), Effect::None);
    // Nothing else turns: a missing tile, an empty cell.
    assert_eq!(s.apply(&d, Intent::DialTurn("nope".into(), 1), &no_error), Effect::None);
    assert_eq!(s.apply(&d, Intent::DialTurn("p1-e5".into(), 1), &no_error), Effect::None);
}

#[test]
fn a_dial_does_nothing_on_a_grid() {
    let on_grid = typed_doc("grid", &[(0, dial("d0"))]);
    let mut s = ViewState::open(&on_grid, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&on_grid, Intent::DialTurn("d0".into(), 1), &no_error), Effect::None);
    assert_eq!(s.apply(&on_grid, Intent::Press("d0".into()), &no_error), Effect::None);
    assert_eq!(s.view(&on_grid, 1, &none).tiles[0].kind, "empty", "an unsupported item shows as an empty tile");
}

#[test]
fn an_unsupported_item_stays_in_the_file_and_comes_back_with_the_type() {
    let mut d = typed_doc("radial", &[(0, dial("d"))]);
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.view(&d, 1, &none).tiles[0].kind, "dial");
    d["deck_profiles"][0]["type"] = json!("grid");
    assert_eq!(s.view(&d, 2, &none).tiles[0].kind, "empty", "a grid (a phone) has only keys");
    assert_eq!(d["deck_profiles"][0]["slices"][0]["id"], "d", "the file is untouched");
    d["deck_profiles"][0]["type"] = json!("radial");
    assert_eq!(s.view(&d, 3, &none).tiles[0].kind, "dial");
}

// ── Dial slots: single, stack, wheel, trigger ───────────────────────────────

fn item(cid: &str, ty: &str) -> Value {
    json!({ "cid": cid, "type": ty, "label": cid.to_uppercase(), "icon": "gauge", "plugin": "p", "action_type": cid })
}

fn slot(id: &str, layout: &str, items: Vec<Value>) -> Value {
    json!({ "id": id, "label": "", "kind": { "type": "dial_slot", "layout": layout, "items": items } })
}

fn run(item_id: &str, ty: &str, trigger: &'static str, value: Option<f64>) -> Effect {
    Effect::ExecuteItem { slice: json!({ "id": item_id, "label": item_id.to_uppercase(), "icon": "gauge", "kind": item(item_id, ty) }), trigger, value }
}

/// A slot in the first cell of the dial row of a device layout (what a hardware deck has).
fn slot_state(s: Value) -> (Value, ViewState) {
    let (d, _) = device_doc("t-slots", &[(8, s)]);
    let st = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    (d, st)
}

/// A raw input of a device's dial `col` (the dial row of its layout), as the plugin sends it.
fn dial_in(event: &str, col: usize, ticks: i32) -> Intent {
    Intent::Input { event: event.into(), region: Some("dials".into()), column: col, row: 0, ticks }
}

#[test]
fn a_single_dial_gets_left_right_and_press() {
    let (d, mut s) = slot_state(slot("s", "single", vec![item("vol", "dial")]));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 2), &no_error), run("vol", "dial", "right", Some(2.0)));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, -1), &no_error), run("vol", "dial", "left", Some(1.0)));
    assert_eq!(s.apply(&d, dial_in("dialDown", 0, 0), &no_error), run("vol", "dial", "down", None));
    assert_eq!(s.apply(&d, dial_in("touchTap", 0, 0), &no_error), run("vol", "dial", "tap", None), "a tap on its strip is its own event");
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 1), &|id| id == "vol"), Effect::ClearError("vol".into()));
    assert_eq!(s.apply(&d, dial_in("dialUp", 0, 0), &no_error), run("vol", "dial", "up", None));
    assert_eq!(s.apply(&d, dial_in("dialUp", 0, 0), &|id| id == "vol"), Effect::None, "a release clears no error");
}

#[test]
fn a_stack_turns_the_dial_in_front_and_a_press_switches_to_the_next() {
    let (d, mut s) = slot_state(slot("s", "stack", vec![item("a", "dial"), item("b", "dial"), item("c", "dial")]));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 1), &no_error), run("a", "dial", "right", Some(1.0)));
    assert_eq!(s.apply(&d, dial_in("touchTap", 0, 0), &no_error), run("a", "dial", "tap", None), "a tap reaches the dial in front");
    assert_eq!(s.apply(&d, dial_in("dialDown", 0, 0), &no_error), Effect::Changed, "the host moved what is in front");
    assert_eq!(s.apply(&d, dial_in("touchTap", 0, 0), &no_error), run("b", "dial", "tap", None));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, -3), &no_error), run("b", "dial", "left", Some(3.0)));
    s.apply(&d, dial_in("dialDown", 0, 0), &no_error);
    s.apply(&d, dial_in("dialDown", 0, 0), &no_error);
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 1), &no_error), run("a", "dial", "right", Some(1.0)), "and it wraps");
    // The slot's own tile takes no press or turn: only dial events do.
    assert_eq!(s.apply(&d, Intent::Press("s".into()), &no_error), Effect::None);
}

#[test]
fn a_wheel_selects_by_turning_and_a_press_runs_the_selected_key() {
    let (d, mut s) = slot_state(slot("s", "wheel", vec![item("a", "key"), item("b", "key"), item("c", "key")]));
    assert_eq!(s.apply(&d, dial_in("dialDown", 0, 0), &no_error), run("a", "key", "down", None));
    assert_eq!(s.apply(&d, dial_in("dialUp", 0, 0), &no_error), run("a", "key", "up", None));
    assert_eq!(s.apply(&d, dial_in("touchTap", 0, 0), &no_error), run("a", "key", "press", None), "a tap is a press to a key");
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 1), &no_error), Effect::Changed);
    assert_eq!(s.apply(&d, dial_in("dialDown", 0, 0), &no_error), run("b", "key", "down", None));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, -2), &no_error), Effect::Changed);
    assert_eq!(s.apply(&d, dial_in("dialDown", 0, 0), &no_error), run("c", "key", "down", None), "-2 from b wraps to c");
    // The view the device is sent has the selection in front.
    let v = s.view(&d, 1, &none);
    let t = v.tiles.iter().find(|t| t.id == "s").unwrap();
    assert_eq!(t.dial.as_ref().unwrap().index, 2);
    assert_eq!(t.title, "");
}

#[test]
fn a_trigger_runs_its_left_press_and_right_key() {
    let (d, mut s) = slot_state(slot("s", "trigger", vec![item("l", "key"), item("p", "key"), item("r", "key")]));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, -1), &no_error), run("l", "key", "press", None));
    assert_eq!(s.apply(&d, dial_in("dialDown", 0, 0), &no_error), run("p", "key", "down", None));
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 4), &no_error), run("r", "key", "press", None));
}

#[test]
fn contract_events_parse_and_other_names_do_not() {
    let i = Intent::from_params(&json!({ "event": "dialRotate", "payload": { "coordinates": { "column": 2, "row": 0 }, "ticks": -4, "region": "dials" } })).unwrap();
    assert_eq!(i, Intent::Input { event: "dialRotate".into(), region: Some("dials".into()), column: 2, row: 0, ticks: -4 });
    assert!(Intent::from_params(&json!({ "event": "keyDown", "payload": {} })).is_err(), "coordinates are needed");
    assert!(Intent::from_params(&json!({ "event": "willAppear", "payload": { "coordinates": { "column": 0, "row": 0 } } })).is_err());
    for old in ["press", "hold_start", "key_down", "dial_turn", "dial_item", "slider_set"] {
        assert!(Intent::from_params(&json!({ "intent": old, "tile": "x" })).is_err(), "{old}");
    }
}

#[test]
fn a_key_event_at_a_cell_runs_the_key_there_and_the_layouts_act_on_keydown() {
    let (d, _) = device_doc("t-view-keys", &[(1, btn("k1")), (2, json!({ "id": "f", "label": "F", "kind": { "type": "folder", "slices": (0..64).map(|i| empty(&format!("fe{i}"))).collect::<Vec<_>>() } }))]);
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let key = |event: &str, col: usize, row: usize| Intent::Input { event: event.into(), region: Some("keys".into()), column: col, row, ticks: 0 };
    assert!(matches!(s.apply(&d, key("keyDown", 1, 0), &no_error), Effect::Execute { trigger: "down", ref slice, .. } if slice == "k1"));
    assert!(matches!(s.apply(&d, key("keyUp", 1, 0), &no_error), Effect::Execute { trigger: "up", .. }));
    assert_eq!(s.apply(&d, key("keyDown", 3, 1), &no_error), Effect::None, "an empty cell");
    assert_eq!(s.apply(&d, key("keyDown", 2, 0), &no_error), Effect::Changed, "a folder opens on keydown");
    assert_eq!(s.apply(&d, key("keyUp", 2, 0), &no_error), Effect::None);
    // Inside the folder the first key is Back.
    assert_eq!(s.apply(&d, key("keyDown", 0, 0), &no_error), Effect::Changed);
    assert!(s.folder.is_none());
    crate::profile_types::set_plugin_types("t-view-keys", &[]);
}

#[test]
fn an_empty_slot_and_a_slot_on_a_grid_do_nothing() {
    let (d, mut s) = slot_state(slot("s", "stack", vec![]));
    assert_eq!(s.apply(&d, Intent::Press("s".into()), &no_error), Effect::None);
    assert_eq!(s.apply(&d, Intent::DialTurn("s".into(), 1), &no_error), Effect::None);
    let g = typed_doc("grid", &[(0, slot("s", "single", vec![item("a", "dial")]))]);
    let mut s = ViewState::open(&g, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&g, Intent::DialTurn("s".into(), 1), &no_error), Effect::None);
}

// ── Device layouts ────────────────────────────────────────────────

fn layout_decl() -> crate::profile_types::LayoutDecl {
    use crate::profile_types::{Control, LayoutDecl};
    let (k, s, d) = (Control::Key, Control::Strip, Control::Dial);
    LayoutDecl { id: "keys4x2-dials4".into(), label: "4 x 2, 4 dials".into(), matrix: vec![vec![k; 4], vec![k; 4], vec![s; 4], vec![d; 4]], screen: None, strip: None }
}

fn btn(id: &str) -> Value {
    json!({ "id": id, "label": id, "kind": { "type": "key", "plugin": "p", "action_type": "a" } })
}

/// A profile (8 keys over two rows, 4 dials under a strip) of the plugin layout `plugin`.
fn device_doc(plugin: &str, slots: &[(usize, Value)]) -> (Value, String) {
    crate::profile_types::set_plugin_types(plugin, &[layout_decl()]);
    let ty = crate::profile_types::plugin_type_id(plugin, "keys4x2-dials4");
    // One item per control: the keys at 0..8, then the dials at 8..12.
    let mut v: Vec<Value> = (0..64).map(|i| empty(&format!("e{i}"))).collect();
    for (i, s) in slots {
        v[*i] = s.clone();
    }
    (json!({ "deck_profiles": [{ "id": "p1", "name": "P", "type": ty, "slices": v }] }), ty)
}

#[test]
fn a_device_layout_shows_its_keys_and_dials_and_cuts_what_a_control_does_not_take() {
    let (d, _) = device_doc("t-view-a", &[(1, btn("k1")), (5, btn("k5")), (8, slot("s0", "single", vec![item("vol", "dial")])), (9, btn("misplaced")), (2, slot("misplaced2", "single", vec![item("x", "dial")]))]);
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let v = s.view(&d, 1, &none);
    assert_eq!(v.layout.as_deref(), Some("t-view-a:keys4x2-dials4"));
    assert_eq!(v.tiles.len(), 12);
    let keys: Vec<_> = v.tiles.iter().filter(|t| t.region.as_deref() == Some("keys")).collect();
    let dials: Vec<_> = v.tiles.iter().filter(|t| t.region.as_deref() == Some("dials")).collect();
    assert_eq!((keys.len(), dials.len()), (8, 4));
    let k5 = keys.iter().find(|t| t.id == "k5").unwrap();
    assert_eq!((k5.col, k5.row), (1, 1), "slot 5 of a 4-wide grid");
    assert_eq!(keys.iter().find(|t| t.col == 2 && t.row == 0).unwrap().kind, "empty", "a dial slot on a key is cut");
    assert_eq!(dials[0].kind, "dial_slot");
    assert_eq!((dials[0].col, dials[0].row), (0, 0));
    assert_eq!(dials[1].kind, "empty", "a button on a dial is cut");
    let mut ids: Vec<_> = v.tiles.iter().map(|t| t.id.clone()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 12, "every tile has its own id");
    crate::profile_types::set_plugin_types("t-view-a", &[]);
}

#[test]
fn a_press_only_runs_where_the_region_takes_the_kind() {
    let (d, _) = device_doc("t-view-b", &[(0, btn("k0")), (9, btn("misplaced")), (8, slot("s0", "stack", vec![item("a", "dial"), item("b", "dial")]))]);
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&d, Intent::Press("k0".into()), &no_error), Effect::Execute { profile: "p1".into(), slice: "k0".into(), trigger: "press", value: None });
    assert_eq!(s.apply(&d, Intent::Press("misplaced".into()), &no_error), Effect::None);
    assert_eq!(s.apply(&d, dial_in("dialRotate", 0, 1), &no_error), run("a", "dial", "right", Some(1.0)));
    crate::profile_types::set_plugin_types("t-view-b", &[]);
}

#[test]
fn in_a_folder_the_first_key_is_back_and_there_is_no_slider_anywhere() {
    let folder = json!({ "id": "f", "label": "F", "kind": { "type": "folder", "slices": (0..64).map(|i| if i == 3 { btn("inner") } else { empty(&format!("fe{i}")) }).collect::<Vec<_>>() } });
    let (d, _) = device_doc("t-view-fold", &[(0, folder), (1, slider("sl", "row", 2))]);
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(s.view(&d, 1, &none).tiles.iter().find(|t| t.col == 1 && t.row == 0 && t.region.as_deref() == Some("keys")).unwrap().kind, "empty", "a slider is not in this layout");
    assert_eq!(s.apply(&d, Intent::Press("f".into()), &no_error), Effect::Changed);
    let v = s.view(&d, 2, &none);
    let back = v.tiles.iter().find(|t| t.id == "@back").unwrap();
    assert_eq!((back.col, back.row, back.kind.as_str(), back.region.as_deref()), (0, 0, "back", Some("keys")));
    assert!(v.tiles.iter().any(|t| t.id == "inner"));
    assert_eq!(s.apply(&d, Intent::Press("@back".into()), &no_error), Effect::Changed);
    assert!(s.view(&d, 3, &none).tiles.iter().any(|t| t.id == "f"), "back at the top");
    assert_eq!(s.apply(&d, Intent::Press("@back".into()), &no_error), Effect::None, "no back at the top");
    crate::profile_types::set_plugin_types("t-view-fold", &[]);
}

#[test]
fn a_wheel_and_a_trigger_show_their_actions_each_with_its_own_icon_and_a_stack_shows_the_current_one() {
    let with_icon = |id: &str, icon: &str, ty: &str| json!({ "type": ty, "plugin": "p", "action_type": id, "cid": id, "label": id.to_uppercase(), "icon": icon, "show_title": true });
    let it = |id: &str, icon: &str| with_icon(id, icon, "key");
    // Titles shown (the slot's switch and its actions'), so the test sees them.
    let slot = |id: &str, layout: &str, items: Vec<Value>| {
        let mut s = slot(id, layout, items);
        s["show_title"] = json!(true);
        s
    };
    let (d, _) = device_doc(
        "t-view-w",
        &[
            (8, slot("wheel3", "wheel", vec![it("a", "rocket"), it("b", "gauge"), it("c", "play")])),
            (9, slot("trig", "trigger", vec![it("l", "arrow-left"), it("p", "check"), it("r", "arrow-right")])),
            (10, slot("wheel2", "wheel", vec![it("x", "sun"), it("y", "moon")])),
            (11, slot("stack", "stack", vec![with_icon("s1", "volume-2", "dial"), with_icon("s2", "mic", "dial")])),
        ],
    );
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let ts: Vec<Tile> = s.view(&d, 1, &none).tiles.into_iter().filter(|t| t.region.as_deref() == Some("dials")).collect();
    let shown = |t: &Tile| t.dial.as_ref().unwrap().all.iter().map(|i| i.as_ref().map(|i| (i.title.clone(), i.icon.as_deref().unwrap_or("").to_owned()))).collect::<Vec<_>>();
    // The device is sent every action in role order, each with its own title and icon, and works out
    // what is in front and beside it itself.
    assert_eq!(shown(&ts[0]), vec![Some(("A".into(), "rocket".into())), Some(("B".into(), "gauge".into())), Some(("C".into(), "play".into()))]);
    assert_eq!(shown(&ts[1]), vec![Some(("L".into(), "arrow-left".into())), Some(("P".into(), "check".into())), Some(("R".into(), "arrow-right".into()))]);
    assert_eq!(shown(&ts[2]), vec![Some(("X".into(), "sun".into())), Some(("Y".into(), "moon".into()))]);
    assert_eq!(shown(&ts[3]), vec![Some(("S1".into(), "volume-2".into())), Some(("S2".into(), "mic".into()))]);
    // The host puts the first action in front of each slot until a dial moves it.
    assert_eq!(ts[0].dial.as_ref().unwrap().items[1].as_ref().unwrap().title, "A");
    assert_eq!(ts[0].dial.as_ref().unwrap().index, 0);
    crate::profile_types::set_plugin_types("t-view-w", &[]);
}

/// A slot whose actions are cells of its own grid (like a folder's children).
fn cell_slot(id: &str, layout: &str, placed: &[(usize, &str, &str, &str)]) -> Value {
    let mut cells: Vec<Value> = (0..64).map(|i| json!({ "id": format!("{id}-e{i}"), "kind": { "type": "empty" } })).collect();
    for (at, cid, ty, icon) in placed {
        cells[*at] = json!({ "id": cid, "label": cid.to_uppercase(), "icon": icon, "show_title": true, "kind": { "type": ty, "plugin": "p", "action_type": cid } });
    }
    json!({ "id": id, "label": "", "show_title": true, "kind": { "type": "dial_slot", "layout": layout, "slices": cells } })
}

#[test]
fn a_slot_keeps_its_actions_as_cells_of_its_own_grid_each_a_tile_with_its_own_icon_and_config() {
    let (d, _) = device_doc(
        "t-view-c",
        &[
            // A wheel: tiles of its 4 x 2 grid (cells 0..3 and 8..11), empty ones skipped.
            (8, cell_slot("wh", "wheel", &[(1, "a", "key", "rocket"), (8, "b", "key", "sun"), (11, "c", "key", "moon")])),
            // A trigger: left, press, right; the middle one empty.
            (9, cell_slot("tr", "trigger", &[(0, "l", "key", "arrow-left"), (2, "r", "key", "arrow-right")])),
            // A stack: its four dials.
            (10, cell_slot("st", "stack", &[(0, "d1", "dial", "volume-2"), (3, "d4", "dial", "mic")])),
        ],
    );
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let ts: Vec<Tile> = s.view(&d, 1, &none).tiles.into_iter().filter(|t| t.region.as_deref() == Some("dials")).collect();
    let titles = |t: &Tile| t.dial.as_ref().unwrap().all.iter().map(|i| i.as_ref().map(|i| i.title.clone())).collect::<Vec<_>>();
    assert_eq!(titles(&ts[0]), vec![Some("A".into()), Some("B".into()), Some("C".into())], "the wheel's order is its tiles' order (a, b, c)");
    assert_eq!(titles(&ts[1]), vec![Some("L".into()), None, Some("R".into())], "an empty place on a trigger shows nothing");
    assert_eq!(titles(&ts[2]), vec![Some("D1".into()), Some("D4".into())]);
    // The press of the trigger's empty middle does nothing; running its left action runs that tile.
    assert_eq!(s.apply(&d, Intent::Press("tr".into()), &no_error), Effect::None);
    let e = s.apply(&d, dial_in("dialRotate", 1, -1), &no_error);
    assert!(matches!(e, Effect::ExecuteItem { .. }), "{e:?}");
    crate::profile_types::set_plugin_types("t-view-c", &[]);
}

#[test]
fn a_wheels_actions_show_what_their_plugins_push_() {
    let (d, _) = device_doc(
        "t-view-live",
        &[
            (8, cell_slot("wh", "wheel", &[(0, "a", "key", "rocket"), (1, "np", "key", "music"), (2, "c", "key", "moon")])),
            (9, {
                let mut s = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2")]);
                s["kind"]["slices"][0]["label"] = json!("Volume");
                s
            }),
        ],
    );
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let live = |id: &str| match id {
        "np" => Some(SliceRuntime { icon: Some("data:image/png;base64,AAAA".into()), label: Some("Song".into()), ..Default::default() }),
        "v" => Some(SliceRuntime { state: Some("42".into()), ..Default::default() }),
        _ => None,
    };
    let ts: Vec<Tile> = s.view(&d, 1, &live).tiles.into_iter().filter(|t| t.region.as_deref() == Some("dials")).collect();
    let np = ts[0].dial.as_ref().unwrap().all[1].as_ref().unwrap();
    assert_eq!(np.icon.as_deref(), Some("data:image/png;base64,AAAA"), "the action's pushed icon");
    assert_eq!(np.title, "Song");
    assert_eq!(ts[1].dial.as_ref().unwrap().all[0].as_ref().unwrap().title, "Volume", "a dial's state is not put in its title");
    crate::profile_types::set_plugin_types("t-view-live", &[]);
}

#[test]
fn a_titles_container_and_its_content_must_both_have_it_on() {
    let mut off = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2"), (1, "w", "dial", "mic")]);
    off["kind"]["slices"][0]["show_title"] = json!(false);
    off["kind"]["slices"][1]["show_title"] = json!(true);
    let (d, _) = device_doc("t-view-titles", &[(8, off)]);
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let titles = |d: &Value| {
        let t = s.view(d, 1, &none).tiles.into_iter().find(|t| t.region.as_deref() == Some("dials")).unwrap();
        t.dial.unwrap().all.into_iter().map(|i| i.unwrap().title).collect::<Vec<_>>()
    };
    assert_eq!(titles(&d), ["", "W"], "the stack is on: a dial shows its title only when its own is on too");
    // The stack off: nothing shows, whatever its dials say.
    let mut off = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2")]);
    off["show_title"] = json!(false);
    off["kind"]["slices"][0]["show_title"] = json!(true);
    let (d2, _) = device_doc("t-view-titles", &[(8, off)]);
    assert_eq!(titles(&d2), [""]);
    crate::profile_types::set_plugin_types("t-view-titles", &[]);
}

// ── The processed profile and the preview pointer ───────────────────────────────

fn live_volume(id: &str) -> Option<SliceRuntime> {
    match id {
        "v" => Some(SliceRuntime { state: Some("42".into()), ..Default::default() }),
        "np" => Some(SliceRuntime { icon: Some("data:image/png;base64,AAAA".into()), label: Some("Song".into()), ..Default::default() }),
        _ => None,
    }
}

#[test]
fn a_preview_is_a_pointer_into_the_one_processed_profile_with_the_cell_of_every_tile() {
    let mut stack = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2"), (1, "w", "dial", "mic")]);
    stack["kind"]["slices"][0]["label"] = json!("V");
    let wheel = cell_slot("wh", "wheel", &[(0, "a", "key", "rocket"), (1, "np", "key", "music"), (9, "c", "key", "moon")]);
    let (d, _) = device_doc("t-view-pv", &[(1, btn("k1")), (8, stack), (9, wheel)]);
    let profile = &d["deck_profiles"][0];
    let processed = process_profile(profile, &live_volume);
    // One page for the profile and one per dial slot.
    let mut pages: Vec<_> = processed.pages.keys().cloned().collect();
    pages.sort();
    assert_eq!(pages, vec!["", "st", "wh"]);
    assert!(processed.instances.contains("v") && processed.instances.contains("np"), "every instance of the profile, slot cells included");

    // The editor looks at the profile: the device layout, each tile knowing its cell.
    let me = ViewState::open_preview(&d, "p1", None);
    let v = me.view_of(&d, 1, Some(&processed));
    assert_eq!(v.layout.as_deref(), Some("t-view-pv:keys4x2-dials4"));
    assert!(!v.matrix.is_empty(), "the preview is told the matrix");
    let k1 = v.tiles.iter().find(|t| t.id == "k1").unwrap();
    assert_eq!(k1.cell, Some(1));
    let dials: Vec<_> = v.tiles.iter().filter(|t| t.region.as_deref() == Some("dials")).collect();
    assert_eq!((dials[0].cell, dials[1].cell), (Some(8), Some(9)), "a dial's cell is its cell of the profile grid");
    // A device on the same profile gets the same tiles, without the editor's fields.
    let dev = ViewState::open(&d, None, None, Some("p1"), 4, 4).view_of(&d, 1, Some(&processed));
    assert!(dev.tiles.iter().all(|t| t.cell.is_none()) && dev.matrix.is_empty());
    // The editor shows the first dial in front; the device is sent all of them and picks itself.
    assert_eq!(dials[0].title, "V");
    assert_eq!(dev.tiles.iter().find(|t| t.id == "st").unwrap().dial.as_ref().unwrap().all[0].as_ref().unwrap().title, "V");
    crate::profile_types::set_plugin_types("t-view-pv", &[]);
}

#[test]
fn an_open_dial_slot_is_a_page_of_its_cells_each_a_tile_with_its_own_title_and_state() {
    let mut stack = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2"), (1, "w", "dial", "mic")]);
    stack["kind"]["slices"][0]["label"] = json!("V");
    stack["kind"]["slices"][1]["show_title"] = json!(false);
    let wheel = cell_slot("wh", "wheel", &[(0, "a", "key", "rocket"), (1, "np", "key", "music"), (9, "c", "key", "moon")]);
    let (d, _) = device_doc("t-view-ps", &[(8, stack), (9, wheel)]);
    let processed = process_profile(&d["deck_profiles"][0], &live_volume);

    let st = ViewState::open_preview(&d, "p1", Some("st")).view_of(&d, 1, Some(&processed));
    assert_eq!((st.slot.as_deref(), st.cols, st.rows), (Some("stack"), 4, 1));
    assert_eq!(st.matrix.len(), 2, "a stack is drawn as the device's four dials");
    let tile = |v: &DeckView, id: &str| v.tiles.iter().find(|t| t.id == id).cloned().unwrap();
    assert_eq!(tile(&st, "v").title, "V", "a dial's title is as set");
    assert_eq!(tile(&st, "w").title, "", "its own Show title is off");
    assert_eq!((tile(&st, "v").cell, tile(&st, "w").cell), (Some(0), Some(1)));

    let wh = ViewState::open_preview(&d, "p1", Some("wh")).view_of(&d, 1, Some(&processed));
    assert_eq!((wh.slot.as_deref(), wh.cols, wh.rows), (Some("wheel"), 4, 2));
    assert_eq!(tile(&wh, "np").title, "Song", "a pushed title shows in the slot's page too");
    assert_eq!(tile(&wh, "np").icon.as_deref(), Some("data:image/png;base64,AAAA"));
    assert_eq!(tile(&wh, "c").cell, Some(9), "the cell of the slot's own 8-wide grid");
    crate::profile_types::set_plugin_types("t-view-ps", &[]);
}

#[test]
fn a_dial_slot_in_a_folder_is_open_to_an_editor_and_not_to_a_device() {
    let stack = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2"), (1, "w", "dial", "mic")]);
    let folder = json!({ "id": "f", "label": "More", "kind": { "type": "folder", "slices": [empty("back"), stack] } });
    let (d, _) = device_doc("t-view-pf", &[(0, folder)]);
    let processed = process_profile(&d["deck_profiles"][0], &live_volume);
    let open = ViewState::open_preview(&d, "p1", Some("st"));
    let page = open.view_of(&d, 1, Some(&processed));
    assert_eq!((page.folder.as_deref(), page.slot.as_deref(), page.tiles.len()), (Some("st"), Some("stack"), 4));
    let mut device = ViewState { preview: false, ..open };
    device.reconcile(&d);
    assert_eq!(device.folder, None);
    crate::profile_types::set_plugin_types("t-view-pf", &[]);
}

#[test]
fn a_containers_show_title_hides_its_content_in_the_processed_pages() {
    let mut off = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2")]);
    off["show_title"] = json!(false);
    let (d, _) = device_doc("t-view-pt", &[(8, off)]);
    let processed = process_profile(&d["deck_profiles"][0], &none);
    let page = ViewState::open_preview(&d, "p1", Some("st")).view_of(&d, 1, Some(&processed));
    assert_eq!(page.tiles.iter().find(|t| t.id == "v").unwrap().title, "", "the stack is off: its dial shows no title");
    let dev = ViewState::open(&d, None, None, Some("p1"), 4, 4).view_of(&d, 1, Some(&processed));
    assert_eq!(dev.tiles.iter().find(|t| t.id == "st").unwrap().title, "");
    crate::profile_types::set_plugin_types("t-view-pt", &[]);
}

#[test]
fn a_grid_preview_is_the_whole_8_by_8_and_a_device_the_corner_it_reported() {
    let mut slices: Vec<Value> = (0..64).map(|i| empty(&format!("e{i}"))).collect();
    slices[0] = btn("a");
    slices[9] = btn("b");
    let d = json!({ "deck_profiles": [{ "id": "g", "name": "G", "show_labels": true, "slices": slices }] });
    let processed = process_profile(&d["deck_profiles"][0], &none);
    let all = ViewState::open_preview(&d, "g", None).view_of(&d, 1, Some(&processed));
    assert_eq!((all.cols, all.rows, all.tiles.len()), (8, 8, 64));
    let b = all.tiles.iter().find(|t| t.id == "b").unwrap();
    assert_eq!((b.col, b.row, b.cell), (1, 1, Some(9)));
    let small = ViewState::open(&d, None, None, Some("g"), 2, 2).view_of(&d, 1, Some(&processed));
    assert_eq!(small.tiles.len(), 4);
    assert!(small.tiles.iter().all(|t| t.cell.is_none()));
}

#[test]
fn what_is_in_front_on_a_wheel_or_a_stack_is_each_devices_and_the_snapshot_holds_none() {
    let wheel = cell_slot("wh", "wheel", &[(0, "a", "key", "rocket"), (1, "b", "key", "music"), (2, "c", "key", "moon")]);
    let stack = cell_slot("st", "stack", &[(0, "d1", "dial", "volume-2"), (1, "d2", "dial", "mic")]);
    let (d, _) = device_doc("t-view-own", &[(8, wheel), (9, stack)]);
    let processed = process_profile(&d["deck_profiles"][0], &none);
    assert_eq!(processed.pages[""].tiles.iter().find(|t| t.id == "wh").unwrap().dial.as_ref().unwrap().all.len(), 3);
    // Two devices on the same profile each have their own selection.
    let mut one = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let two = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    assert_eq!(one.apply(&d, dial_in("dialRotate", 0, 1), &no_error), Effect::Changed);
    let index = |v: &ViewState| v.view_of(&d, 1, Some(&processed)).tiles.iter().find(|t| t.id == "wh").unwrap().dial.as_ref().unwrap().index;
    assert_eq!((index(&one), index(&two)), (1, 0));
    // The editor's canvas is not linked to any device: it shows the first action in front.
    let pv = ViewState::open_preview(&d, "p1", None).view_of(&d, 1, Some(&processed));
    let wh = pv.tiles.iter().find(|t| t.id == "wh").unwrap();
    assert_eq!(wh.dial.as_ref().unwrap().items[1].as_ref().unwrap().title, "A");
    crate::profile_types::set_plugin_types("t-view-own", &[]);
}

#[test]
fn a_single_slot_has_no_title_switch_of_its_own() {
    let mut single = cell_slot("s", "single", &[(0, "v", "dial", "volume-2")]);
    single["show_title"] = json!(false);
    let (d, _) = device_doc("t-view-single", &[(8, single)]);
    let processed = process_profile(&d["deck_profiles"][0], &none);
    let dev = ViewState::open(&d, None, None, Some("p1"), 4, 4).view_of(&d, 1, Some(&processed));
    let t = dev.tiles.iter().find(|t| t.id == "s").unwrap();
    assert_eq!(t.dial.as_ref().unwrap().all[0].as_ref().unwrap().title, "V", "the action's own switch decides");
    crate::profile_types::set_plugin_types("t-view-single", &[]);
}

// ── Golden outputs and the shared fixture (plans/DECK_CLEANUP_PLAN.md, phase 0) ─────────
//
// What the resolver makes of one fixed deck, written down before the cleanup began. A cleanup that
// changes what a client is shown fails here. Regenerate on purpose with `UPDATE_GOLDEN=1`.

/// A deck with every kind a client can meet: a grid profile (a key, a two-state key, a multi-action,
/// a link, a folder holding a two-state key) and a device profile (keys, a stack, a wheel and a
/// trigger slot, a dial action in a stack).
pub(crate) fn fixture_deck(plugin: &str) -> Value {
    let two_state = |id: &str| json!({ "id": id, "label": "Mic", "icon": "mic", "show_title": true, "kind": { "type": "key",
        "states": [{ "label": "Off", "icon": "mic-off" }, { "label": "On", "icon": "mic" }] } });
    let folder_cells = grid("f", &[(0, two_state("ft")), (8, btn("fb"))]);
    let folder = json!({ "id": "f", "label": "Folder", "icon": "folder", "show_title": true, "kind": { "type": "folder", "slices": folder_cells } });
    let cells = grid(
        "g",
        &[
            (0, btn("b1")),
            (1, two_state("t")),
            (2, json!({ "id": "h", "label": "PTT", "kind": { "type": "key" } })),
            (3, json!({ "id": "np", "label": "Song", "icon": "music", "kind": { "type": "key", "plugin": "spotify", "action_type": "np" } })),
            (4, json!({ "id": "m", "label": "Multi", "kind": { "type": "multi", "actions": [{ "cid": "m1", "action_type": "a" }, { "cid": "m2", "action_type": "b" }] } })),
            (5, json!({ "id": "l", "label": "Go", "kind": { "type": "link", "profile_id": "p1" } })),
            (7, json!({ "id": "bad", "label": "Broken", "kind": { "type": "key", "plugin": "p", "action_type": "a" } })),
            (24, folder),
        ],
    );
    let (mut doc, _) = device_doc(
        plugin,
        &[
            (1, btn("k1")),
            (2, json!({ "id": "k2", "label": "Mic", "icon": "mic", "show_title": true, "kind": { "type": "key", "states": [{ "label": "Off", "icon": "mic-off" }, { "label": "On", "icon": "mic" }] } })),
            (8, cell_slot("st", "stack", &[(0, "v", "dial", "volume-2"), (1, "w", "dial", "mic")])),
            (9, cell_slot("wh", "wheel", &[(0, "a", "key", "rocket"), (1, "np", "key", "music"), (2, "c", "key", "moon")])),
            (10, cell_slot("tr", "trigger", &[(0, "l1", "key", "arrow-left"), (1, "pr", "key", "check"), (2, "r1", "key", "arrow-right")])),
        ],
    );
    doc["deck_profiles"][0]["id"] = json!("p1");
    let grid_profile = json!({ "id": "g", "name": "Grid", "icon": "grid", "show_labels": true, "slices": cells });
    doc["deck_profiles"].as_array_mut().unwrap().insert(0, grid_profile);
    doc
}

/// The live state the golden tests use: a two-state key in its first state, a dial value, a pushed title and image, an error.
pub(crate) fn fixture_state(id: &str) -> Option<SliceRuntime> {
    match id {
        "t" | "ft" | "k2" => Some(rt(Some("0"))),
        "v" => Some(rt(Some("7"))),
        "np" => Some(SliceRuntime { icon: Some(Arc::from("data:image/png;base64,AAAA")), label: Some("Song".into()), ..Default::default() }),
        "bad" => Some(SliceRuntime { error: Some("plugin offline".into()), ..Default::default() }),
        "pr" => Some(SliceRuntime { label: Some("9".into()), ..Default::default() }),
        _ => None,
    }
}

/// A processed profile as text, pages in key order.
pub(crate) fn dump_processed(p: &ProcessedProfile) -> String {
    let mut keys: Vec<&String> = p.pages.keys().collect();
    keys.sort();
    let mut out = String::new();
    for k in keys {
        out += &format!("== page '{k}'\n{:#?}\n", p.pages[k]);
    }
    let mut instances: Vec<&String> = p.instances.iter().collect();
    instances.sort();
    out + &format!("== instances\n{instances:?}\n")
}

fn golden(name: &str, got: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("golden").join(name);
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("{name}: no golden file; run with UPDATE_GOLDEN=1 on code known to be right"));
    // A Windows checkout with core.autocrlf turns the file's line ends into CRLF (.gitattributes pins
    // LF too); the resolver's output is LF on every OS.
    let want = want.replace("\r\n", "\n");
    assert!(want == got, "{name}: the resolver's output changed (UPDATE_GOLDEN=1 rewrites it when that is intended)");
}

fn view_json(v: &DeckView) -> String {
    serde_json::to_string_pretty(v).unwrap()
}

#[test]
fn golden_processed_profiles() {
    let d = fixture_deck("t-golden-proc");
    let mut out = String::new();
    for p in d["deck_profiles"].as_array().unwrap() {
        out += &format!("##### profile {}\n{}", p["id"], dump_processed(&process_profile(p, &fixture_state)));
    }
    crate::profile_types::set_plugin_types("t-golden-proc", &[]);
    golden("processed.txt", &out);
}

#[test]
fn golden_views_of_every_client_kind() {
    let d = fixture_deck("t-golden-views");
    let g = process_profile(profile_by_id(&d, "g").unwrap(), &fixture_state);
    let p1 = process_profile(profile_by_id(&d, "p1").unwrap(), &fixture_state);
    let mut out = String::new();
    let mut add = |title: &str, v: DeckView| out += &format!("##### {title}\n{}\n", view_json(&v));
    // A phone: the grid cropped to what it shows, at three sizes, and inside a folder.
    for (cols, rows) in [(4, 4), (5, 3), (8, 8)] {
        add(&format!("phone {cols}x{rows}"), ViewState::open(&d, None, None, Some("g"), cols, rows).view_of(&d, 1, Some(&g)));
    }
    let mut s = ViewState::open(&d, None, None, Some("g"), 4, 4);
    s.folder = Some("f".into());
    add("phone folder", s.view_of(&d, 2, Some(&g)));
    // A locked phone, so `locked` is in the view.
    add("phone locked", ViewState::open(&d, None, Some("g"), None, 4, 4).view_of(&d, 3, Some(&g)));
    // A hardware device on the layout profile: every dial action is sent, none picked.
    add("hardware", ViewState::open(&d, None, None, Some("p1"), 4, 4).view_of(&d, 4, Some(&p1)));
    // The editors' canvases: the profile, each folder and each dial slot.
    add("preview grid", ViewState::open_preview(&d, "g", None).view_of(&d, 5, Some(&g)));
    add("preview folder", ViewState::open_preview(&d, "g", Some("f")).view_of(&d, 6, Some(&g)));
    add("preview device", ViewState::open_preview(&d, "p1", None).view_of(&d, 7, Some(&p1)));
    for slot in ["st", "wh", "tr"] {
        add(&format!("preview slot {slot}"), ViewState::open_preview(&d, "p1", Some(slot)).view_of(&d, 8, Some(&p1)));
    }
    crate::profile_types::set_plugin_types("t-golden-views", &[]);
    golden("views.txt", &out);
}

#[test]
fn processing_a_profile_is_counted() {
    let d = fixture_deck("t-golden-count");
    let before = stats::profiles();
    process_profile(&d["deck_profiles"][0], &none);
    // Other tests run in parallel and also count: at least ours.
    assert!(stats::profiles() > before);
    crate::profile_types::set_plugin_types("t-golden-count", &[]);
}

// ── Deck::of is the old scoped_doc, without the copies ──────────────────────────

fn typed(id: &str, ty: &str, auto: &str) -> Value {
    let mut p = json!({ "id": id, "name": id.to_uppercase(), "slices": grid(id, &[(0, btn(&format!("{id}-b")))]), "auto_open": { "conditions": [{ "kind": "app", "value": auto }] } });
    if ty != "grid" {
        p["type"] = json!(ty);
    }
    p
}

#[test]
fn a_borrowed_deck_is_what_the_copying_scope_was() {
    let doc = json!({ "deck_profiles": [typed("a", "grid", "x"), typed("b", "other", "y"), typed("c", "grid", "z"), typed("d", "grid", "w"), typed("e", "other", "v")] });
    let ids = |d: &Deck| d.profiles().map(|p| p["id"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let sets: Vec<Option<Vec<String>>> = vec![
        None,
        Some(vec![]),
        Some(vec!["c".into(), "a".into()]),                 // order is the deck's, not the list's
        Some(vec!["a".into(), "b".into(), "nope".into()]),  // another type and a missing id are cut
        Some(vec!["e".into()]),
    ];
    for ty in ["grid", "other", "none"] {
        for set in &sets {
            for default in [None, Some("a"), Some("c"), Some("e"), Some("zzz")] {
                let old = crate::deck::scoped_doc(&doc, ty, set.as_deref(), default);
                let new = Deck::of(&doc, ty, set.as_deref(), default);
                let ctx = format!("{ty} {set:?} {default:?}");
                assert_eq!(ids(&new), ids(&old.deck()), "{ctx}: the same profiles in the same order");
                assert_eq!(new.default_id(), old.deck().default_id(), "{ctx}: the same default");
                // And a client reading either is shown the same thing.
                let (vo, vn) = (ViewState::open(&old, None, None, Some("c"), 4, 4), ViewState::open(&new, None, None, Some("c"), 4, 4));
                assert_eq!(vo, vn, "{ctx}: the same place");
                let proc = |d: &Deck| vn.current_in(d).map(|p| process_profile(p, &none));
                assert_eq!(view_json(&vo.view_of(&old, 1, proc(&old.deck()).as_ref())), view_json(&vn.view_of(&new, 1, proc(&new).as_ref())), "{ctx}: the same view");
            }
        }
    }
}

#[test]
fn a_scoped_deck_borrows_the_document_it_was_made_from() {
    let doc = json!({ "deck_profiles": [typed("a", "grid", "x"), typed("c", "grid", "z")] });
    let deck = Deck::of(&doc, "grid", None, Some("c"));
    let first = deck.profiles().next().unwrap();
    assert!(std::ptr::eq(first, &doc["deck_profiles"][0]), "the profile is the document's own, not a copy");
}

// ── Making again only the pages a state change touches ──────────────────────────

/// A small seeded generator, so a failure repeats.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as usize) % n
    }
}

fn some_state(rng: &mut Lcg, n: usize) -> Option<SliceRuntime> {
    match rng.next(9) {
        0 => Some(rt(Some("off"))),
        1 => Some(rt(Some("on"))),
        2 => Some(rt(Some("42"))),
        3 => Some(rt(Some("nope"))),
        4 => Some(SliceRuntime { label: Some(format!("L{n}")), ..Default::default() }),
        5 => Some(SliceRuntime { icon: Some(Arc::from("data:image/png;base64,AAAA")), ..Default::default() }),
        6 => Some(SliceRuntime { label: Some(n.to_string()), ..Default::default() }),
        7 => Some(SliceRuntime { error: Some("boom".into()), ..Default::default() }),
        _ => None,
    }
}

#[test]
fn making_again_only_the_touched_pages_equals_processing_the_whole_profile() {
    let doc = fixture_deck("t-equiv-pages");
    let mut rng = Lcg(0x5eed);
    for pid in ["g", "p1"] {
        let profile = profile_by_id(&doc, pid).unwrap();
        let mut ids: Vec<String> = process_profile(profile, &none).instances.into_iter().collect();
        ids.sort();
        ids.push("not-in-this-profile".into());
        let mut state: std::collections::HashMap<String, SliceRuntime> = std::collections::HashMap::new();
        let mut live = process_profile(profile, &|i: &str| state.get(i).cloned());
        for step in 0..400 {
            let mut changed = std::collections::HashSet::new();
            for _ in 0..1 + rng.next(3) {
                let id = ids[rng.next(ids.len())].clone();
                match some_state(&mut rng, step) {
                    Some(s) => state.insert(id.clone(), s),
                    None => state.remove(&id),
                };
                changed.insert(id);
            }
            let read = |i: &str| state.get(i).cloned();
            let (next, made) = live.reprocess(profile, &changed, &read).expect("the profile is the one it was made from");
            let full = process_profile(profile, &read);
            assert!(next == full, "{pid} step {step} {changed:?}: the pages made again differ from the whole profile processed\n{}\n--- full\n{}", dump_processed(&next), dump_processed(&full));
            assert_eq!(dump_processed(&next), dump_processed(&full));
            assert!(made <= next.pages.len());
            live = next;
        }
    }
    crate::profile_types::set_plugin_types("t-equiv-pages", &[]);
}

#[test]
fn a_change_makes_again_the_pages_made_from_it_and_no_others() {
    let doc = fixture_deck("t-equiv-count");
    let g = process_profile(profile_by_id(&doc, "g").unwrap(), &none);
    let p1 = process_profile(profile_by_id(&doc, "p1").unwrap(), &none);
    let set = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<std::collections::HashSet<_>>();
    let made = |p: &ProcessedProfile, profile: &str, ids: &[&str]| p.reprocess(profile_by_id(&doc, profile).unwrap(), &set(ids), &fixture_state).unwrap().1;

    assert_eq!(made(&g, "g", &["t"]), 1, "a two-state key on the profile's own page");
    assert_eq!(made(&g, "g", &["ft"]), 1, "a two-state key in a folder: the folder's page");
    assert_eq!(made(&g, "g", &["fb"]), 1, "a key in a folder: the folder's page");
    assert_eq!(made(&g, "g", &["not-in-this-profile"]), 0, "an instance it does not hold");
    assert_eq!(made(&g, "g", &["m1"]), 0, "a multi's child: no tile is made from it");
    assert!(made(&p1, "p1", &["v"]) <= 2, "a dial in a stack: the slot's page and the slot's tile");
    assert!(made(&p1, "p1", &["v"]) >= 1);
    assert_eq!(made(&p1, "p1", &["k1"]), 1, "a key");
    // Nothing changed: the pages are shared with the profile they came from, not copied.
    let (same, n) = g.reprocess(profile_by_id(&doc, "g").unwrap(), &set(&["t"]), &|i: &str| none(i)).unwrap();
    assert_eq!(n, 1);
    let untouched = same.pages.iter().filter(|(k, p)| Arc::ptr_eq(p, &g.pages[*k])).count();
    assert_eq!(untouched, g.pages.len(), "a page that came out the same is the same page");
    crate::profile_types::set_plugin_types("t-equiv-count", &[]);
}

/// What phase 7 saves, in numbers: `cargo test -p nervedeck-core --release -- --ignored --nocapture
/// the_cost_of`. Not a pass or fail, a measurement.
#[test]
#[ignore]
fn the_cost_of_a_state_tick_whole_profile_against_one_page() {
    let doc = fixture_deck("t-bench");
    let profile = profile_by_id(&doc, "g").unwrap();
    let state = std::cell::RefCell::new(std::collections::HashMap::<String, SliceRuntime>::new());
    let read = |i: &str| state.borrow().get(i).cloned();
    let live = process_profile(profile, &read);
    let changed: std::collections::HashSet<String> = ["t".to_owned()].into();
    const N: u32 = 2000;
    let t = std::time::Instant::now();
    for i in 0..N {
        state.borrow_mut().insert("t".into(), rt(Some(if i % 2 == 0 { "on" } else { "off" })));
        std::hint::black_box(process_profile(profile, &read));
    }
    let whole = t.elapsed() / N;
    let t = std::time::Instant::now();
    for i in 0..N {
        state.borrow_mut().insert("t".into(), rt(Some(if i % 2 == 0 { "on" } else { "off" })));
        std::hint::black_box(live.reprocess(profile, &changed, &read));
    }
    let one = t.elapsed() / N;
    println!("a state tick on a 64-cell profile with a folder: whole profile {whole:?}, only its page {one:?}");
    crate::profile_types::set_plugin_types("t-bench", &[]);
}

#[test]
fn a_dial_with_a_range_shows_its_state_as_a_bar_and_a_number() {
    let mut stack = cell_slot("st", "stack", &[(0, "v", "dial", "volume-2"), (1, "w", "dial", "mic")]);
    stack["kind"]["slices"][0]["kind"]["min"] = json!(0);
    stack["kind"]["slices"][0]["kind"]["max"] = json!(200);
    stack["kind"]["slices"][0]["kind"]["unit"] = json!("%");
    let (d, _) = device_doc("t-view-dv", &[(8, stack)]);
    let live = |id: &str| match id {
        "v" | "w" => Some(SliceRuntime { state: Some("50".into()), ..Default::default() }),
        _ => None,
    };
    let s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let t = &s.view(&d, 1, &live).tiles.into_iter().find(|t| t.id == "st").unwrap();
    let item = t.dial.as_ref().unwrap().all[0].as_ref().unwrap();
    assert_eq!(item.value_text.as_deref(), Some("50%"));
    let bar = item.bar.as_ref().unwrap();
    assert_eq!((bar.value, bar.min, bar.max), (50.0, 0.0, 200.0));
    assert_eq!(t.value_text.as_deref(), Some("50%"), "the slot's tile carries the one in front");
    let no_range = t.dial.as_ref().unwrap().all[1].as_ref().unwrap();
    assert!(no_range.bar.is_none() && no_range.value_text.is_none(), "an action with no range has no bar");
    crate::profile_types::set_plugin_types("t-view-dv", &[]);
}

#[test]
fn a_phone_has_only_keys_so_touch_and_dial_events_do_nothing_on_its_grid() {
    let d = typed_doc("grid", &[(0, btn("k")), (1, dial("d"))]);
    let mut s = ViewState::open(&d, None, None, Some("p1"), 4, 4);
    let at = |event: &str, col: usize| Intent::Input { event: event.into(), region: None, column: col, row: 0, ticks: 1 };
    for event in ["touchTap", "dialRotate", "dialDown", "dialUp"] {
        assert_eq!(s.apply(&d, at(event, 0), &no_error), Effect::None, "{event} on a key");
        assert_eq!(s.apply(&d, at(event, 1), &no_error), Effect::None, "{event} on a dial the grid cannot hold");
    }
    assert!(matches!(s.apply(&d, at("keyDown", 0), &no_error), Effect::Execute { trigger: "down", .. }));
}

#[test]
fn a_layout_is_not_bound_to_the_grids_width_and_a_device_names_its_controls_by_the_matrix() {
    use crate::profile_types::{Control, LayoutDecl};
    let matrix = vec![vec![Control::Key; 9], vec![Control::Key, Control::Gap, Control::Key], vec![Control::Dial; 2]];
    crate::profile_types::set_plugin_types("t-odd", &[LayoutDecl { id: "odd".into(), label: "Odd".into(), matrix, screen: None, strip: None }]);
    let ty = crate::profile_types::get("t-odd:odd").unwrap();
    let mut slices = vec![serde_json::Value::Null; 64];
    slices[10] = serde_json::json!({ "id": "right", "label": "x", "kind": { "type": "key" } });
    let tiles = super::layout_tiles(&ty, &slices, true, &|_| None, None, false);
    assert_eq!(tiles.len(), 13);
    let t = tiles.iter().find(|t| t.id == "right").unwrap();
    assert_eq!((t.col, t.row, t.region.as_deref()), (2, 1, Some("keys")));
    assert_eq!((tiles[8].col, tiles[8].row, tiles[8].id.as_str()), (8, 0, "@keys:8"));
    assert_eq!((tiles[12].col, tiles[12].region.as_deref(), tiles[12].id.as_str()), (1, Some("dials"), "@dials:1"));
    crate::profile_types::set_plugin_types("t-odd", &[]);
}

// ── The ring ──────────────────────────────────────────────────────────────────

/// A `radial` profile with `slots` filled, as a client of the ring sees it.
fn ring_doc(slots: &[(usize, Value)]) -> Value {
    let mut p = json!({ "id": "r", "name": "Ring", "type": "radial", "slices": grid("r", slots) });
    p["show_labels"] = json!(true);
    json!({ "deck_profiles": [p] })
}

fn ring_input(event: &str, column: usize, ticks: i32) -> Intent {
    Intent::Input { event: event.into(), region: Some("keys".into()), column, row: 0, ticks }
}

#[test]
fn a_ring_shows_eight_places_that_stay_where_they_are() {
    let d = ring_doc(&[(0, btn("top")), (3, btn("fourth")), (8, btn("outside"))]);
    let deck = Deck::of(&d, "radial", None, None);
    let v = ViewState::open(&deck, None, None, None, 8, 1).view(&deck, 1, &none);
    assert_eq!((v.layout.as_deref(), v.tiles.len()), (Some("radial"), 8));
    assert_eq!(v.tiles.iter().map(|t| t.col).collect::<Vec<_>>(), (0..8).collect::<Vec<u8>>());
    assert_eq!((v.tiles[0].id.as_str(), v.tiles[3].id.as_str()), ("top", "fourth"));
    assert_eq!(v.tiles[1].kind, "empty", "an empty place stays empty");
}

#[test]
fn a_dial_on_a_ring_turns_and_is_pressed_and_shows_its_number() {
    let volume = json!({ "id": "vol", "label": "Volume", "kind": { "type": "dial", "plugin": "p", "action_type": "a", "min": 0, "max": 100, "unit": "%" } });
    let d = ring_doc(&[(2, volume.clone())]);
    let mut s = ViewState::open(&d, None, None, Some("r"), 8, 1);
    let ok = |_: &str| false;
    let run = |trigger, value| Effect::Execute { profile: "r".into(), slice: "vol".into(), trigger, value };
    assert_eq!(s.apply(&d, ring_input("dialRotate", 2, -3), &ok), run("left", Some(3.0)));
    assert_eq!(s.apply(&d, ring_input("dialDown", 2, 0), &ok), run("down", None));
    assert_eq!(s.apply(&d, ring_input("dialUp", 2, 0), &ok), run("up", None));
    assert_eq!(s.apply(&d, ring_input("keyDown", 2, 0), &ok), Effect::None, "a dial is no key");
    let live = |id: &str| (id == "vol").then(|| SliceRuntime { state: Some("42".into()), ..Default::default() });
    let t = &s.view(&d, 1, &live).tiles[2];
    assert_eq!((t.kind.as_str(), t.title.as_str(), t.value_text.as_deref()), ("dial", "Volume", Some("42%")));
    assert_eq!(t.bar.as_ref().map(|b| b.value), Some(42.0));

    // The same dial on a Stream Deck's key is still refused.
    let (hw, _) = device_doc("t-ring-hw", &[(2, volume)]);
    let mut s = ViewState::open(&hw, None, None, Some("p1"), 4, 4);
    assert_eq!(s.apply(&hw, ring_input("dialRotate", 2, 1), &ok), Effect::None);
    assert_eq!(s.view(&hw, 1, &none).tiles[2].kind, "empty");
    crate::profile_types::set_plugin_types("t-ring-hw", &[]);
}

#[test]
fn a_folder_on_a_ring_has_back_at_the_top_and_seven_places() {
    let folder = json!({ "id": "f", "label": "F", "kind": { "type": "folder", "slices": grid("f", &[(0, btn("hidden")), (1, btn("in"))]) } });
    let d = ring_doc(&[(4, folder)]);
    let mut s = ViewState::open(&d, None, None, Some("r"), 8, 1);
    let ok = |_: &str| false;
    assert_eq!(s.apply(&d, ring_input("keyDown", 4, 0), &ok), Effect::Changed);
    let v = s.view(&d, 2, &none);
    assert_eq!((v.tiles[0].kind.as_str(), v.tiles[1].id.as_str(), v.tiles.len()), ("back", "in", 8));
    assert_eq!(s.apply(&d, ring_input("keyDown", 0, 0), &ok), Effect::Changed);
    assert_eq!(s.folder, None);
}
