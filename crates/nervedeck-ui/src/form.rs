//! Fields for settings that are kept elsewhere: whoever shows them says what each one's value is, and hears what
//! the user makes of it. Only what is being typed is kept here.

mod names;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::combobox::{Combobox, ComboboxEvent, ComboboxState};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::{ListEvent, ListState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::searchable_list::{SearchableGroup, SearchableListDelegate, SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, IndexPath, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::Request;
use nervedeck_core::deck;
use serde_json::{json, Value};

pub use self::names::{installed, name_of};
use self::names::Names;
use crate::combo::{caps, combo};
use crate::engine::ask;
use crate::icons::icon;
use crate::picker;
use crate::shortcut;
use crate::tile::lucide;

/// So many are found without a search.
const FEW: usize = 8;

/// What is filled in for `{…}` in a text when its action runs, and what that is called.
const TOKENS: [(&str, &str); 10] = [
    ("{selection}", "Selected text"),
    ("{files}", "Selected files"),
    ("{clipboard}", "Clipboard text"),
    ("{app}", "App name"),
    ("{title}", "Window title"),
    ("{url}", "Browser address"),
    ("{document}", "Open document's path"),
    ("{date}", "Today's date"),
    ("{time}", "Current time"),
    ("{input:Prompt}", "Ask when run"),
];

/// A field: `key` is what it is known by, `value` what is kept for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: String,
    pub label: SharedString,
    pub control: Control,
    pub value: Value,
    /// What there is to know about it, under it.
    pub hint: SharedString,
    /// The hint is what is wrong with it.
    pub wrong: bool,
    /// It needs only half of the width: two of those stand side by side.
    pub half: bool,
    pub place: Place,
    /// It can be taken away, with what is under it: that is the field `….remove`, with the last part of the key
    /// replaced.
    pub removes: bool,
}

/// Where a field is, and its name.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Place {
    /// Under its name.
    #[default]
    Named,
    /// It says itself what it is about, so the name is only read out.
    Quiet,
    /// So is this one, which belongs to the field above.
    Under,
}

pub fn row(key: impl Into<String>, label: impl Into<SharedString>, control: Control, value: Value) -> Row {
    Row { key: key.into(), label: label.into(), control, value, hint: SharedString::default(), wrong: false, half: false, place: Place::Named, removes: false }
}

/// Plain text. `placeholder`: what it says while there is none.
pub fn line(placeholder: impl Into<SharedString>) -> Control {
    Control::Text { placeholder: placeholder.into(), tokens: false, offers: Vec::new(), suggest: Suggest::OpenApps }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// `tokens`: it can hold [`TOKENS`]. `offers`: texts that can be chosen in place of what is there.
    Text { placeholder: SharedString, tokens: bool, offers: Vec<Choice>, suggest: Suggest },
    /// A password or a token: what is typed is hidden.
    Secret { placeholder: SharedString },
    /// Text of several lines.
    Lines { placeholder: SharedString, tokens: bool },
    Number,
    /// One of many, in groups with a name. `instead`: what it says when the value is none of them.
    Choice { groups: Vec<(SharedString, Vec<Choice>)>, instead: SharedString },
    /// Any of some.
    Several { choices: Vec<Choice>, instead: SharedString },
    /// The same, all of them seen, and at least one is chosen.
    Checks { choices: Vec<Choice> },
    /// One of a few.
    Segments { choices: Vec<Choice> },
    Switch,
    /// A key combination: `ctrl shift s`.
    Shortcut,
    /// Keys, buttons and what devices have, pressed in whatever app is in front ([`shortcut`]), or null.
    Binding,
    /// An icon, or null. It is next to the field after it.
    Icon,
    /// An installed app, as the engine lists it, or `{ label, value }` with what was typed.
    App { placeholder: SharedString },
    /// A list of words. `others`: those that can be added without typing them.
    Tags { others: Vec<String> },
    /// Only to read.
    Note,
    /// Only to read, and as long as it needs to be.
    Prose,
    /// The name of what comes after it.
    Heading,
    /// Something to do: it is changed to null.
    Press { icon: &'static str },
}

/// What the texts that can be chosen in place of what is typed are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Suggest {
    OpenApps,
    /// What a plugin suggests.
    Plugin,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub value: String,
    pub label: SharedString,
}

impl SearchableListItem for Choice {
    type Value = String;

    fn title(&self) -> SharedString {
        self.label.clone()
    }

    fn value(&self) -> &String {
        &self.value
    }
}

/// What the user did in a field.
#[derive(Debug, Clone, PartialEq)]
pub enum Edited {
    /// `typing`: more of it may follow.
    To { key: String, value: Value, typing: bool },
    /// Typing in it is over.
    Left { key: String },
}

