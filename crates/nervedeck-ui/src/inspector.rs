//! The settings of what is selected on the canvas. The canvas keeps the document: this shows what is in it, and
//! has the canvas change it. Showing something never changes it.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{OpenApp, ProfileEntry, Request};
use nervedeck_core::actions::{Action, Actions, InputKind, Provider, CUSTOM, OWN};
use nervedeck_core::profile_types::{ProfileType, DIAL, DIAL_SLOT, FOLDER, KEY};
use serde_json::{json, Value};

use crate::about;
use crate::add::{Add, New, FIRST_STEP};
use crate::canvas::edit::{Enter, Item, Remove};
use crate::canvas::{profile_name, Canvas, Choose};
use crate::cells;
use crate::engine::ask;
use crate::form::{self, line, row, started_by, Choice, Control, Edited, Form, Row, Suggest};
use crate::icons::icon;
use crate::parts;
use crate::plugin_settings::{PluginSettings, Target};
use crate::rules::Signal;
use crate::shortcut::Menu;
use crate::tile::{chip, lucide};

/// The layouts of a dial, and what each does.
pub const DIAL_LAYOUTS: [(&str, &str, &str); 4] = [
    ("single", "Single", "One dial action: turning and pressing go to it."),
    ("stack", "Stack", "Up to four dial actions. Pressing the dial goes to the next one, turning goes to the current one."),
    ("wheel", "Wheel", "Up to eight key actions. Turning brings the next one to the middle, pressing runs that one."),
    ("trigger", "Trigger", "Three key actions: turn left, press, turn right."),
];

/// What there is to choose from.
#[derive(Clone, Default)]
pub struct Known {
    pub actions: Rc<Actions>,
    pub profiles: Vec<ProfileEntry>,
    pub layouts: Vec<ProfileType>,
    /// AI assistants may be given profiles.
    pub assistants: bool,
    /// What a rule can ask for. None until the engine has said it.
    pub signals: Option<Vec<Signal>>,
    /// The apps with a window that is open now, by what a rule compares.
    pub open_apps: Vec<Choice>,
    /// The menus with a shortcut of their own.
    pub menus: Vec<Menu>,
}

/// What the settings that are shown are of.
#[derive(Debug, Clone, PartialEq)]
enum Of {
    Item(Item),
    /// The profile with this id itself.
    Profile(String),
}

/// The profile that is shown is to be deleted.
pub struct DeleteProfile;

/// The state of a key and the step of a multi action that are being edited.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct At {
    state: usize,
    step: usize,
}

pub struct Inspector {
    canvas: Entity<Canvas>,
    known: Rc<Known>,
    form: Entity<Form>,
    /// The settings of the step.
    step: Entity<Form>,
    /// What can go where nothing is.
    add: Entity<Add>,
    /// What is shown, and what of it.
    of: Option<Of>,
    at: At,
    /// Edits in the same one are undone together.
    turn: usize,
    /// The field that is being typed in.
    typing: Option<String>,
    /// The plugin's own settings of the action.
    plugin: Entity<PluginSettings>,
    scroll: ScrollHandle,
}

/// A step that is dragged to another place among the steps.
#[derive(Clone, PartialEq)]
struct Dragged {
    item: Item,
    step: usize,
    name: SharedString,
}

impl EventEmitter<DeleteProfile> for Inspector {}

impl Inspector {
    pub fn new(canvas: Entity<Canvas>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let [form, step] = [(), ()].map(|()| cx.new(|cx| Form::new(window, cx)));
        for form in [&form, &step] {
            cx.subscribe_in(form, window, Self::edited).detach();
        }
        cx.observe_in(&canvas, window, |this, _, window, cx| this.refresh(window, cx)).detach();
        // Another app may have been opened meanwhile.
        cx.observe_window_activation(window, |this, window, cx| if window.is_window_active() { this.look_around(window, cx) }).detach();
        let add = cx.new(|cx| Add::new(canvas.downgrade(), window, cx));
        cx.subscribe_in(&add, window, |this, _, new: &New, window, cx| this.canvas.update(cx, |canvas, cx| canvas.add(new, None, window, cx))).detach();
        cx.subscribe_in(&canvas, window, |this, _, _: &Choose, window, cx| this.add.update(cx, |add, cx| add.focus(window, cx))).detach();
        let plugin = cx.new(|cx| PluginSettings::new(window, cx));
        Self { canvas, known: Rc::default(), form, step, add, of: None, at: At::default(), turn: 0, typing: None, plugin, scroll: ScrollHandle::new() }
    }

    /// The actions there are. `catalog`: the engine's plugins.
    pub fn set_actions(&mut self, catalog: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let actions = Rc::new(Actions::new(catalog));
        self.learn(|known| known.actions = actions, window, cx);
    }

    pub fn set_profiles(&mut self, profiles: Vec<ProfileEntry>, window: &mut Window, cx: &mut Context<Self>) {
        if self.known.profiles != profiles {
            self.learn(|known| known.profiles = profiles, window, cx);
        }
    }

    pub fn set_layouts(&mut self, layouts: Vec<ProfileType>, window: &mut Window, cx: &mut Context<Self>) {
        self.learn(|known| known.layouts = layouts, window, cx);
    }

    pub fn set_assistants(&mut self, assistants: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.learn(|known| known.assistants = assistants, window, cx);
    }

    pub fn set_menus(&mut self, menus: Vec<Menu>, window: &mut Window, cx: &mut Context<Self>) {
        if self.known.menus != menus {
            self.learn(|known| known.menus = menus, window, cx);
        }
    }

    /// What rules can be about may be something else now.
    /// What a plugin tells the settings it shows.
    pub fn hear_plugin(&mut self, event: &nervedeck_api::Event, window: &mut Window, cx: &mut Context<Self>) {
        self.plugin.update(cx, |plugin, cx| plugin.hear(event, window, cx));
    }

