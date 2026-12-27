//! What can go in the place that is selected: NerveDeck's actions and those of the plugins, and the tiles that hold
//! others. One is clicked, or dragged to where it should be.

use std::rc::Rc;

use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IndexPath, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_core::actions::Actions;
use nervedeck_core::profile_types::{DIAL, DIAL_SLOT, FOLDER, KEY, LINK, MULTI};
use serde_json::Value;

use crate::canvas::Canvas;
use crate::cells;
use crate::icons::icon;
use crate::inspector::DIAL_LAYOUTS;
use crate::tile::chip;

/// The action a new step of a multi action has.
pub const FIRST_STEP: &str = "keybind";

/// A tile that isn't in a profile yet.
#[derive(Clone, PartialEq)]
pub struct New {
    pub name: SharedString,
    pub item: Value,
}

impl Render for New {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.name.clone(), cx)
    }
}

/// What a place takes, on two pages when that is both.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Page {
    #[default]
    Keys,
    Dials,
}

impl Page {
    const ALL: [(Self, &str); 2] = [(Self::Keys, "Keys"), (Self::Dials, "Dials")];

    fn holds(self, kind: &str) -> bool {
        matches!(kind, DIAL | DIAL_SLOT) == (self == Self::Dials)
    }
}

pub struct Add {
    list: Entity<ListState<Offers>>,
    actions: Rc<Actions>,
    /// The kinds of tile the place takes.
    kinds: Vec<&'static str>,
    /// The page that was picked. A place that has only the other one shows that.
    page: Page,
}

impl EventEmitter<New> for Add {}

impl Add {
    pub fn new(canvas: WeakEntity<Canvas>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let offers = Offers { canvas, groups: Vec::new(), found: Vec::new(), words: String::new(), on: None, chosen: None };
        let list = cx.new(|cx| ListState::new(offers, window, cx).searchable(true));
        cx.subscribe(&list, |_, list, event: &ListEvent, cx| {
            if let ListEvent::Confirm(_) = event {
                let chosen = list.update(cx, |list, _| list.delegate_mut().chosen.take());
                chosen.into_iter().for_each(|new| cx.emit(new));
            }
        })
        .detach();
        Self { list, actions: Rc::default(), kinds: Vec::new(), page: Page::default() }
    }

    /// The keyboard goes to the search field, for another action.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.search_for_nothing(window, cx);
        self.list.update(cx, |list, cx| list.focus(window, cx));
    }

    /// What was searched is found, or something else is done now.
    pub fn search_for_nothing(&self, window: &mut Window, cx: &mut App) {
        if self.list.read(cx).delegate().words.is_empty() {
            return;
        }
        self.list.update(cx, |list, cx| {
            list.set_query("", window, cx);
            // That chose the first row, for Enter.
            list.set_selected_index(None, window, cx);
        });
    }

    /// Offer what goes in a place for these `kinds`.
    pub fn offer(&mut self, kinds: Vec<&'static str>, actions: &Rc<Actions>, window: &mut Window, cx: &mut Context<Self>) {
        if self.kinds != kinds || !Rc::ptr_eq(&self.actions, actions) {
            (self.kinds, self.actions) = (kinds, actions.clone());
            self.fill(window, cx);
        }
    }

    fn pages(&self) -> Vec<(Page, &'static str)> {
        Page::ALL.into_iter().filter(|(page, _)| self.kinds.iter().any(|kind| page.holds(kind))).collect()
    }

    fn shown(&self) -> Page {
        let pages = self.pages();
        pages.iter().find(|(page, _)| *page == self.page).or(pages.first()).map_or(self.page, |(page, _)| *page)
    }

    fn turn(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.fill(window, cx);
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let page = self.shown();
        let kinds: Vec<_> = self.kinds.iter().copied().filter(|kind| page.holds(kind)).collect();
        let groups = groups(&kinds, &self.actions);
        self.list.update(cx, |list, cx| {
            let offers = list.delegate_mut();
            offers.groups = groups;
            offers.find();
            list.set_selected_index(None, window, cx);
            cx.notify();
        });
        cx.notify();
    }
}

