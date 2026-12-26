//! The open profile: what is on its controls. The engine says what a tile shows and says it again when that
//! changes; this draws it and goes in and out of folders and dials.

use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, StyledExt as _, Theme, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{IconImage, Request};
use nervedeck_core::canvas_view::{CanvasTile, CanvasView, Picture};
use nervedeck_core::profile_types::ProfileType;
use serde_json::Value;

use crate::arrange::{arrange, Arrangement, Dir, Rect, Spot};
use crate::engine::ask;
use crate::icons;
use crate::pictures::{self, Pictures};
use crate::tile;

/// Room around the controls.
const MARGIN: f32 = 24.;

/// The profile to show.
#[derive(Clone, PartialEq)]
pub struct Open {
    pub id: String,
    pub name: SharedString,
    pub layout_name: SharedString,
    /// None when the plugin that brings the layout is gone.
    pub layout: Option<ProfileType>,
}

/// A folder or a dial that is open.
struct Inside {
    id: String,
    name: SharedString,
    /// Where it is, to select it again on the way out.
    cell: usize,
}

/// What the engine was asked to show.
#[derive(Clone, PartialEq)]
struct Asked {
    profile: String,
    container: Option<String>,
    ink: String,
}

pub struct Canvas {
    open: Option<Open>,
    path: Vec<Inside>,
    /// The selected cell. None until the view of the place that was opened is here.
    at: Option<usize>,
    /// Selected by the last click, for a double click.
    clicked: Option<usize>,
    on_screen: bool,
    asked: Option<Asked>,
    /// Which canvas this is to the engine: another one each time it is shown again, so that nothing said to the
    /// one before is taken for it.
    client: usize,
    view: CanvasView,
    pictures: Pictures,
    keys: FocusHandle,
}

