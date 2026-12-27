//! A plugin's own settings for an action (its Stream Deck property inspector), drawn here as fields: the engine reads
//! the page (`nervedeck-pi`) and this window speaks for it, as the page's `pi.js` would. A page that isn't made with
//! that script opens in the browser.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::button::Button;
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Sizable as _, WindowExt as _};
use gpui_kit::*;
use nervedeck_api::{Event, PluginForm, Request};
use nervedeck_pi::{Choice as Offer, Field};
use serde_json::{json, Map, Value};

use crate::engine::ask;
use crate::form::{row, Suggest, Choice, Control, Edited, Form, Place, Row};
use crate::tile::lucide;

/// The settings of which action, and of which placed item.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub plugin: String,
    pub action: String,
    pub item: String,
}

/// Moving through the items with the keys doesn't open a page for each of them.
const SETTLING: Duration = Duration::from_millis(300);

/// A form that is open, and what it holds now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Page {
    pub fields: Vec<Field>,
    pub settings: Value,
    pub globals: Value,
    /// What the plugin filled in for a list, by the list's event.
    pub lists: HashMap<String, Vec<Offer>>,
    pub status: String,
    /// What is being typed for a secret, by its name. Each secret that was sent clears the field it was typed in.
    pub secrets: HashMap<String, String>,
    pub sent_secrets: usize,
    /// The groups that are unfolded, by their number in the page. All are folded at first, as in the page.
    pub unfolded: Vec<usize>,
}

enum State {
    Nothing,
    Waiting,
    Open { id: String, page: Page, fills: HashMap<String, String> },
    /// It opens in the browser, for this reason.
    Browser(String),
    Failed(String),
}

pub struct PluginSettings {
    target: Option<Target>,
    state: State,
    form: Entity<Form>,
    /// How often a page was asked for. Only the answer to the last time counts.
    asked: usize,
}