    /// The window closes: the plugin's settings page with it.
    pub fn close_plugin(&mut self, cx: &mut Context<Self>) {
        self.plugin.update(cx, PluginSettings::close);
    }

    pub fn look_around(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.of, Some(Of::Profile(_))) {
            return;
        }
        let (signals, open) = (ask::<Vec<Signal>>(Request::ListSignals {}, cx), ask::<Vec<OpenApp>>(Request::ListOpenApps {}, cx));
        let installed = form::installed(cx);
        cx.spawn_in(window, async move |this, cx| {
            // One by one: to list the windows may take a while.
            let signals = signals.await.inspect_err(|e| log::warn!("The signals aren't known: {e}")).unwrap_or_default();
            this.update_in(cx, |this, window, cx| {
                if this.known.signals.as_ref() != Some(&signals) {
                    this.learn(|known| known.signals = Some(signals), window, cx);
                }
            })?;
            let open = open.await.inspect_err(|e| log::warn!("The open apps aren't known: {e}")).unwrap_or_default();
            let installed = installed.await.unwrap_or_default();
            let name = |app: &OpenApp| if app.name == app.id { form::name_of(&app.id, &installed) } else { None };
            let open: Vec<_> = open.into_iter().map(|app| Choice { label: name(&app).unwrap_or_else(|| app.name.into()), value: app.id }).collect();
            this.update_in(cx, |this, window, cx| {
                if this.known.open_apps != open {
                    this.learn(|known| known.open_apps = open, window, cx);
                }
            })
        })
        .detach();
    }

    fn learn(&mut self, learn: impl FnOnce(&mut Known), window: &mut Window, cx: &mut Context<Self>) {
        learn(Rc::make_mut(&mut self.known));
        self.refresh(window, cx);
    }

    /// The item that is shown.
    fn item(&self) -> Option<&Item> {
        if let Some(Of::Item(item)) = &self.of { Some(item) } else { None }
    }

    /// Show what is selected, as it is now.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let canvas = self.canvas.read(cx);
        let itself = canvas.profile().filter(|_| canvas.is_about()).map(|profile| {
            let of = Of::Profile(profile["id"].as_str().unwrap_or_default().to_owned());
            (of, about::rows(profile, &self.known), Default::default())
        });
        let item = canvas.selected().zip(canvas.profile()).map(|((item, cell), profile)| {
            let steps = step_rows(cell, self.at.step, &self.known);
            (Of::Item(item), rows(cell, self.at, profile, &self.known), steps)
        });
        let selected = itself.or(item);
        let of = selected.as_ref().map(|(of, ..)| of);
        if of != self.of.as_ref() {
            let of = of.cloned();
            self.left(window, cx);
            let was_about = matches!(self.of, Some(Of::Profile(_)));
            self.of = of;
            if !was_about {
                self.look_around(window, cx);
            }
            self.turn += 1;
            if std::mem::take(&mut self.at) != At::default() {
                return self.refresh(window, cx);
            }
            self.scroll.set_offset(Point::default());
        }
        let target = canvas_target(&self.canvas, &self.known, cx);
        self.plugin.update(cx, |plugin, cx| plugin.show(target, window, cx));
        let Some((of, rows, (step, step_rows))) = selected else {
            // Nobody sees them any more.
            for form in [&self.form, &self.step] {
                form.update(cx, Form::rest);
            }
            if let Some(kinds) = self.canvas.read(cx).offers() {
                let actions = self.known.actions.clone();
                self.add.update(cx, |add, cx| add.offer(kinds, &actions, window, cx));
            }
            return;
        };
        self.add.update(cx, |add, cx| add.search_for_nothing(window, cx));
        let of = match of {
            Of::Item(item) => format!("{}/{}", item.profile, item.id),
            Of::Profile(id) => id,
        };
        self.form.update(cx, |form, cx| form.show(&of, rows, window, cx));
        self.step.update(cx, |form, cx| form.show(&format!("{of}/{step}"), step_rows, window, cx));
    }

    /// Change the item that is shown.
    fn change(&mut self, typing: bool, change: impl FnOnce(&mut Value), window: &mut Window, cx: &mut Context<Self>) {
        let Some(Of::Item(item)) = &self.of else { return };
        self.canvas.update(cx, |canvas, cx| canvas.edit_item(item, self.turn, typing, change, window, cx));
    }

    fn edited(&mut self, _: &Entity<Form>, edited: &Edited, window: &mut Window, cx: &mut Context<Self>) {
        match edited {
            Edited::To { key, value, typing } => {
                if !typing || self.typing.as_ref() != Some(key) {
                    self.turn += 1;
                }
                self.typing = typing.then(|| key.clone());
                if let Some(Of::Profile(id)) = &self.of {
                    let change = |profile: &mut Value| about::put(profile, key, value.clone(), &self.known);
                    self.canvas.update(cx, |canvas, cx| canvas.edit_profile(id, self.turn, *typing, change, window, cx));
                    if key == "auto_open.add" {
                        // It is the last thing on the page.
                        self.scroll.scroll_to_bottom();
                    }
                    return;
                }
                let (known, at) = (self.known.clone(), self.at);
                let shown = self.canvas.read(cx).profile().is_some_and(shows_titles);
                self.change(*typing, |item| put(item, key, value.clone(), at, shown, &known.actions), window, cx);
                if !typing {
                    self.adopt(key, window, cx);
                }
            }
            Edited::Left { key } if self.typing.as_ref() == Some(key) => self.left(window, cx),
            Edited::Left { .. } => {}
        }
    }

    /// Typing is over.
    fn left(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.typing.take() {
            self.adopt(&key, window, cx);
        }
    }

    /// Give a key the icon of the app or the page that was just chosen for it. It is one step back together with
    /// the choice.
    fn adopt(&self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.item().cloned() else { return };
        let Some(cell) = self.canvas.read(cx).find(&item).map(cells::subject).filter(|cell| cell["kind"]["type"] == KEY) else { return };
        let Some((_, action)) = action_of(&cell["kind"], &self.known.actions).filter(|(provider, _)| provider.id == OWN) else { return };
        let (own_icon, inputs, turn) = (action.icon.clone(), cell["kind"]["inputs"].clone(), self.turn);
        let canvas = self.canvas.downgrade();
        match (&*action.id, key) {
            ("launch", "inputs.path") => {
                let app = inputs["path"].clone();
                // A path that was copied may be in quotes.
                let by = started_by(&app).trim().trim_matches('"').trim();
                let from = [by, app["executable"].as_str().unwrap_or_default()].into_iter().filter(|file| has_icon(file));
                let icons: Vec<_> = from.map(|file| ask::<String>(Request::ExtractAppIcon { exe_path: file.to_owned() }, cx)).collect();
                cx.spawn_in(window, async move |_, cx| {
                    let mut icon = None;
                    for found in icons {
                        icon = icon.or(found.await.inspect_err(|e| log::debug!("No icon of the app: {e}")).ok());
                    }
                    let Some(icon) = icon else { return Ok(()) };
                    let adopt = |cell: &mut Value| {
                        let cell = cells::subject_mut(cell);
                        // One that was picked by hand stays.
                        let now = cell["icon"].as_str();
                        let replaced = now.is_none() || now == own_icon.as_deref() || now == cell["kind"]["inputs"]["auto_icon"].as_str();
                        if replaced && cell["kind"]["inputs"]["path"] == app {
                            cell["kind"]["inputs"]["auto_icon"] = json!(icon);
                            cell["icon"] = json!(icon);
                        }
                    };
                    canvas.update_in(cx, |canvas, window, cx| canvas.edit_item(&item, turn, false, adopt, window, cx))
                })
                .detach();
            }
            ("open-url", "inputs.preset" | "inputs.url") => {
                let page = |inputs: &Value| inputs[if inputs["preset"] == CUSTOM { "url" } else { "preset" }].as_str().unwrap_or_default().trim().to_owned();
                let url = page(&inputs);
                if !url.starts_with("http") {
                    return;
                }
                let icon = ask::<String>(Request::FetchUrlFavicon { url: url.clone() }, cx);
                cx.spawn_in(window, async move |_, cx| {
                    let Ok(icon) = icon.await.inspect_err(|e| log::debug!("No icon of the page: {e}")) else { return Ok(()) };
                    let adopt = |cell: &mut Value| {
                        let cell = cells::subject_mut(cell);
                        if page(&cell["kind"]["inputs"]) == url {
                            cell["icon"] = json!(icon);
                        }
                    };
                    canvas.update_in(cx, |canvas, window, cx| canvas.edit_item(&item, turn, false, adopt, window, cx))
                })
                .detach_and_log_err(cx);
            }
            _ => {}
        }
    }

    /// Edit another state or step.
    fn go(&mut self, at: At, window: &mut Window, cx: &mut Context<Self>) {
        self.left(window, cx);
        self.at = at;
        self.refresh(window, cx);
    }

    /// Change the steps, and go to the one that is `at` then.
    fn change_steps(&mut self, at: usize, change: impl FnOnce(&mut Vec<Value>), window: &mut Window, cx: &mut Context<Self>) {
        self.left(window, cx);
        self.turn += 1;
        self.at.step = at;
        let change = |item: &mut Value| {
            let steps = &mut item["kind"]["actions"];
            let mut all = steps.as_array_mut().map(std::mem::take).unwrap_or_default();
            change(&mut all);
            *steps = Value::Array(all);
        };
        self.change(false, change, window, cx);
        self.refresh(window, cx);
    }

    fn move_step(&mut self, from: usize, to: usize, window: &mut Window, cx: &mut Context<Self>) {
        let change = |steps: &mut Vec<Value>| {
            if from.max(to) < steps.len() {
                let step = steps.remove(from);
                steps.insert(to, step);
            }
        };
        self.change_steps(to, change, window, cx);
    }

    fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known.clone();
        let Some((_, action)) = known.actions.find(FIRST_STEP) else { return };
        let last = self.item().and_then(|item| self.canvas.read(cx).find(item)).map_or(0, |cell| steps(cell).len());
        self.change_steps(last, |steps| steps.push(action.step(&cells::step_id())), window, cx);
    }

    /// The looks a key has, to pick the one to edit.
    fn states(&self, states: &[Value], cell: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        let wells = states.iter().enumerate().map(|(n, state)| {
            // The first one is what the key itself has.
            let from = if n == 0 { cell } else { state };
            let on = self.at.state == n;
            let picture = icon(from["icon"].as_str(), "square", px(22.), cx);
            let at = At { state: n, ..self.at };
            let well = Button::new(("state", n)).outline().size_12().p_0().selected(on).accessibility_label(state_name(n)).tooltip(state_name(n)).child(picture);
            well.on_click(cx.listener(move |this, _, window, cx| this.go(at, window, cx)))
        });
        let wells: Vec<_> = wells.collect();
        h_flex().flex_wrap().gap_2().children(wells)
    }

    fn steps(&self, item: &Item, steps: &[Value], cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let at = self.at.step.min(steps.len().saturating_sub(1));
        let lines = steps.iter().enumerate().map(|(n, step)| {
            let (on, name) = (n == at, SharedString::from(name_of(step, &self.known.actions).to_owned()));
            let picture = icon(action_of(step, &self.known.actions).and_then(|(_, action)| action.icon.as_deref()), "square", px(16.), cx);
            let pick = Button::new(("step", n)).ghost().small().flex_1().min_w_0().justify_start().selected(on).accessibility_label(format!("Step {}: {name}", n + 1));
            let pick = pick.child(h_flex().w_full().min_w_0().gap_2().child(div().w_4().flex_shrink_0().text_color(muted).child(format!("{}", n + 1))).child(picture).child(div().truncate().child(name.clone())));
            let pick = pick.on_click(cx.listener(move |this, _, window, cx| this.go(At { step: n, ..this.at }, window, cx)));
            let tool = |id: &'static str, name: &'static str, icon| Button::new((id, n)).ghost().xsmall().icon(lucide(icon)).accessibility_label(name).tooltip(name);
            let tools = on.then(|| {
                h_flex()
                    .flex_shrink_0()
                    .child(tool("step-up", "Move up", "chevron-up").disabled(n == 0).on_click(cx.listener(move |this, _, window, cx| this.move_step(n, n - 1, window, cx))))
                    .child(tool("step-down", "Move down", "chevron-down").disabled(n + 1 == steps.len()).on_click(cx.listener(move |this, _, window, cx| this.move_step(n, n + 1, window, cx))))
                    .child(tool("step-remove", "Remove step", "x").on_click(cx.listener(move |this, _, window, cx| {
                        this.change_steps(n.saturating_sub(1), |steps| drop((n < steps.len()).then(|| steps.remove(n))), window, cx);
                    })))
            });
            let dragged = Dragged { item: item.clone(), step: n, name };
            let line = h_flex().id(("step-line", n)).w_full().gap_1().rounded(cx.theme().radius).child(pick).children(tools);
            line.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                .drag_over::<Dragged>(|line, _, _, cx| line.bg(cx.theme().secondary_active))
                .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                    if this.item() == Some(&dragged.item) && dragged.step != n {
                        this.move_step(dragged.step, n, window, cx);
                    }
                }))
        });
        let lines: Vec<_> = lines.collect();
        let add = Button::new("add-step").outline().small().icon(lucide("plus")).label("Add step");
        v_flex()
            .gap_1()
            .child(h_flex().h_6().text_sm().text_color(muted).child("Steps"))
            .children(lines)
            .child(h_flex().pt_1().child(add.on_click(cx.listener(|this, _, window, cx| this.add_step(window, cx)))))
    }

    /// What is in a folder or on a dial, which is edited on the canvas.
    fn contents(&self, cell: &Value, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = cell["kind"]["type"] == FOLDER;
        let count = match (cells::held(cell).len(), folder) {
            (1, true) => "1 item".to_owned(),
            (n, true) => format!("{n} items"),
            (1, false) => "1 action".to_owned(),
            (n, false) => format!("{n} actions"),
        };
        let open = Button::new("open").outline().small().icon(lucide(if folder { "folder-open" } else { "pencil" })).label(if folder { "Open folder" } else { "Edit actions" });
        let open = open.on_click(cx.listener(|this, _, window, cx| this.canvas.update(cx, |canvas, cx| {
            canvas.focus(window, cx);
            canvas.enter(&Enter, window, cx);
        })));
        h_flex().justify_between().text_sm().text_color(cx.theme().muted_foreground).child(count).child(open)
    }

    fn body(&self, item: &Item, cell: &Value, cx: &mut Context<Self>) -> Div {
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let inner = cells::subject(cell);
        let kind = &inner["kind"];
        let states = states_of(inner);
        let action = has_action(kind).then(|| (name_of(kind, &self.known.actions), action_of(kind, &self.known.actions)));
        let plugin = action.and_then(|(_, found)| found).map(|(provider, _)| provider).filter(|provider| provider.id != OWN);
        let count = (!states.is_empty()).then(|| format!("{} states", states.len()));
        let under: Vec<_> = plugin.map(|plugin| plugin.name.clone()).into_iter().chain(count).collect();
        let of = action.map_or(cells::kind_name_of(cell), |(name, _)| name).to_owned();
        let notes = |kind: &Value| {
            let notes: Vec<_> = notes(kind, &self.known.actions).into_iter().map(|(bad, text)| div().text_sm().text_color(if bad { danger } else { muted }).child(text)).collect();
            notes
        };
        let more = match kind["type"].as_str() {
            Some("multi") => {
                let steps = steps(inner);
                let step = steps.get(self.at.step.min(steps.len().saturating_sub(1)));
                let settings = step.map(|step| v_flex().gap_4().pt_4().border_t_1().border_color(cx.theme().border).child(self.step.clone()).children(notes(step)));
                vec![self.steps(item, steps, cx).into_any_element()].into_iter().chain(settings.map(IntoElement::into_any_element)).collect()
            }
            Some(FOLDER | DIAL_SLOT) => vec![self.contents(cell, cx).into_any_element()],
            _ => Vec::new(),
        };
        v_flex()
            .gap_4()
            .child(heading(of.into(), &under.join(" · "), cx))
            .children(notes(kind))
            .when(!states.is_empty(), |body| body.child(self.states(states, inner, cx)))
            .child(self.form.clone())
            .child(self.plugin.clone())
            .children(more)
    }
}

