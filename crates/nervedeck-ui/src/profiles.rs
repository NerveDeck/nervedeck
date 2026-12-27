//! The profiles: the list of them, and the open one.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{DeckIndex, ProfileEntry, Request};
use nervedeck_core::deck;
use nervedeck_core::profile_types::{self, ProfileType};

use crate::canvas::{profile_name, Canvas, Open};
use crate::engine::ask;
use crate::icons::icon;
use crate::inspector::{DeleteProfile, Inspector};

pub mod edit;
use edit::{Added, Delete, MoveDown, MoveUp, NewProfile, Rename, Renaming};

const LIST_W: Pixels = px(220.);
/// In place of a layout's name, when the plugin that brings the layout is gone.
pub const MISSING: &str = "Plugin missing";

pub struct Profiles {
    types: Vec<ProfileType>,
    list: Vec<ProfileEntry>,
    /// The id of the profile shown.
    open: Option<String>,
    canvas: Entity<Canvas>,
    inspector: Entity<Inspector>,
    search: Entity<InputState>,
    keys: FocusHandle,
    scroll: ScrollHandle,
    /// How often the list was asked for, or changed here. Only the answer to the last time counts.
    asked: usize,
    added: Option<Added>,
    renaming: Option<Renaming>,
}

impl Profiles {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search profiles"));
        cx.subscribe(&search, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let canvas = cx.new(|cx| Canvas::new(window, cx));
        // Its name or its layout may have been changed or changed back.
        cx.observe_in(&canvas, window, |this, canvas, window, cx| {
            if canvas.read(cx).layout() != this.entry(cx).map(|open| this.drawn_as(&open).id).as_ref() {
                this.show(window, cx);
            }
            cx.notify();
        })
        .detach();
        let inspector = cx.new(|cx| Inspector::new(canvas.clone(), window, cx));
        cx.subscribe_in(&inspector, window, |this, _, _: &DeleteProfile, window, cx| this.ask_to_delete(&Delete, window, cx)).detach();
        let mut profiles = Self {
            types: Vec::new(),
            list: Vec::new(),
            open: None,
            canvas,
            inspector,
            search,
            keys: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            asked: 0,
            added: None,
            renaming: None,
        };
        profiles.load(true, window, cx);
        profiles
    }

    /// Read the list again, and what plugins bring to it if that may be something else now.
    pub fn load(&mut self, plugins: bool, window: &mut Window, cx: &mut Context<Self>) {
        let types = plugins.then(|| ask::<Vec<ProfileType>>(Request::GetProfileTypes {}, cx));
        if plugins {
            self.load_actions(window, cx);
        }
        let index = ask::<DeckIndex>(Request::GetDeckIndex {}, cx);
        self.asked += 1;
        let number = self.asked;
        cx.spawn_in(window, async move |this, cx| {
            let answers = async {
                let types = if let Some(types) = types { Some(types.await?) } else { None };
                Ok::<_, String>((types, index.await?))
            };
            let answers = answers.await;
            this.update_in(cx, |this, window, cx| match answers {
                Ok((types, index)) => {
                    if let Some(types) = types {
                        this.inspector.update(cx, |inspector, cx| inspector.set_layouts(types.clone(), window, cx));
                        this.types = types;
                    }
                    if number == this.asked {
                        this.take(index.profiles, window, cx);
                    }
                }
                Err(e) => window.push_notification((NotificationType::Error, SharedString::from(e)), cx),
            })
        })
        .detach();
    }

    fn load_actions(&self, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = ask::<String>(Request::GetPlugins {}, cx);
        let inspector = self.inspector.clone();
        cx.spawn_in(window, async move |_, cx| {
            let catalog = catalog.await.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
            cx.update(|window, cx| match catalog {
                Ok(catalog) => inspector.update(cx, |inspector, cx| inspector.set_actions(&catalog, window, cx)),
                Err(e) => window.push_notification((NotificationType::Error, SharedString::from(format!("The plugins can't be read: {e}"))), cx),
            })
        })
        .detach();
    }

    fn take(&mut self, list: Vec<ProfileEntry>, window: &mut Window, cx: &mut Context<Self>) {
        self.inspector.update(cx, |inspector, cx| inspector.set_profiles(list.clone(), window, cx));
        self.list = list;
        let is_there = |id: &str| self.list.iter().any(|p| p.id == id);
        self.canvas.update(cx, |canvas, _| canvas.keep(is_there));
        self.renaming.take_if(|renaming| !is_there(&renaming.id));
        let added = self.added.take_if(|added| is_there(&added.id));
        let open = self.open.take_if(|open| is_there(open));
        self.open = added.as_ref().map(|added| added.id.clone()).or(open);
        if let Some(Added { id, .. }) = &added {
            if self.listed(cx).iter().all(|(_, listed)| listed != id) {
                self.search.update(cx, |search, cx| search.set_value("", window, cx));
            }
            let at = self.listed(cx).into_iter().find(|(_, listed)| listed == id);
            self.scroll.scroll_to_item(at.map_or(0, |(line, _)| line));
        }
        if self.open.is_none() {
            let first = self.listed(cx).into_iter().next().map(|(_, id)| id);
            self.open = first.or_else(|| Some(self.list.first()?.id.clone()));
        }
        self.show(window, cx);
        if added.is_some_and(|added| added.rename) {
            self.rename(&Rename, window, cx);
        }
        cx.notify();
    }