impl PluginSettings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let form = cx.new(|cx| Form::new(window, cx));
        cx.subscribe_in(&form, window, Self::edited).detach();
        Self { target: None, state: State::Nothing, form, asked: 0 }
    }

    /// Show the settings of this action, or none.
    pub fn show(&mut self, target: Option<Target>, window: &mut Window, cx: &mut Context<Self>) {
        if target == self.target {
            return;
        }
        self.close(cx);
        self.target = target;
        self.asked += 1;
        if self.target.is_none() {
            return;
        }
        self.state = State::Waiting;
        let number = self.asked;
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(SETTLING).await;
            let Ok(Some(answer)) = this.update(cx, |this, cx| {
                let target = this.target.clone().filter(|_| number == this.asked)?;
                Some(ask::<PluginForm>(Request::OpenPluginForm { plugin_id: target.plugin, action_id: Some(target.action), instance_id: Some(target.item) }, cx))
            }) else {
                return;
            };
            let answer = answer.await;
            drop(this.update_in(cx, |this, window, cx| {
                if number != this.asked {
                    // Opened for nothing.
                    if let Ok(PluginForm { id, form: Some(_), .. }) = answer {
                        drop(ask::<()>(Request::ClosePluginForm { id }, cx));
                    }
                    return;
                }
                match answer {
                    Ok(PluginForm { id, settings, form: Some(form), .. }) => this.opened(id, form.fields, settings, window, cx),
                    Ok(PluginForm { why, .. }) => this.state = State::Browser(why.unwrap_or_default()),
                    Err(e) => this.state = State::Failed(e),
                }
                cx.notify();
            }));
        })
        .detach();
        cx.notify();
    }

    /// The window closes, or another item is shown.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let State::Open { id, .. } = std::mem::replace(&mut self.state, State::Nothing) {
            drop(ask::<()>(Request::ClosePluginForm { id }, cx));
        }
        self.form.update(cx, Form::rest);
    }

    fn opened(&mut self, id: String, fields: Vec<Field>, settings: Value, window: &mut Window, cx: &mut Context<Self>) {
        let page = Page { fields, settings: object(settings), globals: json!({}), ..Page::default() };
        // What the page asks for when it opens.
        let mut first = Vec::new();
        if named(&page.fields).any(|field| field.global) {
            first.push(json!({ "event": "getGlobalSettings" }));
        }
        first.extend(sources(&page.fields).into_iter().map(|source| to_plugin(json!({ "event": source }))));
        if has_status(&page.fields) {
            first.push(to_plugin(json!({ "event": "status" })));
        }
        self.state = State::Open { id, page, fills: HashMap::new() };
        first.into_iter().for_each(|message| self.send(message, cx));
        self.refresh(window, cx);
    }

    /// What the plugin tells its page.
    pub fn hear(&mut self, event: &Event, window: &mut Window, cx: &mut Context<Self>) {
        let State::Open { id: open, page, fills } = &mut self.state else { return };
        let message = match event {
            Event::PluginForm { id, message } if id == open => message,
            Event::PluginFormClosed { id } if id == open => {
                // Its plugin was started again: so is the page.
                let target = self.target.take();
                self.state = State::Nothing;
                return self.show(target, window, cx);
            }
            _ => return,
        };
        let mut changed = Vec::new();
        match message["event"].as_str() {
            Some("didReceiveSettings") => page.settings = object(message["payload"]["settings"].clone()),
            Some("didReceiveGlobalSettings") => page.globals = object(message["payload"]["settings"].clone()),
            Some("sendToPropertyInspector") => {
                let payload = &message["payload"];
                match (payload["event"].as_str(), payload.get("items")) {
                    (Some("refresh"), _) => changed.extend(sources(&page.fields).into_iter().map(|source| to_plugin(json!({ "event": source })))),
                    (Some("status"), _) => page.status = payload["text"].as_str().unwrap_or_default().to_owned(),
                    (Some(event), Some(items)) => {
                        let items: Vec<Offer> = serde_json::from_value(items.clone()).unwrap_or_default();
                        // A button asked for one value: it goes into its field as if typed.
                        if let Some(into) = fills.remove(event).filter(|_| !items.is_empty()) {
                            changed.extend(page.set(&into, json!(items[0].value)));
                        }
                        page.lists.insert(event.to_owned(), items);
                    }
                    _ => {}
                }
            }
            _ => return,
        }
        changed.into_iter().for_each(|message| self.send(message, cx));
        self.refresh(window, cx);
    }

    fn send(&self, message: Value, cx: &mut Context<Self>) {
        let State::Open { id, .. } = &self.state else { return };
        let done = ask::<()>(Request::PluginFormSend { id: id.clone(), message }, cx);
        cx.spawn(async move |_, _| {
            if let Err(e) = done.await {
                log::warn!("The plugin didn't get what its settings said: {e}");
            }
        })
        .detach();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let State::Open { id, page, .. } = &self.state else { return };
        let rows = rows(page);
        let id = id.clone();
        self.form.update(cx, |form, cx| form.show(&id, rows, window, cx));
        cx.notify();
    }

    fn edited(&mut self, _: &Entity<Form>, edited: &Edited, window: &mut Window, cx: &mut Context<Self>) {
        let State::Open { page, fills, .. } = &mut self.state else { return };
        let mut said = Vec::new();
        match edited {
            Edited::To { key, value, .. } => match key.split_once('.') {
                Some(("s" | "g", name)) => said.extend(page.set(name, value.clone())),
                Some(("send", event)) => said.push(to_plugin(json!({ "event": event }))),
                Some(("group", number)) => {
                    let number: usize = number.parse().unwrap_or_default();
                    match page.unfolded.iter().position(|open| *open == number) {
                        Some(at) => drop(page.unfolded.remove(at)),
                        None => page.unfolded.push(number),
                    }
                }
                Some(("fill", into)) => {
                    if let Some(event) = fill_of(&page.fields, into) {
                        fills.insert(event.clone(), into.to_owned());
                        said.push(to_plugin(json!({ "event": event })));
                    }
                }
                // Kept until typing is over.
                Some(("secret", rest)) => {
                    let name = rest.split_once('.').map_or(rest, |(_, name)| name);
                    page.secrets.insert(name.to_owned(), value.as_str().unwrap_or_default().to_owned());
                }
                _ => log::error!("There is no field {key}"),
            },
            Edited::Left { key } => {
                let Some(("secret", rest)) = key.split_once('.') else { return };
                let name = rest.split_once('.').map_or(rest, |(_, name)| name);
                let Some(typed) = page.secrets.remove(name).filter(|typed| !typed.is_empty()) else { return };
                said.push(to_plugin(json!({ "event": "setSecret", "name": name, "value": typed })));
                page.sent_secrets += 1;
                window.push_notification((NotificationType::Success, "Sent to the plugin, which keeps it in the system's keyring."), cx);
            }
        }
        said.into_iter().for_each(|message| self.send(message, cx));
        self.refresh(window, cx);
    }

    fn open_in_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else { return };
        let url = ask::<String>(Request::PluginSettingsUrl { plugin_id: target.plugin, action_id: Some(target.action), instance_id: Some(target.item) }, cx);
        cx.spawn_in(window, async move |this, cx| {
            let opened = match url.await {
                Ok(url) => match this.update(cx, |_, cx| ask::<()>(Request::OpenExternal { url }, cx)) {
                    Ok(opened) => opened.await,
                    Err(_) => return,
                },
                Err(e) => Err(e),
            };
            if let Err(e) = opened {
                drop(this.update_in(cx, |_, window, cx| window.push_notification((NotificationType::Error, SharedString::from(e)), cx)));
            }
        })
        .detach();
    }
}