/// What the settings are of, and what it belongs to.
fn heading(of: SharedString, under: &str, cx: &App) -> Div {
    let of = div().id("settings-of").role(Role::Heading).aria_label(of.clone()).truncate().font_semibold().child(of).test_support();
    let under = (!under.is_empty()).then(|| div().truncate().text_sm().text_color(cx.theme().muted_foreground).child(under.to_owned()));
    v_flex().child(of).children(under)
}

impl Render for Inspector {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let canvas = self.canvas.read(cx);
        if canvas.profile().is_none() {
            return div().into_any_element();
        }
        let (selected, offers) = (canvas.selected().map(|(item, cell)| (item, cell.clone())), canvas.offers().is_some());
        let (back, about) = (canvas.is_back_selected(), canvas.is_about());
        let says = |heading: &'static str, text: &'static str, cx: &App| v_flex().gap_1().child(div().font_semibold().child(heading)).child(div().text_sm().text_color(cx.theme().muted_foreground).child(text));
        let body = match &selected {
            _ if about => Some(v_flex().gap_4().child(heading("Profile settings".into(), "", cx)).child(self.form.clone())),
            _ if offers => None,
            Some((item, cell)) => Some(self.body(item, cell, cx)),
            None if back => Some(says("Back", "It goes back out of the folder.", cx)),
            None => Some(says("Not shown", "What is here doesn't work on this control.", cx)),
        };
        let remove = selected.map(|(_, cell)| {
            let what = match cells::subject(&cell)["kind"]["type"].as_str() {
                Some(FOLDER) => "Remove folder",
                Some("link") => "Remove link",
                Some(DIAL_SLOT) => "Remove dial",
                _ => "Remove action",
            };
            let remove = Button::new("remove").ghost().icon(lucide("trash-2")).label(what).on_click(cx.listener(|this, _, window, cx| this.canvas.update(cx, |canvas, cx| {
                canvas.focus(window, cx);
                canvas.remove(&Remove, window, cx);
            })));
            remove
        });
        let delete = about.then(|| {
            let last = self.known.profiles.len() <= 1;
            let delete = Button::new("delete-profile").ghost().icon(lucide("trash-2")).label("Delete profile").disabled(last);
            delete.when(last, |delete| delete.tooltip("The last profile can't be deleted")).on_click(cx.listener(|_, _, _, cx| cx.emit(DeleteProfile)))
        });
        let filled = body.is_some();
        parts::settings("inspector", "Settings of what is selected", body, &self.scroll, cx)
            // Out of a field, back to the canvas.
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    // While something is dragged, that is what ends.
                    if !cx.stop_active_drag(window) {
                        this.canvas.update(cx, |canvas, cx| canvas.focus(window, cx));
                    }
                    cx.stop_propagation();
                }
            }))
            .when(!filled, |panel| panel.child(self.add.clone()))
            .children(remove.or(delete).map(parts::below))
            .into_any_element()
    }
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.name.clone(), cx)
    }
}

