//! Which NerveDeck this is, what there is to read about it, and what helps with a problem.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::Request;
use serde::Deserialize;
use serde_json::Value;

use super::{failed, row, rows, Settings};
use crate::engine::ask;
use crate::legal::Legal;
use crate::tile::lucide;

const SOURCE: &str = "https://github.com/NerveDeck/nervedeck";
const PROBLEMS: &str = "https://github.com/NerveDeck/nervedeck/issues";

/// What the engine says of itself and of this PC.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Diagnostics {
    version: String,
    os: String,
    log_tail: String,
}

impl Diagnostics {
    /// All of it as a text to send. `catalog`: the plugins, as the engine lists them.
    fn text(&self, catalog: &str) -> String {
        let catalog: Value = serde_json::from_str(catalog).unwrap_or_default();
        let plugins = catalog["plugins"].as_array().into_iter().flatten().map(|plugin| {
            let manifest = &plugin["manifest"];
            let name = manifest["name"].as_str().or(manifest["id"].as_str()).unwrap_or("?");
            format!("{name} {}", manifest["version"].as_str().unwrap_or_default()).trim_end().to_owned()
        });
        let plugins = plugins.collect::<Vec<_>>().join(", ");
        let plugins = if plugins.is_empty() { "none" } else { &plugins };
        format!("NerveDeck {}\n{}\nPlugins: {plugins}\n--- last log lines ---\n{}", self.version, self.os, self.log_tail)
    }
}

impl Settings {
    pub(super) fn look_at_version(&mut self, cx: &mut Context<Self>) {
        let is = ask::<Diagnostics>(Request::GetDiagnostics {}, cx);
        cx.spawn(async move |this, cx| {
            let is = is.await;
            this.update(cx, |this, cx| match is {
                Ok(is) => {
                    this.version = Some((format!("NerveDeck {}", is.version).into(), is.os.into()));
                    cx.notify();
                }
                Err(e) => log::warn!("The version isn't known: {e}"),
            })
        })
        .detach();
    }

    fn copy_diagnostics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (is, catalog) = (ask::<Diagnostics>(Request::GetDiagnostics {}, cx), ask::<String>(Request::GetPlugins {}, cx));
        cx.spawn_in(window, async move |this, cx| {
            let text = async { Ok::<_, String>(is.await?.text(&catalog.await?)) };
            let text = text.await;
            this.update_in(cx, |_, window, cx| match text {
                Ok(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    window.push_notification((NotificationType::Success, "The diagnostics are copied."), cx);
                }
                Err(e) => failed(e, window, cx),
            })
        })
        .detach();
    }

    pub(super) fn read(&mut self, what: Option<Legal>, cx: &mut Context<Self>) {
        self.reading = what;
        self.page.set_offset(Point::default());
        cx.notify();
    }

    pub(super) fn about(&self, cx: &mut Context<Self>) -> Div {
        let (version, os) = self.version.clone().unwrap_or_else(|| ("NerveDeck".into(), SharedString::default()));
        let copy = Button::new("copy-diagnostics").outline().small().label("Copy").accessibility_label("Copy diagnostics");
        let copy = copy.on_click(cx.listener(|this, _, window, cx| this.copy_diagnostics(window, cx)));
        let web = |id: &'static str, name: &'static str, url: &'static str| {
            let open = Button::new(id).ghost().small().icon(lucide("external-link")).label("Open").accessibility_label(format!("Open: {name}"));
            open.on_click(move |_, _, cx| drop(ask::<()>(Request::OpenExternal { url: url.into() }, cx)))
        };
        let first = [
            row(version, os, div(), cx),
            row("Report a problem", "On GitHub, where you need an account.", web("problems", "Report a problem", PROBLEMS), cx),
            row("Diagnostics", "The versions, your plugins and the end of the log. Look through them before you post them.", copy, cx),
            row("Source code", "NerveDeck is free software.", web("source", "Source code", SOURCE), cx),
        ];
        let legal = Legal::ALL.map(|legal| {
            let read = Button::new(legal.id()).ghost().small().label("Read").accessibility_label(format!("Read: {}", legal.name()));
            row(legal.name(), "", read.on_click(cx.listener(move |this, _, _, cx| this.read(Some(legal), cx))), cx)
        });
        rows(first.into_iter().chain(legal), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::Diagnostics;

    #[test]
    fn the_diagnostics_say_what_is_there() {
        let is = Diagnostics { version: "0.7.0".into(), os: "Linux".into(), log_tail: "it began".into() };
        let catalog = r#"{"plugins":[{"manifest":{"id":"obs","name":"OBS Studio","version":"2.0"}},{"manifest":{"id":"mine"}}]}"#;
        assert_eq!(is.text(catalog), "NerveDeck 0.7.0\nLinux\nPlugins: OBS Studio 2.0, mine\n--- last log lines ---\nit began");
        assert!(is.text("").contains("Plugins: none\n"));
    }
}
