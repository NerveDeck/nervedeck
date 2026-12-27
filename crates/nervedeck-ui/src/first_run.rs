//! What someone sees the first time: the license, what the system lets NerveDeck do, starting with the computer, a
//! phone, and the Radial Menu with its shortcut. Someone who has been through it before only sees the license again,
//! and only when it changed. Where it is, is kept, so closing the window comes back to the same step.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{Event, Phones, Request};
use serde_json::{json, Value};

use crate::devices::Pairing;
use crate::engine::ask;
use crate::legal::Legal;
use crate::profiles::Profiles;
use crate::settings::Permissions;
use crate::tile::lucide;
use crate::notices;

mod menu;
use menu::Menu;
#[cfg(test)]
pub use menu::RADIAL;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    Welcome,
    Terms,
    Permissions,
    Start,
    Phone,
    Menu,
    Shortcut,
}

impl Step {
    const ALL: [Self; 7] = [Self::Welcome, Self::Terms, Self::Permissions, Self::Start, Self::Phone, Self::Menu, Self::Shortcut];

    /// What it is kept as in the settings (`first_run_step`). The old window's names stay.
    fn id(self) -> &'static str {
        match self {
            Self::Welcome => "welcome",
            Self::Terms => "terms",
            Self::Permissions => "permissions",
            Self::Start => "startup",
            Self::Phone => "phone",
            Self::Menu => "menu",
            Self::Shortcut => "menu_shortcut",
        }
    }

    /// Its name in the list of steps.
    fn name(self) -> &'static str {
        match self {
            Self::Welcome => "Welcome",
            Self::Terms => "License and privacy",
            Self::Permissions => "Input access",
            Self::Start => "Start on login",
            Self::Phone => "Phone",
            Self::Menu => "Radial Menu",
            Self::Shortcut => "Menu shortcut",
        }
    }

    /// Its heading, and the line under it.
    fn says(self) -> (&'static str, &'static str) {
        match self {
            Self::Welcome => (
                "Welcome to NerveDeck",
                "Put the things you do all day on a Stream Deck, on your phone, and on a ring that opens at your pointer. Setting up takes about a minute.",
            ),
            Self::Terms => ("License and privacy", "NerveDeck is free software. Please read the license and the privacy note to continue."),
            Self::Permissions => ("Allow input access", "NerveDeck needs these to hear a menu's shortcut in every app, and to press keys for your actions."),
            Self::Start => ("Start when you sign in", "NerveDeck waits quietly in the tray, so your devices, shortcuts and phone work without opening this window. You can change this later in Settings."),
            Self::Phone => ("Use your phone as a deck", "Optional. Scan the code with the NerveDeck app on your phone."),
            Self::Menu => (
                "Add the Radial Menu",
                "Optional. A ring of eight actions that opens at your pointer, over any app. It is a plugin: you can remove it at any time on the Plugins page.",
            ),
            Self::Shortcut => ("Pick the menu's shortcut", "Press it in any app, and the Radial Menu opens where your pointer is."),
        }
    }
}

/// The steps someone is shown, and where they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    steps: Vec<Step>,
    at: usize,
    /// They have been through it before: only the license changed.
    returning: bool,
    /// The license that is accepted.
    terms: String,
}

/// What there is to show, with these settings and the engine's word on the license (`GetTermsStatus`). None: nothing.
pub fn plan(settings: &Value, terms: &Value) -> Option<Plan> {
    let returning = settings["first_run_done"] == true || settings["onboarding_done"] == true;
    let accepted = terms["terms_ok"] == true;
    let version = terms["terms_version"].as_str().unwrap_or_default().to_owned();
    if returning && accepted {
        return None;
    }
    if returning {
        return Some(Plan { steps: vec![Step::Terms], at: 0, returning, terms: version });
    }
    let steps: Vec<Step> = Step::ALL.into_iter().filter(|step| *step != Step::Permissions || cfg!(target_os = "linux")).collect();
    let saved = settings["first_run_step"].as_str().and_then(|id| steps.iter().position(|step| step.id() == id)).unwrap_or(0);
    // Not past the license before it is accepted, also when it changed meanwhile.
    let terms_at = steps.iter().position(|step| *step == Step::Terms).unwrap_or(0);
    let at = if accepted { saved } else { saved.min(terms_at) };
    Some(Plan { steps, at, returning, terms: version })
}