/// Whether the engine can find an icon by it: a program, not a command with arguments.
fn has_icon(file: &str) -> bool {
    match () {
        _ if file.is_empty() => false,
        _ if cfg!(target_os = "macos") => file.trim_end_matches('/').to_lowercase().ends_with(".app"),
        _ if cfg!(target_os = "windows") => file.to_lowercase().ends_with(".exe") || file.starts_with("shell:AppsFolder\\"),
        _ => file.ends_with(".desktop") || file.chars().all(|c| c.is_ascii_alphanumeric() || "_./~+-".contains(c)),
    }
}

/// `kind`: of an item, or a step.
fn action_of<'a>(kind: &Value, actions: &'a Actions) -> Option<(&'a Provider, &'a Action)> {
    actions.find(kind["action_type"].as_str()?)
}

fn has_action(kind: &Value) -> bool {
    kind["type"] == KEY || kind["type"] == DIAL
}

/// The name of an action, or its id when nothing here has it.
fn name_of<'a>(kind: &'a Value, actions: &'a Actions) -> &'a str {
    match action_of(kind, actions) {
        Some((_, action)) => &action.label,
        None => kind["action_type"].as_str().filter(|id| !id.is_empty()).unwrap_or("No action"),
    }
}

fn steps(cell: &Value) -> &[Value] {
    cell["kind"]["actions"].as_array().map_or(&[], Vec::as_slice)
}