impl Page {
    /// Set what is shown for a setting. Some: what tells the plugin, all the settings of that kind as they are now.
    fn set(&mut self, name: &str, value: Value) -> Vec<Value> {
        let Some(field) = named(&self.fields).find(|field| field.name == name) else { return Vec::new() };
        let global = field.global;
        let value = if field.check { json!(value == true) } else { json!(value.as_str().unwrap_or_default()) };
        let all: Vec<(String, Value)> = named(&self.fields).filter(|field| field.global == global).map(|field| (field.name.to_owned(), self.value(&field))).collect();
        let into = if global { &mut self.globals } else { &mut self.settings };
        for (other, now) in all {
            into[&other] = now;
        }
        into[name] = value;
        let event = if global { "setGlobalSettings" } else { "setSettings" };
        let mut said = vec![json!({ "event": event, "payload": into.clone() })];
        // Lists that depend on it are asked for again.
        if !global {
            said.extend(depending(&self.fields, name).into_iter().map(|source| to_plugin(json!({ "event": source }))));
        }
        said
    }

    /// What a field shows: what is saved, or else what the page says first.
    fn value(&self, field: &Named) -> Value {
        let saved = if field.global { &self.globals } else { &self.settings };
        match (saved.get(field.name), field.check) {
            (Some(saved), true) => json!(*saved == true || *saved == "true"),
            (Some(Value::String(text)), false) => json!(text),
            (Some(Value::Number(number)), false) => json!(number.to_string()),
            (Some(Value::Bool(on)), false) => json!(on.to_string()),
            (_, true) => json!(field.default == "true"),
            (_, false) => json!(field.default),
        }
    }

    /// Whether a row is shown, by its "show if".
    fn shows(&self, show_if: &Option<nervedeck_pi::ShowIf>) -> bool {
        let Some(show_if) = show_if else { return true };
        let Some(field) = named(&self.fields).find(|field| field.name == show_if.name) else { return false };
        let value = self.value(&field);
        match &show_if.values {
            None => value == true || value.as_str().is_some_and(|text| !text.is_empty()),
            Some(values) => values.iter().any(|one| value.as_str() == Some(one.as_str())),
        }
    }
}