impl Plan {
    /// They have been through it before.
    pub fn is_returning(&self) -> bool {
        self.returning
    }

    fn step(&self) -> Step {
        self.steps[self.at]
    }
}

/// It is over: the pages take its place.
pub struct Finished;

pub struct FirstRun {
    plan: Plan,
    /// The license was read.
    agreed: bool,
    /// The acceptance, or the end, is on its way to the engine.
    busy: bool,
    reading: Legal,
    /// NerveDeck starts when the user signs in. None: that isn't known yet.
    starts: Option<bool>,
    permissions: Entity<Permissions>,
    pairing: Entity<Pairing>,
    menu: Entity<Menu>,
    /// How often the phones were asked for. Only the answer to the last time counts.
    asked: usize,
    text: ScrollHandle,
    page: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<Finished> for FirstRun {}

impl FirstRun {
    pub fn new(plan: Plan, settings: &Value, profiles: Entity<Profiles>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pairing = cx.new(|cx| Pairing::new(window, cx));
        let remote = settings["lanGateway"]["enabled"] != false;
        pairing.update(cx, |pairing, cx| pairing.set_remote(remote, window, cx));
        cx.subscribe_in(&pairing, window, |this, _, _: &crate::devices::Approved, window, cx| this.look_at_phones(window, cx)).detach();
        let menu = cx.new(|cx| Menu::new(profiles, window, cx));
        // Whether there is a shortcut to pick.
        cx.observe(&menu, |_, _, cx| cx.notify()).detach();
        let mut first_run = Self {
            plan,
            agreed: false,
            busy: false,
            reading: Legal::License,
            starts: None,
            permissions: cx.new(|cx| Permissions::new(window, cx)),
            pairing,
            menu,
            asked: 0,
            text: ScrollHandle::new(),
            page: ScrollHandle::new(),
            focus: cx.focus_handle(),
        };
        first_run.show(window, cx);
        first_run
    }

    pub fn keys(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub fn hear(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::SettingsChanged(settings) => {
                let remote = settings["lanGateway"]["enabled"] != false;
                self.pairing.update(cx, |pairing, cx| pairing.set_remote(remote, window, cx));
            }
            Event::DevicesChanged => {
                self.look_at_phones(window, cx);
                self.menu.update(cx, |menu, cx| menu.look_at_devices(window, cx));
            }
            Event::PluginCatalogChanged => self.menu.update(cx, |menu, cx| menu.look_at_plugins(window, cx)),
            _ => {}
        }
    }

    /// Ask for what the step shows, and have the others stop looking.
    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step = self.plan.step();
        self.page.set_offset(Point::default());
        self.permissions.update(cx, |permissions, cx| permissions.set_on_screen(step == Step::Permissions, cx));
        self.pairing.update(cx, |pairing, cx| pairing.set_on_screen(step == Step::Phone, window, cx));
        self.menu.update(cx, |menu, cx| menu.set_on_screen(matches!(step, Step::Menu | Step::Shortcut), step == Step::Shortcut, window, cx));
        match step {
            Step::Start => self.look_at_start(window, cx),
            Step::Phone => self.look_at_phones(window, cx),
            _ => {}
        }
        self.focus.focus(window, cx);
        cx.notify();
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

    /// The phones that ask to be paired.
    fn look_at_phones(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.plan.step() != Step::Phone {
            return;
        }
        self.asked += 1;
        let (number, phones) = (self.asked, ask::<Phones>(Request::ListWebClients {}, cx));
        cx.spawn_in(window, async move |this, cx| {
            let phones = phones.await;
            this.update(cx, |this, cx| match phones {
                Ok(phones) if number == this.asked => this.pairing.update(cx, |pairing, cx| pairing.set_asking(phones.pending, cx)),
                Ok(_) => {}
                Err(e) => log::warn!("The phones can't be read: {e}"),
            })
        })
        .detach();
    }

    /// The step after this one. The Radial Menu's shortcut only comes when there is a menu. None: this is the last.
    fn after(&self, cx: &App) -> Option<usize> {
        let installed = self.menu.read(cx).is_installed();
        (self.plan.at + 1..self.plan.steps.len()).find(|at| self.plan.steps[*at] != Step::Shortcut || installed)
    }