/// The looks of a key that has more than one.
fn states_of(cell: &Value) -> &[Value] {
    cell["kind"]["states"].as_array().filter(|states| cell["kind"]["type"] == KEY && states.len() > 1).map_or(&[], Vec::as_slice)
}

fn state_name(n: usize) -> String {
    format!("State {}", n + 1)
}

fn shows_titles(profile: &Value) -> bool {
    profile["show_labels"] == true
}

/// What the user has to know of an action, and whether it keeps the action from working.
fn notes(kind: &Value, actions: &Actions) -> Vec<(bool, SharedString)> {
    let Some((provider, action)) = action_of(kind, actions) else {
        let is_missing = kind["action_type"].as_str().is_some_and(|id| !id.is_empty());
        return is_missing.then(|| (true, "The plugin of this action isn't installed.".into())).into_iter().collect();
    };
    let disabled = action.disabled.as_ref().map(|why| (true, format!("Disabled by NerveDeck: {why}").into()));
    let setup = provider.needs_setup.then(|| (true, format!("{} needs setup before this action works.", provider.name).into()));
    disabled.into_iter().chain(setup).collect()
}

/// The action whose plugin's settings the selected item shows, if it has them.
fn canvas_target(canvas: &Entity<Canvas>, known: &Known, cx: &App) -> Option<Target> {
    let canvas = canvas.read(cx);
    let (_, cell) = canvas.selected().filter(|_| !canvas.is_about())?;
    let subject = cells::subject(cell);
    let kind = &subject["kind"];
    let (provider, action) = action_of(kind, &known.actions).filter(|_| has_action(kind))?;
    let has_page = provider.id != OWN && action.inputs.iter().any(|input| input.kind == InputKind::Page);
    has_page.then(|| Target { plugin: provider.id.clone(), action: action.id.clone(), item: subject["id"].as_str().unwrap_or_default().to_owned() })
}

