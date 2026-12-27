//! The devices that show profiles: the list of them, and the open one with its settings. A phone is paired here too.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{Asking, Phones, PluginDevice, PluginDevices, Request};
use serde_json::{json, Value};

use crate::engine::ask;
use crate::form::{Edited, Form};
use crate::profiles::Profiles;
use crate::tile::lucide;
use crate::{files, icons, parts, shortcut};
use crate::notices;

mod device;
mod pairing;
use device::{Background, Behind, Device, Id, Known};
pub use pairing::{Approved, Pairing};

/// The page for the phones that ask is to be shown.
pub struct Review;

/// What the page shows.
#[derive(Debug, Clone, PartialEq)]
enum Open {
    Pairing,
    Device(Id),
}

enum Line {
    Group(&'static str),
    Entry(Open),
}

pub struct Devices {
    /// The profiles the devices can show are among them.
    profiles: Entity<Profiles>,
    phones: Phones,
    plugins: Vec<PluginDevice>,
    /// None until the engine has said which there are.
    open: Option<Open>,
    /// How often the devices were asked for, or changed here. Only the answer to the last time counts.
    asked: usize,
    pairing: Entity<Pairing>,
    /// The phone that was just approved, until it is in the list.
    approved: Option<String>,
    /// The phones that ask and that the user was told of.
    told: Vec<String>,
    /// The name that is being typed for the open device.
    typing: Option<String>,
    form: Entity<Form>,
    /// Those of the open device, by their hash. None: on its way, or it can't be shown.
    pictures: HashMap<String, Option<Arc<Image>>>,
    /// Another one is on its way to the engine.
    sending: Option<(Id, Behind)>,
    on_screen: bool,
    keys: FocusHandle,
    scroll: ScrollHandle,
    settings: ScrollHandle,
}

impl EventEmitter<Review> for Devices {}

impl Devices {
    pub fn new(profiles: Entity<Profiles>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(window, cx));
        cx.subscribe_in(&form, window, Self::edited).detach();
        cx.observe_in(&profiles, window, |this, _, window, cx| this.refresh(window, cx)).detach();
        let pairing = cx.new(|cx| Pairing::new(window, cx));
        cx.subscribe_in(&pairing, window, |this, _, approved: &pairing::Approved, window, cx| {
            this.approved = Some(approved.0.clone());
            this.load(window, cx);
        })
        .detach();
        // The list says how many ask, and whether phones can.
        cx.observe(&pairing, |_, _, cx| cx.notify()).detach();
        let mut devices = Self {
            profiles,
            phones: Phones::default(),
            plugins: Vec::new(),
            open: None,
            asked: 0,
            pairing,
            approved: None,
            told: Vec::new(),
            typing: None,
            form,
            pictures: HashMap::new(),
            sending: None,
            on_screen: false,
            keys: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            settings: ScrollHandle::new(),
        };
        devices.load(window, cx);
        devices
    }

