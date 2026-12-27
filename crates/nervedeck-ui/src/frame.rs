//! The window around the pages: the title bar with what leads to them, and dark or light.

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Selectable as _, Sizable as _, StyledExt as _, Theme, ThemeMode, TitleBar, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{Event, Request};
use serde_json::{json, Value};

use crate::canvas::edit::{self, shortcut, Redo, Undo};
use crate::devices::{self, Devices, Review};
use crate::first_run::{self, FirstRun, Finished};
use crate::goto::{self, GoTo, Place};
use crate::picker;
use crate::plugins::Plugins;
use crate::profiles::edit::NewProfile;
use crate::profiles::{self, Profiles};
use crate::parts;
use crate::settings::{Section, Settings};
use crate::notices;
use crate::tile::lucide;
use crate::tour::{self, TakeTour};
use crate::engine::ask;

actions!(nervedeck, [ShowProfiles, ShowDevices, ShowPlugins, ShowSettings]);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Page {
    Profiles,
    Devices,
    Plugins,
    Settings,
}

const TABS: [(Page, &str); 3] = [(Page::Profiles, "Profiles"), (Page::Devices, "Devices"), (Page::Plugins, "Plugins")];

/// A little longer than the kit takes for it.
const DIALOG_FADES: Duration = Duration::from_millis(400);

pub fn init(cx: &mut App) {
    edit::init(cx);
    profiles::edit::init(cx);
    picker::init(cx);
    crate::plugins::init(cx);
    goto::init(cx);
    notices::init(cx);
    // At the top it would be over the buttons there.
    let theme = Theme::global_mut(cx);
    theme.notification.placement = Anchor::BottomRight;
    // In grey, like everything else that is selected.
    theme.list.active_highlight = false;
    cx.bind_keys([
        shortcut("cmd-1", "ctrl-1", ShowProfiles, None),
        shortcut("cmd-2", "ctrl-2", ShowDevices, None),
        shortcut("cmd-3", "ctrl-3", ShowPlugins, None),
        shortcut("cmd-,", "ctrl-,", ShowSettings, None),
    ]);
}

pub struct Frame {
    page: Page,
    profiles: Entity<Profiles>,
    devices: Entity<Devices>,
    plugins: Entity<Plugins>,
    settings: Entity<Settings>,
    /// Shown in place of the pages until it is over.
    first_run: Option<Entity<FirstRun>>,
    /// Dark or light as set in the settings; `None`: as the system.
    mode: Option<ThemeMode>,
    focus: FocusHandle,
    /// The tour was taken or skipped once.
    toured: bool,
}