/// The fields of the form, as they are now.
pub fn rows(page: &Page) -> Vec<Row> {
    let mut rows = Vec::new();
    add_rows(page, &page.fields, &mut rows, &mut 0);
    rows
}

/// `groups`: how many groups came before.
fn add_rows(page: &Page, fields: &[Field], rows: &mut Vec<Row>, groups: &mut usize) {
    for field in fields {
        let named = named_of(field);
        let key = |kind: &str| format!("{kind}.{}", named.as_ref().map_or("", |named| named.name));
        let setting = || if named.as_ref().is_some_and(|named| named.global) { key("g") } else { key("s") };
        let value = || named.as_ref().map_or(Value::Null, |named| page.value(named));
        let new = match field {
            Field::Text { show_if, .. } | Field::Check { show_if, .. } | Field::Choice { show_if, .. } | Field::Lines { show_if, .. } | Field::Secret { show_if, .. } | Field::Button { show_if, .. } | Field::Hint { show_if, .. } | Field::Status { show_if }
                if !page.shows(show_if) =>
            {
                continue
            }
            Field::Text { label, placeholder, source, suggestions, fill, numeric, .. } => {
                let offers = source.as_ref().and_then(|source| page.lists.get(source)).unwrap_or(suggestions);
                let control = Control::Text { placeholder: placeholder.clone().into(), tokens: false, offers: choices(offers), suggest: Suggest::Plugin };
                let control = if *numeric && offers.is_empty() { Control::Number } else { control };
                rows.push(row(setting(), label.clone(), control, value()));
                fill.as_ref().map(|fill| row(key("fill"), fill.label.clone(), Control::Press { icon: "download" }, Value::Null))
            }
            Field::Check { label, .. } => Some(Row { place: Place::Quiet, ..row(setting(), label.clone(), Control::Switch, value()) }),
            Field::Choice { label, options, source, .. } => {
                let mut offers = choices(source.as_ref().and_then(|source| page.lists.get(source)).unwrap_or(options));
                let now = value();
                let now_text = now.as_str().unwrap_or_default();
                // A choice that came before its options, or that the plugin doesn't offer any more, is kept.
                if !now_text.is_empty() && offers.iter().all(|offer| offer.value != now_text) {
                    offers.insert(0, Choice { value: now_text.into(), label: now_text.to_owned().into() });
                }
                Some(row(setting(), label.clone(), Control::Choice { groups: vec![(SharedString::default(), offers)], instead: "Choose…".into() }, now))
            }
            Field::Lines { label, placeholder, .. } => Some(row(setting(), label.clone(), Control::Lines { placeholder: placeholder.clone().into(), tokens: false }, value())),
            Field::Secret { secret, label, placeholder, .. } => {
                Some(row(format!("secret.{}.{secret}", page.sent_secrets), label.clone(), Control::Secret { placeholder: placeholder.clone().into() }, json!(page.secrets.get(secret).cloned().unwrap_or_default())))
            }
            Field::Button { send, label, .. } => Some(row(format!("send.{send}"), label.clone(), Control::Press { icon: "send" }, Value::Null)),
            Field::Hint { text, .. } => Some(Row { place: Place::Quiet, ..row(format!("hint.{}", rows.len()), "", Control::Prose, json!(text)) }),
            Field::Status { .. } if page.status.is_empty() => None,
            Field::Status { .. } => Some(Row { place: Place::Quiet, ..row("status", "", Control::Prose, json!(page.status)) }),
            Field::Group { title, fields } => {
                let number = *groups;
                *groups += 1;
                let open = page.unfolded.contains(&number);
                rows.push(Row { place: Place::Quiet, ..row(format!("group.{number}"), title.clone(), Control::Press { icon: if open { "chevron-down" } else { "chevron-right" } }, Value::Null) });
                if open {
                    add_rows(page, fields, rows, groups);
                }
                None
            }
        };
        rows.extend(new);
    }
}

