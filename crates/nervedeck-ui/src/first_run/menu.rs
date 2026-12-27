//! The Radial Menu in the first run: the offer to add it from the registry, and then its shortcut. Nothing adds it
//! by itself.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, StyledExt as _, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::{PluginDevice, PluginDevices, RegistryPlugin, Request};
use serde_json::Value;

use crate::engine::ask;
use crate::form::{Edited, Form};
use crate::plugins::known;
use crate::profiles::Profiles;
use crate::shortcut;
use crate::tile::lucide;

/// The plugin's id, in the registry and once it is installed.
pub const RADIAL: &str = "com.nervedeck.radial";

pub struct Menu {
    /// Its menus can't have the shortcut of a profile.
    profiles: Entity<Profiles>,
    /// It is installed. None: that isn't known yet.
    installed: Option<bool>,
    /// What the registry has of it. None: not asked yet, or on its way. Some(Ok(None)): not there for this system.
    offer: Option<Result<Option<RegistryPlugin>, String>>,
    installing: bool,
    /// The devices of all plugins: the menu is among them once its plugin runs.
    devices: Vec<PluginDevice>,
    form: Entity<Form>,
    /// Shown, and whether its shortcut is.
    on_screen: bool,
    shortcut: bool,
    /// How often the devices were asked for, or changed here. Only the answer to the last time counts.
    asked: usize,
}

