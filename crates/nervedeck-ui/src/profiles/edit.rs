//! What can be done with the profiles in the list. The engine does it and says that the profiles changed; the list
//! is read again then.

use std::future::Future;

use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use nervedeck_api::Request;
use nervedeck_core::profile_io::ImportReport;
use nervedeck_core::profile_types;
use serde_json::json;

use super::{name_of, Line, Profiles};
use crate::canvas::edit::shortcut;
use crate::engine::ask;
use crate::{files, tile};
use crate::notices;

actions!(profiles, [NewProfile, Rename, Copy, MoveUp, MoveDown, Settings, Share, Delete]);

/// The list's keys are its own while it has the keyboard, and not a text field in it.
pub const KEYS: &str = "Profiles";

pub fn init(cx: &mut App) {
    let in_list = Some("Profiles && !Input");
    cx.bind_keys([
        shortcut("cmd-n", "ctrl-n", NewProfile, None),
        KeyBinding::new("f2", Rename, in_list),
        shortcut("cmd-d", "ctrl-d", Copy, in_list),
        shortcut("cmd-up", "ctrl-up", MoveUp, in_list),
        shortcut("cmd-down", "ctrl-down", MoveDown, in_list),
        KeyBinding::new("backspace", Delete, in_list),
        KeyBinding::new("delete", Delete, in_list),
    ]);
}

/// A profile that was added, until it is in the list.
pub(super) struct Added {
    pub id: String,
    pub rename: bool,
}

/// The name that is being typed.
pub(super) struct Renaming {
    pub id: String,
    pub input: Entity<InputState>,
    _heard: Subscription,
}

impl Profiles {
    fn failed(e: String, window: &mut Window, cx: &mut Context<Self>) {
        notices::tell(NotificationType::Error, SharedString::from(e), window, cx);
    }

    /// Add an empty profile, with the open one's layout unless another is asked for.
    pub fn new_profile(&mut self, layout: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let same = || self.entry(cx).map(|open| open.layout).filter(|layout| self.types.iter().any(|t| t.id == *layout));
        let layout = layout.or_else(same).unwrap_or_else(|| profile_types::GRID_TYPE.to_owned());
        let added = ask::<String>(Request::NewDeckProfile { layout }, cx);
        Self::add(async move { Ok(Some(Added { id: added.await?, rename: true })) }, window, cx);
    }

    pub(super) fn copy(&mut self, _: &Copy, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.clone() else { return };
        let added = ask::<String>(Request::CopyDeckProfile { id }, cx);
        Self::add(async move { Ok(Some(Added { id: added.await?, rename: true })) }, window, cx);
    }