/// The fields of an item: how it looks, and what it does.
fn rows(item: &Value, at: At, profile: &Value, known: &Known) -> Vec<Row> {
    let cell = cells::subject(item);
    let kind = &cell["kind"];
    let mut rows = Vec::new();
    if item["kind"]["type"] == DIAL_SLOT {
        let layout = cells::slot_layout(&item["kind"]);
        let choices = DIAL_LAYOUTS.map(|(id, name, _)| Choice { value: id.into(), label: name.into() }).to_vec();
        let hint = DIAL_LAYOUTS.iter().find(|(id, ..)| *id == layout).map_or("", |(.., hint)| hint).into();
        rows.push(Row { hint, ..row("layout", "Dial holds", Control::Segments { choices }, json!(layout)) });
    }
    let states = states_of(cell);
    // The first state is what the key itself has.
    let state = if at.state < states.len() { at.state } else { 0 };
    let looks = if state == 0 { cell } else { &states[state] };
    let of = if states.is_empty() { String::new() } else { format!(" of state {}", state + 1) };
    let action = action_of(kind, &known.actions).filter(|_| has_action(kind)).map(|(_, action)| action);
    let title = looks["label"].as_str().unwrap_or_default();
    // Without one of its own it goes by this.
    let instead = action.map_or_else(|| cells::name(item), |action| &action.label).to_owned();
    // A dial with several actions shows their icons.
    if kind["type"] != DIAL_SLOT {
        rows.push(row("icon", format!("Icon{of}"), Control::Icon, looks["icon"].clone()));
    }
    rows.push(row("title", format!("Title{of}"), line(instead), json!(title)));
    if let Some(action) = action {
        rows.extend(fields("inputs.", action, &kind["inputs"]));
    }
    if kind["type"] == DIAL {
        let number = |key: &str, name: &'static str, or: i64| Row { half: true, ..row(key, name, Control::Number, if kind[key].is_number() { kind[key].clone() } else { json!(or) }) };
        rows.extend([number("min", "Lowest", 0), number("max", "Highest", 100)]);
        rows.push(row("unit", "Unit", line(""), json!(kind["unit"].as_str().unwrap_or_default())));
    }
    if kind["type"] == "link" {
        // A device shows profiles of its own layout only.
        let others = known.profiles.iter().filter(|other| profile["id"] != *other.id && profile["type"].as_str().unwrap_or("grid") == other.layout);
        let others: Vec<_> = others.map(|other| Choice { value: other.id.clone(), label: profile_name(other.name.as_deref().unwrap_or_default()) }).collect();
        let to = kind["profile_id"].as_str().unwrap_or_default();
        let instead = match () {
            _ if !to.is_empty() => "A profile that isn't there",
            _ if others.is_empty() => "No other profile of this layout",
            _ => "Choose a profile",
        };
        rows.push(row("profile_id", "Opens", Control::Choice { groups: vec![(SharedString::default(), others)], instead: instead.into() }, json!(to)));
    }
    rows.push(row("show_title", "Show title", Control::Switch, json!(cell["show_title"].as_bool().unwrap_or(shows_titles(profile)))));
    rows
}

/// The fields of a step of a multi action, and what tells it from the others.
fn step_rows(item: &Value, at: usize, known: &Known) -> (String, Vec<Row>) {
    let steps = steps(item);
    let at = at.min(steps.len().saturating_sub(1));
    let Some(step) = steps.get(at).filter(|_| item["kind"]["type"] == "multi") else { return (String::new(), Vec::new()) };
    let id = step["action_type"].as_str().unwrap_or_default();
    let group = |(provider, actions): (&Provider, Vec<&Action>)| {
        let name = if provider.needs_setup { format!("{} (needs setup)", provider.name) } else { provider.name.clone() };
        (name.into(), actions.into_iter().map(|action| Choice { value: action.id.clone(), label: action.label.clone().into() }).collect())
    };
    let groups = known.actions.choices(KEY).map(group).collect();
    let instead = if id.is_empty() { "Choose an action" } else { name_of(step, &known.actions) }.to_owned();
    let mut rows = vec![row("step.action", "Action", Control::Choice { groups, instead: instead.into() }, json!(id))];
    if let Some((_, action)) = known.actions.find(id) {
        rows.extend(fields("step.inputs.", action, &step["inputs"]));
    }
    (format!("{at}/{}", step["cid"].as_str().unwrap_or_default()), rows)
}

/// The fields an action's settings have.
fn fields(before: &str, action: &Action, inputs: &Value) -> Vec<Row> {
    let inputs = action.filled_in(inputs);
    let field = |input: &nervedeck_core::actions::Input| {
        let value = inputs[&input.key].clone();
        let is_empty = value.is_null() || value == "";
        let text = match &value {
            Value::String(_) => value.clone(),
            Value::Null => json!(""),
            other => json!(other.to_string()),
        };
        let placeholder = SharedString::from(input.placeholder.clone().unwrap_or_default());
        let (control, value) = match input.kind {
            InputKind::Page => return None,
            InputKind::Readonly if is_empty => return None,
            InputKind::Readonly => (Control::Note, text),
            InputKind::Textarea => (Control::Lines { placeholder, tokens: input.placeholders }, text),
            InputKind::Checkbox => (Control::Switch, json!(value == true)),
            InputKind::Keybind => (Control::Shortcut, text),
            InputKind::Combobox => (Control::App { placeholder }, if is_empty { json!("") } else { value }),
            InputKind::Select => {
                let choices = input.options.iter().map(|choice| Choice { value: choice.value.clone(), label: choice.label.clone().into() }).collect();
                let instead = text.as_str().filter(|text| !text.is_empty()).unwrap_or("Choose").to_owned();
                (Control::Choice { groups: vec![(SharedString::default(), choices)], instead: instead.into() }, text)
            }
            InputKind::Text | InputKind::File | InputKind::Unknown => (Control::Text { placeholder, tokens: input.placeholders, offers: Vec::new(), suggest: Suggest::OpenApps }, text),
        };
        Some(row(format!("{before}{}", input.key), input.label.clone(), control, value))
    };
    action.inputs.iter().filter(|input| input.is_shown(&inputs)).filter_map(field).collect()
}