/// What there is to choose from: the kit's groups, without a line above the only one when that has no name.
struct Groups {
    named: bool,
    list: SearchableVec<SearchableGroup<Choice>>,
}

impl Groups {
    fn new(groups: &[(SharedString, Vec<Choice>)]) -> Self {
        let list = groups.iter().map(|(name, choices)| SearchableGroup::new(name.clone()).items(choices.iter().cloned())).collect::<Vec<_>>();
        Self { named: groups.iter().any(|(name, _)| !name.is_empty()), list: SearchableVec::new(list) }
    }
}

impl SearchableListDelegate for Groups {
    type Item = Choice;

    fn sections_count(&self, cx: &App) -> usize {
        self.list.sections_count(cx)
    }

    fn section(&self, section: usize) -> Option<AnyElement> {
        #[allow(deprecated)] // It is how the kit's own groups say it.
        self.named.then(|| self.list.section(section)).flatten()
    }

    fn items_count(&self, section: usize) -> usize {
        self.list.items_count(section)
    }

    fn item(&self, at: IndexPath) -> Option<&Choice> {
        self.list.item(at)
    }

    fn position<V>(&self, value: &V) -> Option<IndexPath>
    where
        Choice: SearchableListItem<Value = V>,
        V: PartialEq,
    {
        self.list.position(value)
    }

    fn perform_search(&mut self, query: &str, window: &mut Window, cx: &mut App) -> Task<()> {
        self.list.perform_search(query, window, cx)
    }
}

struct Field {
    row: Row,
    state: State,
    _heard: Vec<Subscription>,
}

/// What a control needs besides the value.
enum State {
    Nothing,
    Text(Entity<InputState>),
    Lines(Entity<TextareaState>),
    Choice(Entity<SelectState<Groups>>),
    App(Entity<InputState>, Entity<ListState<Names>>),
    Tags(Entity<InputState>, Entity<ListState<Names>>),
    Several(Entity<ComboboxState<Groups>>),
}

struct Recording {
    key: String,
    /// The last thing pressed is nothing the engine can press.
    refused: bool,
    /// Waits for what the engine hears, when it is the one that records. An answer that comes after the recording
    /// is over reaches nobody.
    engine: Option<Task<()>>,
    _keys: Subscription,
}

pub struct Form {
    /// What the fields are about.
    of: String,
    fields: Vec<Field>,
    recording: Option<Recording>,
    /// The field that can't be recorded, and why.
    trouble: Option<(String, SharedString)>,
}

impl EventEmitter<Edited> for Form {}