impl Menu {
    pub fn new(profiles: Entity<Profiles>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(window, cx));
        cx.subscribe_in(&form, window, Self::edited).detach();
        Self { profiles, installed: None, offer: None, installing: false, devices: Vec::new(), form, on_screen: false, shortcut: false, asked: 0 }
    }

    pub fn is_installed(&self) -> bool {
        self.installed == Some(true)
    }

    pub fn is_busy(&self) -> bool {
        self.installing
    }

    /// `shortcut`: its shortcut is shown, else the offer.
    pub fn set_on_screen(&mut self, on: bool, shortcut: bool, window: &mut Window, cx: &mut Context<Self>) {
        let was = self.on_screen;
        (self.on_screen, self.shortcut) = (on, shortcut);
        if on && !was {
            self.look_at_plugins(window, cx);
            self.look_at_devices(window, cx);
            if !matches!(self.offer, Some(Ok(_))) {
                self.look_in_registry(window, cx);
            }
        }
        self.refresh(window, cx);
        cx.notify();
    }

    pub fn look_at_plugins(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = ask::<String>(Request::GetPlugins {}, cx);
        cx.spawn_in(window, async move |this, cx| {
            let catalog = catalog.await.and_then(|text| serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()));
            this.update_in(cx, |this, window, cx| match catalog {
                Ok(catalog) => {
                    this.installed = Some(known::installed(&catalog).iter().any(|plugin| plugin.id == RADIAL));
                    this.refresh(window, cx);
                    cx.notify();
                }
                Err(e) => log::warn!("The installed plugins can't be read: {e}"),
            })
        })
        .detach();
    }

    fn look_in_registry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.offer = None;
        let offers = ask::<String>(Request::FetchPluginRegistry {}, cx);
        cx.spawn_in(window, async move |this, cx| {
            let offers = offers.await.and_then(|text| known::read::<RegistryPlugin>(&text));
            this.update(cx, |this, cx| {
                this.offer = Some(offers.map(|offers| offers.into_iter().find(|offer| offer.id == RADIAL && known::is_here(offer))));
                cx.notify();
            })
        })
        .detach();
    }

    pub fn look_at_devices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asked += 1;
        let (number, devices) = (self.asked, ask::<PluginDevices>(Request::ListPluginDevices {}, cx));
        cx.spawn_in(window, async move |this, cx| {
            let devices = devices.await;
            this.update_in(cx, |this, window, cx| match devices {
                Ok(devices) if number == this.asked => {
                    this.devices = devices.devices;
                    this.refresh(window, cx);
                    cx.notify();
                }
                Ok(_) => {}
                Err(e) => log::warn!("The devices can't be read: {e}"),
            })
        })
        .detach();
    }

    /// The menu of the Radial Menu, once its plugin runs.
    fn device(&self) -> Option<&PluginDevice> {
        self.devices.iter().find(|device| device.plugin == RADIAL && device.on_demand)
    }

    fn install(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Ok(Some(offer))) = &self.offer else { return };
        if self.installing {
            return;
        }
        self.installing = true;
        let done = ask::<Value>(Request::InstallRegistryPlugin { uuid: offer.uuid.clone() }, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            drop(this.update_in(cx, |this, window, cx| {
                this.installing = false;
                match done {
                    Ok(_) => this.installed = Some(true),
                    Err(e) => window.push_notification((NotificationType::Error, SharedString::from(format!("The Radial Menu couldn't be added: {e}"))), cx),
                }
                this.look_at_plugins(window, cx);
                this.look_at_devices(window, cx);
                cx.notify();
            }));
        })
        .detach();
    }

    /// Show the shortcut's fields, as the menu has it now.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.device().filter(|_| self.on_screen && self.shortcut).cloned();
        let Some(device) = device else {
            self.form.update(cx, Form::rest);
            return;
        };
        let (profiles, _) = self.profiles.read(cx).known(cx);
        let taken = shortcut::taken_from(&device, &profiles, &shortcut::menus(&self.devices));
        let rows = shortcut::rows(device.keybind.as_ref().unwrap_or(&Value::Null), taken, "Opens the menu, whichever app is in front.");
        self.form.update(cx, |form, cx| form.show(&device.id, rows, window, cx));
    }

    fn edited(&mut self, _: &Entity<Form>, edited: &Edited, window: &mut Window, cx: &mut Context<Self>) {
        let Edited::To { key, value, .. } = edited else { return };
        let Some(field) = key.strip_prefix("keybind") else { return log::error!("There is no field {key}") };
        let Some(device) = self.devices.iter_mut().find(|device| device.plugin == RADIAL && device.on_demand) else { return };
        let mut keybind = device.keybind.take().unwrap_or_default();
        shortcut::put(&mut keybind, field.trim_start_matches('.'), value.clone());
        device.keybind = Some(keybind).filter(|keybind| !keybind.is_null());
        let request = Request::SetPluginDeviceKeybind { device: device.id.clone(), keybind: device.keybind.clone() };
        // What the engine says of the devices until it has this is older.
        self.asked += 1;
        let done = ask::<()>(request, cx);
        self.refresh(window, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            drop(this.update_in(cx, |this, window, cx| {
                if let Err(e) = done {
                    window.push_notification((NotificationType::Error, SharedString::from(e)), cx);
                }
                this.look_at_devices(window, cx);
            }));
        })
        .detach();
    }

    /// What the registry says of it, and the button that adds it.
    fn offer(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let card = h_flex().id("radial-offer").w_full().p_4().gap_4().items_start().rounded(theme.radius_lg).border_1().border_color(theme.border);
        let picture = h_flex().size(px(48.)).flex_shrink_0().justify_center().rounded(theme.radius_lg).bg(theme.secondary).child(lucide("circle-dot").size(px(24.)));
        let (summary, action): (SharedString, AnyElement) = match &self.offer {
            _ if self.is_installed() => {
                let done = h_flex().id("radial-added").role(Role::Status).aria_label("Added").gap_2().text_sm().text_color(muted).child(lucide("circle-check").size(px(16.))).child("Added");
                ("It is on this PC now. Its shortcut comes next.".into(), done.test_support().into_any_element())
            }
            None => ("Looking in the store…".into(), Spinner::new().into_any_element()),
            Some(Ok(Some(offer))) => {
                let summary = offer.summary.clone().unwrap_or_else(|| "A ring of eight actions that opens at your pointer.".into());
                let add = Button::new("add-radial").primary().label("Add").loading(self.installing).disabled(self.installing || self.installed.is_none());
                (summary.into(), add.on_click(cx.listener(|this, _, window, cx| this.install(window, cx))).into_any_element())
            }
            Some(Ok(None)) => ("It isn't in the store for this system yet. You can add it later on the Plugins page.".into(), div().into_any_element()),
            Some(Err(e)) => {
                let again = Button::new("look-again").outline().label("Try again").on_click(cx.listener(|this, _, window, cx| this.look_in_registry(window, cx)));
                (format!("The store can't be reached: {e}").into(), again.into_any_element())
            }
        };
        let says = v_flex().flex_1().min_w_0().gap_1().child(div().font_semibold().child("Radial Menu")).child(div().text_sm().text_color(muted).child(summary));
        card.child(picture).child(says).child(div().flex_shrink_0().child(action)).test_support().into_any_element()
    }
}

impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.shortcut || !self.is_installed() {
            return self.offer(cx);
        }
        let theme = cx.theme();
        let body = match self.device() {
            Some(_) => div().w_full().child(self.form.clone()).into_any_element(),
            None => {
                let waiting = h_flex().id("radial-starting").role(Role::Status).aria_label("The Radial Menu is starting").gap_3().text_sm().text_color(theme.muted_foreground);
                waiting.child(Spinner::new()).child("The Radial Menu is starting…").test_support().into_any_element()
            }
        };
        v_flex().w_full().p_4().rounded(theme.radius_lg).border_1().border_color(theme.border).child(body).into_any_element()
    }
}