    /// On to the next step, or the end.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(at) = self.after(cx) else { return self.finish(window, cx) };
        self.plan.at = at;
        if !self.plan.returning {
            self.keep(json!({ "first_run_step": self.plan.step().id() }), window, cx);
        }
        self.show(window, cx);
    }

    /// Back to the step before, but never to the license once it is accepted.
    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.before(cx) else { return };
        self.plan.at = at;
        self.keep(json!({ "first_run_step": self.plan.step().id() }), window, cx);
        self.show(window, cx);
    }

    fn before(&self, cx: &App) -> Option<usize> {
        if self.busy || self.plan.returning {
            return None;
        }
        let installed = self.menu.read(cx).is_installed();
        let at = (0..self.plan.at).rev().find(|at| self.plan.steps[*at] != Step::Shortcut || installed)?;
        (self.plan.steps[at] != Step::Terms).then_some(at)
    }

    /// Save where they are, and say nothing when that fails: it only means starting a step earlier next time.
    fn keep(&self, changes: Value, window: &mut Window, cx: &mut Context<Self>) {
        let done = ask::<()>(Request::ChangeSettings { changes }, cx);
        cx.spawn_in(window, async move |_, _| {
            if let Err(e) = done.await {
                log::warn!("Where the first run is couldn't be kept: {e}");
            }
        })
        .detach();
    }

    /// The license was read: say so, and let the engine start what waited for it.
    fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.agreed || self.busy {
            return;
        }
        self.busy = true;
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        let accepted = ask::<()>(Request::ChangeSettings { changes: json!({ "terms_accepted": { "version": self.plan.terms, "at": at } }) }, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let accepted = accepted.await;
            let started = match accepted {
                Ok(()) => {
                    let Ok(started) = this.update(cx, |_, cx| ask::<Value>(Request::StartAfterTerms {}, cx)) else { return };
                    started.await.map(|status| status["terms_ok"] == true)
                }
                Err(e) => Err(e),
            };
            drop(this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match started {
                    Ok(true) => this.next(window, cx),
                    Ok(false) => failed("NerveDeck has a newer license than this window. Close the window and open it again.".into(), window, cx),
                    Err(e) => failed(e, window, cx),
                }
                cx.notify();
            }));
        })
        .detach();
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.permissions.update(cx, |permissions, cx| permissions.set_on_screen(false, cx));
        self.pairing.update(cx, |pairing, cx| pairing.set_on_screen(false, window, cx));
        self.menu.update(cx, |menu, cx| menu.set_on_screen(false, false, window, cx));
        if self.plan.returning {
            return cx.emit(Finished);
        }
        self.busy = true;
        let done = ask::<()>(Request::ChangeSettings { changes: json!({ "first_run_done": true, "first_run_step": null }) }, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            drop(this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match done {
                    Ok(()) => cx.emit(Finished),
                    Err(e) => failed(e, window, cx),
                }
                cx.notify();
            }));
        })
        .detach();
    }

    /// The steps at the left, done ones ticked.
    fn steps(&self, cx: &App) -> impl IntoElement {
        let theme = cx.theme();
        let count = self.plan.steps.len();
        let lines = self.plan.steps.iter().enumerate().map(|(n, step)| {
            let (done, on) = (n < self.plan.at, n == self.plan.at);
            let mark = h_flex().size_6().flex_shrink_0().justify_center().rounded(px(7.)).text_xs().font_bold();
            let mark = match (done, on) {
                (true, _) => mark.bg(theme.success).text_color(theme.success_foreground).child(lucide("check").size(px(14.))),
                (_, true) => mark.bg(theme.primary).text_color(theme.primary_foreground).child((n + 1).to_string()),
                _ => mark.bg(theme.secondary).text_color(theme.muted_foreground).child((n + 1).to_string()),
            };
            let says = format!("{}{}", step.name(), if done { ", done" } else { "" });
            h_flex()
                .id(SharedString::from(format!("step-{}", step.id())))
                .role(Role::ListItem)
                .aria_label(says)
                .aria_selected(on)
                .min_h(px(44.))
                .px_3()
                .gap_3()
                .rounded(theme.radius_lg)
                .text_sm()
                .map(|line| match on {
                    true => line.bg(theme.secondary).font_semibold().text_color(theme.foreground),
                    false => line.font_medium().text_color(theme.muted_foreground),
                })
                .child(mark)
                .child(step.name())
                .test_support()
        });
        let lines: Vec<_> = lines.collect();
        let counted = div().px_3().pb_2().text_xs().font_semibold().text_color(theme.muted_foreground).child(format!("Step {} of {count}", self.plan.at + 1));
        v_flex().id("steps").role(Role::List).aria_label("Setup steps").w(px(256.)).h_full().flex_shrink_0().p_4().pt_10().gap_1().child(counted).children(lines)
    }

    fn terms(&self, cx: &mut Context<Self>) -> Div {
        let tabs = TabBar::new("legal").segmented().small().children(Legal::ALL.map(|legal| Tab::new().label(legal.name())));
        let tabs = tabs.selected_index(Legal::ALL.iter().position(|legal| *legal == self.reading).unwrap_or(0));
        let tabs = tabs.on_click(cx.listener(|this, at: &usize, _, cx| {
            this.reading = Legal::ALL[*at];
            this.text.set_offset(Point::default());
            cx.notify();
        }));
        let theme = cx.theme();
        let text = div().id("legal-text").size_full().p_5().text_sm().track_scroll(&self.text).overflow_y_scroll().child(self.reading.text());
        let text = div().relative().h(px(300.)).w_full().rounded(theme.radius_lg).border_1().border_color(theme.border).child(text).vertical_scrollbar(&self.text);
        let agree = Checkbox::new("agree").label("I have read the license and the privacy note").checked(self.agreed);
        let agree = agree.on_click(cx.listener(|this, on: &bool, _, cx| {
            this.agreed = *on;
            cx.notify();
        }));
        let go = Button::new("accept").primary().large().label("Continue").loading(self.busy).disabled(!self.agreed || self.busy);
        let go = go.on_click(cx.listener(|this, _, window, cx| this.accept(window, cx)));
        v_flex().w_full().gap_4().child(h_flex().child(tabs)).child(text).child(agree).child(h_flex().child(go))
    }

    fn start(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme();
        let switch = Switch::new("autostart").accessibility_label("Start NerveDeck with this computer").checked(self.starts == Some(true)).disabled(self.starts.is_none());
        let switch = switch.on_change(cx.listener(|this, on: &bool, window, cx| this.set_start(*on, window, cx)));
        let line = h_flex().w_full().p_4().gap_3().justify_between().rounded(theme.radius_lg).border_1().border_color(theme.border).font_medium();
        line.child("Start NerveDeck with this computer").child(switch)
    }

    /// The step's own part, under its heading.
    fn body(&self, step: Step, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match step {
            Step::Welcome => welcome(cx).into_any_element(),
            Step::Terms => self.terms(cx).into_any_element(),
            Step::Permissions => self.permissions.clone().into_any_element(),
            Step::Start => self.start(cx).into_any_element(),
            Step::Phone => {
                let theme = cx.theme();
                let frame = div().h(px(460.)).w_full().rounded(theme.radius_lg).border_1().border_color(theme.border).overflow_hidden();
                frame.child(self.pairing.clone()).into_any_element()
            }
            Step::Menu | Step::Shortcut => self.menu.clone().into_any_element(),
        })
    }

    /// Continue and the others. The license has its own.
    fn buttons(&self, step: Step, cx: &mut Context<Self>) -> Option<Div> {
        if step == Step::Terms {
            return None;
        }
        let label = if self.after(cx).is_none() { "Finish" } else { "Continue" };
        let go = Button::new("next").primary().large().label(label).loading(self.busy).disabled(self.busy || self.menu.read(cx).is_busy());
        let go = go.on_click(cx.listener(|this, _, window, cx| this.next(window, cx)));
        let later = matches!(step, Step::Phone).then(|| Button::new("later").ghost().large().label("Later").on_click(cx.listener(|this, _, window, cx| this.next(window, cx))));
        let back = self.before(cx).map(|_| Button::new("back").ghost().large().label("Back").on_click(cx.listener(|this, _, window, cx| this.back(window, cx))));
        Some(h_flex().gap_2().child(go).children(later).child(div().flex_1()).children(back))
    }
}