    pub fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let answer = async {
                let Some(path) = files::open(cx).await? else { return Ok(None) };
                let report = this.update(cx, |_, cx| ask::<ImportReport>(Request::ImportProfiles { path }, cx)).map_err(|e| e.to_string())?;
                report.await.map(Some)
            };
            let answer: Result<Option<ImportReport>, String> = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(Some(report)) => {
                    let (title, more) = said_of(&report);
                    let kind = if more.is_empty() { NotificationType::Success } else { NotificationType::Warning };
                    let kept = [title].into_iter().chain(more).collect::<Vec<_>>().join(" ");
                    notices::tell_as(imported(&report), kind, &kept, window, cx);
                    this.added = report.ids.into_iter().next().map(|id| Added { id, rename: false });
                    this.load(false, window, cx);
                }
                Ok(None) => {}
                Err(e) => Self::failed(e, window, cx),
            })
        })
        .detach();
    }

    /// Open what the engine has added, once it is in the list.
    fn add(added: impl Future<Output = Result<Option<Added>, String>> + 'static, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let added = added.await;
            this.update_in(cx, |this, window, cx| match added {
                Ok(added) => {
                    this.added = added;
                    this.load(false, window, cx);
                }
                Err(e) => Self::failed(e, window, cx),
            })
        })
        .detach();
    }

    /// Save one profile to a file, or all of them.
    pub fn export(&mut self, profile_id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let all = profile_id.is_none();
        let name = ask::<String>(Request::ExportFileName { profile_id: profile_id.clone() }, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = async {
                let Some(path) = files::save(&name.await?, cx).await? else { return Ok(None) };
                let saved = this.update(cx, |_, cx| ask::<String>(Request::ExportProfiles { profile_id, path }, cx)).map_err(|e| e.to_string())?;
                saved.await.map(Some)
            };
            let answer: Result<Option<String>, String> = answer.await;
            this.update_in(cx, |_, window, cx| match answer {
                Ok(Some(path)) => {
                    let what = if all { "All profiles are" } else { "The profile is" };
                    notices::tell(NotificationType::Success, format!("{what} saved to {path}"), window, cx);
                }
                Ok(None) => {}
                Err(e) => Self::failed(e, window, cx),
            })
        })
        .detach();
    }

    pub(super) fn share(&mut self, _: &Share, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.open.clone() {
            self.export(Some(id), window, cx);
        }
    }

    /// Show the open profile's own settings.
    pub(super) fn settings(&mut self, _: &Settings, window: &mut Window, cx: &mut Context<Self>) {
        self.canvas.update(cx, |canvas, cx| canvas.set_about(true, window, cx));
    }

    /// Have the open profile's name typed.
    pub(super) fn rename(&mut self, _: &Rename, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, name)) = self.live(cx).into_iter().find(|p| Some(&p.id) == self.open.as_ref()).map(|p| (p.id, p.name)) else { return };
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.unwrap_or_default()));
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let heard = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                this.named(true, window, cx);
                this.keys.focus(window, cx);
            }
            // Another window in front is no reason to stop: the field still has the keyboard then.
            InputEvent::Blur if !input.focus_handle(cx).is_focused(window) => this.named(true, window, cx),
            _ => {}
        });
        self.renaming = Some(Renaming { id, input, _heard: heard });
        cx.notify();
    }

    /// The name is typed, or it stays what it was.
    pub(super) fn named(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Renaming { id, input, .. }) = self.renaming.take() else { return };
        let name = input.read(cx).value().trim().to_owned();
        let was = self.live(cx).into_iter().find(|p| p.id == id).and_then(|p| p.name).unwrap_or_default();
        if keep && !name.is_empty() && name != was {
            self.canvas.update(cx, |canvas, cx| canvas.rename(&id, &name, window, cx));
        }
        cx.notify();
    }

    /// The profile above or below the open one, if it has the same layout.
    fn neighbour(&self, by: isize, cx: &App) -> Option<String> {
        let live = self.live(cx);
        let lines = self.lines(&live, cx);
        let at = lines.iter().position(|line| matches!(line, Line::Profile(p) if Some(&p.id) == self.open.as_ref()))?;
        match lines.get(at.checked_add_signed(by)?)? {
            Line::Profile(profile) => Some(profile.id.clone()),
            Line::Layout(_) => None,
        }
    }

    /// Change places with a neighbour. The order is also that in which profiles that open by themselves are tried.
    pub(super) fn move_by(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let at = |id: Option<&String>| self.list.iter().position(|p| Some(&p.id) == id);
        let (Some(from), Some(to)) = (at(self.open.as_ref()), at(self.neighbour(by, cx).as_ref())) else { return };
        let moved = self.list.remove(from);
        self.list.insert(to, moved);
        // A list that was asked for before this would put it back.
        self.asked += 1;
        let ids: Vec<_> = self.list.iter().map(|p| json!({ "id": p.id })).collect();
        let answer = ask::<()>(Request::SaveDeckIndex { index: json!({ "profiles": ids }) }, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = answer.await {
                this.update_in(cx, |this, window, cx| {
                    Self::failed(e, window, cx);
                    this.load(false, window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach();
        cx.notify();
    }

    pub(super) fn ask_to_delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.entry(cx).filter(|_| self.list.len() > 1) else { return };
        let (this, name, id) = (cx.weak_entity(), name_of(&profile), profile.id);
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id) = (this.clone(), id.clone());
            alert
                .title(format!("Delete “{name}”?"))
                .description("The profile and everything in it are removed. This can't be undone.")
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| this.delete(id.clone(), window, cx));
                    true
                })
        });
    }

    fn delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        // The dialog gives it back only when it has faded out.
        self.keys.focus(window, cx);
        if self.open.as_ref() == Some(&id) {
            let other = |id_of: &String| *id_of != id;
            let listed = || self.listed(cx).into_iter().map(|(_, id)| id).find(other);
            let any = || self.list.iter().map(|p| p.id.clone()).find(other);
            self.open = self.neighbour(1, cx).or_else(|| self.neighbour(-1, cx)).or_else(listed).or_else(any);
            self.show(window, cx);
        }
        let document = self.canvas.update(cx, |canvas, _| canvas.take_away(&id));
        let answer = ask::<()>(Request::DeleteDeckProfile { id: id.clone() }, cx);
        cx.spawn_in(window, async move |this, cx| {
            if let Err(e) = answer.await {
                this.update_in(cx, |this, window, cx| {
                    if let Some(document) = document {
                        this.canvas.update(cx, |canvas, _| canvas.give_back(id, document));
                    }
                    Self::failed(e, window, cx);
                })?;
            }
            anyhow::Ok(())
        })
        .detach();
        cx.notify();
    }

    /// What can be done with the open profile.
    pub(super) fn menu(&self, menu: PopupMenu, cx: &App) -> PopupMenu {
        let entry = |name: &'static str, icon, action: Box<dyn Action>| PopupMenuItem::new(name).icon(tile::lucide(icon)).action(action);
        menu.action_context(self.keys.clone())
            .item(entry("Settings", "sliders-horizontal", Box::new(Settings)))
            .item(entry("Rename", "pencil", Box::new(Rename)))
            .item(entry("Duplicate", "copy-plus", Box::new(Copy)))
            .separator()
            .item(entry("Move up", "arrow-up", Box::new(MoveUp)).disabled(self.neighbour(-1, cx).is_none()))
            .item(entry("Move down", "arrow-down", Box::new(MoveDown)).disabled(self.neighbour(1, cx).is_none()))
            .separator()
            .item(entry("Share…", "share", Box::new(Share)))
            .separator()
            .item(entry("Delete…", "trash-2", Box::new(Delete)).disabled(self.list.len() < 2).danger())
    }

    /// The ways to add a profile, and to keep a copy of all of them.
    pub(super) fn ways_to_add(this: &Entity<Self>, menu: PopupMenu, cx: &App) -> PopupMenu {
        let entry = |name: SharedString, does: fn(&mut Self, Option<String>, &mut Window, &mut Context<Self>), layout: Option<String>| {
            let this = this.downgrade();
            PopupMenuItem::new(name).on_click(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| does(this, layout.clone(), window, cx));
            })
        };
        let layouts = this.read(cx).types.iter().map(|t| entry(t.label.clone().into(), Self::new_profile, Some(t.id.clone())));
        let menu = layouts.fold(menu.label("New profile"), PopupMenu::item);
        menu.separator()
            .item(entry("Import…".into(), |this, _, window, cx| this.import(window, cx), None))
            .item(entry("Back up all…".into(), Self::export, None))
    }
}

