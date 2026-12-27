//! Fields for settings that are kept elsewhere: whoever shows them says what each one's value is, and hears what
//! the user makes of it. Only what is being typed is kept here.

use std::rc::Rc;

use futures::future::Shared;
use futures::FutureExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::{ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::searchable_list::{SearchableGroup, SearchableListDelegate, SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IndexPath, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::Request;
use serde_json::{json, Value};

use crate::combo::{caps, combo};
use crate::engine::ask;
use crate::icons::icon;
use crate::picker;
use crate::tile::lucide;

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
    /// It needs only half of the width: two of those stand side by side.
    pub half: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Control {
    /// `tokens`: it can hold [`TOKENS`].
    Text { placeholder: SharedString, tokens: bool },
    /// Text of several lines.
    Lines { placeholder: SharedString, tokens: bool },
    Number,
    /// One of many, in groups with a name. `instead`: what it says when the value is none of them.
    Choice { groups: Vec<(SharedString, Vec<Choice>)>, instead: SharedString },
    /// One of a few, and what the one that is chosen means.
    Segments { choices: Vec<Choice>, hint: SharedString },
    Switch,
    /// A key combination: `ctrl shift s`.
    Shortcut,
    /// An icon, or null. It is next to the field after it.
    Icon,
    /// An installed app, as the engine lists it, or `{ label, value }` with what was typed.
    App { placeholder: SharedString },
    /// Only to read.
    Note,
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
    App(Entity<InputState>, Entity<ListState<Apps>>),
}

struct Recording {
    key: String,
    /// The last thing pressed is nothing the engine can press.
    refused: bool,
    _keys: Subscription,
}

pub struct Form {
    /// What the fields are about.
    of: String,
    fields: Vec<Field>,
    recording: Option<Recording>,
}

impl EventEmitter<Edited> for Form {}

impl Form {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // The keys go to another window then.
        cx.observe_window_activation(window, |this, _, cx| this.stop_recording(cx)).detach();
        Self { of: String::new(), fields: Vec::new(), recording: None }
    }

    /// Show these fields. A field that was there keeps its cursor and what is being typed, unless its value was
    /// changed elsewhere, or the fields are `of` something else now.
    pub fn show(&mut self, of: &str, rows: Vec<Row>, window: &mut Window, cx: &mut Context<Self>) {
        if of != self.of {
            self.of = of.to_owned();
            self.fields.clear();
            self.recording = None;
        } else if self.fields.iter().map(|field| &field.row).eq(&rows) {
            return;
        }
        let mut before = std::mem::take(&mut self.fields);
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
        cx.notify();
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
                    let apps = Apps { input: input.clone(), all: None, found: Vec::new(), at: None };
                    let list = cx.new(|cx| ListState::new(apps, window, cx));
                    // Before anything is typed, so that a name is known as the app's.
                    list.update(cx, |_, cx| Apps::look(String::new(), cx).detach());
                    let key = row.key.clone();
                    heard.push(cx.subscribe(&list, move |this, list, event: &ListEvent, cx| {
                        if let ListEvent::Confirm(at) = event {
                            let app = list.read(cx).delegate().app(at.row).cloned();
                            app.into_iter().for_each(|app| this.set(&key, app, false, cx));
                        }
                    }));
                    (State::App(input, list), heard)
                }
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
            Control::Segments { .. } | Control::Switch | Control::Shortcut | Control::Icon | Control::Note => (State::Nothing, Vec::new()),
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
        if self.recording.take().is_some_and(|recording| recording.key == key) {
            return;
        }
        let this = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, _, cx| {
            cx.stop_propagation();
            drop(this.update(cx, |this, cx| this.recorded(&event.keystroke, cx)));
        });
        self.recording = Some(Recording { key: key.to_owned(), refused: false, _keys: keys });
    }

    fn recorded(&mut self, pressed: &Keystroke, cx: &mut Context<Self>) {
        let Some(recording) = &mut self.recording else { return };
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
        if self.recording.take().is_some() {
            cx.notify();
        }
    }

    fn row(&self, field: &Field, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Row { key, label, value, .. } = &field.row;
        let id = ElementId::from(SharedString::from(key));
        let muted = cx.theme().muted_foreground;
        let control = match (&field.row.control, &field.state) {
            (Control::Text { .. } | Control::Number, State::Text(input)) => Input::new(input).id(id).aria_label(label.clone()).into_any_element(),
            (Control::Lines { .. }, State::Lines(lines)) => Textarea::new(lines).aria_label(label.clone()).into_any_element(),
            (Control::App { .. }, State::App(input, list)) => Input::new(input).id(id).aria_label(label.clone()).list(list).into_any_element(),
            (Control::Choice { groups, instead }, State::Choice(select)) => {
                let nothing = if groups.iter().all(|(_, choices)| choices.is_empty()) { "There is nothing to choose from." } else { "Nothing has that name." };
                let empty = move |_: &mut Window, _: &App| div().px_3().py_2().text_sm().text_color(muted).child(nothing);
                Select::new(select).id(id).accessibility_label(label.clone()).placeholder(instead.clone()).search_placeholder("Search").empty(empty).into_any_element()
            }
            (Control::Segments { choices, hint }, _) => {
                let (of, values) = (key.clone(), choices.iter().map(|choice| choice.value.clone()).collect::<Vec<_>>());
                let choose = cx.listener(move |this, at: &usize, _, cx| this.set(&of, json!(values[*at]), false, cx));
                let tabs = TabBar::new(id).segmented().small().children(choices.iter().map(|choice| Tab::new().label(choice.label.clone())));
                let tabs = tabs.when_some(choices.iter().position(|choice| *value == *choice.value), TabBar::selected_index);
                let hint = div().text_xs().text_color(muted).child(hint.clone());
                v_flex().gap_2().child(tabs.on_click(choose)).child(hint).into_any_element()
            }
            (Control::Switch, _) => {
                let of = key.clone();
                let switch = Switch::new(id).label(label.clone()).checked(*value == true);
                let switch = switch.on_change(cx.listener(move |this, on: &bool, _, cx| this.set(&of, json!(on), false, cx)));
                // It has its name next to it.
                return h_flex().child(switch).into_any_element();
            }
            (Control::Shortcut, _) => self.shortcut(&field.row, id, window, cx),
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
        v_flex().w_full().gap_1().child(name).child(control).into_any_element()
    }

    fn shortcut(&self, row: &Row, id: ElementId, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let recording = self.recording.as_ref().filter(|recording| recording.key == row.key);
        let keys = text_of(&row);
        let says = match recording {
            Some(Recording { refused: true, .. }) => "NerveDeck can't press that one",
            Some(_) => "Press the shortcut…",
            None if keys.is_empty() => "Click to record a shortcut",
            None => "",
        };
        let caps = if says.is_empty() { caps(&keys) } else { Vec::new() };
        let spoken = if says.is_empty() { format!("{}: {}", row.label, caps.join(" ")) } else { format!("{}: {says}", row.label) };
        let of = row.key.clone();
        let button = Button::new(id)
            .outline()
            .w_full()
            .accessibility_label(spoken)
            .when(recording.is_some(), |button| button.border_color(theme.ring))
            .child(h_flex().w_full().gap_1().children(caps.into_iter().map(Kbd::label)).when(!says.is_empty(), |line| line.text_color(theme.muted_foreground).font_normal().child(says)))
            .on_click(cx.listener(move |this, _, _, cx| this.record(&of, cx)));
        // A click on the button itself ends it too.
        let button = div().child(button);
        button.when(recording.is_some(), |button| button.on_mouse_down_out(cx.listener(|this, _, _, cx| this.stop_recording(cx)))).into_any_element()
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
                State::Nothing | State::Choice(_) => {}
            }
        }
    }
}

