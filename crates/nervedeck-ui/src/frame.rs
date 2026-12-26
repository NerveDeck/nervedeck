//! The window around the pages: the title bar with what leads to them, and dark or light.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Selectable as _, Sizable as _, Theme, ThemeMode, TitleBar, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::Event;
use serde_json::Value;

use crate::profiles::Profiles;

actions!(nervedeck, [ShowProfiles, ShowDevices, ShowPlugins]);

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Profiles,
    Devices,
    Plugins,
    Settings,
}

const TABS: [(Page, &str); 3] = [(Page::Profiles, "Profiles"), (Page::Devices, "Devices"), (Page::Plugins, "Plugins")];

pub fn init(cx: &mut App) {
    #[cfg(target_os = "macos")]
    let [profiles, devices, plugins] = ["cmd-1", "cmd-2", "cmd-3"];
    #[cfg(not(target_os = "macos"))]
    let [profiles, devices, plugins] = ["ctrl-1", "ctrl-2", "ctrl-3"];
    cx.bind_keys([KeyBinding::new(profiles, ShowProfiles, None), KeyBinding::new(devices, ShowDevices, None), KeyBinding::new(plugins, ShowPlugins, None)]);
}

pub struct Frame {
    page: Page,
    profiles: Entity<Profiles>,
    /// Dark or light as set in the settings; `None`: as the system.
    mode: Option<ThemeMode>,
    focus: FocusHandle,
}

impl Frame {
    pub fn new(settings: &Value, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_appearance(window, |frame, window, cx| frame.look(window, cx)).detach();
        let profiles = cx.new(|cx| Profiles::new(window, cx));
        let frame = Self { page: Page::Profiles, profiles, mode: mode(settings), focus: cx.focus_handle() };
        frame.look(window, cx);
        frame.focus.focus(window, cx);
        frame
    }

    fn look(&self, window: &mut Window, cx: &mut App) {
        match self.mode {
            Some(mode) => Theme::change(mode, Some(window), cx),
            None => Theme::sync_system_appearance(Some(window), cx),
        }
    }

    pub fn hear(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::SettingsChanged(settings) => {
                self.mode = mode(&settings);
                self.look(window, cx);
            }
            Event::DeckPreview { client, view } => {
                let canvas = self.profiles.read(cx).canvas().clone();
                canvas.update(cx, |canvas, cx| canvas.hear(&client, view, window, cx));
            }
            Event::PluginCatalogChanged => self.profiles.update(cx, |profiles, cx| profiles.load(window, cx)),
            Event::AppLog { level, message } => {
                let kind = if level == "error" { NotificationType::Error } else { NotificationType::Warning };
                window.push_notification((kind, SharedString::from(message)), cx);
            }
            _ => {}
        }
    }

    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        let canvas = self.profiles.read(cx).canvas().clone();
        canvas.update(cx, |canvas, cx| canvas.set_on_screen(page == Page::Profiles, window, cx));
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
        let mut tabs = TabBar::new("pages").segmented().small().children(TABS.map(|(_, name)| Tab::new().label(name)));
        if let Some(open) = TABS.iter().position(|(page, _)| *page == self.page) {
            tabs = tabs.selected_index(open);
        }
        let tabs = tabs.on_click(cx.listener(|frame, tab: &usize, window, cx| frame.go(TABS[*tab].0, window, cx)));
        let settings = Button::new("settings")
            .ghost()
            .small()
            .icon(IconName::Settings)
            .accessibility_label("Settings")
            .tooltip("Settings")
            .selected(self.page == Page::Settings)
            .on_click(cx.listener(|frame, _, window, cx| frame.go(Page::Settings, window, cx)));
        let page = match self.page {
            Page::Profiles => self.profiles.clone().into_any_element(),
            _ => h_flex().size_full().justify_center().text_color(cx.theme().muted_foreground).child("This page isn't in the new window yet.").into_any_element(),
        };
        v_flex()
            .id("nervedeck")
            .size_full()
            .track_focus(&self.focus)
            .on_action(cx.listener(|frame, _: &ShowProfiles, window, cx| frame.go(Page::Profiles, window, cx)))
            .on_action(cx.listener(|frame, _: &ShowDevices, window, cx| frame.go(Page::Devices, window, cx)))
            .on_action(cx.listener(|frame, _: &ShowPlugins, window, cx| frame.go(Page::Plugins, window, cx)))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child(h_flex().w_full().pr_2().justify_between().child(tabs).child(settings)))
            .child(div().flex_1().min_h_0().child(page))
    }
}
