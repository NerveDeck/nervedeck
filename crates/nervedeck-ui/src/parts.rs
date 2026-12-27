//! What every page is made of: the list at the left, the bar above the middle, and the settings at the right.

use gpui_kit::component::button::Button;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::{MarkdownExtensions, TextView};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The list at the left.
pub fn list(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex().w(px(220.)).h_full().flex_shrink_0().bg(theme.sidebar).text_color(theme.sidebar_foreground).border_r_1().border_color(theme.sidebar_border)
}

/// The name of what comes after it in the list.
pub fn group(name: impl Into<SharedString>, first: bool, cx: &App) -> Div {
    h_flex().h_8().flex_shrink_0().px_2().when(!first, |line| line.mt_3()).text_xs().text_color(cx.theme().muted_foreground).child(name.into())
}

/// A line of the list. `on`: it is what the page shows. `focused`: the keyboard goes through the list.
pub fn line(on: bool, focused: bool, cx: &App) -> Div {
    h_flex().h_8().pl_2().gap_2().flex_shrink_0().border_1().border_color(if on && focused { cx.theme().ring } else { transparent_black() })
}

/// A line that opens something. `says`: its name.
pub fn entry(line: Div, id: impl Into<ElementId>, says: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    line.id(id).role(Role::ListBoxOption).aria_label(says).aria_selected(on).pr_2().rounded(theme.radius).text_sm().map(|line| match on {
        true => line.font_medium().bg(theme.sidebar_accent).text_color(theme.sidebar_accent_foreground),
        false => line.hover(|line| line.bg(theme.sidebar_accent.opacity(0.8))),
    })
}

/// Where the key leads in a list with `count` lines to open, of which `at` is open. None: it is no key for that.
pub fn step(pressed: &Keystroke, at: Option<usize>, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    match (pressed.key.as_str(), at) {
        _ if pressed.modifiers.modified() => None,
        ("home", _) | ("down", None) => Some(0),
        ("end", _) | ("up", None) => Some(last),
        ("down", Some(at)) => Some((at + 1).min(last)),
        ("up", Some(at)) => Some(at.saturating_sub(1)),
        _ => None,
    }
}

/// The bar above the middle.
pub fn bar(cx: &App) -> Div {
    h_flex().h(px(48.)).flex_shrink_0().px_4().gap_2().border_b_1().border_color(cx.theme().border)
}

/// The panel at the right. `body`: none when it is filled in another way.
pub fn settings(id: &'static str, says: &'static str, body: Option<Div>, scroll: &ScrollHandle, cx: &App) -> Stateful<Div> {
    let page = body.map(|body| {
        let page = v_flex().id("settings").size_full().p_4().track_scroll(scroll).overflow_y_scroll().child(body);
        // Not in the page: its padding would count twice then.
        div().relative().w_full().flex_1().min_h_0().child(page).vertical_scrollbar(scroll)
    });
    v_flex().id(id).role(Role::Region).aria_label(says).w(px(300.)).h_full().flex_shrink_0().border_l_1().border_color(cx.theme().border).children(page)
}

/// A text in Markdown, whoever wrote it: it can only show text, and lead to the web.
pub fn written(id: &'static str, text: SharedString) -> TextView {
    let is_web = |url: &str| url.starts_with("https://") || url.starts_with("http://");
    let text = TextView::markdown(id, text).markdown_extensions(MarkdownExtensions::default().raw_html(false)).selectable(true);
    text.link(move |link, _| is_web(&link.url).then(|| link.clone())).image_source(|_| ImageSource::Custom(std::sync::Arc::new(|_, _| None)))
}

/// A dot: there is something new there.
pub fn dot(cx: &App) -> Div {
    div().flex_shrink_0().size_2().rounded_full().bg(cx.theme().primary)
}

/// What stays below the settings, whatever part of them is seen.
pub fn below(button: Button) -> Div {
    h_flex().p_3().justify_center().child(button)
}
