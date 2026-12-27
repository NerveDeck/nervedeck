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