/// Set what the field `key` stands for. `shown`: whether the profile shows titles.
fn put(item: &mut Value, key: &str, value: Value, at: At, shown: bool, actions: &Actions) {
    if key == "layout" {
        return cells::set_layout(item, value.as_str().unwrap_or("single"));
    }
    let cell = cells::subject_mut(item);
    if let Some(field) = key.strip_prefix("step.") {
        let at = at.step.min(steps(cell).len().saturating_sub(1));
        let Some(step) = cell["kind"]["actions"].as_array_mut().and_then(|steps| steps.get_mut(at)) else { return };
        return match field.strip_prefix("inputs.") {
            Some(input) => set_input(step, input, value, actions),
            None => {
                let cid = step["cid"].as_str().map_or_else(cells::step_id, str::to_owned);
                if let Some((_, action)) = value.as_str().and_then(|id| actions.find(id)) {
                    *step = action.step(&cid);
                }
            }
        };
    }
    if let Some(input) = key.strip_prefix("inputs.") {
        return set_input(&mut cell["kind"], input, value, actions);
    }
    match key {
        "title" | "icon" => {
            let field = if key == "title" { "label" } else { "icon" };
            let states = states_of(cell).len();
            let state = if at.state < states { at.state } else { 0 };
            if states > 0 {
                cell["kind"]["states"][state][field] = value.clone();
            }
            if state == 0 {
                cell[field] = value;
            }
        }
        // Without its own word it goes with the profile.
        "show_title" => cell["show_title"] = if value == shown { Value::Null } else { value },
        "unit" => cell["kind"]["unit"] = if value == "" { Value::Null } else { value },
        "min" | "max" | "profile_id" => cell["kind"][key] = value,
        _ => log::error!("There is no field {key}"),
    }
}