    /// The profiles, with what was just changed.
    fn live(&self, cx: &App) -> Vec<ProfileEntry> {
        self.list.iter().map(|profile| self.live_one(profile, cx)).collect()
    }

    fn live_one(&self, profile: &ProfileEntry, cx: &App) -> ProfileEntry {
        let Some(ahead) = self.canvas.read(cx).ahead(&profile.id) else { return profile.clone() };
        ProfileEntry {
            name: ahead["name"].as_str().map(str::to_owned),
            icon: ahead["icon"].as_str().map(str::to_owned),
            layout: deck::profile_type(ahead).to_owned(),
            tags: deck::clean_tags(&ahead["tags"]),
            ..profile.clone()
        }
    }

    /// The list as it is on the screen now, of [`Self::live`].
    fn lines<'a>(&'a self, live: &'a [ProfileEntry], cx: &App) -> Vec<Line<'a>> {
        lines(&self.types, live, &self.search.read(cx).value())
    }

    /// The profiles in it: the line and the id of each.
    fn listed(&self, cx: &App) -> Vec<(usize, String)> {
        let live = self.live(cx);
        let lines = self.lines(&live, cx).into_iter().enumerate();
        lines.filter_map(|(at, line)| if let Line::Profile(profile) = line { Some((at, profile.id.clone())) } else { None }).collect()
    }

    fn open(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(id);
        self.show(window, cx);
        cx.notify();
    }

    /// The open profile.
    fn entry(&self, cx: &App) -> Option<ProfileEntry> {
        Some(self.live_one(self.list.iter().find(|p| Some(&p.id) == self.open.as_ref())?, cx))
    }

    /// Its layout, or the plain grid when the plugin that brings the layout is gone.
    fn drawn_as(&self, profile: &ProfileEntry) -> ProfileType {
        self.types.iter().find(|t| t.id == profile.layout).cloned().or_else(|| profile_types::get(profile_types::GRID_TYPE)).expect("the grid type exists")
    }

