//! Go to (Ctrl+K): type a few letters of a profile, a page, a section of the settings or a plugin, and Enter goes
//! there.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{ProfileEntry, Request};
use nervedeck_core::profile_types::ProfileType;
use serde_json::Value;

use crate::canvas::edit::shortcut;
use crate::engine::ask;
use crate::frame::Page;
use crate::plugins::known;
use crate::settings::{Section, SECTIONS};
use crate::{icons, profiles, tile};

actions!(go_to, [GoTo, Up, Down]);

/// The built-in actions are no plugin to look at.
const BUILT_IN: &str = "nervedeck-actions";

/// How tall the list is at most.
const LIST: Pixels = px(360.);

pub fn init(cx: &mut App) {
    let field = Some("GoTo > Input");
    cx.bind_keys([shortcut("cmd-k", "ctrl-k", GoTo, None), KeyBinding::new("up", Up, field), KeyBinding::new("down", Down, field)]);
}

/// Where it goes.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    Profile(String),
    Page(Page),
    Section(Section),
    Plugin(String),
}

/// The part of the list it is in.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Group {
    Profiles,
    Pages,
    Settings,
    Plugins,
}

impl Group {
    fn name(self) -> &'static str {
        match self {
            Group::Profiles => "Profiles",
            Group::Pages => "Pages",
            Group::Settings => "Settings",
            Group::Plugins => "Plugins",
        }
    }
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub place: Place,
    pub name: String,
    /// What is said at its right.
    hint: Option<String>,
    /// Its icon, and what is drawn when it has none or that can't be.
    icon: Option<String>,
    instead: &'static str,
    group: Group,
    /// What else it is found by.
    also: Vec<String>,
}

impl Entry {
    fn has(&self, word: &str) -> bool {
        let found = |text: &str| text.to_lowercase().contains(word);
        found(&self.name) || self.hint.as_deref().is_some_and(found) || self.also.iter().any(|text| found(text))
    }
}

/// The keys that show a page, as they are written.
fn keys(page: Page) -> &'static str {
    let mac = cfg!(target_os = "macos");
    match page {
        Page::Profiles if mac => "⌘1",
        Page::Profiles => "Ctrl+1",
        Page::Devices if mac => "⌘2",
        Page::Devices => "Ctrl+2",
        Page::Plugins if mac => "⌘3",
        Page::Plugins => "Ctrl+3",
        Page::Settings if mac => "⌘,",
        Page::Settings => "Ctrl+,",
    }
}

/// The profiles, the pages and the sections of the settings, in the order they show.
pub fn entries(types: &[ProfileType], list: &[ProfileEntry]) -> Vec<Entry> {
    let profiles = profiles::lines(types, list, "").into_iter().filter_map(|line| match line {
        profiles::Line::Profile(profile) => Some(profile),
        profiles::Line::Layout(_) => None,
    });
    let profiles = profiles.map(|profile| Entry {
        place: Place::Profile(profile.id.clone()),
        name: profiles::name_of(profile).to_string(),
        hint: Some(profiles::layout_of(types, profile).to_owned()),
        icon: profile.icon.clone(),
        instead: "layout-grid",
        group: Group::Profiles,
        also: profile.tags.clone(),
    });
    let pages = [(Page::Profiles, "Profiles", "layout-grid"), (Page::Devices, "Devices", "smartphone"), (Page::Plugins, "Plugins", "puzzle"), (Page::Settings, "Settings", "settings")];
    let pages = pages.into_iter().map(|(page, name, icon)| Entry {
        place: Place::Page(page),
        name: name.to_owned(),
        hint: Some(keys(page).to_owned()),
        icon: None,
        instead: icon,
        group: Group::Pages,
        also: Vec::new(),
    });
    let sections = SECTIONS.into_iter().map(|(section, name, icon, _)| Entry {
        place: Place::Section(section),
        name: name.to_owned(),
        // Its heading says that.
        hint: None,
        icon: None,
        instead: icon,
        group: Group::Settings,
        also: vec!["Settings".to_owned()],
    });
    profiles.chain(pages).chain(sections).collect()
}

