//! Whether there is a newer NerveDeck, and the way to it.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Sizable as _, StyledExt as _};
use gpui_kit::*;
use nervedeck_api::Request;
use serde::Deserialize;
use serde_json::Value;

use super::{is_cancelled, row, rows};
use crate::engine::ask;
use crate::parts;

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    /// It is here, and in use from the next start on.
    Ready,
    Error,
}

/// As the engine says it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Status {
    phase: Phase,
    /// The version that runs, and the newest one.
    current: String,
    version: Option<String>,
    notes: Option<SharedString>,
    /// What comes of [`Request::ApplyUpdate`]: "open" shows its page on the web, "package" has the package manager
    /// install it.
    action: Option<String>,
    error: Option<String>,
    supported: bool,
}

pub struct Updates {
    /// None until the engine has said it.
    status: Option<Status>,
    /// The newer version there is, also while NerveDeck looks again.
    found: Option<String>,
    /// What the user was told of.
    told: Option<(Phase, String)>,
    /// The engine does what the user asked for.
    busy: bool,
    /// Why the last update wasn't installed, and what to do about it.
    trouble: Option<SharedString>,
}

impl Updates {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let status = ask::<Value>(Request::GetUpdateStatus {}, cx);
        cx.spawn(async move |this, cx| {
            let status = status.await;
            this.update(cx, |this, cx| match status {
                Ok(status) => drop(this.take(&status, cx)),
                Err(e) => log::warn!("It isn't known whether there is an update: {e}"),
            })
        })
        .detach();
        Self { status: None, found: None, told: None, busy: false, trouble: None }
    }

    /// The newer version there is.
    pub fn found(&self) -> Option<&str> {
        self.found.as_deref()
    }

    /// It is this now. Some: what to tell the user, who hasn't heard of it.
    pub fn take(&mut self, status: &Value, cx: &mut Context<Self>) -> Option<String> {
        let status = Status::deserialize(status).inspect_err(|e| log::error!("What is said of updates can't be read: {e}")).ok()?;
        cx.notify();
        let (phase, version) = (status.phase, status.version.clone());
        self.status = Some(status);
        match phase {
            Phase::Available | Phase::Downloading | Phase::Ready => self.found = version.clone(),
            Phase::UpToDate => self.found = None,
            Phase::Idle | Phase::Checking | Phase::Error => {}
        }
        let version = version.filter(|_| matches!(phase, Phase::Available | Phase::Ready))?;
        let news = Some((phase, version.clone()));
        if self.told == news {
            return None;
        }
        self.told = news;
        Some(format!("NerveDeck {version} is {}.", if phase == Phase::Ready { "ready to install" } else { "available" }))
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        self.act(Request::CheckForUpdate {}, cx);
    }

    /// Have the engine do it. It says how far it is as it goes.
    fn act(&mut self, request: Request, cx: &mut Context<Self>) {
        (self.busy, self.trouble) = (true, None);
        let done = ask::<Value>(request, cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let done = done.await;
            this.update(cx, |this, cx| {
                this.busy = false;
                this.trouble = done.err().filter(|e| !is_cancelled(e)).map(SharedString::from);
                cx.notify();
            })
        })
        .detach();
    }
}

impl Render for Updates {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(status) = &self.status else { return div() };
        let (current, phase) = (format!("NerveDeck {}", status.current), status.phase);
        let version = format!("NerveDeck {}", status.version.as_deref().unwrap_or_default());
        let to_web = status.action.as_deref() == Some("open");
        let how = match status.action.as_deref() {
            Some("open") => " Its page opens in your browser.",
            Some("package") => " Your desktop asks for your password, your package manager installs it, and NerveDeck starts again.",
            _ => "",
        };
        let have = format!("You have {}.{how}", status.current);
        let (is, more) = match phase {
            _ if !status.supported => (current, "This is a test build. It doesn't look for updates.".to_owned()),
            Phase::Idle => (current, "NerveDeck looks for a newer version a few times a day.".to_owned()),
            Phase::Checking => (current, "Looking for a newer version…".to_owned()),
            Phase::UpToDate => (current, "This is the latest version.".to_owned()),
            Phase::Error => (current, format!("NerveDeck couldn't look for a newer version: {}", status.error.as_deref().unwrap_or("it isn't known why"))),
            Phase::Available => (format!("{version} is available"), have),
            Phase::Downloading => (format!("{version} is on its way"), have),
            Phase::Ready => (format!("{version} is ready"), "It is in use when NerveDeck starts again.".to_owned()),
        };
        let working = matches!(phase, Phase::Checking | Phase::Downloading);
        let apply = matches!(phase, Phase::Available | Phase::Downloading | Phase::Ready).then(|| {
            let label = if to_web { "Download" } else if phase == Phase::Ready { "Restart" } else { "Install" };
            let apply = Button::new("apply-update").primary().small().label(label).loading(phase == Phase::Downloading).disabled(self.busy || working);
            apply.on_click(cx.listener(|this, _, _, cx| this.act(Request::ApplyUpdate {}, cx)))
        });
        let look = status.supported.then(|| {
            let look = Button::new("look-for-updates").outline().small().label("Check now").loading(phase == Phase::Checking).disabled(self.busy || working);
            look.on_click(cx.listener(|this, _, _, cx| this.look(cx)))
        });
        let says = SharedString::from(format!("{is}. {more}"));
        let version = row(is, more, h_flex().gap_2().children(look).children(apply), cx);
        let trouble = self.trouble.clone().map(|trouble| {
            let text = trouble.to_string();
            let copy = Button::new("copy-trouble").outline().small().label("Copy").on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(text.clone())));
            row("That didn't work", trouble, copy, cx)
        });
        let notes = status.notes.clone().filter(|_| matches!(phase, Phase::Available | Phase::Downloading | Phase::Ready)).map(|notes| {
            v_flex().w_full().py_4().gap_3().child(div().font_medium().child("What's new")).child(div().text_sm().child(parts::written("notes", notes)))
        });
        let rows = rows(std::iter::once(version).chain(trouble).chain(notes), cx);
        div().w_full().child(rows.id("updates").role(Role::Status).aria_label(says).test_support())
    }
}