impl State {
    fn text(&self, cx: &App) -> String {
        match self {
            Self::Text(input) | Self::App(input, _) => input.read(cx).value().to_string(),
            Self::Lines(lines) => lines.read(cx).value().to_string(),
            Self::Nothing | Self::Choice(_) => String::new(),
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
            Self::Nothing | Self::Choice(_) => {}
        }
    }
}

impl Render for Form {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut fields = self.fields.iter().peekable();
        while let Some(field) = fields.next() {
            let row = self.row(field, window, cx);
            if field.row.control == Control::Icon {
                let next = fields.next().map(|next| self.row(next, window, cx));
                rows.push(h_flex().items_end().gap_2().child(row).children(next.map(|next| div().flex_1().min_w_0().child(next))).into_any_element());
                continue;
            }
            let beside = field.row.half.then(|| fields.next_if(|next| next.row.half)).flatten().map(|next| self.row(next, window, cx));
            rows.push(match beside {
                Some(beside) => h_flex().gap_3().child(div().flex_1().min_w_0().child(row)).child(div().flex_1().min_w_0().child(beside)).into_any_element(),
                None => row,
            });
        }
        v_flex().w_full().gap_4().children(rows)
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

/// The apps that are installed, as the engine lists them: `{ label, value, … }`.
pub type Installed = Rc<Vec<Value>>;

type Looking = Shared<Task<Result<Installed, String>>>;

#[derive(Default)]
struct Found(Option<Looking>);

impl Global for Found {}

/// Looked for once, unless that failed.
pub fn installed(cx: &mut App) -> Looking {
    if let Some(found) = &cx.default_global::<Found>().0 {
        return found.clone();
    }
    let answer = ask::<String>(Request::ListInstalledApps {}, cx);
    let looking = cx.spawn(async move |cx| {
        let apps = answer.await.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()));
        if apps.is_err() {
            cx.update(|cx| cx.default_global::<Found>().0 = None);
        }
        apps.map(Rc::new)
    });
    let looking = looking.shared();
    cx.default_global::<Found>().0 = Some(looking.clone());
    looking
}

