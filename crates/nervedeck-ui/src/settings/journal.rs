//! Today's log of NerveDeck, to look through and to send with a report of a problem.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Colorize as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::Request;
use serde::Deserialize;

use crate::engine::ask;
use crate::tile::lucide;
use crate::{files, parts};
use crate::notices;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Level {
    Error,
    Warning,
    Info,
    Debug,
}

/// Something that was written into the log.
#[derive(Debug, Clone, PartialEq)]
struct Record {
    level: Level,
    /// The time of the day here. Empty when it says none.
    time: SharedString,
    /// The part of the program that wrote it, and what it says.
    from: SharedString,
    says: SharedString,
}

/// As the engine reads it.
#[derive(Debug, Default, Deserialize)]
struct Today {
    text: String,
    /// The file has more, before this.
    truncated: bool,
    /// The small things are written down too.
    debug: bool,
}

pub struct Journal {
    /// None until the engine has read it.
    today: Option<Result<Today, String>>,
    records: Rc<Vec<Record>>,
    /// Only what went wrong.
    problems: bool,
    /// Those that are shown, by their number.
    shown: Rc<Vec<usize>>,
    list: ListState,
}

impl Journal {
    pub fn new() -> Self {
        // It opens at its end, where the newest is.
        let list = ListState::new(0, ListAlignment::Bottom, px(400.));
        Self { today: None, records: Rc::default(), problems: false, shown: Rc::default(), list }
    }

    /// Read it again.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        let today = ask::<Today>(Request::ReadAppLog {}, cx);
        cx.spawn(async move |this, cx| {
            let today = today.await;
            this.update(cx, |this, cx| {
                this.records = Rc::new(today.as_ref().map(|today| records(&today.text)).unwrap_or_default());
                this.today = Some(today);
                this.sift(cx);
            })
        })
        .detach();
    }

    fn sift(&mut self, cx: &mut Context<Self>) {
        let is_shown = |record: &Record| !self.problems || matches!(record.level, Level::Error | Level::Warning);
        self.shown = Rc::new(self.records.iter().enumerate().filter(|(_, record)| is_shown(record)).map(|(n, _)| n).collect());
        self.list.reset(self.shown.len());
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = ask::<String>(Request::AppLogFileName {}, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = async {
                let Some(path) = files::save(&name.await?, cx).await? else { return Ok(None) };
                let saved = this.update(cx, |_, cx| ask::<String>(Request::SaveAppLog { path }, cx)).map_err(|e| e.to_string())?;
                saved.await.map(Some)
            };
            let answer: Result<Option<String>, String> = answer.await;
            this.update_in(cx, |_, window, cx| match answer {
                Ok(Some(path)) => notices::tell(NotificationType::Success, SharedString::from(format!("The log is saved to {path}")), window, cx),
                Ok(None) => {}
                Err(e) => notices::tell(NotificationType::Error, SharedString::from(e), window, cx),
            })
        })
        .detach();
    }

    fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let done = ask::<()>(Request::OpenLogsFolder {}, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Err(e) = done.await else { return };
            let _ = this.update_in(cx, |_, window, cx| notices::tell(NotificationType::Error, SharedString::from(e), window, cx));
        })
        .detach();
    }

    fn bar(&self, cx: &mut Context<Self>) -> Div {
        let text = self.today.as_ref().and_then(|today| today.as_ref().ok()).map(|today| today.text.clone()).unwrap_or_default();
        let nothing = text.is_empty();
        let problems = Switch::new("problems").small().label("Only warnings and errors").checked(self.problems);
        let problems = problems.on_change(cx.listener(|this, on: &bool, _, cx| {
            this.problems = *on;
            this.sift(cx);
        }));
        let quiet = |id: &'static str, icon: &str, what: &'static str| Button::new(id).ghost().small().icon(lucide(icon)).accessibility_label(what).tooltip(what);
        let copy = Button::new("copy-log").ghost().small().icon(lucide("copy")).label("Copy").disabled(nothing).on_click(move |_, window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            window.push_notification((NotificationType::Success, "The log is copied."), cx);
        });
        let save = Button::new("save-log").ghost().small().icon(lucide("download")).label("Save…").disabled(nothing).on_click(cx.listener(|this, _, window, cx| this.save(window, cx)));
        let name = div().id("open-section").role(Role::Heading).aria_label("Log").flex_1().font_semibold().child("Log").test_support();
        parts::bar(cx)
            .child(name)
            .child(div().mr_2().child(problems))
            .child(quiet("read-again", "refresh-cw", "Read it again").on_click(cx.listener(|this, _, _, cx| this.load(cx))))
            .child(quiet("logs-folder", "folder-open", "Open the folder").on_click(cx.listener(|this, _, window, cx| this.open_folder(window, cx))))
            .child(copy)
            .child(save)
    }
}