/// The installed plugins, from the engine's catalog.
pub fn plugins(catalog: &Value) -> Vec<Entry> {
    let installed = known::installed(catalog).into_iter().filter(|plugin| plugin.id != BUILT_IN);
    let entries = installed.map(|plugin| Entry {
        place: Place::Plugin(plugin.id.clone()),
        name: plugin.name,
        hint: None,
        icon: plugin.icon,
        instead: "puzzle",
        group: Group::Plugins,
        also: vec![plugin.id],
    });
    entries.collect()
}

/// The entries that have every word of `search`, by their place in `all`.
pub fn find(all: &[Entry], search: &str) -> Vec<usize> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    (0..all.len()).filter(|&at| words.iter().all(|word| all[at].has(word))).collect()
}

/// It was chosen where to go.
pub struct Chose(pub Place);

pub struct GoToList {
    all: Vec<Entry>,
    search: Entity<InputState>,
    /// What has every word, by its place in `all`.
    found: Vec<usize>,
    /// The line of `found` Enter goes to.
    on: usize,
    /// The plugins are on their way.
    is_waiting: bool,
    /// Enter was pressed before they came, and nothing else matched.
    is_pending: bool,
    scroll: ScrollHandle,
}

impl EventEmitter<Chose> for GoToList {}

impl GoToList {
    fn new(all: Vec<Entry>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Where to?"));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.is_pending = false;
                this.fill(cx);
            }
            InputEvent::PressEnter { .. } => this.choose(None, cx),
            _ => {}
        })
        .detach();
        let catalog = ask::<String>(Request::GetPlugins {}, cx);
        cx.spawn(async move |this, cx| {
            // Without them the rest can still be gone to.
            let plugins = catalog.await.ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).map(|catalog| plugins(&catalog)).unwrap_or_default();
            this.update(cx, |this, cx| this.take(plugins, cx))
        })
        .detach();
        let mut list = Self { all, search, found: Vec::new(), on: 0, is_waiting: true, is_pending: false, scroll: ScrollHandle::new() };
        list.fill(cx);
        list
    }

    fn take(&mut self, plugins: Vec<Entry>, cx: &mut Context<Self>) {
        self.all.extend(plugins);
        self.is_waiting = false;
        // They come last: what was in view stays where it was.
        self.found = find(&self.all, &self.search.read(cx).value());
        if std::mem::take(&mut self.is_pending) {
            self.choose(None, cx);
        }
        cx.notify();
    }

    fn fill(&mut self, cx: &mut Context<Self>) {
        self.found = find(&self.all, &self.search.read(cx).value());
        self.on = 0;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.found.len() as isize;
        if count == 0 {
            return;
        }
        self.on = (self.on as isize + by).rem_euclid(count) as usize;
        self.scroll.scroll_to_item(self.line_of(self.on));
        cx.notify();
    }

    /// Where the entry is among the lines, which have a heading before each group.
    fn line_of(&self, on: usize) -> usize {
        let mut line = 0;
        let mut group = None;
        for (at, &entry) in self.found.iter().enumerate() {
            let of = self.all[entry].group;
            if group != Some(of) {
                group = Some(of);
                line += 1;
            }
            if at == on {
                return line;
            }
            line += 1;
        }
        line
    }

    /// Go where the line `at` of what was found leads, or the one Enter is on.
    fn choose(&mut self, at: Option<usize>, cx: &mut Context<Self>) {
        match self.found.get(at.unwrap_or(self.on)) {
            Some(&entry) => cx.emit(Chose(self.all[entry].place.clone())),
            None => self.is_pending = self.is_waiting,
        }
    }

    fn row(&self, at: usize, entry: &Entry, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let on = at == self.on;
        let (muted, accent, accent_text, radius) = (theme.muted_foreground, theme.accent, theme.accent_foreground, theme.radius);
        let picture = icons::icon(entry.icon.as_deref(), entry.instead, px(16.), cx);
        h_flex()
            .id(("go-to", at))
            .role(Role::ListBoxOption)
            .aria_label(SharedString::from(entry.name.clone()))
            .aria_selected(on)
            .h_9()
            .flex_shrink_0()
            .w_full()
            .px_2()
            .gap_2()
            .rounded(radius)
            .text_sm()
            .map(|row| match on {
                true => row.bg(accent).text_color(accent_text),
                false => row.hover(|row| row.bg(accent.opacity(0.5))),
            })
            .child(picture)
            .child(div().flex_1().min_w_0().truncate().font_medium().child(entry.name.clone()))
            .children(entry.hint.clone().map(|hint| div().flex_shrink_0().text_xs().text_color(muted).child(hint)))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(Some(at), cx)))
            .test_support()
            .into_any_element()
    }
}

