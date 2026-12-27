//! What scripts and AI assistants on this PC may do with NerveDeck.

use gpui_kit::component::button::Button;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{h_flex, Disableable as _, Sizable as _, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::Request;
use serde::Deserialize;
use serde_json::json;

use super::{row, rows, Settings};
use crate::engine::ask;
use crate::parts;

/// How an assistant is told of NerveDeck: the text for its settings, and the command for Claude Code.
#[derive(Debug, Clone, Deserialize)]
pub struct Setup {
    config: String,
    claude_code: String,
}

impl Settings {
    /// Scripts and assistants can use NerveDeck.
    pub(super) fn is_open_to_others(&self) -> bool {
        self.all["controlApi"]["enabled"] == true
    }

    pub(super) fn look_at_setup(&mut self, cx: &mut Context<Self>) {
        let setup = ask::<Setup>(Request::GetMcpSetup {}, cx);
        cx.spawn(async move |this, cx| {
            let setup = setup.await;
            this.update(cx, |this, cx| match setup {
                Ok(setup) => {
                    this.setup = Some(setup);
                    cx.notify();
                }
                Err(e) => log::warn!("It isn't known how an assistant connects: {e}"),
            })
        })
        .detach();
    }

    pub(super) fn automation(&self, cx: &mut Context<Self>) -> Div {
        let on = self.is_open_to_others();
        let switch = Switch::new("control-api").accessibility_label("Local control API").checked(on);
        let switch = switch.on_change(cx.listener(|this, on: &bool, window, cx| this.change("controlApi", json!({ "enabled": on }), window, cx)));
        let copy = |id: &'static str, label: &'static str, text: Option<&String>| {
            let (is, text) = (text.is_some(), text.cloned().unwrap_or_default());
            Button::new(id).outline().small().label(label).disabled(!is).on_click(move |_, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                window.push_notification((NotificationType::Success, "Copied"), cx);
            })
        };
        let setup = self.setup.as_ref().filter(|_| on);
        let ways = h_flex()
            .gap_2()
            .child(copy("copy-config", "Copy config", setup.map(|setup| &setup.config)))
            .child(copy("copy-claude-code", "Copy Claude Code command", setup.map(|setup| &setup.claude_code)));
        let assistants = match on {
            true => "Add NerveDeck to Claude, Cursor or another MCP client. An assistant only sees the profiles that have “AI assistants” switched on.",
            false => "They need the local control API.",
        };
        let config = setup.map(|setup| {
            let config = parts::written("mcp-config", format!("```json\n{}\n```", setup.config).into());
            div().w_full().pb_4().text_sm().child(config)
        });
        let api = "Scripts and tools that you run can open a menu and run what is on your profiles. They can't press keys or run a command of their own, and every call is in the log.";
        rows([row("Local control API", api, switch, cx), row("AI assistants (MCP)", assistants, ways, cx)], cx).children(config)
    }
}
