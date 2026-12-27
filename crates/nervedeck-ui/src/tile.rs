//! What is on a control, drawn from the engine's tile. Nothing here decides what a tile shows.

use std::f32::consts::{FRAC_1_SQRT_2, PI};

use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_core::canvas_view::{CanvasTile, Mode, Picture};
use nervedeck_core::deck_view::DialBar;

use crate::pictures::Pictures;

/// Below this side a tile has no room for a title.
const TITLED: f32 = 54.;
/// Below this width the display above a dial has none.
const NAMED: f32 = 92.;
const SMALLEST_TEXT: f32 = 7.;

pub fn is_filled(tile: &CanvasTile) -> bool {
    !matches!(&*tile.kind, "" | "empty")
}

/// A key's content; `side` is what it measures.
pub fn key(tile: &CanvasTile, side: f32, round: bool, pictures: &Pictures, window: &mut Window, cx: &App) -> Div {
    let theme = cx.theme();
    let titled = side >= TITLED && !tile.title.is_empty();
    let picture = tile.icon.as_ref();
    let whole = !titled && picture.is_some_and(|p| p.image && (!round || p.mode == Mode::Cover));
    let around = picture.filter(|p| round && p.mode == Mode::Fill).and_then(Picture::colour_around).map(|[r, g, b]| rgb(u32::from_be_bytes([0, r, g, b])));
    let rounding = if round { px(side / 2.) } else { corners(side) - px(1.) };
    let corner = |icon: Icon| {
        let badge = div().absolute().flex().items_center().justify_center();
        if round {
            // On the rim.
            let d = side * 0.27;
            let inset = px(side * (0.5 - 0.5 * FRAC_1_SQRT_2) - d / 2.);
            return badge.top(inset).right(inset).size(px(d)).rounded_full().bg(theme.background).border_1().border_color(theme.border).child(icon.size(px(d * 0.55)));
        }
        let badge = badge.top(px(side * 0.08)).right(px(side * 0.08)).child(icon.size(px((side * 0.15).max(9.))));
        badge.when(whole, |plate| plate.p_px().rounded(px(3.)).bg(theme.background.opacity(0.7)))
    };
    let bar = tile.bar.as_ref().map(|bar| if round { arc(Some(share(bar)), theme.border, theme.foreground, (side * 0.03).max(2.)).into_any_element() } else { level(bar, side * 0.6, 3., cx).into_any_element() });
    v_flex()
        .size_full()
        .relative()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .gap(px(side * 0.07))
        .rounded(rounding)
        .when_some(around, |key, fill| key.bg(fill))
        .children(picture.map(|p| {
            let size = if whole { relative(1.) } else { px(side * if titled { 0.3 } else { 0.42 }).into() };
            image(tile, 0, p, size, whole.then_some(rounding), pictures)
        }))
        .when(titled, |key| key.child(text(&tile.title, (side * 0.115).clamp(10., 14.), side * 0.88, window)))
        .children(bar)
        .children(tile.badge.as_ref().map(|badge| corner(lucide(badge)).text_color(if whole { theme.foreground } else { theme.muted_foreground })))
        .children(tile.error.as_ref().map(|_| corner(lucide("circle-alert")).text_color(theme.danger)))
}

/// A dial's part of the display strip.
pub fn section(tile: &CanvasTile, w: f32, h: f32, pictures: &Pictures, window: &mut Window, cx: &App) -> Div {
    let theme = cx.theme();
    let size = (h * 0.17).clamp(10., 14.);
    let pad = h * 0.15;
    let row = h_flex().size_full().overflow_hidden().relative().justify_center().px(px(pad)).gap(px(pad));
    let dial = tile.dial.as_ref();
    if let Some(dial) = dial.filter(|dial| !dial.items.is_empty()) {
        // Several at once: what a press runs is in the middle and bigger.
        let room = w - pad * 2.;
        return row.gap_0().children(dial.items.iter().enumerate().map(|(n, face)| {
            let on = dial.focus.contains(&n);
            let wide = room * if on { 0.5 } else { 0.25 };
            let icon = face.as_ref().and_then(|face| face.icon.as_ref()).map(|icon| image(tile, n + 1, icon, px((h * if on { 0.4 } else { 0.26 }).min(wide * 0.8)).into(), None, pictures));
            let title = face.as_ref().filter(|face| on && !face.title.is_empty()).map(|face| text(&face.title, size, wide * 0.94, window));
            v_flex().w(px(wide)).flex_shrink_0().items_center().gap(px(h * 0.06)).when(!on, |face| face.opacity(0.6)).children(icon).children(title)
        }));
    }
    let icon = tile.icon.as_ref().map(|icon| image(tile, 0, icon, px(h * 0.34).into(), None, pictures));
    let bar = |w: f32| tile.bar.as_ref().map(|bar| level(bar, w, (h * 0.06).max(3.), cx));
    let dots = dial.filter(|dial| dial.count > 1).map(|dial| {
        let dot = |n: usize| div().size(px(4.)).rounded_full().bg(if n == dial.index { theme.foreground } else { theme.muted_foreground.opacity(0.4) });
        h_flex().absolute().bottom(px(h * 0.08)).left_0().right_0().justify_center().gap_1().children((0..dial.count).map(dot))
    });
    if w <= NAMED {
        return row.child(v_flex().items_center().gap(px(h * 0.08)).children(icon).children(bar(w - pad * 2.))).children(dots);
    }
    let room = w - pad * 2. - if icon.is_some() { h * 0.34 + pad } else { 0. };
    let value = tile.value_text.as_deref().filter(|value| !value.is_empty()).map(|value| text(value, size, room * 0.4, window).text_color(theme.muted_foreground));
    let title = text(&tile.title, size, if value.is_some() { room * 0.58 } else { room }, window);
    let line = (!tile.title.is_empty() || value.is_some()).then(|| h_flex().w_full().justify_between().child(title).children(value));
    let words = (line.is_some() || tile.bar.is_some()).then(|| v_flex().w(px(room)).gap(px(h * 0.08)).children(line).children(bar(room)));
    row.children(icon).children(words).children(dots)
}