impl Canvas {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Another ink.
        cx.observe_global_in::<Theme>(window, Self::point).detach();
        Self {
            open: None,
            path: Vec::new(),
            at: None,
            clicked: None,
            on_screen: true,
            asked: None,
            client: 0,
            view: CanvasView::default(),
            pictures: Pictures::default(),
            keys: cx.focus_handle(),
        }
    }

    pub fn show(&mut self, open: Option<Open>, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_ref().map(|open| &open.id) != open.as_ref().map(|open| &open.id) {
            self.path.clear();
            self.at = None;
        }
        self.open = open;
        self.point(window, cx);
        cx.notify();
    }

    /// Whether its page is the one on the screen. Off it the engine isn't bothered: plugins hear which of their
    /// tiles are seen.
    pub fn set_on_screen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.on_screen = on;
        self.point(window, cx);
    }

    fn client(&self) -> String {
        format!("window-{}", self.client)
    }

    /// Have the engine show what is open.
    fn point(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.open.as_ref().filter(|_| self.on_screen);
        let asked = open.map(|open| Asked { profile: open.id.clone(), container: self.path.last().map(|inside| inside.id.clone()), ink: icons::ink(cx) });
        if asked == self.asked {
            return;
        }
        self.asked = asked.clone();
        let Some(Asked { profile, container, ink }) = asked else {
            drop(ask::<Value>(Request::DeckPreviewClose { client: self.client() }, cx));
            self.client += 1;
            self.view.rev = 0;
            return;
        };
        let answer = ask::<CanvasView>(Request::DeckPreviewOpen { client: self.client(), profile, container, ink }, cx);
        let client = self.client;
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(view) if client == this.client => this.take(view, window, cx),
                Ok(_) => {}
                Err(e) => window.push_notification((NotificationType::Error, SharedString::from(e)), cx),
            })
        })
        .detach();
    }

    /// The engine's canvas `client` looks like this now.
    pub fn hear(&mut self, client: &str, view: Value, window: &mut Window, cx: &mut Context<Self>) {
        if client != self.client() {
            return;
        }
        match serde_json::from_value(view) {
            Ok(view) => self.take(view, window, cx),
            Err(e) => log::error!("The canvas can't be read: {e}"),
        }
    }

    /// Answers and events come by two ways and may overtake each other, so only what is newer and of the place
    /// that is open counts.
    fn take(&mut self, view: CanvasView, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.asked.as_ref().is_some_and(|asked| view.profile.as_ref() == Some(&asked.profile) && view.folder == asked.container);
        if !wanted || view.rev <= self.view.rev {
            return;
        }
        let (fetch, gone) = self.pictures.turn(&self.view, &view);
        self.view = view;
        for image in gone {
            cx.drop_image(image, Some(window));
        }
        for picture in fetch {
            self.fetch(picture, window, cx);
        }
        if self.at.is_none() {
            let first = |of: fn(&CanvasTile) -> bool| self.view.tiles.iter().find(|tile| tile.kind != "back" && of(tile)).map(|tile| tile.cell);
            self.at = first(tile::is_filled).or_else(|| first(|_| true));
        }
        cx.notify();
    }

    fn fetch(&self, picture: Picture, window: &mut Window, cx: &mut Context<Self>) {
        let answer = ask::<IconImage>(Request::GetIconImage { icon: format!("~/{}", picture.id), ink: None }, cx);
        cx.spawn_in(window, async move |this, cx| {
            let of = picture.clone();
            let image = match answer.await {
                Ok(answer) => cx.background_executor().spawn(async move { pictures::decode(&of, &answer) }).await,
                Err(e) => Err(e),
            };
            match image {
                Ok(image) => drop(this.update_in(cx, |this, window, cx| {
                    for image in this.pictures.arrived(&picture.id, image, &this.view) {
                        cx.drop_image(image, Some(window));
                    }
                    cx.notify();
                })),
                Err(e) => log::warn!("The picture {} can't be shown: {e}", picture.id),
            }
        })
        .detach();
    }

    /// The view, when it is of the place that is open: right after going somewhere it still is of the one before.
    fn view(&self) -> Option<&CanvasView> {
        let asked = self.asked.as_ref()?;
        (self.view.profile.as_ref() == Some(&asked.profile) && self.view.folder == asked.container).then_some(&self.view)
    }

    fn tile(&self, cell: usize) -> Option<&CanvasTile> {
        self.view()?.tiles.iter().find(|tile| tile.cell == cell)
    }

    fn arrangement(&self) -> Arrangement {
        let layout = self.open.as_ref().and_then(|open| open.layout.as_ref());
        arrange(&self.view, layout.and_then(|layout| layout.shape), layout.and_then(|layout| layout.strip))
    }

    fn select(&mut self, cell: usize, cx: &mut Context<Self>) {
        self.at = Some(cell);
        cx.notify();
    }

    /// Go into the folder or dial that is selected, or out of the open one if that is the Back tile.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tile) = self.at.and_then(|cell| self.tile(cell)) else { return };
        if tile.kind == "back" {
            return self.leave(self.path.len().saturating_sub(1), window, cx);
        }
        if !opens(tile) {
            return;
        }
        let name = if tile.title.is_empty() { kind_name(tile).into() } else { SharedString::from(tile.title.clone()) };
        self.path.push(Inside { id: tile.id.clone(), name, cell: tile.cell });
        self.at = None;
        self.point(window, cx);
        cx.notify();
    }

    /// Out of what is open, until `depth` folders are.
    fn leave(&mut self, depth: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(left) = self.path.get(depth) else { return };
        self.at = Some(left.cell);
        self.path.truncate(depth);
        // Also after a click on a name above the canvas.
        self.keys.focus(window, cx);
        self.point(window, cx);
        cx.notify();
    }

    fn on_click(&mut self, cell: usize, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tile) = self.tile(cell) else { return };
        let back = tile.kind == "back";
        // The second click is on what the first one brought here when that was a Back tile.
        let twice = clicks == 2 && self.clicked == Some(cell);
        self.clicked = (!back).then_some(cell);
        self.select(cell, cx);
        if back || twice {
            self.enter(window, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let mut go = |dir| {
            let next = self.at.and_then(|at| self.arrangement().next(at, dir)).filter(|_| self.view().is_some());
            next.map(|cell| self.select(cell, cx)).unwrap_or_default()
        };
        match event.keystroke.key.as_str() {
            "left" => go(Dir::Left),
            "right" => go(Dir::Right),
            "up" => go(Dir::Up),
            "down" => go(Dir::Down),
            "enter" => self.enter(window, cx),
            "escape" => self.leave(self.path.len().saturating_sub(1), window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn header(&self, open: &Open, cx: &mut Context<Self>) -> impl IntoElement {
        let names = std::iter::once(&open.name).chain(self.path.iter().map(|inside| &inside.name));
        let crumbs = names.enumerate().flat_map(|(depth, name)| {
            let arrow = (depth > 0).then(|| tile::lucide("chevron-right").size(px(14.)).flex_shrink_0().text_color(cx.theme().muted_foreground).into_any_element());
            let last = depth == self.path.len();
            let crumb = div().id(("crumb", depth)).min_w_0().truncate().font_semibold().child(name.clone());
            let crumb = crumb.when(!last, |crumb| {
                crumb.role(Role::Link).aria_label(name.clone()).cursor_pointer().hover(|crumb| crumb.underline()).on_click(cx.listener(move |this, _, window, cx| this.leave(depth, window, cx)))
            });
            arrow.into_iter().chain([crumb.test_support().into_any_element()])
        });
        let crumbs: Vec<_> = crumbs.collect();
        h_flex()
            .h(px(48.))
            .flex_shrink_0()
            .px_4()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .children(crumbs)
            .child(div().flex_shrink_0().text_sm().text_color(cx.theme().muted_foreground).child(open.layout_name.clone()))
    }

    /// One control and what is on it.
    fn key(&self, spot: &Spot, scale: f32, round: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (on, side) = (self.at == Some(spot.cell), spot.at.w * scale);
        let tile = self.tile_of(spot.cell);
        let filled = tile.is_some_and(tile::is_filled);
        let content = tile.filter(|tile| tile::is_filled(tile)).map(|tile| tile::key(tile, side, round, &self.pictures, window, cx));
        let control = self.control(spot, scale, window, cx);
        let theme = cx.theme();
        control
            .map(|key| if round { key.rounded_full() } else { key.rounded(tile::corners(side)) })
            .border_1()
            .border_color(if on { theme.primary } else { theme.border })
            .when(on, |key| key.border_2())
            .map(|key| match filled {
                true => key.bg(theme.secondary).hover(|key| key.bg(theme.secondary_hover)),
                // Opaque, so that a ring's circle ends at its keys.
                false => key.bg(theme.background).hover(|key| key.bg(theme.muted)),
            })
            .children(content)
            .test_support()
            .into_any_element()
    }

    fn dial(&self, spot: &Spot, scale: f32, bare: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let on = self.at == Some(spot.cell);
        let tile = self.tile_of(spot.cell);
        let edge = if on { cx.theme().primary } else { cx.theme().border };
        let knob = tile::knob(tile.filter(|_| bare), tile.and_then(|tile| tile.bar.as_ref()), spot.at.w * scale, edge, &self.pictures, window, cx);
        // Opaque, or the ring around the one in use shows through.
        let around = cx.theme().background;
        self.control(spot, scale, window, cx).rounded_full().bg(around).child(knob).test_support().into_any_element()
    }

    /// The part of the display above a dial. The dial is the control: this only is another place to click it.
    fn section(&self, spot: &Spot, scale: f32, last: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (on, cell) = (self.at == Some(spot.cell), spot.cell);
        let content = self.tile_of(cell).map(|tile| tile::section(tile, spot.at.w * scale, spot.at.h * scale, &self.pictures, window, cx));
        let theme = cx.theme();
        placed(spot.at, scale)
            .id(("display", cell))
            .cursor_pointer()
            .when(!last, |part| part.border_r_1().border_color(theme.border))
            .children(content)
            .when(on, |part| part.child(div().absolute().inset_0().border_2().border_color(theme.primary).rounded(px(6.))))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.on_click(cell, event.click_count(), window, cx)))
            .test_support()
            .into_any_element()
    }

    /// What every control has in common.
    fn control(&self, spot: &Spot, scale: f32, window: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let cell = spot.cell;
        let on = self.at == Some(cell);
        let tile = self.tile_of(cell);
        let problem = tile.and_then(|tile| tile.error.clone());
        let ring = cx.theme().ring;
        let focused = on && self.keys.is_focused(window) && window.last_input_was_keyboard();
        placed(spot.at, scale)
            .id(("cell", cell))
            .role(Role::ListBoxOption)
            .aria_label(spoken(tile))
            .aria_selected(on)
            .when(on, |key| key.aria_active_descendant())
            .cursor_pointer()
            .when(focused, |key| key.shadow(vec![BoxShadow { color: ring, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.), inset: false }]))
            .when_some(problem, |key, problem| key.tooltip(move |window, cx| Tooltip::new(problem.clone()).build(window, cx)))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| this.on_click(cell, event.click_count(), window, cx)))
    }

    /// The tile to draw, also while it is of the place before.
    fn tile_of(&self, cell: usize) -> Option<&CanvasTile> {
        self.view.tiles.iter().find(|tile| tile.cell == cell)
    }

    /// Everything, as big as there is room for.
    fn controls(&self, room: Size<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let all = self.arrangement();
        let scale = all.scale(f32::from(room.width) - 2. * MARGIN, f32::from(room.height) - 2. * MARGIN);
        let whole = div().relative().flex_shrink_0().w(px(all.w * scale)).h(px(all.h * scale));
        let ring = all.ring.then(|| self.middle(&all, scale, cx));
        let theme = cx.theme();
        let strips: Vec<_> = all.strips.iter().map(|strip| placed(*strip, scale).rounded(px(8.)).border_1().border_color(theme.border).bg(theme.secondary.opacity(0.5))).collect();
        let keys: Vec<_> = all.keys.iter().map(|spot| self.key(spot, scale, all.ring, window, cx)).collect();
        let parts: Vec<_> = all.sections.iter().enumerate().map(|(n, spot)| self.section(spot, scale, all.sections.get(n + 1).is_none_or(|next| next.at.y > spot.at.y), window, cx)).collect();
        let dials: Vec<_> = all.dials.iter().enumerate().map(|(n, spot)| self.dial(spot, scale, n >= all.sections.len(), window, cx)).collect();
        whole.children(ring).children(strips).children(keys).children(parts).children(dials)
    }

    /// A ring's circle, and in its middle the name of what is selected.
    fn middle(&self, all: &Arrangement, scale: f32, cx: &App) -> Div {
        let theme = cx.theme();
        let (top, hub) = (all.keys.first().map_or(0., |key| key.at.y + key.at.h / 2.), all.w * 0.25);
        let circle = |at: Rect| placed(at, scale).rounded_full().border_1().border_color(theme.border);
        let name = self.at.and_then(|cell| self.tile_of(cell)).map(|tile| SharedString::from(tile.title.clone()));
        div()
            .child(circle(Rect { x: top, y: top, w: all.w - 2. * top, h: all.h - 2. * top }))
            .child(circle(Rect { x: (all.w - hub) / 2., y: (all.h - hub) / 2., w: hub, h: hub }).flex().items_center().justify_center().overflow_hidden().px_2().font_semibold().children(name))
    }
}

