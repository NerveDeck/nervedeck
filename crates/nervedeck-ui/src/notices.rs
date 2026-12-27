//! The notices that were shown, kept for later: the bell in the title bar lists them, newest first. They are kept in
//! the engine's `notifications.json`, in the form the old window kept them, so neither loses the other's.

use chrono::{DateTime, Datelike as _, Local, SecondsFormat, Utc};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::Request;
use serde::{Deserialize, Serialize};

use crate::engine::ask;

/// How many are kept.
const MOST: usize = 200;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    /// "error", "warning", "success" or "info".
    pub level: String,
    pub message: String,
    /// When, as RFC 3339.
    pub timestamp: String,
}

#[derive(Default)]
pub struct History {
    entries: Vec<Entry>,
    /// The file is read: until then what is said is only put before what comes from it.
    is_read: bool,
    /// Errors since the list was last looked at.
    pub unseen: usize,
    /// How many were said, to tell them apart.
    said: usize,
}

impl Global for History {}

fn level(kind: NotificationType) -> &'static str {
    match kind {
        NotificationType::Error => "error",
        NotificationType::Warning => "warning",
        NotificationType::Success => "success",
        _ => "info",
    }
}

pub fn init(cx: &mut App) {
    cx.set_global(History::default());
}

/// Read what was kept. What was said before it came stays in front of it.
pub fn load(cx: &mut App) {
    let kept = ask::<String>(Request::LoadNotifications {}, cx);
    cx.spawn(async move |cx| {
        let kept = match kept.await {
            Ok(text) => serde_json::from_str::<Vec<Entry>>(&text).unwrap_or_else(|e| {
                log::warn!("The kept notices can't be read: {e}");
                Vec::new()
            }),
            Err(e) => {
                log::warn!("The kept notices can't be read: {e}");
                Vec::new()
            }
        };
        cx.update(|cx| {
            let history = cx.global_mut::<History>();
            let said = !history.entries.is_empty();
            history.entries.extend(kept);
            history.entries.truncate(MOST);
            history.is_read = true;
            if said {
                save(cx);
            }
            cx.refresh_windows();
        })
    })
    .detach();
}

fn save(cx: &mut App) {
    let text = serde_json::to_string(&cx.global::<History>().entries).unwrap_or_else(|_| "[]".to_owned());
    let saved = ask::<serde_json::Value>(Request::SaveNotifications { text }, cx);
    cx.background_spawn(async move {
        if let Err(e) = saved.await {
            log::warn!("The notices can't be kept: {e}");
        }
    })
    .detach();
}

/// Keep a notice that is shown.
pub fn keep(kind: NotificationType, message: &str, cx: &mut App) {
    let now = Utc::now();
    let history = cx.global_mut::<History>();
    history.said += 1;
    let entry = Entry {
        id: format!("notif-{}-{}", now.timestamp_millis(), history.said),
        level: level(kind).to_owned(),
        message: message.to_owned(),
        timestamp: now.to_rfc3339_opts(SecondsFormat::Millis, true),
    };
    history.entries.insert(0, entry);
    history.entries.truncate(MOST);
    if matches!(kind, NotificationType::Error) {
        history.unseen += 1;
    }
    if history.is_read {
        save(cx);
    }
    cx.refresh_windows();
}

/// Show a notice, and keep it.
pub fn tell(kind: NotificationType, message: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    let message = message.into();
    keep(kind, &message, cx);
    window.push_notification((kind, message), cx);
}

/// Show a notice made in another way, and keep what it says.
pub fn tell_as(notice: Notification, kind: NotificationType, message: &str, window: &mut Window, cx: &mut App) {
    keep(kind, message, cx);
    window.push_notification(notice, cx);
}

pub fn clear(cx: &mut App) {
    let history = cx.global_mut::<History>();
    history.entries.clear();
    history.unseen = 0;
    if history.is_read {
        save(cx);
    }
    cx.refresh_windows();
}