impl Frame {
    pub fn new(settings: &Value, first_run: Option<first_run::Plan>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |frame, window, cx| frame.look(window, cx)).detach();
        let profiles = cx.new(|cx| Profiles::new(window, cx));
        let devices = cx.new(|cx| Devices::new(profiles.clone(), window, cx));
        cx.subscribe_in(&devices, window, |frame, devices, _: &Review, window, cx| {
            frame.go(Page::Devices, window, cx);
            devices.update(cx, |devices, cx| devices.review(window, cx));
        })
        .detach();
        // The title bar says how many phones ask.
        cx.observe(&devices, |_, _, cx| cx.notify()).detach();
        // The field with the keyboard is gone: without this no shortcut would do anything.
        cx.on_focus_lost(window, |frame, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            if let Some(first_run) = &frame.first_run {
                return first_run.read(cx).keys().focus(window, cx);
            }
            match frame.page {
                Page::Profiles => {
                    let canvas = frame.profiles.read(cx).canvas().clone();
                    canvas.update(cx, |canvas, cx| canvas.focus(window, cx));
                }
                // A dialog that fades out gives it back, but only if nobody else has it by then.
                _ => cx
                    .spawn_in(window, async |this, cx| {
                        cx.background_executor().timer(DIALOG_FADES).await;
                        this.update_in(cx, |frame, window, cx| {
                            if window.focused(cx).is_none() {
                                frame.focus.focus(window, cx);
                            }
                        })
                    })
                    .detach(),
            }
        })
        .detach();
        let plugins = cx.new(|cx| Plugins::new(window, cx));
        let page = cx.new(|cx| Settings::new(window, cx));
        // The title bar says that there is an update.
        cx.observe(&page, |_, _, cx| cx.notify()).detach();
        // Someone new gets the tour once the first run is over.
        let fresh = first_run.as_ref().is_some_and(|plan| !plan.is_returning());
        let first_run = first_run.map(|plan| {
            let first_run = cx.new(|cx| FirstRun::new(plan, settings, profiles.clone(), window, cx));
            cx.subscribe_in(&first_run, window, move |frame, _, _: &Finished, window, cx| {
                frame.first_run = None;
                frame.go(Page::Profiles, window, cx);
                if fresh && !frame.toured {
                    frame.take_tour(&TakeTour, window, cx);
                }
            })
            .detach();
            first_run
        });
        notices::load(cx);
        let mut frame = Self { page: Page::Profiles, profiles, devices, plugins, settings: page, first_run, mode: None, focus: cx.focus_handle(), toured: false };
        frame.settle(settings, window, cx);
        match &frame.first_run {
            Some(first_run) => first_run.read(cx).keys().focus(window, cx),
            None => frame.focus.focus(window, cx),
        }
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            drop(this.update(cx, |frame, cx| frame.finish(window, cx)));
            true
        });
        frame
    }

    /// The window is about to close: what was typed last isn't sent yet.
    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let canvas = self.profiles.read(cx).canvas().clone();
        canvas.update(cx, |canvas, cx| canvas.flush(window, cx));
        self.devices.update(cx, |devices, cx| devices.named(window, cx));
        let inspector = self.profiles.read(cx).inspector().clone();
        inspector.update(cx, |inspector, cx| inspector.close_plugin(cx));
    }

    /// The settings are these now.
    fn settle(&mut self, settings: &Value, window: &mut Window, cx: &mut Context<Self>) {
        self.mode = mode(settings);
        self.toured = settings["onboarding_done"] == true;
        self.look(window, cx);
        self.settings.update(cx, |page, cx| page.take(settings, cx));
        // Without the control API there is nothing an assistant could connect to.
        let assistants = settings["developer_mode"] == true || settings["controlApi"]["enabled"] == true;
        let inspector = self.profiles.read(cx).inspector().clone();
        inspector.update(cx, |inspector, cx| inspector.set_assistants(assistants, window, cx));
        self.plugins.update(cx, |plugins, cx| plugins.set_developer(settings["developer_mode"] == true, cx));
        let remote = settings["lanGateway"]["enabled"] != false;
        self.devices.update(cx, |devices, cx| devices.set_remote(remote, window, cx));
    }

    fn look(&self, window: &mut Window, cx: &mut App) {
        match self.mode {
            Some(mode) => Theme::change(mode, Some(window), cx),
            None => Theme::sync_system_appearance(Some(window), cx),
        }
    }

    pub fn hear(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(first_run) = &self.first_run {
            first_run.update(cx, |first_run, cx| first_run.hear(&event, window, cx));
        }
        match event {
            Event::SettingsChanged(settings) => {
                self.settle(&settings, window, cx);
            }
            Event::DeckPreview { client, view } => {
                let canvas = self.profiles.read(cx).canvas().clone();
                canvas.update(cx, |canvas, cx| canvas.hear(&client, view, window, cx));
            }
            Event::DevicesChanged => self.devices.update(cx, |devices, cx| devices.load(window, cx)),
            Event::PluginCatalogChanged => {
                // A plugin may have brought a layout.
                self.profiles.update(cx, |profiles, cx| profiles.load(true, window, cx));
                self.plugins.update(cx, |plugins, cx| plugins.reload(window, cx));
            }
            Event::PluginStatuses(runs) => self.plugins.update(cx, |plugins, cx| plugins.set_runs(&runs, window, cx)),
            Event::PluginNotice { level, plugin, message, .. } => self.notice(&level, plugin, message, window, cx),
            Event::ProfilesChanged => self.profiles.update(cx, |profiles, cx| profiles.load(false, window, cx)),
            Event::SignalsChanged => {
                let inspector = self.profiles.read(cx).inspector().clone();
                inspector.update(cx, |inspector, cx| inspector.look_around(window, cx));
            }
            Event::AppLog { level, message } => {
                let kind = if level == "error" { NotificationType::Error } else { NotificationType::Warning };
                notices::tell(kind, SharedString::from(message), window, cx);
            }
            Event::UpdateStatus(status) => {
                if let Some(news) = self.settings.update(cx, |settings, cx| settings.take_update(&status, cx)) {
                    self.tell_of_update(news, window, cx);
                }
            }
            Event::PluginForm { .. } | Event::PluginFormClosed { .. } => {
                let inspector = self.profiles.read(cx).inspector().clone();
                inspector.update(cx, |inspector, cx| inspector.hear_plugin(&event, window, cx));
            }
            // The devices are read again then, and that is among them.
            Event::WebClientPending { .. } => {}
            _ => {}
        }
    }

    /// A plugin has something to say, or something is wrong with it.
    fn notice(&mut self, level: &str, plugin: String, message: String, window: &mut Window, cx: &mut Context<Self>) {
        struct Says;
        // With something to do in it, it stays until that is done.
        let key = SharedString::from(format!("{plugin}: {message}"));
        let (this, id) = (cx.weak_entity(), key.clone());
        let show = move |_: &mut Notification, _: &mut Window, _: &mut Context<Notification>| {
            let (this, plugin, id) = (this.clone(), plugin.clone(), id.clone());
            Button::new("show-plugin").small().label("Show plugin").on_click(move |_, window, cx| {
                window.remove_notification1::<Says>(id.clone(), cx);
                let _ = this.update(cx, |frame, cx| {
                    frame.go(Page::Plugins, window, cx);
                    frame.plugins.update(cx, |plugins, cx| plugins.choose(plugin.clone(), window, cx));
                });
            })
        };
        let kind = if level == "error" { NotificationType::Error } else { NotificationType::Info };
        let kept = message.clone();
        notices::tell_as(Notification::new().id1::<Says>(key).with_type(kind).message(message).action(show), kind, &kept, window, cx);
    }

    /// There is a newer NerveDeck. A second notice takes the place of the first.
    fn tell_of_update(&mut self, news: String, window: &mut Window, cx: &mut Context<Self>) {
        struct Update;
        let this = cx.weak_entity();
        let show = move |_: &mut Notification, _: &mut Window, _: &mut Context<Notification>| {
            let this = this.clone();
            Button::new("show-update").small().label("View").on_click(move |_, window, cx| {
                window.remove_notification::<Update>(cx);
                let _ = this.update(cx, |frame, cx| {
                    frame.settings.update(cx, |settings, cx| settings.open(Section::Updates, window, cx));
                    frame.go(Page::Settings, window, cx);
                });
            })
        };
        notices::tell_as(Notification::new().id::<Update>().with_type(NotificationType::Info).message(news.clone()).action(show), NotificationType::Info, &news, window, cx);
    }

    /// Undo or redo, wherever the keyboard is on the page: a text field has its own.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Profiles {
            let canvas = self.profiles.read(cx).canvas().clone();
            canvas.update(cx, |canvas, cx| canvas.step(back, window, cx));
        }
    }

    fn new_profile(&mut self, _: &NewProfile, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Profiles {
            self.go(Page::Profiles, window, cx);
        }
        self.profiles.update(cx, |profiles, cx| profiles.new_profile(None, window, cx));
    }

    /// Show the tour. Once it is over it doesn't follow the first run again.
    fn take_tour(&mut self, _: &TakeTour, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.go(Page::Profiles, window, cx);
        let this = cx.weak_entity();
        let over = move |_: &mut Window, cx: &mut App| {
            let Ok(toured) = this.update(cx, |frame, _| std::mem::replace(&mut frame.toured, true)) else { return };
            if !toured {
                let done = ask::<()>(Request::ChangeSettings { changes: json!({ "onboarding_done": true }) }, cx);
                cx.background_spawn(async move {
                    if let Err(e) = done.await {
                        log::warn!("That the tour was taken isn't saved: {e}");
                    }
                })
                .detach();
            }
        };
        tour::open(over, window, cx);
    }

    /// Open Go to. Another dialog asks something: that comes first.
    fn go_to(&mut self, _: &GoTo, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let (list, types) = self.profiles.read(cx).known(cx);
        let this = cx.weak_entity();
        let chose = move |place: Place, window: &mut Window, cx: &mut App| drop(this.update(cx, |frame, cx| frame.go_to_place(place, window, cx)));
        goto::open(goto::entries(&types, &list), chose, window, cx);
    }

    fn go_to_place(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        match place {
            Place::Profile(id) => {
                self.go(Page::Profiles, window, cx);
                self.profiles.update(cx, |profiles, cx| profiles.open(id, window, cx));
            }
            Place::Page(page) => self.go(page, window, cx),
            Place::Section(section) => {
                self.settings.update(cx, |settings, cx| settings.open(section, window, cx));
                self.go(Page::Settings, window, cx);
            }
            Place::Plugin(id) => {
                self.go(Page::Plugins, window, cx);
                self.plugins.update(cx, |plugins, cx| plugins.choose(id, window, cx));
            }
        }
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        let canvas = self.profiles.read(cx).canvas().clone();
        canvas.update(cx, |canvas, cx| canvas.set_on_screen(page == Page::Profiles, window, cx));
        self.devices.update(cx, |devices, cx| devices.set_on_screen(page == Page::Devices, window, cx));
        self.plugins.update(cx, |plugins, cx| plugins.set_on_screen(page == Page::Plugins, window, cx));
        self.settings.update(cx, |settings, cx| settings.set_on_screen(page == Page::Settings, window, cx));
        self.focus.focus(window, cx);
        cx.notify();
    }
}

