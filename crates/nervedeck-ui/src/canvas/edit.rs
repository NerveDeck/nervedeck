//! Editing on the canvas. The document says what is on a cell and what may be done with it; what is drawn follows
//! when the engine has the edit.

use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{h_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::Request;
use serde_json::Value;

use super::Canvas;
use crate::add::New;
use crate::arrange::Dir;
use crate::cells::{self, Change, Inside, Place, Refused};
use crate::document::Document;
use crate::engine::ask;
use crate::tile;
use crate::notices;

actions!(canvas, [Enter, Cut, Copy, Paste, Duplicate, Remove, Undo, Redo]);

/// The canvas's keys are its own only while it has the keyboard, so a text field keeps its Copy and Delete.
pub const KEYS: &str = "Canvas";

pub fn init(cx: &mut App) {
    let on_canvas = Some(KEYS);
    // A text field has its own Undo. Without a context these would come before it.
    let elsewhere = Some("!Input");
    cx.bind_keys([
        KeyBinding::new("enter", Enter, on_canvas),
        shortcut("cmd-x", "ctrl-x", Cut, on_canvas),
        shortcut("cmd-c", "ctrl-c", Copy, on_canvas),
        shortcut("cmd-v", "ctrl-v", Paste, on_canvas),
        shortcut("cmd-d", "ctrl-d", Duplicate, on_canvas),
        KeyBinding::new("backspace", Remove, on_canvas),
        KeyBinding::new("delete", Remove, on_canvas),
        shortcut("cmd-z", "ctrl-z", Undo, elsewhere),
        shortcut("cmd-shift-z", "ctrl-y", Redo, elsewhere),
        shortcut("cmd-shift-z", "ctrl-shift-z", Redo, elsewhere),
    ]);
}

pub fn shortcut(mac: &'static str, others: &'static str, action: impl Action, context: Option<&str>) -> KeyBinding {
    KeyBinding::new(if cfg!(target_os = "macos") { mac } else { others }, action, context)
}

/// How long typing has to pause before what was typed is sent.
const PAUSE: Duration = Duration::from_millis(300);
/// How long "Saved" shows after a save.
const SAVED_SHOWS: Duration = Duration::from_millis(1400);

/// An item, to find it again after it was moved.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub profile: String,
    path: Vec<Inside>,
    pub id: String,
}

/// What is being dragged, to know it again where it is dropped.
#[derive(Clone, PartialEq)]
pub(super) struct Dragged {
    profile: String,
    container: Option<String>,
    cell: usize,
    id: String,
}

impl Canvas {
    fn document(&self) -> Option<&Document> {
        self.documents.get(&self.open.as_ref()?.id)
    }