/// When, as it is said: the time today, a day and the time before, and the year only when it is another.
pub fn when(timestamp: &str, now: DateTime<Local>) -> String {
    let Ok(at) = DateTime::parse_from_rfc3339(timestamp) else { return timestamp.to_owned() };
    let at = at.with_timezone(&Local);
    if at.date_naive() == now.date_naive() {
        at.format("%H:%M").to_string()
    } else if at.year() == now.year() {
        at.format("%-d %b, %H:%M").to_string()
    } else {
        at.format("%-d %b %Y, %H:%M").to_string()
    }
}

/// The list, as the bell opens it.
pub fn list(cx: &mut App) -> impl IntoElement {
    let theme = cx.theme();
    let (muted, border) = (theme.muted_foreground, theme.border);
    let lights = |level: &str| match level {
        "error" => theme.danger,
        "warning" => theme.warning,
        "success" => theme.success,
        _ => muted.opacity(0.5),
    };
    let entries = cx.global::<History>().entries.clone();
    let now = Local::now();
    let count = entries.len();
    let rows = entries.iter().enumerate().map(|(at, entry)| {
        let says = match entry.level.as_str() {
            "error" => "Error",
            "warning" => "Warning",
            "success" => "Done",
            _ => "Note",
        };
        h_flex()
            .id(("notice", at))
            .role(Role::ListItem)
            .aria_label(SharedString::from(format!("{says}: {}", entry.message)))
            .items_start()
            .gap_3()
            .px_4()
            .py_3()
            .when(at + 1 < count, |row| row.border_b_1().border_color(border))
            .child(h_flex().h_5().flex_shrink_0().child(div().size_2().rounded_full().bg(lights(&entry.level))))
            .child(
                v_flex()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().child(entry.message.clone()))
                    .child(div().text_xs().text_color(muted).child(when(&entry.timestamp, now))),
            )
            .test_support()
    });
    let rows: Vec<_> = rows.collect();
    let nothing = rows.is_empty().then(|| {
        v_flex()
            .id("no-notices")
            .items_center()
            .gap_1()
            .py_8()
            .child(div().text_sm().font_medium().child("All quiet"))
            .child(div().text_xs().text_color(muted).child("Errors and other news show up here."))
            .test_support()
    });
    let clear = Button::new("clear-notices").ghost().small().label("Clear all").disabled(entries.is_empty()).on_click(|_, _, cx| clear(cx));
    let heading = v_flex().min_w_0().gap_1().child(div().font_semibold().child("Notifications")).child(div().text_xs().text_color(muted).child("Errors and news from recent sessions"));
    let scroll = window_scroll(cx);
    v_flex()
        .id("notices")
        .role(Role::Region)
        .aria_label("Notifications")
        .w(px(360.))
        .max_h(px(480.))
        .child(h_flex().justify_between().gap_3().py_3().pl_4().pr_2().border_b_1().border_color(border).child(heading).child(clear))
        .child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(v_flex().id("notice-list").role(Role::List).size_full().track_scroll(&scroll).overflow_y_scroll().children(rows).children(nothing))
                .vertical_scrollbar(&scroll),
        )
}

/// Where the list is scrolled to. One is enough: one list is open at a time.
fn window_scroll(cx: &mut App) -> ScrollHandle {
    #[derive(Default)]
    struct Scroll(ScrollHandle);
    impl Global for Scroll {}
    cx.default_global::<Scroll>().0.clone()
}

#[cfg(test)]
mod tests {
    use chrono::{Local, TimeZone as _};

    use super::when;

    #[test]
    fn the_time_says_no_more_than_it_has_to() {
        let now = Local.with_ymd_and_hms(2026, 12, 27, 18, 0, 0).unwrap();
        let at = |y, mo, d, h, mi| Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap().to_rfc3339();
        assert_eq!(when(&at(2026, 12, 27, 9, 5), now), "09:05");
        assert_eq!(when(&at(2026, 12, 3, 9, 5), now), "3 Dec, 09:05");
        assert_eq!(when(&at(2025, 1, 30, 21, 40), now), "30 Jan 2025, 21:40");
        assert_eq!(when("not a time", now), "not a time");
    }
}