impl Form {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The keys go to another window then, which is all the same to the engine.
        cx.observe_window_activation(window, |this, _, cx| if this.records_here() { this.stop_recording(cx) }).detach();
        Self { of: String::new(), fields: Vec::new(), recording: None, trouble: None }
    }

    /// Show these fields. A field that was there keeps its cursor and what is being typed, unless its value was
    /// changed elsewhere, or the fields are `of` something else now.
    pub fn show(&mut self, of: &str, rows: Vec<Row>, window: &mut Window, cx: &mut Context<Self>) {
        if of != self.of {
            self.of = of.to_owned();
            self.fields.clear();
            self.rest(cx);
        } else if self.fields.iter().map(|field| &field.row).eq(&rows) {
            return;
        }
        let mut before = std::mem::take(&mut self.fields);
        // What was wrong with a field is old news when it has another value.
        self.trouble.take_if(|(key, _)| {
            let is = |row: &&Row| row.key == *key;
            before.iter().map(|field| &field.row).find(is).map(|row| &row.value) != rows.iter().find(is).map(|row| &row.value)
        });
        for row in rows {
            let same = |field: &Field| field.row.key == row.key && std::mem::discriminant(&field.row.control) == std::mem::discriminant(&row.control);
            let field = match before.iter().position(same) {
                Some(at) => {
                    let mut field = before.swap_remove(at);
                    field.update(row, window, cx);
                    field
                }
                None => self.field(row, window, cx),
            };
            self.fields.push(field);
        }
        if self.recording.as_ref().is_some_and(|recording| self.fields.iter().all(|field| field.row.key != recording.key)) {
            self.stop_recording(cx);
        }
        cx.notify();
    }

    /// Nothing more is entered here for now.
    pub fn rest(&mut self, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        self.trouble = None;
    }

    fn field(&self, row: Row, window: &mut Window, cx: &mut Context<Self>) -> Field {
        let key = row.key.clone();
        let hear = move |this: &mut Self, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>| this.typed(&key, event, window, cx);
        let (state, heard) = match &row.control {
            Control::Text { placeholder, .. } | Control::App { placeholder } => {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder.clone()).default_value(text_of(&row)));
                let mut heard = vec![cx.subscribe_in(&input, window, move |this, _, event, window, cx| hear(this, event, window, cx))];
                if matches!(row.control, Control::Text { .. }) {
                    (State::Text(input), heard)
                } else {
                    let list = Names::apps(input.clone(), window, cx);
                    let key = row.key.clone();
                    heard.push(cx.subscribe(&list, move |this, list, event: &ListEvent, cx| {
                        if let ListEvent::Confirm(at) = event {
                            let app = list.read(cx).delegate().row(at.row).cloned();
                            app.into_iter().for_each(|app| this.set(&key, app, false, cx));
                        }
                    }));
                    (State::App(input, list), heard)
                }
            }
            Control::Tags { others } => {
                let input = cx.new(|cx| InputState::new(window, cx).placeholder("Add a tag"));
                let list = Names::of(others, input.clone(), window, cx);
                let key = row.key.clone();
                let chosen = cx.subscribe(&list, move |this, list, event: &ListEvent, cx| {
                    if let ListEvent::Confirm(at) = event {
                        let tag = list.read(cx).delegate().row(at.row).and_then(|tag| tag["label"].as_str()).map(str::to_owned);
                        tag.iter().for_each(|tag| this.add_tag(&key, tag, cx));
                    }
                });
                let heard = cx.subscribe_in(&input, window, move |this, _, event, window, cx| hear(this, event, window, cx));
                (State::Tags(input, list), vec![heard, chosen])
            }
            Control::Secret { placeholder } => {
                let input = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder.clone()).default_value(text_of(&row)));
                let heard = cx.subscribe_in(&input, window, move |this, _, event, window, cx| hear(this, event, window, cx));
                (State::Text(input), vec![heard])
            }
            Control::Number => {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(text_of(&row)));
                let heard = cx.subscribe_in(&input, window, move |this, _, event, window, cx| hear(this, event, window, cx));
                (State::Text(input), vec![heard])
            }
            Control::Lines { placeholder, .. } => {
                let lines = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8).placeholder(placeholder.clone()).default_value(text_of(&row)));
                let heard = cx.subscribe_in(&lines, window, move |this, _, event, window, cx| hear(this, event, window, cx));
                (State::Lines(lines), vec![heard])
            }
            Control::Choice { groups, .. } => {
                let select = cx.new(|cx| {
                    let mut select = SelectState::new(Groups::new(groups), None, window, cx).searchable(true);
                    select.set_selected_value(&text_of(&row), window, cx);
                    select
                });
                let key = row.key.clone();
                let heard = cx.subscribe(&select, move |this, _, event: &SelectEvent<Groups>, cx| {
                    let SelectEvent::Confirm(chosen) = event;
                    chosen.iter().for_each(|value| this.set(&key, json!(value), false, cx));
                });
                (State::Choice(select), vec![heard])
            }
            Control::Several { choices, .. } => {
                let groups = Groups::new(&[(SharedString::default(), choices.clone())]);
                let search = choices.len() > FEW;
                let several = cx.new(|cx| {
                    let mut several = ComboboxState::new(groups, Vec::new(), window, cx).multiple(true).searchable(search);
                    several.set_selected_values(&texts(&row.value), window, cx);
                    several
                });
                let key = row.key.clone();
                let heard = cx.subscribe(&several, move |this, _, event: &ComboboxEvent<Groups>, cx| {
                    if let ComboboxEvent::Change(chosen) = event {
                        this.chose(&key, chosen, cx);
                    }
                });
                (State::Several(several), vec![heard])
            }
            Control::Checks { .. } | Control::Segments { .. } | Control::Switch | Control::Shortcut | Control::Binding | Control::Icon | Control::Note | Control::Prose | Control::Heading | Control::Press { .. } => (State::Nothing, Vec::new()),
        };
        Field { row, state, _heard: heard }
    }

    /// Its value is this now. Whoever shows the fields hears of it.
    fn set(&mut self, key: &str, value: Value, typing: bool, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter_mut().find(|field| field.row.key == key) else { return };
        if field.row.value != value {
            field.row.value = value.clone();
            cx.emit(Edited::To { key: key.to_owned(), value, typing });
            cx.notify();
        }
    }

    fn typed(&mut self, key: &str, event: &InputEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|field| field.row.key == key) else { return };
        if let State::Tags(input, _) = &field.state {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let (input, tag) = (input.clone(), input.read(cx).value());
                input.update(cx, |input, cx| input.set_value("", window, cx));
                self.add_tag(key, &tag, cx);
            }
            return;
        }
        match event {
            InputEvent::Change => {
                let text = field.state.text(cx);
                let value = match field.row.control {
                    Control::Number => number(&text),
                    // A name that is typed, or typed again, is the app of that name.
                    Control::App { .. } => {
                        let app = if let State::App(_, list) = &field.state { list.read(cx).delegate().named(&text).cloned() } else { None };
                        Some(app.unwrap_or_else(|| json!({ "label": text, "value": text })))
                    }
                    _ => Some(json!(text)),
                };
                value.into_iter().for_each(|value| self.set(key, value, true, cx));
            }
            InputEvent::Blur | InputEvent::PressEnter { .. } => {
                if field.row.control == Control::Number {
                    // What isn't a number goes.
                    field.state.set_text(text_of(&field.row), window, cx);
                }
                cx.emit(Edited::Left { key: key.to_owned() });
            }
            InputEvent::Focus => {}
        }
    }

    /// These of some are chosen now. What isn't among them, like an option a plugin had once, stays.
    fn chose(&mut self, key: &str, chosen: &[String], cx: &mut Context<Self>) {
        let Some(Row { value, control: Control::Several { choices, .. }, .. }) = self.fields.iter().map(|field| &field.row).find(|row| row.key == key) else { return };
        let others = texts(value).into_iter().filter(|value| choices.iter().all(|choice| choice.value != *value));
        let all: Vec<_> = others.chain(chosen.iter().cloned()).collect();
        self.set(key, json!(all), false, cx);
    }

    /// Tick one of some, or take its tick away.
    fn check(&mut self, key: &str, choice: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|field| field.row.key == key) else { return };
        let mut on = texts(&field.row.value);
        match on.iter().position(|on| on == choice) {
            Some(at) => drop(on.remove(at)),
            None => on.push(choice.to_owned()),
        }
        self.set(key, json!(on), false, cx);
    }

    /// Put one of the texts that are offered in place of what is there.
    fn fill(&mut self, key: &str, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|field| field.row.key == key) else { return };
        field.state.set_text(text.clone(), window, cx);
        self.set(key, json!(text), false, cx);
    }

    /// One that others have already is spelled like theirs.
    fn add_tag(&mut self, key: &str, tag: &str, cx: &mut Context<Self>) {
        let Some(Row { value, control: Control::Tags { others }, .. }) = self.fields.iter().map(|field| &field.row).find(|row| row.key == key) else { return };
        let mut tags = deck::clean_tags(value);
        tags.extend(deck::clean_tags(&json!([tag])).into_iter().map(|tag| others.iter().find(|other| other.to_lowercase() == tag.to_lowercase()).cloned().unwrap_or(tag)));
        self.set(key, json!(deck::clean_tags(&json!(tags))), false, cx);
    }

    fn remove_tag(&mut self, key: &str, tag: &str, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|field| field.row.key == key) else { return };
        let mut tags = deck::clean_tags(&field.row.value);
        tags.retain(|other| other != tag);
        self.set(key, json!(tags), false, cx);
    }

    /// Put `token` where the cursor is in a text.
    fn insert(&mut self, key: &str, token: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        match self.fields.iter().find(|field| field.row.key == key).map(|field| &field.state) {
            Some(State::Text(input)) => input.update(cx, |input, cx| {
                input.focus(window, cx);
                input.replace(token, window, cx);
            }),
            Some(State::Lines(lines)) => lines.update(cx, |lines, cx| {
                lines.focus(window, cx);
                lines.replace(token, window, cx);
            }),
            _ => {}
        }
    }

    fn pick_icon(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.fields.iter().find(|field| field.row.key == key) else { return };
        let now = field.row.value.as_str().map(str::to_owned);
        let (this, of, key) = (cx.weak_entity(), self.of.clone(), key.to_owned());
        let picked = move |icon, _: &mut Window, cx: &mut App| {
            // The fields may be of something else by now.
            drop(this.update(cx, |this, cx| if this.of == of { this.set(&key, json!(icon), false, cx) }));
        };
        picker::open(now, picked, window, cx);
    }

    /// The next keys that are pressed are the shortcut, whatever they do otherwise. Not when they were already
    /// waited for.
    fn record(&mut self, key: &str, cx: &mut Context<Self>) {
        cx.notify();
        self.trouble = None;
        let same = self.recording.as_ref().is_some_and(|recording| recording.key == key);
        self.stop_recording(cx);
        let Some(field) = self.fields.iter().find(|field| field.row.key == key).filter(|_| !same) else { return };
        let engine = (field.row.control == Control::Binding).then(|| Self::listen(cx));
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            drop(this.update(cx, |this, cx| this.recorded(&event.keystroke, cx)));
        });
        self.recording = Some(Recording { key: key.to_owned(), refused: false, engine, _keys: keys });
    }

    /// Have the engine record: it hears every key, and what no window hears.
    fn listen(cx: &mut Context<Self>) -> Task<()> {
        let heard = ask::<Option<Value>>(Request::CaptureBinding {}, cx);
        cx.spawn(async move |this, cx| {
            let heard = heard.await;
            let end = |this: &mut Self, cx: &mut Context<Self>| {
                let Some(Recording { key, .. }) = this.recording.take() else { return };
                match heard {
                    Ok(Some(heard)) => {
                        let now = this.fields.iter().find(|field| field.row.key == key).map(|field| shortcut::with(&field.row.value, heard));
                        now.into_iter().for_each(|now| this.set(&key, now, false, cx));
                    }
                    Ok(None) => {}
                    Err(e) => this.trouble = Some((key, e.into())),
                }
                cx.notify();
            };
            drop(this.update(cx, end));
        })
    }

    /// Whether this window hears the keys that are recorded.
    fn records_here(&self) -> bool {
        self.recording.as_ref().is_some_and(|recording| recording.engine.is_none())
    }

    fn recorded(&mut self, pressed: &Keystroke, cx: &mut Context<Self>) {
        // The engine hears it itself.
        let Some(recording) = self.recording.as_mut().filter(|recording| recording.engine.is_none()) else { return };
        match combo(pressed) {
            Some(combo) => {
                let key = std::mem::take(&mut recording.key);
                self.recording = None;
                self.set(&key, json!(combo), false, cx);
            }
            None => recording.refused = true,
        }
        cx.notify();
    }

    fn stop_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(recording) = self.recording.take() {
            if recording.engine.is_some() {
                drop(ask::<()>(Request::CancelCaptureBinding {}, cx));
            }
            cx.notify();
        }
    }

    fn row(&self, field: &Field, cx: &mut Context<Self>) -> AnyElement {
        let Row { key, label, value, hint, wrong, .. } = &field.row;
        let id = ElementId::from(SharedString::from(key));
        let muted = cx.theme().muted_foreground;
        let trouble = self.trouble.as_ref().filter(|(of, _)| of == key).map(|(_, why)| why);
        let (hint, wrong) = match &self.recording {
            Some(Recording { key: of, engine: Some(_), .. }) if of == key => (&SharedString::from("Press them together, then let go. Esc cancels."), &false),
            _ => trouble.map_or((hint, wrong), |why| (why, &true)),
        };
        let hint = (!hint.is_empty()).then(|| {
            let line = div().id(SharedString::from(format!("{key}.hint"))).role(Role::Label).aria_label(hint.clone());
            line.text_xs().text_color(if *wrong { cx.theme().danger } else { muted }).child(hint.clone()).test_support()
        });
        let control = match (&field.row.control, &field.state) {
            (Control::Text { offers, suggest, .. }, State::Text(input)) => {
                let input = Input::new(input).id(id).aria_label(label.clone());
                input.when(!offers.is_empty(), |input| input.suffix(offer(key, offers, *suggest, cx))).into_any_element()
            }
            (Control::Number, State::Text(input)) => Input::new(input).id(id).aria_label(label.clone()).into_any_element(),
            (Control::Secret { .. }, State::Text(input)) => Input::new(input).id(id).aria_label(label.clone()).mask_toggle().into_any_element(),
            (Control::Several { instead, .. }, State::Several(several)) => {
                let several = Combobox::new(several).placeholder(instead.clone()).search_placeholder("Search");
                div().id(id).w_full().role(Role::Group).aria_label(label.clone()).child(several).test_support().into_any_element()
            }
            (Control::Heading, _) => {
                let line = div().id(id).role(Role::Heading).aria_label(label.clone()).font_medium().child(label.clone());
                return v_flex().w_full().pt_4().gap_1().border_t_1().border_color(cx.theme().border).child(line).children(hint).into_any_element();
            }
            (Control::Press { icon }, _) => {
                let of = key.clone();
                let press = Button::new(id).outline().small().icon(lucide(icon)).label(label.clone());
                return h_flex().child(press.on_click(cx.listener(move |_, _, _, cx| Self::press(&of, cx)))).into_any_element();
            }
            (Control::Lines { .. }, State::Lines(lines)) => Textarea::new(lines).aria_label(label.clone()).into_any_element(),
            (Control::App { .. }, State::App(input, list)) => Input::new(input).id(id).aria_label(label.clone()).list(list).into_any_element(),
            (Control::Choice { groups, instead }, State::Choice(select)) => {
                let nothing = if groups.iter().all(|(_, choices)| choices.is_empty()) { "There is nothing to choose from." } else { "Nothing has that name." };
                let empty = move |_: &mut Window, _: &App| div().px_3().py_2().text_sm().text_color(muted).child(nothing);
                Select::new(select).id(id).accessibility_label(label.clone()).placeholder(instead.clone()).search_placeholder("Search").empty(empty).into_any_element()
            }
            (Control::Segments { choices }, _) => {
                let (of, values) = (key.clone(), choices.iter().map(|choice| choice.value.clone()).collect::<Vec<_>>());
                let choose = cx.listener(move |this, at: &usize, _, cx| this.set(&of, json!(values[*at]), false, cx));
                let tabs = TabBar::new(id).segmented().small().children(choices.iter().map(|choice| Tab::new().label(choice.label.clone())));
                let tabs = tabs.when_some(choices.iter().position(|choice| *value == *choice.value), TabBar::selected_index);
                tabs.on_click(choose).into_any_element()
            }
            (Control::Checks { choices }, _) => {
                let on = texts(value);
                let lines = choices.iter().enumerate().map(|(n, choice)| {
                    let (of, this_one, checked) = (key.clone(), choice.value.clone(), on.contains(&choice.value));
                    // Its own label is cut off at the bottom of the line, and with it the tail of a "g".
                    let label = div().pb_0p5().child(choice.label.clone());
                    let check = Checkbox::new(SharedString::from(format!("{key}.{n}"))).child(label).accessibility_label(choice.label.clone()).checked(checked);
                    // The last one stays.
                    let check = check.disabled(checked && choices.iter().filter(|choice| on.contains(&choice.value)).count() == 1);
                    check.on_change(cx.listener(move |this, _: &bool, _, cx| this.check(&of, &this_one, cx)))
                });
                v_flex().id(id).role(Role::Group).aria_label(label.clone()).gap_2().py_1().children(lines.collect::<Vec<_>>()).into_any_element()
            }
            (Control::Switch, _) => {
                let of = key.clone();
                let switch = Switch::new(id).label(label.clone()).checked(*value == true);
                let switch = switch.on_change(cx.listener(move |this, on: &bool, _, cx| this.set(&of, json!(on), false, cx)));
                // It has its name next to it.
                return v_flex().w_full().gap_1().child(h_flex().child(switch)).children(hint).into_any_element();
            }
            (Control::Tags { .. }, State::Tags(input, list)) => {
                let tags = deck::clean_tags(value);
                let chips = tags.iter().enumerate().map(|(n, tag)| self.chip(key, n, tag, cx)).collect::<Vec<_>>();
                let more = Input::new(input).id(id).aria_label(label.clone()).list(list);
                v_flex().gap_2().when(!chips.is_empty(), |tags| tags.child(h_flex().flex_wrap().gap_1().children(chips))).child(more).into_any_element()
            }
            (Control::Prose, _) => {
                let text = SharedString::from(text_of(&field.row));
                div().id(id).role(Role::Note).aria_label(text.clone()).text_sm().text_color(muted).child(text).test_support().into_any_element()
            }
            (Control::Shortcut, _) => self.shortcut(&field.row, id, caps(&text_of(&field.row)), cx),
            (Control::Binding, _) => self.shortcut(&field.row, id, shortcut::caps(value), cx),
            (Control::Icon, _) => {
                let (of, now) = (key.clone(), value.as_str());
                let picture = icon(now, "plus", px(20.), cx);
                let picture = div().when(now.is_none(), |picture| picture.text_color(muted)).child(picture);
                let button = Button::new(id).outline().p_0().size_8().flex_shrink_0().accessibility_label(label.clone()).tooltip(label.clone()).child(picture);
                return button.on_click(cx.listener(move |this, _, window, cx| this.pick_icon(&of, window, cx))).into_any_element();
            }
            _ => {
                let text = SharedString::from(text_of(&field.row));
                let whole = text.clone();
                div().id(id).truncate().text_sm().child(text).tooltip(move |window, cx| Tooltip::new(whole.clone()).build(window, cx)).into_any_element()
            }
        };
        let tokens = matches!(field.row.control, Control::Text { tokens: true, .. } | Control::Lines { tokens: true, .. });
        let name = h_flex().h_6().justify_between().text_sm().text_color(muted).child(label.clone()).when(tokens, |name| name.child(insert(key, cx)));
        let name = (field.row.place == Place::Named).then_some(name);
        let remove = field.row.removes.then(|| {
            let of = format!("{}.remove", key.rsplit_once('.').map_or(&**key, |(of, _)| of));
            let remove = Button::new(SharedString::from(&of)).ghost().small().flex_shrink_0().icon(lucide("x")).accessibility_label(format!("Remove {}", label.to_lowercase())).tooltip("Remove");
            remove.on_click(cx.listener(move |_, _, _, cx| Self::press(&of, cx)))
        });
        let control = h_flex().w_full().gap_1().child(div().flex_1().min_w_0().child(control)).children(remove);
        v_flex().w_full().gap_1().children(name).child(control).children(hint).into_any_element()
    }

    fn press(key: &str, cx: &mut Context<Self>) {
        cx.emit(Edited::To { key: key.to_owned(), value: Value::Null, typing: false });
    }

    /// A tag, and the way to take it off.
    fn chip(&self, key: &str, n: usize, tag: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme, of, name) = (cx.theme(), key.to_owned(), tag.to_owned());
        let remove = Button::new(SharedString::from(format!("{key}.{n}"))).ghost().xsmall().icon(lucide("x")).accessibility_label(format!("Remove tag {tag}")).tooltip("Remove tag");
        let remove = remove.on_click(cx.listener(move |this, _, _, cx| this.remove_tag(&of, &name, cx)));
        let chip = h_flex().max_w_full().h_7().pl_2().pr_0p5().gap_1().rounded(theme.radius).bg(theme.secondary).text_color(theme.secondary_foreground).text_sm();
        chip.child(div().min_w_0().truncate().child(tag.to_owned())).child(remove)
    }

    fn shortcut(&self, row: &Row, id: ElementId, caps: Vec<String>, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let recording = self.recording.as_ref().filter(|recording| recording.key == row.key);
        // A click with a key held can be the shortcut then, or part of it.
        let everywhere = recording.is_some_and(|recording| recording.engine.is_some());
        let says = match recording {
            Some(Recording { refused: true, .. }) => "NerveDeck can't press that one",
            Some(_) => "Press the shortcut…",
            None if caps.is_empty() => "Click to record a shortcut",
            None => "",
        };
        let caps = if says.is_empty() { caps } else { Vec::new() };
        let spoken = if says.is_empty() { format!("{}: {}", row.label, caps.join(" ")) } else { format!("{}: {says}", row.label) };
        let of = row.key.clone();
        let button = Button::new(id)
            .outline()
            .w_full()
            .accessibility_label(spoken)
            .when(recording.is_some(), |button| button.border_color(theme.ring))
            .child(h_flex().w_full().gap_1().children(caps.into_iter().map(Kbd::label)).when(!says.is_empty(), |line| line.text_color(theme.muted_foreground).font_normal().child(says)))
            .on_click(cx.listener(move |this, click: &ClickEvent, _, cx| {
                if !(everywhere && click.modifiers().modified()) {
                    this.record(&of, cx);
                }
            }));
        // A click on the button itself ends it too.
        let button = div().child(button);
        button.when(recording.is_some(), |button| button.on_mouse_down_out(cx.listener(move |this, down: &MouseDownEvent, _, cx| {
            if !everywhere || (down.button == MouseButton::Left && !down.modifiers.modified()) {
                this.stop_recording(cx);
            }
        }))).into_any_element()
    }
}

