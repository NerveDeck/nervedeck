//! How a phone is paired: the switch that lets phones find this PC, the code they scan, and those that ask.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{Asking, Gateway, Request};
use qrcodegen::{QrCode, QrCodeEcc};
use serde_json::json;

use super::device::host;
use crate::engine::ask;
use crate::parts;
use crate::tile::lucide;

/// The user let the phone with this id in.
pub struct Approved(pub String);

/// How often to look whether this PC has other addresses now: nothing says so by itself.
const LOOK_AGAIN: Duration = Duration::from_secs(5);
const CODE_SIDE: Pixels = px(264.);

pub struct Pairing {
    /// Phones may find this PC, as it is in the settings.
    remote: bool,
    /// Where they can reach it. None until the engine has said it.
    gateway: Option<Gateway>,
    code: Option<Rc<QrCode>>,
    /// How often that was asked for. Only the last answer counts.
    asked: usize,
    asking: Vec<Asking>,
    /// The phones that got an answer the engine doesn't know of yet.
    answered: Vec<String>,
    /// Looks at the addresses while this is on the screen.
    looks: Option<Task<()>>,
    scroll: ScrollHandle,
}

impl EventEmitter<Approved> for Pairing {}

impl Pairing {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // It may have joined another network meanwhile.
        cx.observe_window_activation(window, |this, window, cx| if window.is_window_active() && this.looks.is_some() { this.look(window, cx) }).detach();
        Self { remote: true, gateway: None, code: None, asked: 0, asking: Vec::new(), answered: Vec::new(), looks: None, scroll: ScrollHandle::new() }
    }

    pub fn is_remote(&self) -> bool {
        self.remote
    }

    pub fn set_remote(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on != self.remote {
            self.remote = on;
            // It says what was before.
            self.gateway = None;
            cx.notify();
        }
        if self.looks.is_some() {
            self.look(window, cx);
        }
    }

    pub fn set_asking(&mut self, asking: Vec<Asking>, cx: &mut Context<Self>) {
        self.answered.retain(|id| asking.iter().any(|asking| asking.id == *id));
        if asking != self.asking {
            self.asking = asking;
            cx.notify();
        }
    }

    pub fn set_on_screen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        if on == self.looks.is_some() {
            return;
        }
        self.looks = on.then(|| {
            cx.spawn_in(window, async move |this, cx| {
                while this.update_in(cx, Self::look).is_ok() {
                    cx.background_executor().timer(LOOK_AGAIN).await;
                }
            })
        });
    }

    fn look(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asked += 1;
        let (number, answer) = (self.asked, ask::<Gateway>(Request::GetGatewayInfo {}, cx));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| match answer {
                Ok(gateway) if number == this.asked && this.gateway.as_ref() != Some(&gateway) => {
                    let code = |text: &String| QrCode::encode_text(text, QrCodeEcc::Medium).inspect_err(|e| log::error!("There is no code to scan: {e:?}")).ok();
                    this.code = gateway.qr.as_ref().and_then(code).map(Rc::new);
                    this.gateway = Some(gateway);
                    cx.notify();
                }
                Ok(_) => {}
                Err(e) => log::warn!("The addresses of this PC aren't known: {e}"),
            })
        })
        .detach();
    }

    /// Let phones find this PC, or not.
    fn switch(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let done = ask::<()>(Request::ChangeSettings { changes: json!({ "lanGateway": { "enabled": on } }) }, cx);
        (self.remote, self.gateway) = (on, None);
        // An answer that is on its way is about how it was.
        self.asked += 1;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| {
                if let Err(e) = done {
                    this.remote = !on;
                    window.push_notification((NotificationType::Error, SharedString::from(e)), cx);
                }
                this.look(window, cx);
            })
        })
        .detach();
    }

    fn answer(&mut self, id: &str, approve: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.answered.iter().any(|answered| answered == id) {
            return;
        }
        self.answered.push(id.to_owned());
        let id = id.to_owned();
        let request = if approve { Request::ApproveWebClient { client_id: id.clone() } } else { Request::DenyWebClient { client_id: id.clone() } };
        let done = ask::<()>(request, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = done.await;
            this.update_in(cx, |this, window, cx| match done {
                Ok(()) if approve => cx.emit(Approved(id)),
                Ok(()) => {}
                Err(e) => {
                    log::warn!("A phone that asked got no answer: {e}");
                    this.answered.retain(|answered| *answered != id);
                    let what = "The phone doesn't ask any more. Connect again on the phone.";
                    window.push_notification((NotificationType::Error, SharedString::from(what)), cx);
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// A phone that asks, and what to answer it.
    fn request(&self, asking: &Asking, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let name = SharedString::from(name_of(asking));
        let answered = self.answered.contains(&asking.id);
        let answer = |approve: bool| {
            let (id, what) = (asking.id.clone(), if approve { "Approve" } else { "Deny" });
            let button = Button::new(SharedString::from(format!("{what}-{id}"))).small().label(what).accessibility_label(format!("{what} {name}")).disabled(answered);
            let button = if approve { button.primary() } else { button.outline() };
            button.on_click(cx.listener(move |this, click: &ClickEvent, window, cx| {
                // The next phone may be where this one was: the second click isn't for it.
                if click.click_count() < 2 {
                    this.answer(&id, approve, window, cx);
                }
            }))
        };
        let says = v_flex().min_w_0().flex_1().child(div().truncate().font_medium().child(name.clone())).child(div().truncate().text_sm().text_color(theme.muted_foreground).child(format!("Wants to connect from {}", host(&asking.addr))));
        let code = asking.code.as_deref().map(|code| {
            let code = div().text_xl().font_medium().font_family(theme.mono_font_family.clone()).child(spaced(code));
            v_flex().flex_shrink_0().items_end().child(div().text_xs().text_color(theme.muted_foreground).child("Only if the phone shows")).child(code)
        });
        h_flex()
            .id(SharedString::from(format!("asking-{}", asking.id)))
            .role(Role::Group)
            .aria_label(format!("{name} wants to connect"))
            .w_full()
            .p_4()
            .gap_4()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .child(lucide("smartphone").size(px(24.)).flex_shrink_0())
            .child(says)
            .children(code)
            .child(h_flex().flex_shrink_0().gap_2().child(answer(false)).child(answer(true)))
            .test_support()
    }

    /// The code, and under it which PC that is.
    fn code(&self, cx: &App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let square = div().size(CODE_SIDE).rounded(cx.theme().radius).flex().items_center().justify_center();
        let square = match &self.code {
            // Dark on white in both modes: not every phone reads the other way round.
            Some(code) => square.id("code").role(Role::Image).aria_label("The code to scan with the phone").bg(white()).child(drawn(code.clone())).test_support().into_any_element(),
            None => square.bg(cx.theme().secondary).child(Spinner::new().large()).into_any_element(),
        };
        let gateway = self.gateway.iter();
        let name = gateway.clone().map(|gateway| div().max_w_full().truncate().text_sm().font_medium().child(gateway.name.clone()));
        let urls = gateway.flat_map(|gateway| &gateway.urls).map(|url| div().max_w_full().truncate().text_xs().text_color(muted).child(url.trim_start_matches("http://").to_owned()));
        v_flex().w(CODE_SIDE).flex_shrink_0().items_center().gap_4().child(square).child(v_flex().w_full().items_center().gap_1().children(name).children(urls))
    }

    fn steps(&self, cx: &App) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let name = self.gateway.as_ref().map_or("this PC", |gateway| &gateway.name);
        let steps = [
            ("Open NerveDeck on your phone", "The phone has to be on the same network as this PC, or on a VPN they share.".to_owned()),
            ("Scan the code", format!("Or choose {name} in the phone's list of computers.")),
            ("Approve it here", "The request comes up on this page.".to_owned()),
        ];
        let steps = steps.into_iter().enumerate().map(|(n, (what, more))| {
            let number = h_flex().size_6().flex_shrink_0().justify_center().rounded_full().bg(cx.theme().secondary).text_sm().child((n + 1).to_string());
            h_flex().items_start().gap_3().child(number).child(v_flex().min_w_0().gap_1().child(div().font_medium().child(what)).child(div().text_sm().text_color(muted).child(more)))
        });
        v_flex().flex_1().min_w_0().gap_6().children(steps.collect::<Vec<_>>())
    }

    /// Why there is no code to scan.
    fn nothing(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let gateway = self.gateway.as_ref();
        let (what, why, on) = match gateway {
            _ if !self.remote => ("Phone remote is off", "Phones can't find or reach this PC, and NerveDeck doesn't listen on the network.", true),
            Some(gateway) if !gateway.enabled => ("Phone remote couldn't start", "Another program may be using its port. The log says more.", false),
            Some(gateway) if gateway.urls.is_empty() => ("This PC is on no network", "Connect it to the network your phone is on. The code comes up here by itself.", false),
            _ => return None,
        };
        let on = on.then(|| Button::new("turn-on").primary().label("Turn on phone remote").on_click(cx.listener(|this, _, window, cx| this.switch(true, window, cx))));
        let text = div().max_w(px(400.)).text_center().text_sm().text_color(cx.theme().muted_foreground).child(why);
        let what = div().id("nothing").role(Role::Heading).aria_label(what).font_semibold().child(what).test_support();
        Some(v_flex().items_center().gap_4().child(v_flex().items_center().gap_1().child(what).child(text)).children(on))
    }
}

impl Render for Pairing {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let requests: Vec<_> = self.asking.iter().map(|asking| self.request(asking, cx).into_any_element()).collect();
        let switch = Switch::new("remote").label("Phone remote").checked(self.remote).on_change(cx.listener(|this, on: &bool, window, cx| this.switch(*on, window, cx)));
        let body = match self.nothing(cx) {
            Some(nothing) => nothing.into_any_element(),
            None => h_flex().w_full().gap_10().child(self.code(cx)).child(self.steps(cx)).into_any_element(),
        };
        let page = v_flex().w_full().max_w(px(680.)).gap_8().items_center().when(!requests.is_empty(), |page| page.child(v_flex().w_full().gap_2().children(requests))).child(body);
        let page = v_flex().id("pairing").size_full().p_6().items_center().justify_center().track_scroll(&self.scroll).overflow_y_scroll().child(page);
        v_flex()
            .size_full()
            .child(parts::bar(cx).justify_between().child(div().font_semibold().child("Pair a phone")).child(switch))
            .child(div().flex_1().min_h_0().child(page))
    }
}

/// The code in whole points of the screen, with nothing around it for at least four of its squares: phones need that.
fn drawn(code: Rc<QrCode>) -> impl IntoElement {
    let paint = move |bounds: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
        let scale = window.scale_factor();
        let [left, top, side] = [bounds.origin.x, bounds.origin.y, bounds.size.width].map(|length| f32::from(length) * scale);
        let count = code.size();
        let square = (side / (count + 8) as f32).floor().max(1.);
        let [left, top] = [left, top].map(|start| (start + (side - square * count as f32) / 2.).round());
        for (y, from, to) in runs(&code) {
            let corner = point(px((left + from as f32 * square) / scale), px((top + y as f32 * square) / scale));
            window.paint_quad(fill(Bounds::new(corner, size(px((to - from) as f32 * square / scale), px(square / scale))), black()));
        }
    };
    canvas(|_, _, _| (), paint).size_full()
}

/// The dark squares, as many at once as there are side by side: the line, the first and the one after the last.
fn runs(code: &QrCode) -> Vec<(i32, i32, i32)> {
    let mut runs = Vec::new();
    for y in 0..code.size() {
        let mut x = 0;
        while x < code.size() {
            let from = x;
            while code.get_module(x, y) {
                x += 1;
            }
            if x > from {
                runs.push((y, from, x));
            }
            x += 1;
        }
    }
    runs
}

pub fn name_of(asking: &Asking) -> String {
    if asking.label.is_empty() { host(&asking.addr) } else { asking.label.clone() }
}

/// `123456` as `123 456`, which is easier to compare.
pub fn spaced(code: &str) -> String {
    code.split_at_checked(3).map_or_else(|| code.to_owned(), |(a, b)| format!("{a} {b}"))
}

#[cfg(test)]
mod tests {
    use super::{runs, spaced, QrCode, QrCodeEcc};

    #[test]
    fn every_dark_square_is_drawn_once() {
        let code = QrCode::encode_text("http://192.168.1.7:7878", QrCodeEcc::Medium).unwrap();
        let mut drawn: Vec<_> = runs(&code).into_iter().flat_map(|(y, from, to)| (from..to).map(move |x| (y, x))).collect();
        let dark: Vec<_> = (0..code.size()).flat_map(|y| (0..code.size()).map(move |x| (y, x))).filter(|(y, x)| code.get_module(*x, *y)).collect();
        assert_eq!(drawn, dark);
        drawn.dedup();
        assert_eq!(drawn.len(), dark.len());
    }

    #[test]
    fn a_code_is_read_in_two_halves() {
        assert_eq!(["123456", "12", ""].map(spaced), ["123 456", "12", ""]);
    }
}