    /// Have the canvas show the open profile.
    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.entry(cx).map(|profile| Open {
            id: profile.id.clone(),
            name: name_of(&profile),
            layout_name: SharedString::from(layout_of(&self.types, &profile).to_owned()),
            layout: self.drawn_as(&profile),
        });
        self.canvas.update(cx, |canvas, cx| canvas.show(open, window, cx));
    }

    pub fn canvas(&self) -> &Entity<Canvas> {
        &self.canvas
    }

    pub fn inspector(&self) -> &Entity<Inspector> {
        &self.inspector
    }

    /// The arrow keys, Home and End go through the profiles that are listed.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.renaming.is_some() {
            // The other keys are the text field's.
            if event.keystroke.key == "escape" {
                self.named(false, window, cx);
                self.keys.focus(window, cx);
                cx.stop_propagation();
            }
            return;
        }
        let mut listed = self.listed(cx);
        let Some(last) = listed.len().checked_sub(1) else { return };
        let at = listed.iter().position(|(_, id)| Some(id) == self.open.as_ref());
        let to = match (event.keystroke.key.as_str(), at) {
            _ if event.keystroke.modifiers.modified() => return,
            ("home", _) | ("down", None) => 0,
            ("end", _) | ("up", None) => last,
            ("down", Some(at)) => (at + 1).min(last),
            ("up", Some(at)) => at.saturating_sub(1),
            _ => return,
        };
        let (line, id) = listed.swap_remove(to);
        // The first one brings its layout's name with it.
        self.scroll.scroll_to_item(if to == 0 { 0 } else { line });
        self.open(id, window, cx);
        cx.stop_propagation();
    }

    fn row(&self, profile: &ProfileEntry, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.open.as_ref() == Some(&profile.id);
        let (id, right, menu) = (profile.id.clone(), profile.id.clone(), cx.entity());
        let picture = icon(profile.icon.as_deref(), "layout-grid", px(16.), cx);
        let theme = cx.theme();
        let row = h_flex().h_8().pl_2().gap_2().flex_shrink_0().border_1().border_color(if on && focused { theme.ring } else { transparent_black() });
        if let Some(renaming) = self.renaming.as_ref().filter(|renaming| renaming.id == id) {
            let name = Input::new(&renaming.input).id("rename").small().aria_label("Profile name");
            return row.child(picture).child(div().flex_1().min_w_0().child(name)).into_any_element();
        }
        row.id(SharedString::from(&id))
            .role(Role::ListBoxOption)
            .aria_label(name_of(profile))
            .aria_selected(on)
            .pr_2()
            .rounded(theme.radius)
            .text_sm()
            .map(|row| match on {
                true => row.font_medium().bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground),
                false => row.hover(|row| row.bg(theme.sidebar_accent.opacity(0.8))),
            })
            .child(picture)
            .child(div().flex_1().min_w_0().truncate().child(name_of(profile)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| match event.click_count() {
                2 => this.rename(&Rename, window, cx),
                _ => this.open(id.clone(), window, cx),
            }))
            // Before the menu opens: it is about the profile that is open.
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, _, window, cx| this.open(right.clone(), window, cx)))
            .test_support()
            .context_menu(move |popup, _, cx| menu.read(cx).menu(popup, cx))
            .into_any_element()
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.keys.is_focused(window) && window.last_input_was_keyboard();
        let muted = cx.theme().muted_foreground;
        let live = self.live(cx);
        let lines = self.lines(&live, cx);
        let nothing = (lines.is_empty() && !self.list.is_empty()).then(|| div().px_2().text_sm().text_color(muted).child("No profile matches."));
        let lines = lines.into_iter().enumerate().map(|(at, line)| match line {
            Line::Layout(name) => {
                let name = SharedString::from(name.to_owned());
                h_flex().h_8().flex_shrink_0().px_2().when(at > 0, |line| line.mt_3()).text_xs().text_color(muted).child(name).into_any_element()
            }
            Line::Profile(profile) => self.row(profile, focused, cx),
        });
        let lines: Vec<_> = lines.collect();
        let this = cx.entity();
        let add = Button::new("add")
            .ghost()
            .icon(IconName::Plus)
            .accessibility_label("New profile or import")
            .tooltip_with_action("New profile", &NewProfile, None)
            .dropdown_menu(move |menu, _, cx| Self::ways_to_add(&this, menu, cx));
        v_flex()
            .w(LIST_W)
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(h_flex().p_3().gap_1().child(Input::new(&self.search).id("search").cleanable(true).prefix(Icon::new(IconName::Search).small())).child(add))
            .child(
                v_flex()
                    .id("profiles")
                    .role(Role::ListBox)
                    .aria_label("Profiles")
                    .track_focus(&self.keys)
                    .tab_index(0)
                    .key_context(edit::KEYS)
                    .on_key_down(cx.listener(Self::on_key))
                    .on_action(cx.listener(Self::rename))
                    .on_action(cx.listener(Self::copy))
                    .on_action(cx.listener(|this, _: &MoveUp, window, cx| this.move_by(-1, window, cx)))
                    .on_action(cx.listener(|this, _: &MoveDown, window, cx| this.move_by(1, window, cx)))
                    .on_action(cx.listener(Self::settings))
                    .on_action(cx.listener(Self::share))
                    .on_action(cx.listener(Self::ask_to_delete))
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pb_3()
                    .gap_1()
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .children(lines)
                    .children(nothing)
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

impl Render for Profiles {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .size_full()
            .items_start()
            .child(self.list(window, cx))
            .child(div().flex_1().min_w_0().h_full().child(self.canvas.clone()))
            .child(self.inspector.clone())
    }
}

fn name_of(profile: &ProfileEntry) -> SharedString {
    profile_name(profile.name.as_deref().unwrap_or_default())
}

/// The name of its layout.
fn layout_of<'a>(types: &'a [ProfileType], profile: &ProfileEntry) -> &'a str {
    types.iter().find(|t| t.id == profile.layout).map_or(MISSING, |t| &t.label)
}

#[derive(Debug, PartialEq)]
pub enum Line<'a> {
    Layout(&'a str),
    Profile(&'a ProfileEntry),
}

/// The profiles whose name, tags or layout have every word of `search`, each under its layout. The layouts are in
/// the engine's order, then the profiles whose plugin is not here.
pub fn lines<'a>(types: &'a [ProfileType], list: &'a [ProfileEntry], search: &str) -> Vec<Line<'a>> {
    let words: Vec<String> = search.split_whitespace().map(str::to_lowercase).collect();
    let found = |profile: &&ProfileEntry| {
        let mut text = vec![name_of(profile).to_lowercase(), layout_of(types, profile).to_lowercase()];
        text.extend(profile.tags.iter().map(|tag| tag.to_lowercase()));
        words.iter().all(|word| text.iter().any(|text| text.contains(word)))
    };
    let missing = |profile: &ProfileEntry| types.iter().all(|t| t.id != profile.layout);
    let under = |name: &'a str, of: &dyn Fn(&ProfileEntry) -> bool| {
        let profiles: Vec<_> = list.iter().filter(|p| of(p)).filter(found).map(Line::Profile).collect();
        let heading = (!profiles.is_empty()).then_some(Line::Layout(name));
        heading.into_iter().chain(profiles)
    };
    let mut lines: Vec<Line> = types.iter().flat_map(|t| under(&t.label, &|p| p.layout == t.id)).collect();
    lines.extend(under(MISSING, &missing));
    lines
}