impl Field {
    fn update(&mut self, row: Row, window: &mut Window, cx: &mut App) {
        let before = std::mem::replace(&mut self.row, row);
        let changed = before.value != self.row.value;
        if let (State::Choice(select), Control::Choice { groups, .. }) = (&self.state, &self.row.control) {
            let others = !matches!(&before.control, Control::Choice { groups: before, .. } if before == groups);
            if others || changed {
                select.update(cx, |select, cx| {
                    if others {
                        select.set_items(Groups::new(groups), window, cx);
                    }
                    select.set_selected_value(&text_of(&self.row), window, cx);
                });
            }
        } else if let (State::Several(several), Control::Several { choices, .. }) = (&self.state, &self.row.control) {
            let others = !matches!(&before.control, Control::Several { choices: before, .. } if before == choices);
            if others || changed {
                several.update(cx, |several, cx| {
                    if others {
                        several.set_items(Groups::new(&[(SharedString::default(), choices.clone())]), window, cx);
                    }
                    several.set_selected_values(&texts(&self.row.value), window, cx);
                });
            }
        } else if let (State::Tags(_, list), Control::Tags { others }) = (&self.state, &self.row.control) {
            // What is being typed is the next one.
            if self.row.control != before.control {
                list.update(cx, |list, _| list.delegate_mut().set(others));
            }
        } else if changed {
            self.state.set_text(text_of(&self.row), window, cx);
        }
        let hint = |control: &Control| match control {
            Control::Text { placeholder, .. } | Control::Lines { placeholder, .. } | Control::App { placeholder } => placeholder.clone(),
            _ => SharedString::default(),
        };
        let placeholder = hint(&self.row.control);
        if placeholder != hint(&before.control) {
            match &self.state {
                State::Text(input) | State::App(input, _) => input.update(cx, |input, cx| input.set_placeholder(placeholder, window, cx)),
                State::Lines(lines) => lines.update(cx, |lines, cx| lines.set_placeholder(placeholder, window, cx)),
                State::Nothing | State::Choice(_) | State::Several(_) | State::Tags(..) => {}
            }
        }
    }
}

