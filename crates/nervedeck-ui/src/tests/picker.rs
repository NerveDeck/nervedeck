//! What is picked in the dialog with the icons.

use std::time::Duration;

use super::*;

fn opened(cx: &mut TestAppContext) -> Opened {
    let mut say = key("say", "square-terminal");
    say["kind"]["action_type"] = json!("run");
    let mut mic = key("mic", "mic");
    mic["kind"]["action_type"] = json!("light");
    mic["kind"]["states"] = json!([{ "label": "On", "icon": "mic" }, { "label": "Off", "icon": "mic-off" }]);
    let all = vec![(0, say), (1, mic), (2, folder("more", Vec::new())), (9, dial("rooms", "stack", &["Hall", "Attic"]))];
    window(cx, json!({}), vec![profile("all", "All", "test:plus", &[], all)])
}

impl Opened {
    fn tile(&self, cell: usize) -> Value {
        self.fake.borrow().profile("all")["slices"][cell].clone()
    }

    /// The names of the icons in view, and of the one that is there now.
    fn icons(&self, cx: &mut TestAppContext) -> (Vec<String>, Option<String>) {
        self.doing(cx, |window, _| {
            let tiles: Vec<_> = (0..200usize).filter_map(|n| window.try_find(("icon", n))).collect();
            let name = |tile: &gpui_kit::test::ElementSnapshot| tile.label().unwrap().to_owned();
            (tiles.iter().map(name).collect(), tiles.iter().find(|tile| tile.selected() == Some(true)).map(name))
        })
    }

    /// The dialog fades in and out.
    fn wait(&self, cx: &mut TestAppContext) {
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(400));
            self.doing(cx, |window, _| window.refresh());
        }
    }

    fn pick_for(&self, cell: usize, cx: &mut TestAppContext) {
        self.click(("cell", cell), cx);
        self.click("icon", cx);
        self.wait(cx);
    }

    fn is_picking(&self, cx: &mut TestAppContext) -> bool {
        self.wait(cx);
        self.doing(cx, |window, _| window.try_find("no-icon").is_some())
    }

    /// The nth way to add icons.
    fn add(&self, way: usize, cx: &mut TestAppContext) {
        self.click("add-icons", cx);
        self.press(&vec!["down"; way].join(" "), cx);
        self.press("enter", cx);
    }

    /// The headings in view.
    fn sections(&self, cx: &mut TestAppContext) -> Vec<String> {
        self.doing(cx, |window, _| (0..9usize).filter_map(|n| Some(window.try_find(("section", n))?.label()?.to_owned())).collect())
    }

    fn asked_for(&self, what: impl Fn(&Request) -> Option<String>) -> Vec<String> {
        self.fake.borrow().asked.iter().filter_map(what).collect()
    }
}

#[gpui_kit::test]
fn an_icon_is_searched_and_picked_with_enter(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click(("cell", 0usize), cx);
    open.click("title", cx);
    open.type_in("!", cx);
    open.pick_for(0, cx);
    let (all, now) = open.icons(cx);
    assert_eq!((&all[..3], now), (&["mic".to_owned(), "logo.png".to_owned(), "Fire".to_owned()][..], None), "the recent ones, the user's and a pack's");
    open.type_in("square term", cx);
    assert_eq!(open.icons(cx), (vec!["square-terminal, terminal-square".to_owned()], Some("square-terminal, terminal-square".to_owned())));
    open.press(&ctrl("a"), cx);
    open.type_in("no such icon", cx);
    open.press("enter", cx);
    assert!(open.is_picking(cx), "there is nothing to pick");
    open.press(&ctrl("a"), cx);
    open.type_in("mic", cx);
    open.press("enter", cx);
    assert!(!open.is_picking(cx));
    let tile = open.tile(0);
    assert_eq!((&tile["icon"], &tile["label"]), (&json!("mic"), &json!("say!")));
    assert_eq!(open.asked_for(|request| if let Request::RememberIcon { icon } = request { Some(icon.clone()) } else { None }), ["mic"]);
    open.click("canvas", cx);
    open.click(("cell", 0usize), cx);
    open.press(&ctrl("z"), cx);
    let tile = open.tile(0);
    assert_eq!((&tile["icon"], &tile["label"]), (&json!("square-terminal"), &json!("say!")), "only the icon is undone");
}

