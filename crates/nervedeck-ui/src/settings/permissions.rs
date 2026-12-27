//! What the system lets NerveDeck do with keyboards. Only on Linux so far.

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{h_flex, ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::Request;
use serde::Deserialize;

use super::{is_cancelled, row, rows};
use crate::engine::ask;
use crate::tile::lucide;
use crate::notices;

/// How often to look while something is missing: it is given elsewhere, and nothing says so.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// The rules that the engine installs too, for who can't be asked for a password here.
const INPUT_RULE: &str = include_str!("../../../../app/src-tauri/linux/60-nervedeck-input.rules");
const UINPUT_RULE: &str = include_str!("../../../../app/src-tauri/linux/60-nervedeck-uinput.rules");

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
struct Given {
    /// Keyboards and other devices can be read.
    #[serde(rename = "accessibility")]
    input: bool,
    /// Keys can be pressed.
    #[serde(rename = "input_monitoring")]
    keyboard: bool,
}

impl Given {
    fn all(self) -> bool {
        self.input && self.keyboard
    }
}

pub struct Permissions {
    /// None until the engine has said it.
    given: Option<Given>,
    /// The system asks the user for a password.
    asking: bool,
    /// Looks at them while they are on the screen.
    looks: Option<Task<()>>,
}

impl Permissions {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe_window_activation(window, |this, window, cx| if window.is_window_active() && this.looks.is_some() { this.look(cx) }).detach();
        Self { given: None, asking: false, looks: None }
    }

    pub fn set_on_screen(&mut self, on: bool, cx: &mut Context<Self>) {
        if on == self.looks.is_some() {
            return;
        }
        self.looks = on.then(|| {
            cx.spawn(async move |this, cx| {
                let look = |this: &mut Self, cx: &mut Context<Self>| if !this.given.is_some_and(Given::all) { this.look(cx) };
                while this.update(cx, look).is_ok() {
                    cx.background_executor().timer(LOOK_AGAIN).await;
                }
            })
        });
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let answer = ask::<Given>(Request::GetInputPermissions {}, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| match answer {
                Ok(given) => this.take(given, cx),
                Err(e) => log::warn!("It isn't known what the system permits: {e}"),
            })
        })
        .detach();
    }

    fn take(&mut self, given: Given, cx: &mut Context<Self>) {
        if self.given != Some(given) {
            self.given = Some(given);
            cx.notify();
        }
    }

    /// Have the system ask the user for all that is missing.
    fn allow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.asking = true;
        let answer = ask::<Given>(Request::RequestInputPermissions {}, cx);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                this.asking = false;
                cx.notify();
                match answer {
                    Ok(given) => this.take(given, cx),
                    Err(e) if is_cancelled(&e) => {}
                    Err(e) => notices::tell(NotificationType::Error, SharedString::from(e), window, cx),
                }
            })
        })
        .detach();
    }
}

impl Render for Permissions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let is = |id: &'static str, name: &str, given: bool| {
            let (icon, says) = if given { ("circle-check", "Allowed") } else { ("circle-alert", "Not allowed") };
            let status = h_flex().id(id).role(Role::Status).aria_label(format!("{name}: {says}")).gap_2().text_sm().text_color(muted);
            status.child(lucide(icon).size(px(16.)).flex_shrink_0()).child(says).test_support()
        };
        let access = [
            ("input", "Keyboards, mice and macro pads", "A menu's shortcut works in every app.", self.given.map(|given| given.input)),
            ("keyboard", "Virtual keyboard", "Actions can press keys, like a keyboard shortcut or a media key.", self.given.map(|given| given.keyboard)),
        ];
        let access = access.map(|(id, name, hint, given)| row(name, hint, div().children(given.map(|given| is(id, name, given))), cx));
        let missing = self.given.filter(|given| !given.all()).map(|given| {
            let copy = Button::new("copy-command").outline().small().label("Copy command").on_click(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(command(given)));
                window.push_notification((NotificationType::Success, "The command is copied. Run it in a terminal, and it works right away."), cx);
            });
            let allow = Button::new("allow").primary().small().label("Allow").loading(self.asking).disabled(self.asking);
            let allow = allow.on_click(cx.listener(|this, _, window, cx| this.allow(window, cx)));
            let hint = "Your desktop asks for your password once, and it works right away. NerveDeck adds a udev rule for it.";
            row("Give access", hint, h_flex().gap_2().child(copy).child(allow), cx)
        });
        rows(access.into_iter().chain(missing), cx)
    }
}

/// What does the same in a terminal as the engine does with a password.
fn command(given: Given) -> String {
    let rule = |text: &str, name: &str| {
        let rule = text.lines().find(|line| !line.is_empty() && !line.starts_with('#')).unwrap_or_default();
        format!("echo '{rule}' | sudo tee /etc/udev/rules.d/60-nervedeck-{name}.rules")
    };
    let mut steps = Vec::new();
    if !given.input {
        steps.push(rule(INPUT_RULE, "input"));
    }
    if !given.keyboard {
        steps.extend([rule(UINPUT_RULE, "uinput"), "echo uinput | sudo tee /etc/modules-load.d/nervedeck-uinput.conf".into(), "sudo modprobe uinput".into()]);
    }
    steps.extend(["sudo udevadm control --reload".into(), "sudo udevadm trigger".into()]);
    steps.join(" && ")
}

#[cfg(test)]
mod tests {
    use super::{command, Given};

    #[test]
    fn the_command_gives_what_is_missing() {
        let given = |input, keyboard| command(Given { input, keyboard });
        let input = r#"echo 'SUBSYSTEM=="input", KERNEL=="event*", TAG+="uaccess"' | sudo tee /etc/udev/rules.d/60-nervedeck-input.rules"#;
        let reload = "sudo udevadm control --reload && sudo udevadm trigger";
        assert_eq!(given(false, true), format!("{input} && {reload}"));
        let keyboard = r#"echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/60-nervedeck-uinput.rules && echo uinput | sudo tee /etc/modules-load.d/nervedeck-uinput.conf && sudo modprobe uinput"#;
        assert_eq!(given(true, false), format!("{keyboard} && {reload}"));
        assert_eq!(given(false, false), format!("{input} && {keyboard} && {reload}"));
    }
}