impl Render for GoToList {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let mut lines = Vec::new();
        let mut group = None;
        for (at, &entry) in self.found.iter().enumerate() {
            let entry = self.all[entry].clone();
            if group != Some(entry.group) {
                group = Some(entry.group);
                let heading = h_flex().h_7().flex_shrink_0().px_2().when(at > 0, |line| line.mt_2()).text_xs().text_color(muted).child(entry.group.name());
                lines.push(heading.into_any_element());
            }
            lines.push(self.row(at, &entry, cx));
        }
        let nothing = (self.found.is_empty() && !self.is_waiting).then(|| div().id("go-to-nothing").p_2().text_sm().text_color(muted).child("Nothing by that name.").test_support());
        let list = v_flex()
            .id("go-to-list")
            .role(Role::ListBox)
            .aria_label("Places")
            .w_full()
            .max_h(LIST)
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .children(lines)
            .children(nothing);
        v_flex()
            .key_context("GoTo")
            .on_action(cx.listener(|this, _: &Up, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Down, _, cx| this.step(1, cx)))
            // The keys that opened it close it. The window doesn't hear them from here.
            .on_action(|_: &GoTo, window, cx| window.close_dialog(cx))
            .gap_2()
            .child(Input::new(&self.search).id("go-to-search").prefix(tile::lucide("search").small().text_color(muted)).cleanable(true))
            .child(div().relative().w_full().child(list).vertical_scrollbar(&self.scroll))
    }
}

/// Ask where to go. `chose` hears it; it hears nothing when the dialog is closed.
pub fn open(all: Vec<Entry>, chose: impl Fn(Place, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let list = cx.new(|cx| GoToList::new(all, window, cx));
    let heard = window.subscribe(&list, cx, move |_, Chose(place), window, cx| {
        window.close_dialog(cx);
        chose(place.clone(), window, cx);
    });
    heard.detach();
    let search = list.read(cx).search.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        // Enter goes somewhere, which closes it.
        dialog.w(px(520.)).title("Go to").on_ok(|_, _, _| false).child(list.clone())
    });
    search.update(cx, |search, cx| search.focus(window, cx));
}

#[cfg(test)]
mod tests {
    use nervedeck_api::ProfileEntry;
    use serde_json::json;

    use super::{entries, find, plugins, Place};
    use crate::frame::Page;
    use crate::settings::Section;

    fn profile(id: &str, name: &str, tags: &[&str]) -> ProfileEntry {
        serde_json::from_value(json!({ "id": id, "name": name, "type": "grid", "tags": tags })).unwrap()
    }

    #[test]
    fn every_word_is_somewhere_in_what_an_entry_says() {
        let list = [profile("day", "Day", &["work"]), profile("night", "Night", &[])];
        let mut all = entries(&[], &list);
        all.extend(plugins(&json!({ "plugins": [
            { "manifest": { "id": "com.obs", "name": "OBS Studio" } },
            { "manifest": { "id": "nervedeck-actions", "name": "Actions" } },
        ] })));
        let found = |search: &str| find(&all, search).into_iter().map(|at| all[at].place.clone()).collect::<Vec<_>>();
        assert_eq!(found("day"), [Place::Profile("day".into())]);
        assert_eq!(found("WORK"), [Place::Profile("day".into())], "by its tags");
        assert_eq!(found("dev"), [Place::Page(Page::Devices)]);
        assert_eq!(found("upd"), [Place::Section(Section::Updates)]);
        assert_eq!(found("settings upd"), [Place::Section(Section::Updates)], "their heading counts");
        assert_eq!(found("obs"), [Place::Plugin("com.obs".into())]);
        assert!(found("actions").is_empty(), "the built-in actions are no plugin");
        assert!(found("nothing").is_empty());
        assert_eq!(found("").len(), 2 + 4 + 6 + 1, "all of them");
    }
}