impl State {
    fn text(&self, cx: &App) -> String {
        match self {
            Self::Text(input) | Self::App(input, _) => input.read(cx).value().to_string(),
            Self::Lines(lines) => lines.read(cx).value().to_string(),
            Self::Nothing | Self::Choice(_) | Self::Several(_) | Self::Tags(..) => String::new(),
        }
    }

    /// Nobody hears of it.
    fn set_text(&self, text: String, window: &mut Window, cx: &mut App) {
        if self.text(cx) == text {
            return;
        }
        match self {
            Self::Text(input) | Self::App(input, _) => input.update(cx, |input, cx| input.set_value(text, window, cx)),
            Self::Lines(lines) => lines.update(cx, |lines, cx| lines.set_value(text, window, cx)),
            Self::Nothing | Self::Choice(_) | Self::Several(_) | Self::Tags(..) => {}
        }
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows: Vec<Div> = Vec::new();
        let mut fields = self.fields.iter().peekable();
        while let Some(field) = fields.next() {
            let row = self.row(field, cx);
            let place = div().w_full().map(|place| match field.row.place {
                _ if rows.is_empty() => place,
                Place::Under => place.pt_1(),
                Place::Named | Place::Quiet => place.pt_4(),
            });
            if field.row.control == Control::Icon {
                let next = fields.next().map(|next| self.row(next, cx));
                rows.push(place.child(h_flex().items_end().gap_2().child(row).children(next.map(|next| div().flex_1().min_w_0().child(next)))));
                continue;
            }
            let beside = field.row.half.then(|| fields.next_if(|next| next.row.half)).flatten().map(|next| self.row(next, cx));
            rows.push(place.child(match beside {
                Some(beside) => h_flex().gap_3().child(div().flex_1().min_w_0().child(row)).child(div().flex_1().min_w_0().child(beside)).into_any_element(),
                None => row,
            }));
        }
        v_flex().w_full().children(rows)
    }
}