impl Render for FirstRun {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let step = self.plan.step();
        let (title, line) = match step {
            Step::Terms if self.plan.returning => ("License and privacy", "The license and privacy text changed. Please read them to keep using NerveDeck."),
            Step::Shortcut if !self.menu.read(cx).is_installed() => Step::Menu.says(),
            _ => step.says(),
        };
        let heading = div().id("first-run-step").role(Role::Heading).aria_label(title).text_3xl().font_bold().child(title).test_support();
        let line = div().max_w(px(560.)).text_color(cx.theme().muted_foreground).child(line);
        let body = self.body(step, cx);
        let buttons = self.buttons(step, cx);
        let main = v_flex().w_full().max_w(px(640.)).m_auto().gap_6().child(v_flex().gap_2().child(heading).child(line)).children(body).children(buttons);
        let main = v_flex().id("first-run").size_full().p_12().track_scroll(&self.page).overflow_y_scroll().child(main);
        let main = div().relative().flex_1().min_w_0().h_full().child(main).vertical_scrollbar(&self.page);
        h_flex()
            .id("first-run-page")
            .size_full()
            .track_focus(&self.focus)
            .when(!self.plan.returning, |page| page.child(self.steps(cx)))
            .child(main)
    }
}

/// Keys of every kind round a knob, as on the menu.
fn welcome(cx: &App) -> impl IntoElement {
    const KEYS: [&str; 8] = ["rocket", "music", "volume-2", "camera", "folder", "keyboard", "globe", "mic"];
    const RADIUS: f32 = 104.;
    let theme = cx.theme();
    let key = |(n, icon): (usize, &&str)| {
        let angle = n as f32 / KEYS.len() as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let (x, y) = (angle.cos() * RADIUS - 28., angle.sin() * RADIUS - 28.);
        let cap = h_flex().absolute().left(px(160. + x)).top(px(160. + y)).size(px(56.)).justify_center().rounded(px(16.)).bg(theme.background).border_1().border_color(theme.border);
        cap.shadow_sm().child(lucide(icon).size(px(24.)))
    };
    let knob = div().absolute().left(px(160. - 44.)).top(px(160. - 44.)).size(px(88.)).rounded_full().bg(theme.primary).border_4().border_color(theme.primary.opacity(0.35));
    let ring = div().relative().size(px(320.)).child(knob).children(KEYS.iter().enumerate().map(key).collect::<Vec<_>>());
    h_flex().id("welcome").role(Role::Image).aria_label("NerveDeck's keys round a knob").w_full().h(px(320.)).justify_center().rounded(px(24.)).bg(theme.secondary).overflow_hidden().child(ring)
}