impl Render for Canvas {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(open) = &self.open else { return div().into_any_element() };
        let header = self.header(open, cx).into_any_element();
        let label = format!("Keys of {}", open.name);
        let canvas = cx.entity();
        let controls = (!self.view.tiles.is_empty())
            .then(|| container_query(move |room, window, cx| canvas.update(cx, |this, cx| div().size_full().flex().items_center().justify_center().child(this.controls(room, window, cx)))));
        v_flex()
            .size_full()
            .child(header)
            .child(
                div()
                    .id("canvas")
                    .role(Role::ListBox)
                    .aria_label(label)
                    .track_focus(&self.keys)
                    .tab_index(0)
                    .on_key_down(cx.listener(Self::on_key))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .children(controls)
                    .test_support(),
            )
            .into_any_element()
    }
}

fn placed(at: Rect, scale: f32) -> Div {
    div().absolute().left(px(at.x * scale)).top(px(at.y * scale)).w(px(at.w * scale)).h(px(at.h * scale))
}

/// Whether there is something inside. A dial with one action isn't opened: that action is the dial's.
fn opens(tile: &CanvasTile) -> bool {
    tile.kind == "folder" || tile.dial.as_ref().is_some_and(|dial| dial.layout != "single")
}

fn kind_name(tile: &CanvasTile) -> &'static str {
    match &*tile.kind {
        "multi" => "Multi action",
        "folder" => "Folder",
        "link" => "Link",
        "dial" | "dial_slot" => "Dial",
        "back" => "Back",
        "key" => "Key",
        _ => "Empty",
    }
}

/// What a screen reader says of a tile.
fn spoken(tile: Option<&CanvasTile>) -> SharedString {
    match tile {
        Some(tile) if tile::is_filled(tile) && !tile.title.is_empty() && tile.kind != "back" => format!("{}, {}", tile.title, kind_name(tile)).into(),
        Some(tile) => kind_name(tile).into(),
        None => "Empty".into(),
    }
}