#[gpui_kit::test]
fn the_keyboard_goes_into_the_icons_and_back(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.pick_for(0, cx);
    // The recent one, the user's below it, back out of the grid to what is typed, and in again.
    open.press("down down up up", cx);
    open.type_in("arrow", cx);
    let (found, _) = open.icons(cx);
    open.press("down right right enter", cx);
    assert!(!open.is_picking(cx));
    assert_eq!(open.tile(0)["icon"], json!(found[2]));

    open.pick_for(0, cx);
    open.press("down m i c", cx);
    assert_eq!(open.icons(cx).0[0], "mic", "typed on the icons");
    open.press("escape", cx);
    assert!(!open.is_picking(cx));
    assert_eq!(open.tile(0)["icon"], json!(found[2]), "nothing was picked");
}

#[gpui_kit::test]
fn each_state_has_its_icon_or_none(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.click(("cell", 1usize), cx);
    open.click(("state", 1usize), cx);
    open.click("icon", cx);
    open.wait(cx);
    open.type_in("volume-x", cx);
    open.click(("icon", 0usize), cx);
    assert!(!open.is_picking(cx));
    let tile = open.tile(1);
    assert_eq!((&tile["icon"], &tile["kind"]["states"][0]["icon"], &tile["kind"]["states"][1]["icon"]), (&json!("mic"), &json!("mic"), &json!("volume-x")));
    open.click(("state", 0usize), cx);
    open.click("icon", cx);
    open.wait(cx);
    open.click("no-icon", cx);
    assert!(!open.is_picking(cx));
    let tile = open.tile(1);
    assert_eq!((&tile["icon"], &tile["kind"]["states"][0]["icon"]), (&Value::Null, &Value::Null));

    open.click(("cell", 9usize), cx);
    assert!(open.doing(cx, |window, _| window.try_find("icon").is_none()), "a stack shows the icons of its actions");
}

#[gpui_kit::test]
fn pictures_are_asked_for_once_and_only_what_is_in_view(cx: &mut TestAppContext) {
    let open = opened(cx);
    let pictures = || open.asked_for(|request| if let Request::GetIconThumbnails { icons, .. } = request { Some(icons.join(" ")) } else { None });
    open.pick_for(0, cx);
    assert_eq!(pictures(), ["imports/logo.png packs/lava/icons/fire.gif"]);
    // Without the user's own and without the pack.
    open.click(("section", 1usize), cx);
    open.click(("section", 2usize), cx);
    assert_eq!(open.icons(cx).0[..2], ["mic".to_owned(), "a-arrow-down".to_owned()]);
    open.type_in("lava", cx);
    assert_eq!(open.icons(cx).0, ["Fire"], "found in what is closed too");
    assert_eq!(pictures().len(), 1);
    // It moves while the mouse is on it.
    let played = || open.asked_for(|request| if let Request::GetIconImage { icon, .. } = request { Some(icon.clone()) } else { None }).into_iter().filter(|icon| icon.starts_with("packs/")).collect::<Vec<_>>();
    assert!(played().is_empty());
    open.doing(cx, |window, cx| window.hover(("icon", 0usize), cx));
    assert_eq!(played(), ["packs/lava/icons/fire.gif"]);
}

#[gpui_kit::test]
fn an_own_icon_is_added_and_picked_at_once(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.pick_for(0, cx);
    open.add(1, cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.multiple);
        None
    });
    assert!(open.is_picking(cx), "thought better of it");
    open.add(1, cx);
    cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/cat.png".into()]));
    assert!(!open.is_picking(cx));
    assert_eq!(open.tile(0)["icon"], "imports/cat.png");
    assert_eq!(open.asked_for(|request| if let Request::RememberIcon { icon } = request { Some(icon.clone()) } else { None }), ["imports/cat.png"]);

    // Copied: an address, then the text of one.
    for (text, icon) in [("https://example.com/a.png", "imports/loaded.png"), ("<svg/>", "imports/pasted-icon.svg")] {
        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text.into()));
        open.pick_for(0, cx);
        open.add(2, cx);
        assert!(!open.is_picking(cx));
        assert_eq!(open.tile(0)["icon"], icon);
    }

    // What can't be added is said, and the next one is tried all the same.
    open.pick_for(0, cx);
    open.fake.borrow_mut().refuses = Some("not a picture".into());
    open.add(2, cx);
    let wrong = |cx: &mut TestAppContext| open.doing(cx, |window, _| window.try_find("wrong").map(|line| line.label().unwrap().to_owned()));
    assert!(open.is_picking(cx) && wrong(cx).unwrap().contains("not a picture"));
    open.fake.borrow_mut().refuses = None;
    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(" ".into()));
    open.add(2, cx);
    assert!(wrong(cx).unwrap().contains("no picture"));
    open.add(1, cx);
    assert_eq!(wrong(cx), None);
    cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/dog.png".into()]));
    assert!(!open.is_picking(cx));
    assert_eq!(open.tile(0)["icon"], "imports/dog.png");
}