/// The button that puts a token into the text called `key`.
fn insert(key: &str, cx: &Context<Form>) -> impl IntoElement {
    let (form, of) = (cx.weak_entity(), key.to_owned());
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        let here = TOKENS.into_iter().filter(|(token, _)| cfg!(target_os = "macos") || *token != "{document}");
        here.fold(menu.label("Filled in when it runs"), |menu, (token, name)| {
            let (form, of) = (form.clone(), of.clone());
            menu.item(PopupMenuItem::new(name).on_click(move |_, window, cx| drop(form.update(cx, |form, cx| form.insert(&of, token, window, cx)))))
        })
    };
    let id = SharedString::from(format!("{key}.insert"));
    Button::new(id).ghost().xsmall().icon(lucide("braces")).accessibility_label("Insert a placeholder").tooltip("Insert a placeholder").dropdown_menu_with_anchor(Anchor::TopRight, menu)
}

/// The button in the text called `key` that has other ones to choose from.
fn offer(key: &str, offers: &[Choice], suggest: Suggest, cx: &Context<Form>) -> impl IntoElement {
    let (form, of, offers) = (cx.weak_entity(), key.to_owned(), offers.to_vec());
    let (heading, icon, says) = match suggest {
        Suggest::OpenApps => ("Open now", "app-window", "Choose an open app"),
        Suggest::Plugin => ("Suggested", "chevron-down", "Choose a suggestion"),
    };
    let menu = move |menu: PopupMenu, _: &mut Window, _: &mut Context<PopupMenu>| {
        offers.iter().fold(menu.label(heading), |menu, offer| {
            let (form, of, text) = (form.clone(), of.clone(), offer.value.clone());
            menu.item(PopupMenuItem::new(offer.label.clone()).on_click(move |_, window, cx| drop(form.update(cx, |form, cx| form.fill(&of, text.clone(), window, cx)))))
        })
    };
    let id = SharedString::from(format!("{key}.offers"));
    Button::new(id).ghost().xsmall().icon(lucide(icon)).accessibility_label(says).tooltip(says).dropdown_menu_with_anchor(Anchor::TopRight, menu)
}

/// The texts in a list.
fn texts(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// What a field shows for its value.
fn text_of(row: &Row) -> String {
    match &row.value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.as_f64().map(|n| n.to_string()).unwrap_or_default(),
        Value::Bool(is) => is.to_string(),
        app @ Value::Object(_) => ["label", "value"].iter().find_map(|field| app[field].as_str()).unwrap_or_default().to_owned(),
        Value::Null | Value::Array(_) => String::new(),
    }
}

/// None: it isn't one, or not yet.
fn number(text: &str) -> Option<Value> {
    let number: f64 = text.trim().replace(',', ".").parse().ok().filter(|n: &f64| n.is_finite())?;
    Some(if number.fract() == 0. && number.abs() < 1e15 { json!(number as i64) } else { json!(number) })
}

/// What an app in a profile is started by.
pub fn started_by(app: &Value) -> &str {
    app.as_str().or_else(|| app["value"].as_str()).unwrap_or_default()
}
