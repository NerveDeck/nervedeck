//! The settings: the list of their sections, and the open one.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::Request;
use serde_json::{json, Value};

use crate::engine::ask;
use crate::legal::Legal;
use crate::parts;
use crate::tile::lucide;
use crate::notices;

mod about;
mod automation;
mod journal;
mod permissions;
mod updates;
pub use permissions::Permissions;
use automation::Setup;
use journal::Journal;
use updates::Updates;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Section {
    General,
    Permissions,
    Automation,
    Updates,
    Log,
    About,
}

/// What a section is called, its icon, and what its line in the list is known by.
pub const SECTIONS: [(Section, &str, &str, &str); 6] = [
    (Section::General, "General", "sliders-horizontal", "section-general"),
    // The engine's texts lead there by this name.
    (Section::Permissions, "Permissions", "shield-check", "section-permissions"),
    (Section::Automation, "Automation", "bot", "section-automation"),
    (Section::Updates, "Updates", "circle-arrow-up", "section-updates"),
    (Section::Log, "Log", "scroll-text", "section-log"),
    (Section::About, "About", "info", "section-about"),
];

/// The setting's value and its name.
const APPEARANCES: [(&str, &str); 3] = [("system", "System"), ("light", "Light"), ("dark", "Dark")];

/// Those that are on or off: the setting, its name, and what there is to know of it.
const SWITCHES: [(&str, &str, &str); 3] = [
    ("start_minimized", "Start in the tray", "When you start NerveDeck, its window stays closed. It always does when NerveDeck starts by itself."),
    (
        "private_context",
        "Keep the selection, files and clipboard private",
        "An action with {selection}, {files} or {clipboard} in it stops with an error. Plugins read them by themselves, so this doesn't cover plugins.",
    ),
    (
        "developer_mode",
        "Developer options",
        "Install plugins from a file or a folder, let scripts and AI assistants use NerveDeck, see its warnings in this window, and keep more in the log.",
    ),
];

pub struct Settings {
    /// All there are, as the engine has them.
    all: Value,
    section: Section,
    /// NerveDeck starts when the user signs in. None: that isn't known yet.
    starts: Option<bool>,
    permissions: Entity<Permissions>,
    updates: Entity<Updates>,
    setup: Option<Setup>,
    journal: Entity<Journal>,
    /// The version and the system.
    version: Option<(SharedString, SharedString)>,
    /// What is read in place of the section it belongs to.
    reading: Option<Legal>,
    on_screen: bool,
    keys: FocusHandle,
    scroll: ScrollHandle,
    page: ScrollHandle,
}