impl Render for Journal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let nothing = match &self.today {
            None => Some(SharedString::default()),
            Some(Err(e)) => Some(format!("The log can't be read: {e}").into()),
            Some(Ok(_)) if self.records.is_empty() => Some("Nothing yet today.".into()),
            Some(Ok(_)) if self.shown.is_empty() => Some("No warnings and no errors today.".into()),
            Some(Ok(_)) => None,
        };
        let body = match nothing {
            Some(nothing) => div().p_6().text_sm().text_color(muted).child(nothing).into_any_element(),
            None => {
                let (records, shown) = (self.records.clone(), self.shown.clone());
                let list = list(self.list.clone(), move |n, _, cx| drawn(&records[shown[n]], cx).into_any_element());
                div().relative().size_full().child(list.size_full().py_2()).vertical_scrollbar(&self.list).into_any_element()
            }
        };
        let today = self.today.as_ref().and_then(|today| today.as_ref().ok());
        let notes = today.map(|today| {
            let more = if today.debug { "Developer options are on, so more is written down." } else { "To have more written down, switch on developer options before you try a problem again." };
            let end = if today.truncated { " This is only the end of it. Save it to have all." } else { "" };
            let says = format!("Today's log of NerveDeck. {more}{end}");
            div().flex_shrink_0().px_4().py_2().border_t_1().border_color(border).text_xs().text_color(muted).child(says)
        });
        let count = format!("Log, {} entries", self.shown.len());
        v_flex().size_full().child(self.bar(cx)).child(div().id("journal").role(Role::Log).aria_label(count).flex_1().min_h_0().child(body).test_support()).children(notes)
    }
}

fn drawn(record: &Record, cx: &App) -> Div {
    let theme = cx.theme();
    let (level, colour) = match record.level {
        Level::Error => ("Error", theme.danger),
        // Yellow can't be read on white.
        Level::Warning => ("Warning", if theme.mode.is_dark() { theme.warning } else { theme.warning.darken(0.4) }),
        Level::Info => ("", theme.foreground),
        Level::Debug => ("Debug", theme.muted_foreground),
    };
    let from = HighlightStyle { color: Some(theme.muted_foreground), ..Default::default() };
    let says = SharedString::from(if record.from.is_empty() { record.says.to_string() } else { format!("{}  {}", record.from, record.says) });
    let says = StyledText::new(says).with_highlights((!record.from.is_empty()).then(|| (0..record.from.len(), from)));
    // The font is the desktop's: a wider one takes the room it needs.
    let aside = |width: f32| div().flex_shrink_0().min_w(px(width)).whitespace_nowrap();
    h_flex()
        .w_full()
        .items_start()
        .px_4()
        .py_0p5()
        .gap_3()
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .child(aside(60.).text_color(theme.muted_foreground).child(record.time.clone()))
        .child(aside(54.).text_color(colour).child(level))
        .child(div().flex_1().min_w_0().child(says))
}

/// What the log holds. A line without a head, like those of a backtrace, belongs to the record before it.
fn records(text: &str) -> Vec<Record> {
    let mut all: Vec<Record> = Vec::new();
    // Joined at the end: one with many lines isn't copied for each.
    let mut says: Vec<&str> = Vec::new();
    let finish = |all: &mut Vec<Record>, says: &mut Vec<&str>| {
        if let Some(last) = all.last_mut() {
            last.says = says.join("\n").into();
        }
        says.clear();
    };
    for line in text.lines() {
        if let Some((record, first)) = head(line) {
            finish(&mut all, &mut says);
            all.push(record);
            says.push(first);
        } else {
            if all.is_empty() {
                all.push(Record { level: Level::Info, time: SharedString::default(), from: SharedString::default(), says: SharedString::default() });
            }
            says.push(line);
        }
    }
    finish(&mut all, &mut says);
    all
}

/// `[2026-11-27T06:46:07Z WARN  target] message`.
fn head(line: &str) -> Option<(Record, &str)> {
    let (head, says) = line.strip_prefix('[')?.split_once(']')?;
    let mut parts = head.split_whitespace();
    let time = chrono::DateTime::parse_from_rfc3339(parts.next()?).ok()?.with_timezone(&chrono::Local);
    let level = match parts.next()? {
        "ERROR" => Level::Error,
        "WARN" => Level::Warning,
        "INFO" => Level::Info,
        "DEBUG" | "TRACE" => Level::Debug,
        _ => return None,
    };
    let from = parts.next().unwrap_or_default().to_owned().into();
    Some((Record { level, time: time.format("%H:%M:%S").to_string().into(), from, says: SharedString::default() }, says.trim_start()))
}

#[cfg(test)]
mod tests {
    use super::{records, Level};

    #[test]
    fn a_log_is_taken_apart() {
        let text = "of yesterday\n[2026-11-27T06:46:07Z WARN  nervedeck_host::menu] It [really] failed:\n  at a\n\n  at b\n[2026-11-27T06:46:08Z INFO  ui] ok\n[not a head] x\n";
        let is: Vec<_> = records(text).into_iter().map(|record| (record.level, record.from.to_string(), record.says.to_string())).collect();
        let was = |level, from: &str, says: &str| (level, from.to_owned(), says.to_owned());
        assert_eq!(is, [
            was(Level::Info, "", "of yesterday"),
            was(Level::Warning, "nervedeck_host::menu", "It [really] failed:\n  at a\n\n  at b"),
            was(Level::Info, "ui", "ok\n[not a head] x"),
        ]);
        assert_eq!(records(""), []);
    }
}