    /// Read again which there are and how they are set up.
    pub fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (phones, plugins) = (ask::<Phones>(Request::ListWebClients {}, cx), ask::<PluginDevices>(Request::ListPluginDevices {}, cx));
        self.asked += 1;
        let number = self.asked;
        cx.spawn_in(window, async move |this, cx| {
            let answers = async { Ok::<_, String>((phones.await?, plugins.await?.devices)) };
            let answers = answers.await;
            this.update_in(cx, |this, window, cx| match answers {
                Ok((phones, plugins)) if number == this.asked => this.take(phones, plugins, window, cx),
                Ok(_) => {}
                Err(e) => failed(format!("The devices can't be read: {e}"), window, cx),
            })
        })
        .detach();
    }

    fn take(&mut self, phones: Phones, plugins: Vec<PluginDevice>, window: &mut Window, cx: &mut Context<Self>) {
        (self.phones, self.plugins) = (phones, plugins);
        let menus = shortcut::menus(&self.plugins);
        let inspector = self.profiles.read(cx).inspector().clone();
        inspector.update(cx, |inspector, cx| inspector.set_menus(menus, window, cx));
        let asking = self.phones.pending.clone();
        self.pairing.update(cx, |pairing, cx| pairing.set_asking(asking, cx));
        if let Some(new) = self.approved.take_if(|id| self.phones.approved.iter().any(|phone| phone.id == **id)) {
            // The others that ask are waiting where the user is now.
            if self.phones.pending.is_empty() {
                self.choose(Open::Device(Id::Phone(new)), window, cx);
            }
        }
        if self.device().is_none() && self.open != Some(Open::Pairing) {
            // The one that was open is gone, and with it what was typed for it.
            self.typing = None;
            self.open = Some(self.first());
        }
        self.tell(window, cx);
        self.show(window, cx);
    }

    /// What to show when nothing was chosen.
    fn first(&self) -> Open {
        let first = self.entries().find(|open| *open != Open::Pairing).filter(|_| self.phones.pending.is_empty());
        first.unwrap_or(Open::Pairing)
    }

    /// Tell the user which phones ask, unless that is what the page shows, and take back what isn't so any more.
    fn tell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        struct Asks;
        let seen = self.on_screen && self.open == Some(Open::Pairing);
        let asking: &[Asking] = if seen { &[] } else { &self.phones.pending };
        self.told.retain(|id| {
            let still = asking.iter().any(|asking| asking.id == *id);
            if !still {
                window.remove_notification1::<Asks>(SharedString::from(id), cx);
            }
            still
        });
        for asking in asking {
            if self.told.contains(&asking.id) {
                continue;
            }
            self.told.push(asking.id.clone());
            let this = cx.weak_entity();
            let review = move |_: &mut Notification, _: &mut Window, _: &mut Context<Notification>| {
                let this = this.clone();
                Button::new("review").small().label("Review").on_click(move |_, _, cx| drop(this.update(cx, |_, cx| cx.emit(Review))))
            };
            let says = Notification::new().id1::<Asks>(SharedString::from(&asking.id)).with_type(NotificationType::Info);
            let says = says.title(format!("{} wants to connect", pairing::name_of(asking)));
            let says = says.when_some(asking.code.as_deref(), |says, code| says.message(format!("It shows the code {}.", pairing::spaced(code))));
            let kept = format!("{} wants to connect", pairing::name_of(asking));
            notices::tell_as(says.action(review), NotificationType::Info, &kept, window, cx);
        }
    }

    /// Whether phones may find this PC, as it is in the settings.
    pub fn set_remote(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.pairing.update(cx, |pairing, cx| pairing.set_remote(on, window, cx));
    }

    /// How many phones ask to be paired.
    pub fn asking(&self) -> usize {
        self.phones.pending.len()
    }

    pub fn set_on_screen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.on_screen {
            return;
        }
        self.on_screen = on;
        self.named(window, cx);
        if on && !self.phones.pending.is_empty() {
            self.open = Some(Open::Pairing);
        }
        self.tell(window, cx);
        self.show(window, cx);
    }

    /// Show the phones that ask.
    pub fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.choose(Open::Pairing, window, cx);
    }

    fn choose(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.as_ref() != Some(&open) {
            self.named(window, cx);
            self.open = Some(open);
            // The user is elsewhere already.
            self.approved = None;
            self.settings.set_offset(Point::default());
            self.tell(window, cx);
        }
        self.show(window, cx);
    }

    /// Typing the name is over: now it is sent.
    pub fn named(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(name) = self.typing.take() {
            self.change("name", json!(name), window, cx);
        }
    }

    /// The open device.
    fn device(&self) -> Option<Device> {
        let Some(Open::Device(id)) = &self.open else { return None };
        self.find(id)
    }

    fn find(&self, id: &Id) -> Option<Device> {
        match id {
            Id::Phone(id) => self.phones.approved.iter().find(|phone| phone.id == *id).cloned().map(Device::Phone),
            Id::Plugin(id) => self.plugins.iter().find(|device| device.id == *id).cloned().map(Device::Plugin),
        }
    }

    fn known(&self, cx: &App) -> Known {
        let (profiles, layouts) = self.profiles.read(cx).known(cx);
        Known { profiles, layouts, menus: shortcut::menus(&self.plugins) }
    }

    /// Draw what is open, and go after what isn't here yet.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pairs = self.on_screen && self.open == Some(Open::Pairing);
        self.pairing.update(cx, |pairing, cx| pairing.set_on_screen(pairs, window, cx));
        self.refresh(window, cx);
        self.fetch(window, cx);
        cx.notify();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.device().filter(|_| self.on_screen);
        let Some(device) = device else {
            self.form.update(cx, Form::rest);
            return;
        };
        let rows = device.rows(self.typing.as_deref(), &self.known(cx));
        self.form.update(cx, |form, cx| form.show(&format!("{:?}", device.id()), rows, window, cx));
    }

    fn edited(&mut self, _: &Entity<Form>, edited: &Edited, window: &mut Window, cx: &mut Context<Self>) {
        match edited {
            Edited::To { key, value, typing: true } if key == "name" => self.typing = value.as_str().map(str::to_owned),
            Edited::To { key, value, .. } => self.change(key, value.clone(), window, cx),
            Edited::Left { .. } => self.named(window, cx),
        }
    }

    /// Change the open device: here at once, and in the engine.
    fn change(&mut self, key: &str, value: Value, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut device) = self.device() else { return };
        let request = device.put(key, value, &self.known(cx));
        match device {
            Device::Phone(new) => self.phones.approved.iter_mut().filter(|phone| phone.id == new.id).for_each(|phone| *phone = new.clone()),
            Device::Plugin(new) => self.plugins.iter_mut().filter(|device| device.id == new.id).for_each(|device| *device = new.clone()),
        }
        if let Some(request) = request {
            self.send(request, window, cx);
        }
        self.show(window, cx);
    }

    /// Have the engine do it. What it says of the devices until then is older than what is shown here.
    fn send(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        self.asked += 1;
        let done = ask::<()>(request, cx);
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                if let Err(e) = done {
                    failed(e, window, cx);
                }
                this.load(window, cx);
            })
        })
        .detach();
    }

    fn ask_to_forget(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(device) = self.device() else { return };
        let what = match &device {
            Device::Phone(_) => "The phone is disconnected. To use it again, pair it again.",
            Device::Plugin(device) if device.on_demand => "Its shortcut and its settings are removed. It is a new menu when its plugin runs again.",
            Device::Plugin(_) => "Its name, profiles and pictures are removed. It is a new device when it is plugged in again.",
        };
        let (this, name) = (cx.weak_entity(), device.name());
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, device) = (this.clone(), device.clone());
            alert.title(format!("Forget “{name}”?")).description(what).ok_text("Forget").ok_variant(ButtonVariant::Danger).show_cancel(true).on_ok(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| this.forget(&device, window, cx));
                true
            })
        });
    }

    fn forget(&mut self, device: &Device, window: &mut Window, cx: &mut Context<Self>) {
        // The dialog gives it back only when it has faded out.
        self.keys.focus(window, cx);
        match device.id() {
            Id::Phone(id) => self.phones.approved.retain(|phone| phone.id != id),
            Id::Plugin(id) => self.plugins.retain(|device| device.id != id),
        }
        if self.device().is_none() {
            self.typing = None;
            self.open = Some(self.first());
        }
        self.send(device.forget(), window, cx);
        self.show(window, cx);
    }

    /// The pictures of the open device are asked for, and the others are let go.
    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let device = self.device().filter(|_| self.on_screen);
        let backgrounds = device.as_ref().map(Device::backgrounds).unwrap_or_default();
        let is_wanted = |hash: &String| backgrounds.iter().any(|background| background.now.as_ref() == Some(hash));
        let gone: Vec<_> = self.pictures.extract_if(|hash, _| !is_wanted(hash)).filter_map(|(_, picture)| picture).collect();
        gone.into_iter().for_each(|picture| picture.remove_asset(cx));
        let Some(device) = device else { return };
        for Background { behind, now, .. } in backgrounds {
            let Some(hash) = now.filter(|hash| !self.pictures.contains_key(hash)) else { continue };
            self.pictures.insert(hash.clone(), None);
            let answer = ask::<Option<String>>(device.picture(behind), cx);
            cx.spawn_in(window, async move |this, cx| {
                let picture = answer.await.and_then(|url| icons::from_data_url(&url.ok_or("it isn't there")?));
                this.update(cx, |this, cx| match picture {
                    Ok(picture) => {
                        if let Some(place) = this.pictures.get_mut(&hash) {
                            *place = Some(Arc::new(picture));
                            cx.notify();
                        }
                    }
                    Err(e) => log::warn!("The picture of a device can't be shown: {e}"),
                })
            })
            .detach();
        }
    }

    /// Have the user choose a picture.
    fn pick(&mut self, behind: Behind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(device) = self.device() else { return };
        cx.spawn_in(window, async move |this, cx| {
            let Some(path) = files::open(cx).await.transpose() else { return Ok(()) };
            this.update_in(cx, |this, window, cx| match path {
                Ok(path) => this.send_picture(&device, behind, Some(path), window, cx),
                Err(e) => failed(e, window, cx),
            })
        })
        .detach_and_log_err(cx);
    }

    /// The engine cuts it, which takes a moment. The device says then that it has it.
    fn send_picture(&mut self, device: &Device, behind: Behind, path: Option<std::path::PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let place = (device.id(), behind);
        self.sending = Some(place.clone());
        let done = ask::<()>(device.set_picture(behind, path), cx);
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                this.sending.take_if(|sending| *sending == place);
                if let Err(e) = done {
                    failed(e, window, cx);
                }
                this.load(window, cx);
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    fn lines(&self) -> Vec<Line> {
        let phones = self.phones.approved.iter().map(|phone| Id::Phone(phone.id.clone()));
        let plugins = |menus: bool| self.plugins.iter().filter(move |device| device.on_demand == menus).map(|device| Id::Plugin(device.id.clone()));
        let under = |name, ids: Vec<Id>| (!ids.is_empty()).then_some(Line::Group(name)).into_iter().chain(ids.into_iter().map(|id| Line::Entry(Open::Device(id))));
        let pairing = std::iter::once(Line::Entry(Open::Pairing));
        pairing.chain(under("Phones", phones.collect())).chain(under("Hardware", plugins(false).collect())).chain(under("Menus", plugins(true).collect())).collect()
    }

    fn entries(&self) -> impl Iterator<Item = Open> {
        self.lines().into_iter().filter_map(|line| if let Line::Entry(open) = line { Some(open) } else { None })
    }

    /// The arrow keys, Home and End go through the list.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut entries: Vec<_> = self.entries().collect();
        let at = entries.iter().position(|open| Some(open) == self.open.as_ref());
        let Some(to) = parts::step(&event.keystroke, at, entries.len()) else { return };
        let to = entries.swap_remove(to);
        if let Some(line) = self.lines().iter().position(|line| matches!(line, Line::Entry(open) if *open == to)) {
            self.scroll.scroll_to_item(line);
        }
        self.choose(to, window, cx);
        cx.stop_propagation();
    }

    fn entry(&self, open: Open, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.open.as_ref() == Some(&open);
        let muted = cx.theme().muted_foreground;
        let aside = |text: &'static str| div().flex_shrink_0().text_xs().font_normal().text_color(muted).child(text).into_any_element();
        let (id, icon, name, says, aside) = match &open {
            Open::Pairing => {
                let count = self.asking();
                let aside = match count {
                    0 => (!self.pairing.read(cx).is_remote()).then(|| aside("Off")),
                    _ => Some(bubble(count, cx).into_any_element()),
                };
                let says = if count > 0 { format!("Pair a phone, {}", waiting(count)) } else { "Pair a phone".into() };
                (SharedString::from("pair"), "qr-code", SharedString::from("Pair a phone"), says, aside)
            }
            Open::Device(id) => {
                let Some(device) = self.find(id) else { return div().into_any_element() };
                let (well, status) = device.status();
                let says = format!("{}, {status}", device.name());
                (element_id(id), device.icon(), device.name(), says, (!well).then(|| aside(status)))
            }
        };
        parts::entry(parts::line(on, focused, cx), id, says, on, cx)
            .child(lucide(icon).size(px(16.)).flex_shrink_0())
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(aside)
            .on_click(cx.listener(move |this, _, window, cx| this.choose(open.clone(), window, cx)))
            .test_support()
            .into_any_element()
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.keys.is_focused(window) && window.last_input_was_keyboard();
        let lines = self.lines().into_iter().map(|line| match line {
            Line::Group(name) => parts::group(name, false, cx).into_any_element(),
            Line::Entry(open) => self.entry(open, focused, cx),
        });
        let lines: Vec<_> = lines.collect();
        let devices = v_flex()
            .id("devices")
            .role(Role::ListBox)
            .aria_label("Devices")
            .track_focus(&self.keys)
            .tab_index(0)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .p_3()
            .gap_1()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .children(lines);
        parts::list(cx).child(div().relative().flex_1().min_h_0().child(devices).vertical_scrollbar(&self.scroll))
    }

    /// The device itself: what is behind what it shows, and what there is to know of it.
    fn middle(&self, device: &Device, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let backgrounds = device.backgrounds();
        let what = |behind: Behind| match behind {
            Behind::Screen if backgrounds.len() > 1 => Some("Behind everything"),
            Behind::Strip => Some("Only behind the dials, over the one above"),
            _ => None,
        };
        let backgrounds: Vec<_> = backgrounds.iter().map(|background| self.background(device, background, what(background.behind), cx).into_any_element()).collect();
        let icon = backgrounds.is_empty().then(|| lucide(device.icon()).size(px(64.)).text_color(muted));
        let facts = device.facts().into_iter().enumerate().map(|(n, (name, is))| {
            let line = h_flex().h_9().gap_4().justify_between().text_sm().when(n > 0, |line| line.border_t_1().border_color(border));
            line.child(div().flex_shrink_0().text_color(muted).child(name)).child(div().min_w_0().truncate().child(is))
        });
        let facts = v_flex().w_full().max_w(px(360.)).children(facts);
        let page = v_flex().id("device").size_full().p_6().gap_8().items_center().justify_center().overflow_y_scroll().children(icon).children(backgrounds).child(facts);
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(parts::bar(cx).child(div().id("open-device").role(Role::Heading).aria_label(device.name()).min_w_0().truncate().font_semibold().child(device.name()).test_support()))
            .child(div().flex_1().min_h_0().child(page))
    }

    /// `what`: where it is, if that has to be said.
    fn background(&self, device: &Device, background: &Background, what: Option<&'static str>, cx: &mut Context<Self>) -> impl IntoElement {
        let Background { behind, size, now } = background.clone();
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let ratio = size.width as f32 / size.height.max(1) as f32;
        let (w, h, corners) = match behind {
            Behind::Phone => (280. * ratio, 280., 280. * ratio * 0.12),
            _ => (360., 360. / ratio, 6.),
        };
        let picture = now.as_ref().and_then(|hash| self.pictures.get(hash).cloned().flatten());
        let picture = picture.map(|picture| img(picture).size_full().object_fit(ObjectFit::Cover).rounded(px(corners)));
        let shape = div().w(px(w)).h(px(h)).flex_shrink_0().rounded(px(corners)).border_1().border_color(border);
        // A display is black where nothing is shown.
        let shape = if behind == Behind::Phone { shape.bg(cx.theme().secondary) } else { shape.bg(black()) };
        let name = match behind {
            Behind::Phone => "phone",
            Behind::Screen => "screen",
            Behind::Strip => "strip",
        };
        let sending = self.sending.as_ref() == Some(&(device.id(), behind));
        let choose = Button::new((name, 0usize)).outline().small().icon(lucide("image")).label(if now.is_some() { "Change background" } else { "Choose a background" });
        let choose = choose.loading(sending).on_click(cx.listener(move |this, _, window, cx| this.pick(behind, window, cx)));
        let remove = now.is_some().then(|| {
            let remove = Button::new((name, 1usize)).ghost().small().icon(lucide("x")).accessibility_label("Remove background").tooltip("Remove background").disabled(sending);
            remove.on_click(cx.listener(move |this, _, window, cx| {
                if let Some(device) = this.device() {
                    this.send_picture(&device, behind, None, window, cx);
                }
            }))
        });
        let says = format!("Background: {}", if now.is_some() { "your picture" } else { "none" });
        v_flex()
            .items_center()
            .gap_3()
            .child(shape.id(name).role(Role::Image).aria_label(says).children(picture).test_support())
            .children(what.map(|what| div().text_xs().text_color(muted).child(what)))
            .child(h_flex().gap_1().child(choose).children(remove))
    }

    fn settings(&self, device: &Device, cx: &mut Context<Self>) -> impl IntoElement {
        let (what, why_not) = match device {
            Device::Phone(_) => ("Forget phone", None),
            Device::Plugin(device) if device.on_demand => ("Forget menu", device.connected.then_some("It is here as long as its plugin runs")),
            Device::Plugin(device) => ("Forget device", device.connected.then_some("Unplug it first")),
        };
        let forget = Button::new("forget").ghost().icon(lucide("trash-2")).label(what).disabled(why_not.is_some());
        let forget = forget.when_some(why_not, |forget, why_not| forget.tooltip(why_not)).on_click(cx.listener(|this, _, window, cx| this.ask_to_forget(window, cx)));
        parts::settings("device-settings", "Settings of the device", Some(div().child(self.form.clone())), &self.settings, cx)
            // Out of a field, back to the list.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    this.keys.focus(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(parts::below(forget))
    }
}

impl Render for Devices {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = h_flex().size_full().items_start().child(self.list(window, cx));
        match (self.device(), &self.open) {
            (Some(device), _) => page.child(self.middle(&device, cx)).child(self.settings(&device, cx)),
            (None, Some(_)) => page.child(div().flex_1().min_w_0().h_full().child(self.pairing.clone())),
            (None, None) => page,
        }
    }
}

fn failed(e: String, window: &mut Window, cx: &mut Context<Devices>) {
    notices::tell(NotificationType::Error, SharedString::from(e), window, cx);
}

fn element_id(id: &Id) -> SharedString {
    match id {
        Id::Phone(id) => format!("phone-{id}"),
        Id::Plugin(id) => format!("device-{id}"),
    }
    .into()
}

/// So many wait for an answer.
pub fn bubble(count: usize, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex().flex_shrink_0().h_4().min_w_4().px_1().justify_center().rounded_full().bg(theme.primary).text_color(theme.primary_foreground).text_xs().font_medium().child(count.to_string())
}

/// The same in words.
pub fn waiting(count: usize) -> String {
    if count == 1 { "1 phone wants to connect".into() } else { format!("{count} phones want to connect") }
}