fn failed(e: String, window: &mut Window, cx: &mut App) {
    notices::tell(NotificationType::Error, SharedString::from(e), window, cx);
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{plan, Step};

    fn steps(settings: serde_json::Value, ok: bool) -> Option<(Vec<&'static str>, usize, bool)> {
        let plan = plan(&settings, &json!({ "terms_version": "2026-12-19", "terms_ok": ok }))?;
        Some((plan.steps.iter().map(|step| step.id()).collect(), plan.at, plan.returning))
    }

    #[test]
    fn someone_new_sees_every_step() {
        let mut all = vec!["welcome", "terms", "permissions", "startup", "phone", "menu", "menu_shortcut"];
        if !cfg!(target_os = "linux") {
            all.retain(|step| *step != "permissions");
        }
        assert_eq!(steps(json!({}), false), Some((all.clone(), 0, false)));
        assert_eq!(steps(json!({ "first_run_step": "phone" }), true).map(|(_, at, _)| all[at]), Some("phone"), "where it was left");
        assert_eq!(steps(json!({ "first_run_step": "phone" }), false).map(|(_, at, _)| all[at]), Some("terms"), "not past a license that isn't accepted");
        assert_eq!(steps(json!({ "first_run_step": "gone" }), true).map(|(_, at, _)| at), Some(0));
    }

    #[test]
    fn someone_who_was_here_before_only_sees_a_new_license() {
        assert_eq!(steps(json!({ "first_run_done": true }), true), None);
        assert_eq!(steps(json!({ "onboarding_done": true }), true), None, "the tour of the old window counts");
        assert_eq!(steps(json!({ "first_run_done": true, "first_run_step": "phone" }), false), Some((vec!["terms"], 0, true)));
    }

    #[test]
    fn every_step_has_its_own_id() {
        let mut ids: Vec<_> = Step::ALL.iter().map(|step| step.id()).collect();
        ids.dedup();
        assert_eq!(ids.len(), Step::ALL.len());
    }
}