    /// The cells that are open, to edit.
    pub(super) fn place(&self) -> Option<Place<'_>> {
        Place::at(self.document()?.profile(), &self.path, &self.open.as_ref()?.layout)
    }

    fn item(&self) -> Option<&Value> {
        self.place()?.item(self.on()?)
    }

    /// Read the open profile, or save it when that has failed before.
    pub(super) fn read_or_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.open.as_ref().map(|open| open.id.clone()) {
            Some(id) if self.document().is_some_and(|document| document.problem().is_some()) => self.save(&id, window, cx),
            _ => self.read(window, cx),
        }
    }

    /// Read the open profile. It never saves: this is what follows on every save.
    pub(super) fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else { return };
        let sent = self.documents.get(&id).map(Document::sent);
        let answer = ask::<Value>(Request::GetDeckProfile { id: id.clone() }, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Ok(profile) => {
                    match (this.documents.get_mut(&id), sent) {
                        (Some(document), Some(sent)) => document.refresh(profile, sent),
                        (Some(_), None) => return,
                        (None, _) => drop(this.documents.insert(id, Document::new(profile))),
                    }
                    this.settle(window, cx);
                }
                Err(e) => notices::tell(NotificationType::Error, SharedString::from(e), window, cx),
            })
        })
        .detach();
    }

    /// Out of what isn't there any more, and on to a cell to start at.
    pub(super) fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.document() else { return };
        let there = (0..=self.path.len()).rev().find(|depth| cells::along(document.profile(), &self.path[..*depth]).is_some());
        if there.is_some_and(|depth| depth < self.path.len()) {
            self.path.truncate(there.unwrap_or_default());
            self.at = None;
            self.point(window, cx);
        }
        if self.at.is_none() {
            self.at = self.place().and_then(|place| place.first());
        }
        cx.notify();
    }

    /// Send what was typed now.
    pub fn flush(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.soon.take() {
            self.save(&id, window, cx);
        }
    }

    fn save_soon(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.soon.as_ref().is_some_and(|(other, _)| other != id) {
            self.flush(window, cx);
        }
        let pause = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            drop(this.update_in(cx, |this, window, cx| this.flush(window, cx)));
        });
        self.soon = Some((id.to_owned(), pause));
    }

    fn save(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.soon.take_if(|(soon, _)| soon == id);
        self.saved = None;
        let Some(document) = self.documents.get_mut(id) else { return };
        let (number, profile) = document.send();
        let answer = ask::<()>(Request::SaveDeckProfile { profile }, cx);
        let id = id.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                let saved = answer.is_ok();
                let failed = this.documents.get_mut(&id).is_some_and(|document| document.answer(number, answer));
                if failed {
                    notices::tell(NotificationType::Error, "The last change isn't saved.", window, cx);
                }
                let is_open = this.open.as_ref().is_some_and(|open| open.id == id);
                if saved && is_open && this.documents.get(&id).is_some_and(Document::is_saved) {
                    let shown = cx.spawn(async move |this, cx| {
                        cx.background_executor().timer(SAVED_SHOWS).await;
                        drop(this.update(cx, |this, cx| {
                            this.saved = None;
                            cx.notify();
                        }));
                    });
                    this.saved = Some(shown);
                }
                if saved {
                    // Whatever kept another one from being saved may be over.
                    let others: Vec<_> = this.documents.iter().filter(|(_, document)| document.problem().is_some()).map(|(id, _)| id.clone()).collect();
                    others.iter().for_each(|id| this.save(id, window, cx));
                    if this.view().is_none() {
                        // The engine was asked for a folder it hadn't got.
                        this.asked = None;
                        this.point(window, cx);
                    }
                }
                cx.notify();
            })
        })
        .detach();
    }

    /// Do the edit, and select `to`.
    fn change(&mut self, to: usize, change: Result<Change, Refused>, window: &mut Window, cx: &mut Context<Self>) {
        let change = match change {
            Ok(change) => change,
            // One at a time.
            Err(why) => return window.push_notification(Notification::info(why).id::<Refused>(), cx),
        };
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else { return };
        let Some(document) = self.documents.get_mut(&id) else { return };
        document.edit(&self.path, change, self.at.unwrap_or(to), to, None);
        self.save(&id, window, cx);
        self.select(to, cx);
    }

    /// The open profile as it is now.
    pub fn profile(&self) -> Option<&Value> {
        Some(self.document()?.profile())
    }

    /// What is selected, and how to find it again. None for an empty cell and for Back.
    pub fn selected(&self) -> Option<(Item, &Value)> {
        let item = self.item()?;
        Some((Item { profile: self.open.as_ref()?.id.clone(), path: self.path.clone(), id: item["id"].as_str()?.to_owned() }, item))
    }

    pub fn is_back_selected(&self) -> bool {
        self.on().zip(self.place()).is_some_and(|(at, place)| place.is_back(at))
    }

    /// The item as it is now, wherever in its place that is.
    pub fn find(&self, item: &Item) -> Option<&Value> {
        Some(cell_of(self.documents.get(&item.profile)?, item)?.1)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.focus(window, cx);
    }

    /// Change an item, wherever in its place it is now. Nothing happens when it's gone or stays as it is. Edits that
    /// follow each other in one `turn` are undone together; while `typing` they are sent together too.
    pub fn edit_item(&mut self, item: &Item, turn: usize, typing: bool, change: impl FnOnce(&mut Value), window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(&item.profile) else { return };
        let Some((cell, was)) = cell_of(document, item) else { return };
        let mut is = was.clone();
        change(&mut is);
        if is == *was {
            return;
        }
        document.edit(&item.path, vec![(cell, is)], cell, cell, Some(turn));
        if typing { self.save_soon(&item.profile, window, cx) } else { self.save(&item.profile, window, cx) }
        cx.notify();
    }

    pub(super) fn move_to(&mut self, dir: Dir, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(place)) = (self.on(), self.place()) else { return };
        if place.item(at).is_none() && !place.is_back(at) {
            return;
        }
        let Some(to) = self.arrangement().next(at, dir).filter(|_| self.view().is_some()) else { return };
        let swapped = place.swap(at, to);
        self.change(to, swapped, window, cx);
    }

    pub(super) fn copy(&mut self, _: &Copy, _: &mut Window, _: &mut Context<Self>) {
        if let Some(item) = self.item().cloned() {
            self.clipboard = Some(item);
        }
    }

    pub(super) fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        self.remove(&Remove, window, cx);
    }

    pub fn remove(&mut self, _: &Remove, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.on().filter(|_| self.item().is_some()) else { return };
        self.change(at, Ok(vec![(at, cells::empty())]), window, cx);
    }

    pub(super) fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.clipboard.clone() {
            self.put(&item, window, cx);
        }
    }

    pub(super) fn duplicate(&mut self, _: &Duplicate, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = self.item().cloned() {
            self.put(&item, window, cx);
        }
    }

    fn put(&mut self, item: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(at), Some(place)) = (self.on(), self.place()) else { return };
        match place.put(at, item) {
            Ok((to, change)) => {
                let copies = change.iter().flat_map(|(_, copy)| cells::copied(item, copy)).collect::<Vec<_>>();
                if !copies.is_empty() {
                    // Asked now, answered whenever: the save comes after it.
                    drop(ask::<()>(Request::CopyTileSettings { copies }, cx));
                }
                self.change(to, Ok(change), window, cx);
            }
            Err(why) => self.change(at, Err(why), window, cx),
        }
    }

    /// The kinds of tile that can go in the selected cell. None when something is there.
    pub fn offers(&self) -> Option<Vec<&'static str>> {
        self.place()?.offers(self.on()?)
    }

    pub(super) fn can_add(&self, new: &New, cell: usize) -> bool {
        self.view().is_some() && self.place().is_some_and(|place| place.can_set(cell, &new.item).is_ok())
    }

    /// Put a new tile in the cell it was let go over, or in the selected one, and go on there.
    pub fn add(&mut self, new: &New, cell: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.keys.focus(window, cx);
        match cell {
            None => self.put(&new.item, window, cx),
            // What is drawn may still be what was open before.
            Some(cell) if self.view().is_some() => {
                let Some(change) = self.place().map(|place| place.set(cell, &new.item)) else { return };
                self.change(cell, change, window, cx);
            }
            Some(_) => {}
        }
    }

    /// Something else is dragged now.
    pub fn forget_drag(&mut self) {
        self.dragging = None;
    }

    /// Undo the last edit or do it again, and go where it was.
    pub fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.open.as_ref().map(|open| open.id.clone()) else { return };
        let Some(led) = self.documents.get_mut(&id).and_then(|document| if back { document.undo() } else { document.redo() }) else { return };
        // Before the engine is asked to show a folder that is only there again now.
        self.save(&id, window, cx);
        if let Some((path, at)) = led {
            (self.path, self.at, self.about) = (path, Some(at), false);
            self.point(window, cx);
        }
        cx.notify();
    }

    pub fn rename(&mut self, id: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(id) else {
            return notices::tell(NotificationType::Error, "The profile couldn't be read, so its name can't be changed.", window, cx);
        };
        if document.set(|profile| profile["name"] = name.into(), None) {
            self.save(id, window, cx);
            cx.notify();
        }
    }

    /// Change something of a profile itself. `turn` and `typing` are those of [`Self::edit_item`].
    pub fn edit_profile(&mut self, id: &str, turn: usize, typing: bool, change: impl FnOnce(&mut Value), window: &mut Window, cx: &mut Context<Self>) {
        if self.documents.get_mut(id).is_some_and(|document| document.set(change, Some(turn))) {
            if typing { self.save_soon(id, window, cx) } else { self.save(id, window, cx) }
            cx.notify();
        }
    }

    /// A profile as it is here, when that may be ahead of the engine's.
    pub fn ahead(&self, id: &str) -> Option<&Value> {
        let document = self.documents.get(id)?;
        let is_open = self.open.as_ref().is_some_and(|open| open.id == id);
        (is_open || !document.is_saved()).then(|| document.profile())
    }

    pub fn name(&self, id: &str) -> Option<&str> {
        Some(self.ahead(id)?["name"].as_str().unwrap_or_default())
    }

    /// Forget the profiles that aren't there any more.
    pub fn keep(&mut self, is_there: impl Fn(&str) -> bool) {
        self.documents.retain(|id, _| is_there(id));
    }

    /// Take a profile that is going to be deleted away from here: saving it once more would bring it back.
    pub fn take_away(&mut self, id: &str) -> Option<Document> {
        self.soon.take_if(|(soon, _)| soon == id);
        self.documents.remove(id)
    }

    /// It wasn't deleted.
    pub fn give_back(&mut self, id: String, document: Document) {
        self.documents.insert(id, document);
    }

    pub(super) fn dragged(&self, cell: usize) -> Option<Dragged> {
        let place = self.place()?;
        let id = place.item(cell).or_else(|| place.back(cell))?["id"].as_str()?.to_owned();
        Some(Dragged { profile: self.open.as_ref()?.id.clone(), container: self.path.last().map(|inside| inside.id.clone()), cell, id })
    }

    /// Whether it can be let go over `cell`.
    pub(super) fn takes(&self, dragged: &Dragged, cell: usize) -> bool {
        dragged.cell != cell && self.place().is_some_and(|place| place.fits(dragged.cell, cell).is_ok())
    }

    pub(super) fn drop_on(&mut self, dragged: &Dragged, cell: usize, window: &mut Window, cx: &mut Context<Self>) {
        // Something else may be open by now, or in its place.
        if dragged.cell == cell || self.dragged(dragged.cell).as_ref() != Some(dragged) {
            return;
        }
        let Some(swapped) = self.place().map(|place| place.swap(dragged.cell, cell)) else { return };
        self.change(cell, swapped, window, cx);
    }

    pub(super) fn menu(&self, menu: PopupMenu) -> PopupMenu {
        let (item, place) = (self.item(), self.place());
        let back = self.at.zip(place).is_some_and(|(at, place)| place.is_back(at));
        let nothing = item.is_none();
        let entry = |name: &'static str, icon, action: Box<dyn Action>| PopupMenuItem::new(name).icon(tile::lucide(icon)).action(action);
        menu.action_context(self.keys.clone())
            .when(back, |menu| menu.item(entry("Go back", "arrow-left", Box::new(Enter))).separator())
            .when(item.is_some_and(cells::opens), |menu| menu.item(entry("Open", "folder-open", Box::new(Enter))).separator())
            .item(entry("Cut", "scissors", Box::new(Cut)).disabled(nothing))
            .item(entry("Copy", "copy", Box::new(Copy)).disabled(nothing))
            .item(entry("Paste", "clipboard-paste", Box::new(Paste)).disabled(self.clipboard.is_none()))
            .item(entry("Duplicate", "copy-plus", Box::new(Duplicate)).disabled(nothing))
            .separator()
            .item(entry("Delete", "trash-2", Box::new(Remove)).disabled(nothing).danger())
    }

    /// At the end of the header: whether everything is saved, and the way back.
    pub(super) fn tools(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.document();
        let step = |id: &'static str, name: &'static str, icon, action: &dyn Action, can: bool, back: bool, cx: &mut Context<Self>| {
            let click = cx.listener(move |this, _: &ClickEvent, window: &mut Window, cx| {
                this.keys.focus(window, cx);
                this.step(back, window, cx);
            });
            Button::new(id).ghost().small().icon(tile::lucide(icon)).accessibility_label(name).tooltip_with_action(name, action, None).disabled(!can).on_click(click)
        };
        let problem = document.and_then(Document::problem).map(|why| {
            let again = cx.listener(|this, _: &ClickEvent, window: &mut Window, cx| {
                this.keys.focus(window, cx);
                if let Some(id) = this.open.as_ref().map(|open| open.id.clone()) {
                    this.save(&id, window, cx);
                }
            });
            h_flex()
                .min_w_0()
                .gap_2()
                .text_sm()
                .child(div().min_w_0().truncate().text_color(cx.theme().danger).child(format!("Not saved: {why}")))
                .child(Button::new("save").outline().small().label("Try again").on_click(again))
        });
        let muted = cx.theme().muted_foreground;
        let saving = document.filter(|document| document.problem().is_none() && !document.is_saved()).map(|_| {
            div().id("save-state").role(Role::Status).aria_label("Saving…").mr_1().text_xs().text_color(muted).child("Saving…").test_support()
        });
        let saved = (saving.is_none() && problem.is_none() && self.saved.is_some()).then(|| {
            let says = h_flex().gap_1().text_xs().font_medium().text_color(cx.theme().success).child(tile::lucide("check").size(px(14.))).child("Saved");
            says.id("save-state").role(Role::Status).aria_label("Saved").mr_1().test_support()
        });
        h_flex()
            .ml_auto()
            .min_w_0()
            .gap_1()
            .children(problem)
            .children(saving)
            .children(saved)
            .child(step("undo", "Undo", "undo-2", &Undo, document.is_some_and(Document::can_undo), true, cx))
            .child(step("redo", "Redo", "redo-2", &Redo, document.is_some_and(Document::can_redo), false, cx))
            .child(
                Button::new("about")
                    .ghost()
                    .small()
                    .icon(tile::lucide("sliders-horizontal"))
                    .accessibility_label("Profile settings")
                    .tooltip("Profile settings")
                    .selected(self.about)
                    .on_click(cx.listener(|this, _, window, cx| this.set_about(!this.about, window, cx))),
            )
    }

    /// What hangs on the mouse while a tile is dragged.
    pub(super) fn ghost(&mut self, cell: usize, side: f32, round: bool, window: &mut Window, cx: &mut Context<Self>) -> Div {
        self.dragging = Some(cell);
        let content = self.tile_of(cell).map(|tile| tile::key(tile, side, round, &self.pictures, window, cx));
        let theme = cx.theme();
        div()
            .size(px(side))
            .map(|key| if round { key.rounded_full() } else { key.rounded(tile::corners(side)) })
            .bg(theme.secondary)
            .border_1()
            .border_color(theme.primary)
            .shadow_lg()
            // It is drawn outside of everything that says these.
            .text_color(theme.foreground)
            .font_family(theme.font_family.clone())
            .children(content)
    }
}

fn cell_of<'a>(document: &'a Document, item: &Item) -> Option<(usize, &'a Value)> {
    let open = cells::along(document.profile(), &item.path)?;
    let holder = open.last().map_or(document.profile(), |cell| &cell["kind"]);
    holder["slices"].as_array()?.iter().enumerate().find(|(_, cell)| cell["id"] == *item.id)
}

/// See [`Canvas::ghost`].
pub(super) struct Ghost {
    pub canvas: Entity<Canvas>,
    pub cell: usize,
    pub side: f32,
    pub round: bool,
}

impl Render for Ghost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.canvas.clone().update(cx, |canvas, cx| canvas.ghost(self.cell, self.side, self.round, window, cx))
    }
}