fn mode(settings: &Value) -> Option<ThemeMode> {
    match settings["appearance"].as_str() {
        Some("dark") => Some(ThemeMode::Dark),
        Some("light") => Some(ThemeMode::Light),
        _ => None,
    }
}

impl Render for Frame {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The button in the title bar asks nobody.
        let close = cx.listener(|frame, _: &ClickEvent, window, cx| {
            frame.finish(window, cx);
            window.remove_window();
        });
        if let Some(first_run) = &self.first_run {
            let bar = TitleBar::new().on_close_window(close).child(div().text_sm().font_semibold().child("Set up NerveDeck"));
            let page = div().flex_1().min_h_0().child(first_run.clone());
            return v_flex().id("nervedeck").size_full().bg(cx.theme().background).text_color(cx.theme().foreground).child(bar).child(page);
        }
        let asking = self.devices.read(cx).asking();
        let tab = |(page, name): (Page, &'static str)| {
            let tab = Tab::new().label(name);
            if page != Page::Devices || asking == 0 {
                return tab;
            }
            tab.aria_label(format!("{name}, {}", devices::waiting(asking))).suffix(devices::bubble(asking, cx).mr_2())
        };
        let mut tabs = TabBar::new("pages").segmented().small().children(TABS.map(tab));
        if let Some(open) = TABS.iter().position(|(page, _)| *page == self.page) {
            tabs = tabs.selected_index(open);
        }
        let tabs = tabs.on_click(cx.listener(|frame, tab: &usize, window, cx| frame.go(TABS[*tab].0, window, cx)));
        let new = self.settings.read(cx).update(cx).map(|version| format!("Settings, NerveDeck {version} is available"));
        let dot = new.as_ref().map(|_| parts::dot(cx).absolute().top_0p5().right_0p5());
        let says = new.map_or(SharedString::from("Settings"), SharedString::from);
        let settings = Button::new("settings")
            .ghost()
            .small()
            .icon(IconName::Settings)
            .accessibility_label(says.clone())
            .tooltip(says)
            .selected(self.page == Page::Settings)
            .on_click(cx.listener(|frame, _, window, cx| frame.go(Page::Settings, window, cx)));
        let go_to = Button::new("go-to")
            .ghost()
            .small()
            .icon(IconName::Search)
            .accessibility_label("Go to…")
            .tooltip_with_action("Go to…", &GoTo, None)
            .on_click(cx.listener(|frame, _, window, cx| frame.go_to(&GoTo, window, cx)));
        let unseen = cx.global::<notices::History>().unseen;
        let says = match unseen {
            0 => SharedString::from("Notifications"),
            1 => SharedString::from("Notifications, 1 new error"),
            n => SharedString::from(format!("Notifications, {n} new errors")),
        };
        let bell = Button::new("notices-button").ghost().small().icon(lucide("bell")).accessibility_label(says.clone()).tooltip(says);
        // Seen as it opens: what comes while it is open is seen too.
        let bell = Popover::new("notices-popover")
            .anchor(Anchor::TopRight)
            .trigger(bell)
            .on_open_change(|_, _, cx| cx.global_mut::<notices::History>().unseen = 0)
            .content(|_, _, cx| notices::list(cx));
        let bell = div().relative().child(bell).when(unseen > 0, |bell| bell.child(div().absolute().top_0p5().right_0p5().size_2().rounded_full().bg(cx.theme().danger)));
        let page = match self.page {
            Page::Profiles => self.profiles.clone().into_any_element(),
            Page::Devices => self.devices.clone().into_any_element(),
            Page::Plugins => self.plugins.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };
        v_flex()
            .id("nervedeck")
            .size_full()
            .key_context("NerveDeck")
            .track_focus(&self.focus)
            .on_action(cx.listener(|frame, _: &ShowProfiles, window, cx| frame.go(Page::Profiles, window, cx)))
            .on_action(cx.listener(|frame, _: &ShowDevices, window, cx| frame.go(Page::Devices, window, cx)))
            .on_action(cx.listener(|frame, _: &ShowPlugins, window, cx| frame.go(Page::Plugins, window, cx)))
            .on_action(cx.listener(|frame, _: &ShowSettings, window, cx| frame.go(Page::Settings, window, cx)))
            .on_action(cx.listener(Self::new_profile))
            .on_action(cx.listener(Self::go_to))
            .on_action(cx.listener(Self::take_tour))
            .on_action(cx.listener(|frame, _: &Undo, window, cx| frame.step(true, window, cx)))
            .on_action(cx.listener(|frame, _: &Redo, window, cx| frame.step(false, window, cx)))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().on_close_window(close).child(h_flex().w_full().pr_2().justify_between().child(tabs).child(h_flex().gap_1().child(go_to).child(bell).child(div().relative().child(settings).children(dot)))))
            .child(div().flex_1().min_h_0().child(page))
    }
}
