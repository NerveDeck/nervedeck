//! The short tour: a few words on each part of the window, one at a time. It follows the first run once, and can be
//! taken again from the settings.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, StyledExt as _, WindowExt as _};
use gpui_kit::*;

actions!(nervedeck, [TakeTour]);

/// Each step: its heading and what it says.
pub const STEPS: [(&str, &str); 6] = [
    ("Welcome to NerveDeck", "You already have a profile with a few useful actions on it. Here is a quick look around."),
    (
        "Profiles, devices and plugins",
        "A profile is a set of keys and dials for a Stream Deck, your phone or the Radial Menu. Devices and plugins have their own pages at the top, and Ctrl+K goes anywhere.",
    ),
    (
        "Your profiles",
        "They are listed at the left, under their layout. Click + to add one, for your editor or a game. Give it an app, and it opens by itself whenever that app is in front.",
    ),
    (
        "The canvas",
        "Click a key to select it, and drag keys to move or swap them. Enter opens a folder and Escape goes back out. Every change is saved as you make it, and Ctrl+Z undoes it.",
    ),
    (
        "Actions and their settings",
        "Select an empty key and the panel at the right lists what can go there. Select a filled one and it shows that key's settings. The profile's own settings are behind the button at the top right.",
    ),
    ("You're all set", "Press a key on your device and watch it run. You can take this tour again from Settings, under General."),
];

/// The tour is over, finished or skipped.
pub struct Over;

pub struct Tour {
    step: usize,
    is_over: bool,
    /// It has the keyboard, not one of its buttons: Enter is Next.
    keys: FocusHandle,
}

impl EventEmitter<Over> for Tour {}

impl Tour {
    fn go(&mut self, by: isize, cx: &mut Context<Self>) {
        let to = self.step as isize + by;
        if to < 0 {
            return;
        }
        if to as usize >= STEPS.len() {
            return self.end(cx);
        }
        self.step = to as usize;
        cx.notify();
    }

    fn end(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.is_over, true) {
            cx.emit(Over);
        }
    }
}

impl Render for Tour {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (heading, text) = STEPS[self.step];
        let last = self.step + 1 == STEPS.len();
        let muted = cx.theme().muted_foreground;
        let skip = (!last).then(|| Button::new("tour-skip").ghost().label("Skip").on_click(cx.listener(|this, _, _, cx| this.end(cx))));
        let back = (self.step > 0).then(|| Button::new("tour-back").outline().label("Back").on_click(cx.listener(|this, _, _, cx| this.go(-1, cx))));
        let next = Button::new("tour-next").primary().label(if last { "Get started" } else { "Next" }).on_click(cx.listener(|this, _, _, cx| this.go(1, cx)));
        v_flex()
            .id("tour")
            .track_focus(&self.keys)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "enter" && !event.keystroke.modifiers.modified() {
                    this.go(1, cx);
                    cx.stop_propagation();
                }
            }))
            .role(Role::Group)
            .aria_label(SharedString::from(heading))
            .gap_2()
            .child(div().text_xs().font_semibold().text_color(muted).child(format!("{} of {}", self.step + 1, STEPS.len())))
            .child(div().id("tour-heading").role(Role::Heading).aria_label(SharedString::from(heading)).text_lg().font_semibold().child(heading).test_support())
            .child(div().text_sm().text_color(muted).child(text))
            .child(h_flex().mt_4().justify_between().child(div().children(skip)).child(h_flex().gap_2().children(back).child(next)))
            .test_support()
    }
}

/// Show the tour. `over` hears when it is finished, skipped or closed.
pub fn open(over: impl Fn(&mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let tour = cx.new(|cx| Tour { step: 0, is_over: false, keys: cx.focus_handle() });
    let over = std::rc::Rc::new(over);
    let ended = over.clone();
    window
        .subscribe(&tour, cx, move |_, Over, window, cx| {
            window.close_dialog(cx);
            ended(window, cx);
        })
        .detach();
    let closed = tour.downgrade();
    let keys = tour.read(cx).keys.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let (closed, over) = (closed.clone(), over.clone());
        dialog.w(px(420.)).on_ok(|_, _, _| false).child(tour.clone()).on_close(move |_, window, cx| {
            let was_over = closed.update(cx, |tour, _| std::mem::replace(&mut tour.is_over, true)).unwrap_or(true);
            if !was_over {
                over(window, cx);
            }
        })
    });
    keys.focus(window, cx);
}