/// The dial itself. `tile`: what it holds, for a dial without a display above it.
pub fn knob(tile: Option<&CanvasTile>, value: Option<&DialBar>, side: f32, edge: Hsla, pictures: &Pictures, window: &mut Window, cx: &App) -> Div {
    let theme = cx.theme();
    let cap = side * 0.74;
    let icon = tile.and_then(|tile| tile.icon.as_ref().map(|icon| image(tile, 0, icon, px(side * 0.24).into(), None, pictures)));
    let title = tile.filter(|tile| side > 80. && !tile.title.is_empty()).map(|tile| text(&tile.title, 11., cap * 0.8, window));
    div()
        .size_full()
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .child(arc(value.map(share), theme.border, theme.foreground, (side * 0.035).max(2.)))
        .child(v_flex().size(px(cap)).rounded_full().items_center().justify_center().gap(px(side * 0.03)).bg(theme.secondary).border_1().border_color(edge).children(icon).children(title))
}

pub fn corners(side: f32) -> Pixels {
    px((side * 0.13).min(12.))
}

/// What hangs on the mouse while something with a name is dragged.
pub fn chip(name: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex()
        .items_center()
        .h_8()
        .px_3()
        .rounded(theme.radius)
        .bg(theme.secondary)
        .border_1()
        .border_color(theme.primary)
        .shadow_lg()
        // It is drawn outside of everything that says these.
        .text_sm()
        .text_color(theme.foreground)
        .font_family(theme.font_family.clone())
        .child(name)
}

pub fn lucide(name: &str) -> Icon {
    Icon::empty().path(format!("lucide/{name}.svg"))
}

/// How far a dial is turned, from 0 to 1.
fn share(bar: &DialBar) -> f32 {
    let of = (bar.value - bar.min) / (bar.max - bar.min);
    if of.is_finite() { of.clamp(0., 1.) as f32 } else { 0. }
}

fn level(bar: &DialBar, w: f32, h: f32, cx: &App) -> Div {
    let theme = cx.theme();
    div().w(px(w)).h(px(h)).flex_shrink_0().rounded_full().bg(theme.muted).child(div().h_full().w(relative(share(bar))).rounded_full().bg(theme.foreground))
}

/// Three quarters of a circle that is open at the bottom, and the part of it up to `value`.
fn arc(value: Option<f32>, track: Hsla, fill: Hsla, stroke: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let (middle, radius) = (bounds.center(), f32::from(bounds.size.width) / 2. - stroke);
            for (share, colour) in std::iter::once((1., track)).chain(value.filter(|v| *v > 0.).map(|v| (v, fill))) {
                let mut path = PathBuilder::stroke(px(stroke));
                let steps = (48. * share).ceil().max(1.) as usize;
                for n in 0..=steps {
                    let (sin, cos) = (PI * (0.75 + 1.5 * share * n as f32 / steps as f32)).sin_cos();
                    let to = point(middle.x + px(radius * cos), middle.y + px(radius * sin));
                    if n == 0 { path.move_to(to) } else { path.line_to(to) }
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, colour);
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// `whole`: it covers all of `size`, with corners like this.
fn image(tile: &CanvasTile, n: usize, picture: &Picture, size: DefiniteLength, whole: Option<Pixels>, pictures: &Pictures) -> Stateful<Div> {
    // An animation runs only in an element with an id.
    let here = pictures.get(&tile.id, n, picture).map(|image| {
        let image = img(ImageSource::Render(image)).id("frames").size_full();
        match whole {
            Some(rounding) => image.object_fit(ObjectFit::Cover).rounded(rounding),
            None => image.object_fit(ObjectFit::Contain),
        }
    });
    div().id(("picture", n)).size(size).flex_shrink_0().children(here)
}

/// One line, made smaller until it fits: the engine has cut it to a length that can.
fn text(text: &str, size: f32, room: f32, window: &mut Window) -> Div {
    let style = window.text_style();
    let line = SharedString::from(text.to_owned());
    let wide = f32::from(window.text_system().shape_line(line.clone(), px(size), &[style.to_run(line.len())], None).width);
    let size = if wide > room { (size * room / wide).max(SMALLEST_TEXT) } else { size };
    div().flex_shrink_0().max_w(px(room.max(0.))).whitespace_nowrap().text_size(px(size)).line_height(relative(1.3)).child(line)
}
