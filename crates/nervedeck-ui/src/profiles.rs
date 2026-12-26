//! The profiles: the list of them, and the open one.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{DeckIndex, ProfileEntry, Request};
use nervedeck_core::profile_types::{self, ProfileType};

use crate::canvas::{Canvas, Open};
use crate::engine::ask;
use crate::icons::icon;

const LIST_W: Pixels = px(220.);
/// In place of a layout's name, when the plugin that brings the layout is gone.
const MISSING: &str = "Plugin missing";

pub struct Profiles {
    types: Vec<ProfileType>,
    list: Vec<ProfileEntry>,
    /// The id of the profile shown.
    open: Option<String>,
    canvas: Entity<Canvas>,
    search: Entity<InputState>,
    keys: FocusHandle,
    scroll: ScrollHandle,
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
        let mut profiles = Self { types: Vec::new(), list: Vec::new(), open: None, canvas: cx.new(|cx| Canvas::new(window, cx)), search, keys: cx.focus_handle(), scroll: ScrollHandle::new() };
        profiles.load(window, cx);
        profiles
    }

    /// Read the list and the layouts again.
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let types = ask::<Vec<ProfileType>>(Request::GetProfileTypes {}, cx);
        let index = ask::<DeckIndex>(Request::GetDeckIndex {}, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answers = async { Ok::<_, String>((types.await?, index.await?)) }.await;
            this.update_in(cx, |this, window, cx| match answers {
                Ok((types, index)) => {
                    this.types = types;
                    this.list = index.profiles;
                    if !this.list.iter().any(|p| Some(&p.id) == this.open.as_ref()) {
                        this.open = this.listed(cx).first().map(|(_, id)| id.clone());
                    }
                    this.show(window, cx);
                    cx.notify();
                }
                Err(e) => window.push_notification((NotificationType::Error, SharedString::from(e)), cx),
            })
        })
        .detach();
    }

    /// The list as it is on the screen now.
    fn lines(&self, cx: &App) -> Vec<Line<'_>> {
        lines(&self.types, &self.list, &self.search.read(cx).value())
    }

    /// The profiles in it: the line and the id of each.
    fn listed(&self, cx: &App) -> Vec<(usize, String)> {
        let lines = self.lines(cx).into_iter().enumerate();
        lines.filter_map(|(at, line)| if let Line::Profile(profile) = line { Some((at, profile.id.clone())) } else { None }).collect()
    }

    fn open(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(id);
        self.show(window, cx);
        cx.notify();
    }

    /// Have the canvas show the open profile.
    fn show(&self, window: &mut Window, cx: &mut Context<Self>) {
        let profile = self.list.iter().find(|p| Some(&p.id) == self.open.as_ref());
        let open = profile.map(|profile| Open {
            id: profile.id.clone(),
            name: name_of(profile),
            layout_name: SharedString::from(layout_of(&self.types, profile).to_owned()),
            layout: self.types.iter().find(|t| t.id == profile.layout).cloned().or_else(|| profile_types::get(profile_types::GRID_TYPE)).expect("the grid type exists"),
        });
        self.canvas.update(cx, |canvas, cx| canvas.show(open, window, cx));
    }

    pub fn canvas(&self) -> &Entity<Canvas> {
        &self.canvas
    }

    /// The arrow keys, Home and End go through the profiles that are listed.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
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

    fn row(&self, profile: &ProfileEntry, focused: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let on = self.open.as_ref() == Some(&profile.id);
        let id = profile.id.clone();
        let picture = icon(profile.icon.as_deref(), "layout-grid", px(16.), cx);
        let theme = cx.theme();
        h_flex()
            .id(SharedString::from(&id))
            .test_support()
            .role(Role::ListBoxOption)
            .aria_label(name_of(profile))
            .aria_selected(on)
            .h_8()
            .px_2()
            .gap_2()
            .flex_shrink_0()
            .rounded(theme.radius)
            .border_1()
            .border_color(if on && focused { theme.ring } else { transparent_black() })
            .text_sm()
            .map(|row| match on {
                true => row.font_medium().bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground),
                false => row.hover(|row| row.bg(theme.sidebar_accent.opacity(0.8))),
            })
            .child(picture)
            .child(div().flex_1().min_w_0().truncate().child(name_of(profile)))
            .on_click(cx.listener(move |this, _, window, cx| this.open(id.clone(), window, cx)))
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.keys.is_focused(window) && window.last_input_was_keyboard();
        let muted = cx.theme().muted_foreground;
        let lines = self.lines(cx);
        let nothing = (lines.is_empty() && !self.list.is_empty()).then(|| div().px_2().text_sm().text_color(muted).child("No profile matches."));
        let lines = lines.into_iter().enumerate().map(|(at, line)| match line {
            Line::Layout(name) => {
                let name = SharedString::from(name.to_owned());
                h_flex().h_8().flex_shrink_0().px_2().when(at > 0, |line| line.mt_3()).text_xs().text_color(muted).child(name).into_any_element()
            }
            Line::Profile(profile) => self.row(profile, focused, cx).into_any_element(),
        });
        let lines: Vec<_> = lines.collect();
        v_flex()
            .w(LIST_W)
            .h_full()
            .flex_shrink_0()
            .bg(cx.theme().sidebar)
            .text_color(cx.theme().sidebar_foreground)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(div().p_3().child(Input::new(&self.search).id("search").cleanable(true).prefix(Icon::new(IconName::Search).small())))
            .child(
                v_flex()
                    .id("profiles")
                    .role(Role::ListBox)
                    .aria_label("Profiles")
                    .track_focus(&self.keys)
                    .tab_index(0)
                    .on_key_down(cx.listener(Self::on_key))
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
    }
}

fn name_of(profile: &ProfileEntry) -> SharedString {
    profile.name.clone().filter(|name| !name.trim().is_empty()).unwrap_or_else(|| "Unnamed".into()).into()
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