/// A field that is a setting.
struct Named<'a> {
    name: &'a str,
    global: bool,
    check: bool,
    /// What it shows while nothing is saved.
    default: String,
}

fn named_of(field: &Field) -> Option<Named<'_>> {
    let (name, global, check, default) = match field {
        Field::Text { name, global, value, .. } | Field::Lines { name, global, value, .. } => (name, *global, false, value.clone()),
        Field::Choice { name, global, value, .. } => (name, *global, false, value.clone()),
        Field::Check { name, global, checked, .. } => (name, *global, true, checked.to_string()),
        _ => return None,
    };
    Some(Named { name, global, check, default })
}

/// Every setting of the form, in groups too.
fn named(fields: &[Field]) -> impl Iterator<Item = Named<'_>> {
    fields.iter().flat_map(|field| match field {
        Field::Group { fields, .. } => named(fields).collect::<Vec<_>>(),
        field => named_of(field).into_iter().collect(),
    })
}

/// The events of the lists the plugin fills.
fn sources(fields: &[Field]) -> Vec<String> {
    let mut all = Vec::new();
    for field in fields {
        match field {
            Field::Text { source: Some(source), .. } | Field::Choice { source: Some(source), .. } => all.push(source.clone()),
            Field::Group { fields, .. } => all.extend(sources(fields)),
            _ => {}
        }
    }
    all
}

/// Those that are asked for again when `name` changes.
fn depending(fields: &[Field], name: &str) -> Vec<String> {
    let mut all = Vec::new();
    for field in fields {
        match field {
            Field::Choice { source: Some(source), depends, .. } if depends.iter().any(|depends| depends == name) => all.push(source.clone()),
            Field::Group { fields, .. } => all.extend(depending(fields, name)),
            _ => {}
        }
    }
    all
}

fn has_status(fields: &[Field]) -> bool {
    fields.iter().any(|field| match field {
        Field::Status { .. } => true,
        Field::Group { fields, .. } => has_status(fields),
        _ => false,
    })
}

/// What the button beside `into` asks the plugin for.
fn fill_of(fields: &[Field], into: &str) -> Option<String> {
    fields.iter().find_map(|field| match field {
        Field::Text { name, fill: Some(fill), .. } if name == into => Some(fill.event.clone()),
        Field::Group { fields, .. } => fill_of(fields, into),
        _ => None,
    })
}

fn choices(offers: &[Offer]) -> Vec<Choice> {
    offers.iter().map(|offer| Choice { value: offer.value.clone(), label: offer.label.clone().into() }).collect()
}

fn to_plugin(payload: Value) -> Value {
    json!({ "event": "sendToPlugin", "payload": payload })
}

fn object(value: Value) -> Value {
    if value.is_object() { value } else { Value::Object(Map::new()) }
}

impl Render for PluginSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let note = |text: String| div().text_sm().text_color(muted).child(text);
        let body = match &self.state {
            State::Nothing => return div().into_any_element(),
            State::Waiting => h_flex().gap_2().child(Spinner::new().small()).child(note("The plugin's settings are loading…".into())).into_any_element(),
            State::Open { .. } => self.form.clone().into_any_element(),
            State::Browser(why) => {
                log::debug!("The settings page opens in the browser: {why}");
                let open = Button::new("open-plugin-settings").outline().small().icon(lucide("external-link")).label("Open settings");
                let open = open.on_click(cx.listener(|this, _, window, cx| this.open_in_browser(window, cx)));
                v_flex().gap_2().child(note("This plugin's settings open in your browser.".into())).child(h_flex().child(open)).into_any_element()
            }
            State::Failed(why) => note(format!("The plugin's settings can't be shown: {why}")).into_any_element(),
        };
        let panel = v_flex().id("plugin-settings").role(Role::Group).aria_label("The plugin's settings").w_full().gap_4().pt_4().border_t_1().border_color(cx.theme().border);
        panel.child(body).test_support().into_any_element()
    }
}