/// The apps under the field one is typed in.
struct Apps {
    input: Entity<InputState>,
    /// None until they are here.
    all: Option<Installed>,
    /// Those with what is typed in their name.
    found: Vec<usize>,
    at: Option<IndexPath>,
}

impl Apps {
    fn app(&self, row: usize) -> Option<&Value> {
        self.all.as_ref()?.get(*self.found.get(row)?)
    }

    fn named(&self, name: &str) -> Option<&Value> {
        self.all.as_ref()?.iter().find(|app| app["label"] == name)
    }

    /// Get to know them, and find those with `query` in their name.
    fn look(query: String, cx: &mut Context<ListState<Self>>) -> Task<()> {
        let apps = installed(cx);
        cx.spawn(async move |this, cx| {
            let apps = apps.await;
            drop(this.update(cx, |list, cx| {
                let this = list.delegate_mut();
                this.all = Some(apps.inspect_err(|e| log::warn!("The installed apps aren't known: {e}")).unwrap_or_default());
                this.find(&query);
                cx.notify();
            }));
        })
    }

    fn find(&mut self, text: &str) {
        let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        let has = |app: &Value| {
            let name = app["label"].as_str().unwrap_or_default().to_lowercase();
            words.iter().all(|word| name.contains(word))
        };
        self.found = self.all.iter().flat_map(|all| all.iter().enumerate()).filter(|(_, app)| has(app)).map(|(n, _)| n).collect();
    }
}

impl ListDelegate for Apps {
    type Item = ListItem;

    fn perform_search(&mut self, query: &str, _: &mut Window, cx: &mut Context<ListState<Self>>) -> Task<()> {
        if self.all.is_none() {
            return Self::look(query.to_owned(), cx);
        }
        self.find(query);
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.found.len()
    }

    fn render_item(&mut self, at: IndexPath, _: &mut Window, _: &mut Context<ListState<Self>>) -> Option<ListItem> {
        let name = text(self.app(at.row)?, "label");
        Some(ListItem::new(at.row).text_sm().child(div().truncate().child(name)))
    }

    fn item_accessibility_label(&self, at: IndexPath, _: &App) -> Option<SharedString> {
        Some(text(self.app(at.row)?, "label"))
    }

    fn set_selected_index(&mut self, at: Option<IndexPath>, _: &mut Window, _: &mut Context<ListState<Self>>) {
        self.at = at;
    }

    /// Only the text here: the form hears which app it is from the list.
    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        if let Some(name) = self.at.and_then(|at| Some(text(self.app(at.row)?, "label"))) {
            self.input.update(cx, |input, cx| input.set_value(name, window, cx));
        }
    }
}

fn text(app: &Value, field: &str) -> SharedString {
    app[field].as_str().unwrap_or_default().to_owned().into()
}