/// What came of an import. It stays on the screen when there is something to do about it.
fn imported(report: &ImportReport) -> Notification {
    let (title, more) = said_of(report);
    if more.is_empty() {
        return Notification::success(title);
    }
    Notification::warning(more.join(" ")).title(title).autohide(false)
}

fn said_of(report: &ImportReport) -> (String, Vec<String>) {
    let title = match &report.imported[..] {
        [one] => format!("Imported “{one}”"),
        many => format!("Imported {} profiles", many.len()),
    };
    let mut more = Vec::new();
    if !report.plugins.is_empty() {
        let names: Vec<_> = report.plugins.iter().map(|p| if p.name.is_empty() { &*p.id } else { &*p.name }).collect();
        more.push(format!("For everything in it to work, install {} from Plugins.", names.join(", ")));
    }
    if !report.keybinds_dropped.is_empty() {
        more.push(format!("Without a shortcut now, because it is in use already: {}.", report.keybinds_dropped.join(", ")));
    }
    match report.links_cleared {
        0 => {}
        1 => more.push("One link led to a profile that isn't here. It is empty now.".into()),
        n => more.push(format!("{n} links led to profiles that aren't here. They are empty now.")),
    }
    (title, more)
}

#[cfg(test)]
mod tests {
    use nervedeck_core::profile_io::{ImportReport, PluginRef};

    use super::said_of;

    #[test]
    fn an_import_says_what_there_is_to_do() {
        let mut report = ImportReport { imported: vec!["Main".into()], ..Default::default() };
        assert_eq!(said_of(&report), ("Imported “Main”".into(), vec![]));
        report.imported.push("Code".into());
        report.plugins = vec![PluginRef { id: "obs".into(), name: "OBS".into() }, PluginRef { id: "x".into(), name: String::new() }];
        report.links_cleared = 2;
        let (title, more) = said_of(&report);
        assert_eq!((title.as_str(), more.len()), ("Imported 2 profiles", 2));
        assert!(more[0].contains("OBS, x"), "{more:?}");
    }
}