/// The first change of an action's settings also writes down what its other fields showed.
fn set_input(kind: &mut Value, input: &str, value: Value, actions: &Actions) {
    let mut inputs = action_of(kind, actions).map_or_else(|| kind["inputs"].clone(), |(_, action)| action.filled_in(&kind["inputs"]));
    if kind["action_type"] == "launch" && input == "path" {
        // Some apps only start in a folder of their own.
        inputs["cwd"] = value["working_dir"].clone();
    }
    inputs[input] = value;
    kind["inputs"] = inputs;
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    // Not all of it: GPUI has a `test` too.
    #[cfg(target_os = "linux")]
    use super::has_icon;
    use super::{notes, put, rows, step_rows, Actions, At, Control, Known, ProfileEntry, CUSTOM};

    fn known() -> Known {
        let fade = json!({ "id": "fade", "label": "Fade", "type": "key", "inputs": [{ "key": "", "type": "plugin_settings" }] });
        let glow = json!({ "id": "glow", "label": "Glow", "type": "key", "disabled": "too bright" });
        let catalog = json!({ "plugins": [{ "manifest": { "id": "lights", "name": "Lights", "setup_required": true }, "actions": { "actions": [fade, glow] } }] });
        let other = |id: &str, layout: &str| ProfileEntry { id: id.into(), name: Some(id.into()), layout: layout.into(), ..serde_json::from_value(json!({ "id": "", "type": "", "tags": [] })).unwrap() };
        Known { actions: Actions::new(&catalog).into(), profiles: vec![other("p", "grid"), other("q", "grid"), other("ring", "radial")], ..Default::default() }
    }

    fn profile() -> Value {
        json!({ "id": "p", "type": "grid", "show_labels": true })
    }

    fn key(action: &str, inputs: Value) -> Value {
        json!({ "id": "k", "label": "K", "icon": null, "kind": { "type": "key", "action_type": action, "inputs": inputs } })
    }

    /// The fields by key, with what each shows. All but the icon.
    fn shown(item: &Value, at: At) -> Vec<(String, Value)> {
        rows(item, at, &profile(), &known()).into_iter().filter(|row| row.key != "icon").map(|row| (row.key, row.value)).collect()
    }

    fn is(fields: &[(&str, Value)]) -> Vec<(String, Value)> {
        fields.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
    }

    #[test]
    fn an_action_shows_the_fields_it_uses_now() {
        let first = if cfg!(target_os = "macos") { "cmd c" } else { "ctrl c" };
        let preset = key("keybind", json!({}));
        assert_eq!(shown(&preset, At::default()), is(&[("title", json!("K")), ("inputs.preset", json!(first)), ("show_title", json!(true))]), "what isn't set is what it starts with");
        let own = key("keybind", json!({ "preset": CUSTOM, "keys": "ctrl k" }));
        assert_eq!(shown(&own, At::default())[1..3], is(&[("inputs.preset", json!(CUSTOM)), ("inputs.keys", json!("ctrl k"))]));
        assert_eq!(shown(&key("fade", json!({})), At::default()).len(), 2, "the plugin has a page for its settings");
        assert_eq!(shown(&key("unknown", json!({ "x": 1 })), At::default()).len(), 2);

        let link = json!({ "id": "l", "label": "", "show_title": false, "kind": { "type": "link", "profile_id": "q" } });
        let rows = rows(&link, At::default(), &profile(), &known());
        let Control::Choice { groups, .. } = &rows[2].control else { panic!("{rows:?}") };
        assert_eq!(groups[0].1.iter().map(|choice| &*choice.value).collect::<Vec<_>>(), ["q"], "of its layout, and not itself");
        assert_eq!((&rows[2].value, &rows[3].value), (&json!("q"), &json!(false)));
    }

    #[test]
    fn a_field_changes_only_what_it_stands_for() {
        let actions = known().actions;
        let mut item = key("launch", json!({ "path": "a", "extra": [1] }));
        let set = |item: &mut Value, key: &str, value: Value| put(item, key, value, At::default(), true, &actions);
        set(&mut item, "title", json!("New"));
        set(&mut item, "inputs.args", json!("--x"));
        assert_eq!(item, json!({ "id": "k", "label": "New", "icon": null, "kind": { "type": "key", "action_type": "launch", "inputs": { "path": "a", "extra": [1], "args": "--x" } } }));
        set(&mut item, "show_title", json!(false));
        assert_eq!(item["show_title"], false);
        set(&mut item, "show_title", json!(true));
        assert_eq!(item["show_title"], Value::Null, "like the profile, whatever that will be");

        let mut item = key("seek-forward", json!({}));
        set(&mut item, "inputs.custom", json!("7"));
        assert_eq!(item["kind"]["inputs"], json!({ "preset": "10", "custom": "7" }), "with what the other fields showed");

        let turn = json!({ "id": "d", "label": "D", "icon": null, "kind": { "type": "dial", "action_type": "volume-dial", "inputs": {} } });
        let mut dial = json!({ "id": "s", "label": "", "kind": { "type": "dial_slot", "layout": "single", "slices": [turn] } });
        assert_eq!(shown(&dial, At::default()).iter().map(|(key, _)| &**key).collect::<Vec<_>>(), ["layout", "title", "inputs.step", "min", "max", "unit", "show_title"]);
        set(&mut dial, "max", json!(5));
        set(&mut dial, "unit", json!(""));
        let inner = &dial["kind"]["slices"][0]["kind"];
        assert_eq!((&inner["max"], &inner["unit"], &dial["kind"]["max"]), (&json!(5), &Value::Null, &Value::Null));
        set(&mut dial, "layout", json!("stack"));
        assert_eq!(shown(&dial, At::default()).iter().map(|(key, _)| &**key).collect::<Vec<_>>(), ["layout", "title", "show_title"], "its actions are inside now");
    }

    #[test]
    fn each_state_has_its_title_and_icon() {
        let actions = known().actions;
        let mut item = key("fade", json!({}));
        item["kind"]["states"] = json!([{ "label": "old", "icon": "a" }, { "label": "Two", "icon": "b" }]);
        let (first, second) = (At::default(), At { state: 1, ..At::default() });
        assert_eq!([first, second].map(|at| shown(&item, at)[0].1.clone()), ["K", "Two"], "the first is what the key has");
        put(&mut item, "title", json!("One"), first, true, &actions);
        put(&mut item, "title", json!("2"), second, true, &actions);
        assert_eq!((&item["label"], &item["kind"]["states"]), (&json!("One"), &json!([{ "label": "One", "icon": "a" }, { "label": "2", "icon": "b" }])));
        put(&mut item, "icon", json!("c"), first, true, &actions);
        put(&mut item, "icon", Value::Null, second, true, &actions);
        assert_eq!((&item["icon"], &item["kind"]["states"]), (&json!("c"), &json!([{ "label": "One", "icon": "c" }, { "label": "2", "icon": null }])));
        let icon = |at: At| rows(&item, at, &profile(), &known()).into_iter().find(|row| row.key == "icon").map(|row| (row.label.to_string(), row.value));
        assert_eq!([first, second].map(icon), [Some(("Icon of state 1".to_owned(), json!("c"))), Some(("Icon of state 2".to_owned(), Value::Null))]);
        let gone = At { state: 7, ..At::default() };
        assert_eq!(icon(gone), icon(first), "it has fewer now");
    }

    #[test]
    fn a_step_gets_another_action_and_keeps_its_id() {
        let known = known();
        let step = |cid: &str, action: &str| json!({ "cid": cid, "action_type": action, "inputs": {} });
        let mut item = json!({ "id": "m", "label": "", "kind": { "type": "multi", "actions": [step("1", "lock"), step("2", "delay")] } });
        let at = At { step: 1, ..At::default() };
        let (of, rows) = step_rows(&item, 1, &known);
        assert_eq!((&*of, rows.iter().map(|row| &*row.key).collect::<Vec<_>>()), ("1/2", vec!["step.action", "step.inputs.ms"]));
        put(&mut item, "step.inputs.ms", json!("9"), at, true, &known.actions);
        assert_eq!(item["kind"]["actions"], json!([step("1", "lock"), { "cid": "2", "action_type": "delay", "inputs": { "ms": "9" } }]));
        put(&mut item, "step.action", json!("run"), at, true, &known.actions);
        assert_eq!((&item["kind"]["actions"][1]["cid"], &item["kind"]["actions"][1]["action_type"]), (&json!("2"), &json!("run")));
        assert_eq!(step_rows(&item, 9, &known).0, "1/2", "the last one, when there are fewer now");
        assert_eq!(step_rows(&key("lock", json!({})), 0, &known).1, []);
        let Control::Choice { groups, .. } = &rows[0].control else { panic!("{rows:?}") };
        assert_eq!((&*groups[1].0, &*groups[1].1[0].value, groups[1].1.len()), ("Lights (needs setup)", "fade", 1), "not one that is disabled");
    }

    #[test]
    fn what_keeps_an_action_from_working_is_said() {
        let actions = known().actions;
        let said = |action: &str| notes(&json!({ "action_type": action }), &actions).into_iter().map(|(bad, text)| (bad, text.to_string())).collect::<Vec<_>>();
        assert_eq!(said("lock"), []);
        assert_eq!(said("glow")[0], (true, "Disabled by NerveDeck: too bright".to_owned()));
        assert_eq!(said("fade"), [(true, "Lights needs setup before this action works.".to_owned())], "its own settings are under the fields");
        assert_eq!(said("gone")[0].1, "The plugin of this action isn't installed.");
        assert_eq!(said(""), []);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn an_icon_is_looked_for_by_a_program_only() {
        assert_eq!(["firefox", "/usr/bin/gimp", "/usr/share/applications/My App.desktop", "", "ls -l", "echo $HOME"].map(has_icon), [true, true, true, false, false, false]);
    }
}