impl Settings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let updates = cx.new(Updates::new);
        // The list says that there is one.
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        Self {
            all: Value::Null,
            section: Section::General,
            starts: None,
            permissions: cx.new(|cx| Permissions::new(window, cx)),
            updates,
            setup: None,
            journal: cx.new(|_| Journal::new()),
            version: None,
            reading: None,
            on_screen: false,
            keys: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            page: ScrollHandle::new(),
        }
    }

    /// They are these now.
    pub fn take(&mut self, all: &Value, cx: &mut Context<Self>) {
        self.all = all.clone();
        cx.notify();
    }

    /// The newer NerveDeck there is.
    pub fn update<'a>(&self, cx: &'a App) -> Option<&'a str> {
        self.updates.read(cx).found()
    }

    /// It stands so with updates now. Some: what to tell the user of it.
    pub fn take_update(&mut self, status: &Value, cx: &mut Context<Self>) -> Option<String> {
        let news = self.updates.update(cx, |updates, cx| updates.take(status, cx));
        news.filter(|_| !(self.on_screen && self.section == Section::Updates))
    }

    pub fn set_on_screen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on != self.on_screen {
            self.on_screen = on;
            self.look(window, cx);
        }
    }

    pub fn open(&mut self, section: Section, window: &mut Window, cx: &mut Context<Self>) {
        if section != self.section || self.reading.is_some() {
            self.section = section;
            self.reading = None;
            self.page.set_offset(Point::default());
            self.look(window, cx);
            cx.notify();
        }
    }

    /// Ask for what the open section shows and nothing announces.
    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seen = |section| self.on_screen && self.section == section;
        self.permissions.update(cx, |permissions, cx| permissions.set_on_screen(seen(Section::Permissions), cx));
        match self.section {
            _ if !self.on_screen => {}
            Section::General => self.look_at_start(window, cx),
            Section::Automation => self.look_at_setup(cx),
            Section::Log => self.journal.update(cx, Journal::load),
            Section::About => self.look_at_version(cx),
            Section::Permissions | Section::Updates => {}
        }
    }

    /// Those there are for this user and this system. What can be switched off stays while it is on, and the open one
    /// doesn't vanish under the pointer.
    fn sections(&self) -> Vec<(Section, &'static str, &'static str, &'static str)> {
        let is_there = |section| match section {
            Section::Permissions => cfg!(target_os = "linux"),
            Section::Automation => self.all["developer_mode"] == true || self.is_open_to_others() || self.section == Section::Automation,
            Section::General | Section::Updates | Section::Log | Section::About => true,
        };
        SECTIONS.into_iter().filter(|(section, ..)| is_there(*section)).collect()
    }

    fn look_at_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let starts = ask::<bool>(Request::GetAutostart {}, cx);
        cx.spawn_in(window, async move |this, cx| {
            let starts = starts.await;
            this.update(cx, |this, cx| match starts {
                Ok(starts) => {
                    this.starts = Some(starts);
                    cx.notify();
                }
                Err(e) => log::warn!("It isn't known whether NerveDeck starts by itself: {e}"),
            })
        })
        .detach();
    }

    fn set_start(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.starts = Some(on);
        let done = ask::<()>(Request::SetAutostart { enabled: on }, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                if let Err(e) = done {
                    failed(e, window, cx);
                }
                this.look_at_start(window, cx);
            })
        })
        .detach();
    }

    /// Change one of them: here at once, and in the engine. It says to all when it has.
    fn change(&mut self, key: &'static str, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        if !self.all.is_object() {
            self.all = json!({});
        }
        self.all[key] = value.clone();
        let done = ask::<()>(Request::ChangeSettings { changes: json!({ key: value }) }, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let Err(e) = done.await else { return };
            let _ = this.update_in(cx, |_, window, cx| failed(e, window, cx));
            // It isn't so then.
            let Ok(answer) = this.update(cx, |_, cx| ask::<String>(Request::GetSettings {}, cx)) else { return };
            if let Some(all) = answer.await.ok().and_then(|text| serde_json::from_str(&text).ok()) {
                let _ = this.update(cx, |this, cx| this.take(&all, cx));
            }
        })
        .detach();
    }

    /// The arrow keys, Home and End go through the list.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let sections: Vec<_> = self.sections().into_iter().map(|(section, ..)| section).collect();
        let at = sections.iter().position(|section| *section == self.section);
        let Some(to) = parts::step(&event.keystroke, at, sections.len()) else { return };
        self.scroll.scroll_to_item(to);
        self.open(sections[to], window, cx);
        cx.stop_propagation();
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.keys.is_focused(window) && window.last_input_was_keyboard();
        let lines = self.sections().into_iter().map(|(section, name, icon, id)| {
            let on = section == self.section;
            let new = if section == Section::Updates { self.update(cx) } else { None };
            let says = new.map_or_else(|| name.to_owned(), |new| format!("{name}, {new} is available"));
            let dot = new.map(|_| parts::dot(cx));
            parts::entry(parts::line(on, focused, cx), id, says, on, cx)
                .child(lucide(icon).size(px(16.)).flex_shrink_0())
                .child(div().flex_1().child(name))
                .children(dot)
                .on_click(cx.listener(move |this, _, window, cx| this.open(section, window, cx)))
                .test_support()
        });
        let lines: Vec<_> = lines.collect();
        let sections = v_flex()
            .id("sections")
            .role(Role::ListBox)
            .aria_label("Settings")
            .track_focus(&self.keys)
            .tab_index(0)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .p_3()
            .gap_1()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .children(lines);
        parts::list(cx).child(div().relative().flex_1().min_h_0().child(sections).vertical_scrollbar(&self.scroll))
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        let mode = self.all["appearance"].as_str().unwrap_or("system");
        let modes = TabBar::new("appearance").segmented().small().children(APPEARANCES.map(|(_, name)| Tab::new().label(name)));
        // Whatever else it says means the same to the engine.
        let modes = modes.selected_index(APPEARANCES.iter().position(|(value, _)| *value == mode).unwrap_or(0));
        let modes = modes.on_click(cx.listener(|this, at: &usize, window, cx| this.change("appearance", json!(APPEARANCES[*at].0), window, cx)));
        let start = Switch::new("autostart").accessibility_label("Start when you sign in").checked(self.starts == Some(true)).disabled(self.starts.is_none());
        let start = start.on_change(cx.listener(|this, on: &bool, window, cx| this.set_start(*on, window, cx)));
        let switches = SWITCHES.map(|(key, name, hint)| {
            let switch = Switch::new(key).accessibility_label(name).checked(self.all[key] == true);
            row(name, hint, switch.on_change(cx.listener(move |this, on: &bool, window, cx| this.change(key, json!(on), window, cx))), cx)
        });
        let tour = Button::new("take-tour").outline().small().label("Take the tour").on_click(|_, window, cx| window.dispatch_action(Box::new(crate::tour::TakeTour), cx));
        let first = [
            row("Appearance", "System is what your desktop is set to.", modes, cx),
            row("Start when you sign in", "Your devices, shortcuts and phone work without opening this window.", start, cx),
        ];
        let last = [row("The tour", "A few words on each part of the window.", tour, cx)];
        rows(first.into_iter().chain(switches).chain(last), cx)
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let name = SECTIONS.iter().find(|(section, ..)| *section == self.section).map_or("", |(_, name, ..)| name);
        let name = self.reading.map_or(name, Legal::name);
        // Out of what is read, and out of the page to the list.
        let escape = cx.listener(|this, event: &KeyDownEvent, window, cx| {
            if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                if this.reading.is_some() {
                    this.read(None, cx);
                }
                this.keys.focus(window, cx);
                cx.stop_propagation();
            }
        });
        let middle = v_flex().flex_1().min_w_0().h_full().on_key_down(escape);
        let page = h_flex().size_full().items_start().child(self.list(window, cx));
        let body = match self.section {
            _ if self.reading.is_some() => div().text_sm().children(self.reading.map(Legal::text)).into_any_element(),
            Section::General => self.general(cx).into_any_element(),
            Section::Permissions => self.permissions.clone().into_any_element(),
            Section::Automation => self.automation(cx).into_any_element(),
            Section::Updates => self.updates.clone().into_any_element(),
            Section::About => self.about(cx).into_any_element(),
            // It has a bar of its own.
            Section::Log => return page.child(middle.child(self.journal.clone())),
        };
        let body = v_flex().w_full().max_w(px(680.)).child(body);
        let body = v_flex().id("section").size_full().px_6().py_4().items_center().track_scroll(&self.page).overflow_y_scroll().child(body);
        let body = div().relative().flex_1().min_h_0().child(body).vertical_scrollbar(&self.page);
        let back = self.reading.map(|_| {
            let back = Button::new("back").ghost().small().icon(lucide("arrow-left")).accessibility_label("Back").tooltip("Back");
            back.on_click(cx.listener(|this, _, _, cx| this.read(None, cx)))
        });
        let heading = div().id("open-section").role(Role::Heading).aria_label(name).font_semibold().child(name).test_support();
        page.child(middle.child(parts::bar(cx).children(back).child(heading)).child(body))
    }
}

/// The user closed the question for a password: there is nothing to say.
fn is_cancelled(e: &str) -> bool {
    e == "cancelled"
}

/// A setting: its name with what there is to know of it, and what it is set with.
fn row(name: impl Into<SharedString>, hint: impl Into<SharedString>, control: impl IntoElement, cx: &App) -> Div {
    let hint: SharedString = hint.into();
    let hint = (!hint.is_empty()).then(|| div().text_sm().text_color(cx.theme().muted_foreground).child(hint));
    let says = v_flex().flex_1().min_w_0().gap_1().child(div().font_medium().child(name.into())).children(hint);
    h_flex().w_full().py_4().gap_6().child(says).child(div().flex_shrink_0().child(control))
}

/// One under the other, with a line between them.
fn rows(rows: impl IntoIterator<Item = Div>, cx: &App) -> Div {
    let border = cx.theme().border;
    v_flex().w_full().children(rows.into_iter().enumerate().map(|(n, row)| row.when(n > 0, |row| row.border_t_1().border_color(border))))
}

fn failed(e: String, window: &mut Window, cx: &mut Context<Settings>) {
    notices::tell(NotificationType::Error, SharedString::from(e), window, cx);
}