#[gpui_kit::test]
fn an_icon_that_comes_after_the_dialog_was_closed_changes_nothing(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.pick_for(0, cx);
    open.add(1, cx);
    open.fake.borrow_mut().hold = true;
    cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/cat.png".into()]));
    cx.run_until_parked();
    open.press("escape", cx);
    // The dialog is still fading out.
    let (then, outcome) = open.fake.borrow_mut().held.pop().unwrap();
    open.fake.borrow_mut().hold = false;
    then(outcome);
    assert!(!open.is_picking(cx));
    assert_eq!(open.tile(0)["icon"], "square-terminal");
}

#[gpui_kit::test]
fn a_pack_that_comes_after_the_dialog_was_closed_is_drawn_all_the_same(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.pick_for(0, cx);
    open.type_in("fire", cx);
    open.click(("icon", 0usize), cx);
    assert!(!open.is_picking(cx));
    let drawn = || open.asked_for(|request| if let Request::GetIconImage { icon, .. } = request { Some(icon.clone()) } else { None }).iter().filter(|icon| icon.starts_with("packs/lava/")).count();
    let messages = |cx: &mut TestAppContext| open.doing(cx, |window, cx| gpui_kit::component::WindowExt::notifications(window, cx).len());
    let before = drawn();
    for (refuses, asked, said) in [(None, before + 1, 0), (Some("not a ZIP file".to_owned()), before + 1, 1)] {
        open.pick_for(0, cx);
        open.fake.borrow_mut().refuses = refuses;
        open.add(3, cx);
        open.fake.borrow_mut().hold = true;
        cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/lava.zip".into()]));
        cx.run_until_parked();
        open.press("escape", cx);
        assert!(!open.is_picking(cx));
        let (then, outcome) = open.fake.borrow_mut().held.pop().unwrap();
        open.fake.borrow_mut().hold = false;
        then(outcome);
        cx.run_until_parked();
        assert_eq!((messages(cx), drawn()), (said, asked));
    }
}

#[gpui_kit::test]
fn a_pack_is_added_and_removed(cx: &mut TestAppContext) {
    let open = opened(cx);
    open.pick_for(0, cx);
    open.type_in("mic", cx);
    open.add(3, cx);
    cx.simulate_path_prompt_response(|_| Some(vec!["/tmp/glow.zip".into()]));
    assert!(open.is_picking(cx), "there is something to pick from now");
    // All is shown again, with the new one in the middle.
    assert_eq!(open.sections(cx), ["Your icons", "lava", "glow", "Lucide"]);
    let pictures = || open.asked_for(|request| if let Request::GetIconThumbnails { icons, .. } = request { Some(icons.join(" ")) } else { None });
    assert!(pictures().last().unwrap().contains("packs/glow/icons/fire.gif"));

    // Asked first; Enter alone is Cancel.
    let removed = || open.asked_for(|request| if let Request::RemoveIconPack { id } = request { Some(id.clone()) } else { None });
    open.click(("pack", 2usize), cx);
    open.press("up enter", cx);
    open.wait(cx);
    open.click("cancel", cx);
    open.wait(cx);
    assert!(removed().is_empty());
    open.click(("pack", 2usize), cx);
    open.press("up enter", cx);
    open.wait(cx);
    open.click("ok", cx);
    assert!(open.is_picking(cx));
    let left = open.sections(cx);
    assert!(removed() == ["lava"] && left.contains(&"glow".into()) && !left.contains(&"lava".into()), "{left:?}");

    open.click(("pack", 2usize), cx);
    open.press("down enter", cx);
    assert_eq!(open.asked_for(|request| if let Request::OpenExternal { url } = request { Some(url.clone()) } else { None }), ["https://example.com"]);
}