impl Render for Add {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (pages, shown) = (self.pages(), self.shown());
        let tabs = (pages.len() > 1).then(|| {
            let at = pages.iter().position(|(page, _)| *page == shown).unwrap_or_default();
            let tabs = TabBar::new("kinds").segmented().small().selected_index(at).children(pages.iter().map(|(_, name)| Tab::new().label(*name)));
            tabs.on_click(cx.listener(move |this, at: &usize, window, cx| this.turn(pages[*at].0, window, cx)))
        });
        v_flex()
            .size_full()
            .child(h_flex().h(px(56.)).flex_shrink_0().px_4().justify_between().child(div().font_semibold().child("Add an action")).children(tabs))
            .child(div().flex_1().min_h_0().px_2().child(List::new(&self.list).search_placeholder("Search actions")))
    }
}

struct Group {
    name: SharedString,
    /// Nothing of it works before the user has set it up.
    needs_setup: bool,
    offers: Vec<Offer>,
}

struct Offer {
    icon: Option<String>,
    hint: Option<&'static str>,
    new: New,
}

/// What there is of these `kinds`: first what holds others, then the actions by who brings them.
fn groups(kinds: &[&'static str], actions: &Actions) -> Vec<Group> {
    let holder = |icon: &str, name: &'static str, hint: &'static str, item: Value| Offer { icon: Some(icon.to_owned()), hint: Some(hint), new: New { name: name.into(), item } };
    let dial = |id: &str, icon: &str| DIAL_LAYOUTS.iter().find(|(layout, ..)| *layout == id).map(|(_, name, hint)| holder(icon, name, hint, cells::new_dial(id)));
    let holders = kinds.iter().flat_map(|kind| match *kind {
        MULTI => actions.find(FIRST_STEP).map(|(_, first)| holder("workflow", "Multi action", "Runs several actions, one after the other.", cells::new_multi(first.step("")))).into_iter().collect(),
        FOLDER => vec![holder("folder", "Folder", "Holds more keys.", cells::new_folder())],
        LINK => vec![holder("link", "Link", "Opens another profile.", cells::new_link())],
        DIAL_SLOT => [("stack", "layers"), ("wheel", "refresh-ccw"), ("trigger", "chevrons-left-right")].into_iter().filter_map(|(id, icon)| dial(id, icon)).collect(),
        _ => Vec::new(),
    });
    let holders = Group { name: "Layout".into(), needs_setup: false, offers: holders.collect() };
    let brought = kinds.iter().filter(|kind| matches!(**kind, KEY | DIAL)).flat_map(|kind| actions.choices(kind)).map(|(provider, actions)| {
        let offer = |action: &nervedeck_core::actions::Action| Offer { icon: action.icon.clone(), hint: None, new: New { name: action.label.clone().into(), item: action.item(provider) } };
        Group { name: provider.name.clone().into(), needs_setup: provider.needs_setup, offers: actions.into_iter().map(offer).collect() }
    });
    std::iter::once(holders).filter(|group| !group.offers.is_empty()).chain(brought).collect()
}

struct Offers {
    canvas: WeakEntity<Canvas>,
    groups: Vec<Group>,
    /// Those with what is searched in their name or their group's: groups, and the offers of each.
    found: Vec<(usize, Vec<usize>)>,
    words: String,
    on: Option<IndexPath>,
    chosen: Option<New>,
}

impl Offers {
    fn find(&mut self) {
        let words: Vec<String> = self.words.split_whitespace().map(str::to_lowercase).collect();
        let found = self.groups.iter().enumerate().map(|(n, group)| {
            let fits = |offer: &Offer| {
                let name = format!("{} {}", offer.new.name, group.name).to_lowercase();
                words.iter().all(|word| name.contains(word))
            };
            (n, group.offers.iter().enumerate().filter(|(_, offer)| fits(offer)).map(|(n, _)| n).collect::<Vec<_>>())
        });
        self.found = found.filter(|(_, offers)| !offers.is_empty()).collect();
    }

    fn group(&self, section: usize) -> Option<&Group> {
        self.groups.get(self.found.get(section)?.0)
    }

    fn at(&self, at: IndexPath) -> Option<&Offer> {
        self.group(at.section)?.offers.get(*self.found[at.section].1.get(at.row)?)
    }

    fn is_off(&self, at: IndexPath) -> bool {
        self.group(at.section).is_some_and(|group| group.needs_setup)
    }
}

impl ListDelegate for Offers {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, _: &mut Window, _: &mut Context<ListState<Self>>) -> Task<()> {
        self.words = query.to_owned();
        self.find();
        Task::ready(())
    }

    fn sections_count(&self, _: &App) -> usize {
        self.found.len()
    }

    fn items_count(&self, section: usize, _: &App) -> usize {
        self.found.get(section).map_or(0, |(_, offers)| offers.len())
    }

    fn is_item_disabled(&self, at: IndexPath, _: &App) -> bool {
        self.is_off(at)
    }

    fn render_section_header(&mut self, section: usize, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Option<impl IntoElement> {
        let group = self.group(section)?;
        let muted = cx.theme().muted_foreground;
        let heading = h_flex().h_8().px_2().gap_2().justify_between().text_sm().text_color(muted).child(div().min_w_0().truncate().child(group.name.clone()));
        Some(heading.when(group.needs_setup, |heading| heading.child(div().flex_shrink_0().text_xs().child("Needs setup"))))
    }

    fn render_item(&mut self, at: IndexPath, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Option<ListItem> {
        let (offer, off) = (self.at(at)?, self.is_off(at));
        let (new, picture, hint) = (offer.new.clone(), offer.icon.clone(), offer.hint);
        let line = h_flex().min_w_0().gap_2().child(icon(picture.as_deref(), "square", px(16.), cx)).child(div().min_w_0().truncate().child(new.name.clone()));
        let canvas = self.canvas.clone();
        let row = ListItem::new(at).h_8().px_2().text_sm().rounded(cx.theme().radius).disabled(off).child(line);
        let row = row.when_some(hint, |row, hint| row.tooltip(move |window, cx| Tooltip::new(hint).build(window, cx)));
        Some(row.when(!off, |row| {
            row.on_drag(new, move |new, _, _, cx| {
                drop(canvas.update(cx, |canvas, _| canvas.forget_drag()));
                cx.new(|_| new.clone())
            })
        }))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        Some(self.at(at)?.new.name.clone())
    }

    fn render_empty(&mut self, _: &mut Window, cx: &mut Context<ListState<Self>>) -> impl IntoElement {
        div().p_2().text_sm().text_color(cx.theme().muted_foreground).child("No action has that name.")
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.on = at;
    }

    fn confirm(&mut self, _: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        // Enter comes here also for a row that is off.
        let on = self.on.filter(|at| !self.is_off(*at));
        self.chosen = on.and_then(|at| Some(self.at(at)?.new.clone()));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // Not all of it: GPUI has a `test` too.
    use super::{groups, Actions, DIAL, DIAL_SLOT, FOLDER, KEY, MULTI};

    #[test]
    fn a_place_gets_what_is_for_it() {
        let action = |id: &str, kind: &str| json!({ "id": id, "label": id, "type": kind });
        let plugin = |id: &str, setup: bool| json!({ "manifest": { "id": id, "name": id, "setup_required": setup }, "actions": { "actions": [action("Press", "key"), action("Turn", "dial")] } });
        let actions = Actions::new(&json!({ "plugins": [plugin("Lamps", true), plugin("Music", false)] }));
        let names = |kinds: &[&'static str]| {
            let groups = groups(kinds, &actions);
            groups.into_iter().map(|group| (group.name.to_string(), group.needs_setup, group.offers.into_iter().map(|offer| offer.new.name.to_string()).collect::<Vec<_>>())).collect::<Vec<_>>()
        };
        let keys = names(&[KEY, MULTI, FOLDER]);
        assert_eq!(keys[0], ("Layout".into(), false, vec!["Multi action".into(), "Folder".into()]));
        assert!(keys[1].0 == "NerveDeck Actions" && keys[1].2.contains(&"Run Command".to_owned()) && !keys[1].2.contains(&"Volume".to_owned()));
        assert_eq!(keys[2..], [("Music".into(), false, vec!["Press".into()]), ("Lamps".into(), true, vec!["Press".into()])]);
        let dials = names(&[DIAL, DIAL_SLOT]);
        assert_eq!((dials[0].2.len(), &dials[1].2, &dials[2].2), (3, &vec!["Volume".to_owned()], &vec!["Turn".to_owned()]));
        assert_eq!(names(&[DIAL])[0].0, "NerveDeck Actions", "in a stack there is no other stack");
    }
}
