//! The plugins: the store, those that are installed, and the open one with its readme, its actions and its log.

use std::collections::HashMap;

use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::text::{MarkdownExtensions, TextView};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{CommunityPlugin, RegistryPlugin, Request};
use serde_json::Value;

use crate::engine::ask;
use crate::tile::lucide;
use crate::{files, icons, parts};

mod known;
mod store;
use known::{Installed, Picture, Plugin};
use store::{Offers, Store, STORE};

pub fn init(cx: &mut App) {
    store::init(cx);
}

/// The parts of a plugin's page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Part {
    Readme,
    Actions,
    Log,
}

const PARTS: [(Part, &str); 3] = [(Part::Readme, "Overview"), (Part::Actions, "Actions"), (Part::Log, "Log")];

/// So many of the last lines of a log are shown.
const LOG_LINES: usize = 500;

/// What the engine is doing with a plugin.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Doing {
    Starting,
    Stopping,
    Removing,
    Installing,
}

impl Doing {
    /// That it failed.
    fn fails(self) -> &'static str {
        match self {
            Self::Starting => "can't be started",
            Self::Stopping => "can't be stopped",
            Self::Removing => "can't be removed",
            Self::Installing => "can't be installed",
        }
    }
}

pub struct Plugins {
    /// None until the page is seen for the first time.
    installed: Option<Vec<Installed>>,
    /// How each runs: "running", "stopped", "crashed" or "outdated".
    runs: HashMap<String, String>,
    /// What the registry has, and the community. That is read when its page is first seen.
    offers: Offers<RegistryPlugin>,
    community: Offers<CommunityPlugin>,
    /// The page of the store that is shown while no plugin is open.
    store: Store,
    search: Entity<InputState>,
    /// Only plugins of this kind.
    kind: Option<String>,
    /// The ids of the plugins on that page, and of those there is a newer version of.
    found: Vec<String>,
    updates: Vec<String>,
    /// The card the keyboard is on.
    on: usize,
    grid: FocusHandle,
    cards: UniformListScrollHandle,
    /// The id of the plugin the page shows, and whether it was opened from the store.
    open: Option<String>,
    is_from_store: bool,
    part: Part,
    /// Of the open plugin. None: on its way.
    readme: Option<Result<SharedString, String>>,
    log: Option<Result<SharedString, String>>,
    /// How often something was asked for. Only the answer to the last time counts.
    asked: usize,
    read: usize,
    doing: HashMap<String, Doing>,
    /// It is done with these. That shows with the next list.
    done: Vec<String>,
    on_screen: bool,
    /// The user makes plugins: they can be installed from a file or a folder.
    is_developer: bool,
    is_adding: bool,
    /// The list at the left, and the page of a plugin.
    keys: FocusHandle,
    inside: FocusHandle,
    scroll: ScrollHandle,
    page: ScrollHandle,
    facts: ScrollHandle,
}

impl Plugins {

    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search plugins"));
        cx.subscribe_in(&search, window, |this, _, event: &InputEvent, window, cx| match event {
            InputEvent::Change => this.start_over(cx),
            InputEvent::PressEnter { .. } => {
                if let Some(id) = this.found.first().cloned() {
                    this.enter(id, window, cx);
                }
            }
            _ => {}
        })
        .detach();
        Self {
            installed: None,
            runs: HashMap::new(),
            offers: Offers::Unknown,
            community: Offers::Unknown,
            store: Store::Discover,
            search,
            kind: None,
            found: Vec::new(),
            updates: Vec::new(),
            on: 0,
            grid: cx.focus_handle(),
            cards: UniformListScrollHandle::new(),
            open: None,
            is_from_store: false,
            part: Part::Readme,
            readme: None,
            log: None,
            asked: 0,
            read: 0,
            doing: HashMap::new(),
            done: Vec::new(),
            on_screen: false,
            is_developer: false,
            is_adding: false,
            keys: cx.focus_handle(),
            inside: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            page: ScrollHandle::new(),
            facts: ScrollHandle::new(),
        }
    }

    pub fn set_on_screen(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.on_screen = on;
        if on && self.installed.is_none() {
            self.load(window, cx);
            self.look_up(Store::Discover, window, cx);
        }
    }

    pub fn set_developer(&mut self, is: bool, cx: &mut Context<Self>) {
        self.is_developer = is;
        cx.notify();
    }

    /// Plugins came, went or changed. Before the page was seen nobody needs to know.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.installed.is_some() {
            self.load(window, cx);
        }
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (catalog, runs) = (ask::<String>(Request::GetPlugins {}, cx), ask::<HashMap<String, String>>(Request::GetPluginStatuses {}, cx));
        self.asked += 1;
        let number = self.asked;
        cx.spawn_in(window, async move |this, cx| {
            let answers = async { Ok::<_, String>((serde_json::from_str::<Value>(&catalog.await?).map_err(|e| e.to_string())?, runs.await?)) };
            let answers = answers.await;
            this.update_in(cx, |this, window, cx| match answers {
                Ok((catalog, runs)) if number == this.asked => {
                    this.runs = runs;
                    this.take(known::installed(&catalog), window, cx);
                }
                Ok(_) => {}
                Err(e) => {
                    this.settle();
                    failed(format!("The plugins can't be read: {e}"), window, cx);
                }
            })
        })
        .detach();
    }

    /// What the engine is done with no longer shows as under way.
    fn settle(&mut self) {
        for id in self.done.drain(..) {
            self.doing.remove(&id);
        }
    }

    fn take(&mut self, installed: Vec<Installed>, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.plugin();
        self.installed = Some(installed);
        self.settle();
        let now = self.plugin();
        // What the store has is still there without being installed.
        if now.is_none() {
            self.open = None;
        } else if now != before {
            self.fetch(window, cx);
        }
        self.fill(cx);
    }

    /// The engine says how the plugins run now.
    pub fn set_runs(&mut self, runs: &Value, window: &mut Window, cx: &mut Context<Self>) {
        self.runs = serde_json::from_value(runs.clone()).unwrap_or_default();
        // It wrote something as it started or ended.
        if self.on_screen && self.part == Part::Log {
            self.fetch_log(window, cx);
        }
        cx.notify();
    }

    fn ids(&self) -> Vec<String> {
        self.installed.iter().flatten().map(|plugin| plugin.id.clone()).collect()
    }

    fn find(&self, id: &str) -> Option<Plugin> {
        let installed = self.installed.iter().flatten().find(|plugin| plugin.id == id).cloned();
        let offer = self.offers.all().iter().find(|offer| offer.id == id).cloned();
        let community = self.community.all().iter().find(|plugin| plugin.id == id).cloned();
        (installed.is_some() || offer.is_some() || community.is_some()).then_some(Plugin { installed, offer, community })
    }

    /// The open one.
    fn plugin(&self) -> Option<Plugin> {
        self.find(self.open.as_deref()?)
    }

    /// Show the plugin with this id.
    pub fn choose(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.is_from_store = false;
        if self.open.as_ref() != Some(&id) {
            self.open = Some(id);
            self.part = Part::Readme;
            self.page.set_offset(Point::default());
            self.facts.set_offset(Point::default());
            self.fetch(window, cx);
        }
        cx.notify();
    }

    fn turn(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        self.part = part;
        self.page.set_offset(Point::default());
        if part == Part::Log {
            self.fetch_log(window, cx);
        }
        cx.notify();
    }

    /// What there is to read of the open plugin.
    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read += 1;
        (self.readme, self.log) = (None, None);
        let Some(plugin) = self.plugin() else { return };
        let own = plugin.installed.as_ref().map(|plugin| ask::<String>(Request::GetPluginReadme { plugin_id: plugin.id.clone() }, cx));
        let (number, url) = (self.read, plugin.offer.and_then(|offer| offer.readme_url));
        cx.spawn_in(window, async move |this, cx| {
            let own = match own {
                Some(own) => own.await,
                None => Ok(String::new()),
            };
            let readme = match (own, url) {
                (Ok(own), Some(url)) if own.trim().is_empty() => cx.update(|_, cx| ask::<String>(Request::FetchRegistryReadme { url }, cx))?.await,
                (own, _) => own,
            };
            this.update(cx, |this, cx| {
                if number == this.read {
                    this.readme = Some(readme.map(SharedString::from));
                    cx.notify();
                }
            })
        })
        .detach();
        if self.part == Part::Log {
            self.fetch_log(window, cx);
        }
    }

    fn fetch_log(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plugin) = self.plugin() else { return };
        let (number, log) = (self.read, ask::<String>(Request::GetPluginLog { plugin_id: plugin.id().to_owned() }, cx));
        cx.spawn_in(window, async move |this, cx| {
            let log = log.await;
            this.update(cx, |this, cx| {
                if number == this.read {
                    this.log = Some(log.map(|log| SharedString::from(log.trim_end().to_owned())));
                    // The newest is at the end.
                    this.page.scroll_to_bottom();
                    cx.notify();
                }
            })
        })
        .detach();
    }

    /// Have the engine do this with plugins, one after the other, and show that it does.
    fn act(&mut self, doing: Doing, mut what: Vec<(String, Request)>, window: &mut Window, cx: &mut Context<Self>) {
        what.retain(|(id, _)| !self.doing.contains_key(id));
        self.doing.extend(what.iter().map(|(id, _)| (id.clone(), doing)));
        cx.spawn_in(window, async move |this, cx| -> Result<()> {
            for (id, request) in what {
                let done = cx.update(|_, cx| ask::<Value>(request, cx))?.await;
                this.update_in(cx, |this, window, cx| {
                    if let Err(e) = done {
                        let name = this.find(&id).map_or_else(|| id.clone(), |plugin| plugin.name().to_owned());
                        failed(format!("{name} {}: {e}", doing.fails()), window, cx);
                    }
                    if matches!(doing, Doing::Installing | Doing::Removing) {
                        // It may have come with others.
                        icons::forget(&format!("plugins/{id}/"), cx);
                    }
                    this.done.push(id);
                    this.load(window, cx);
                })?;
            }
            Ok(())
        })
        .detach_and_log_err(cx);
        cx.notify();
    }

    /// Install a package, or use a folder where it is, and show the plugin.
    fn add(&mut self, folder: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.is_adding = true;
        cx.spawn_in(window, async move |this, cx| {
            let added = async {
                let Some(path) = (if folder { files::folder(cx).await } else { files::open(cx).await })? else { return Ok(None) };
                let request = match folder {
                    true => Request::LoadUnpackedPlugin { path },
                    false => Request::InstallPlugin { bundle_path: path.to_string_lossy().into_owned() },
                };
                let entry = cx.update(|_, cx| ask::<String>(request, cx)).map_err(|e| e.to_string())?.await?;
                let entry: Value = serde_json::from_str(&entry).map_err(|e| e.to_string())?;
                // Its icons are named after its folder.
                let folder = entry["dir"].as_str().and_then(|dir| std::path::Path::new(dir).file_name()?.to_str());
                Ok::<_, String>(entry["manifest"]["id"].as_str().map(|id| (id.to_owned(), folder.unwrap_or(id).to_owned())))
            };
            let added = added.await;
            this.update_in(cx, |this, window, cx| {
                this.is_adding = false;
                match added {
                    Ok(Some((id, folder))) => {
                        icons::forget(&format!("plugins/{folder}/"), cx);
                        this.choose(id, window, cx);
                        this.load(window, cx);
                    }
                    Ok(None) => {}
                    Err(e) => failed(format!("The plugin can't be installed: {e}"), window, cx),
                }
                cx.notify();
            })
        })
        .detach();
        cx.notify();
    }

    fn ask_to_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plugin) = self.plugin() else { return };
        let unpacked = plugin.installed.as_ref().is_some_and(|plugin| plugin.unpacked);
        let what = if unpacked { "Its actions stop working until you load it again. Its folder stays as it is." } else { "Its actions stop working until you install it again." };
        let (this, title, id) = (cx.weak_entity(), format!("Remove “{}”?", plugin.name()), plugin.id().to_owned());
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id) = (this.clone(), id.clone());
            alert.title(title.clone()).description(what).ok_text("Remove").ok_variant(ButtonVariant::Danger).show_cancel(true).on_ok(move |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    // The dialog gives it back only when it has faded out.
                    this.keys.focus(window, cx);
                    this.act(Doing::Removing, vec![(id.clone(), Request::RemovePlugin { id: id.clone() })], window, cx);
                });
                true
            })
        });
    }

    /// The arrow keys, Home and End go through the list: the store, then what is installed.
    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let mut ids = self.ids();
        let installed = ids.iter().position(|id| Some(id) == self.open.as_ref()).map(|at| at + STORE.len());
        let at = installed.or_else(|| STORE.iter().position(|(store, ..)| *store == self.store));
        let Some(to) = parts::step(&event.keystroke, at, STORE.len() + ids.len()) else { return };
        match to.checked_sub(STORE.len()) {
            Some(plugin) => {
                // The heading is a line too.
                self.scroll.scroll_to_item(to + 1);
                self.choose(ids.swap_remove(plugin), window, cx);
            }
            None => {
                self.scroll.scroll_to_item(to);
                self.visit(STORE[to].0, window, cx);
            }
        }
        cx.stop_propagation();
    }

    /// How it runs, if that is not as it should be. That it doesn't run is fine: it starts when it is needed.
    fn trouble(&self, id: &str) -> Option<&'static str> {
        match self.runs.get(id).map(String::as_str) {
            Some("crashed") => Some("Crashed"),
            Some("outdated") => Some("Too old"),
            _ => None,
        }
    }

    fn entry(&self, plugin: &Installed, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.open.as_deref() == Some(&plugin.id);
        let danger = cx.theme().danger;
        let trouble = self.trouble(&plugin.id);
        let says = [Some(&*plugin.name), trouble].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let id = plugin.id.clone();
        parts::entry(parts::line(on, focused, cx), SharedString::from(format!("plugin-{id}")), says, on, cx)
            .child(icons::icon(plugin.icon.as_deref(), "puzzle", px(16.), cx))
            .child(div().flex_1().min_w_0().truncate().child(plugin.name.clone()))
            .children(trouble.map(|trouble| div().flex_shrink_0().text_xs().font_normal().text_color(danger).child(trouble)))
            .on_click(cx.listener(move |this, _, window, cx| this.choose(id.clone(), window, cx)))
            .test_support()
            .into_any_element()
    }

    /// A page of the store in the list. `inside`: the open plugin isn't in the list itself.
    fn store_entry(&self, (store, name, icon): (Store, &'static str, &'static str), inside: bool, focused: bool, cx: &mut Context<Self>) -> AnyElement {
        let (on, muted) = (inside && self.store == store, cx.theme().muted_foreground);
        let count = Some(self.updates.len()).filter(|count| store == Store::Updates && *count > 0);
        let says = count.map_or_else(|| name.to_owned(), |count| format!("{name}, {count}"));
        parts::entry(parts::line(on, focused, cx), name, says, on, cx)
            .child(lucide(icon).size_4().flex_shrink_0())
            .child(div().flex_1().min_w_0().truncate().child(name))
            .children(count.map(|count| div().flex_shrink_0().text_xs().text_color(muted).child(count.to_string())))
            .on_click(cx.listener(move |this, _, window, cx| this.visit(store, window, cx)))
            .test_support()
            .into_any_element()
    }

    fn list(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.keys.is_focused(window) && window.last_input_was_keyboard();
        let inside = self.plugin().is_none_or(|plugin| plugin.installed.is_none());
        let store = STORE.map(|entry| self.store_entry(entry, inside, focused, cx));
        let installed: Vec<_> = self.installed.iter().flatten().map(|plugin| self.entry(plugin, focused, cx)).collect();
        let plugins = v_flex()
            .id("plugins")
            .role(Role::ListBox)
            .aria_label("Plugins")
            .track_focus(&self.keys)
            .tab_index(0)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .p_3()
            .gap_1()
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .children(store)
            .children((!installed.is_empty() || self.is_developer).then(|| self.heading(cx)))
            .children(installed);
        parts::list(cx).child(div().relative().flex_1().min_h_0().child(plugins).vertical_scrollbar(&self.scroll))
    }

    /// Above those that are installed. Who makes plugins can add their own there.
    fn heading(&self, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let add = self.is_developer.then(|| {
            let add = Button::new("add-plugin").ghost().xsmall().icon(lucide("plus")).accessibility_label("Add a plugin of your own").tooltip("Add a plugin of your own").loading(self.is_adding).disabled(self.is_adding);
            add.dropdown_menu(move |menu, _, _| {
                let way = |name: &'static str, icon: &str, folder: bool| {
                    let this = this.clone();
                    PopupMenuItem::new(name).icon(lucide(icon)).on_click(move |_, window, cx| drop(this.update(cx, |this, cx| this.add(folder, window, cx))))
                };
                menu.item(way("Install a package…", "package", false)).item(way("Load a folder…", "folder-open", true))
            })
        });
        parts::group("Installed", false, cx).justify_between().children(add)
    }

    /// Start or stop.
    fn run(&self, plugin: &Plugin, cx: &mut Context<Self>) -> Button {
        let (id, doing) = (plugin.id().to_owned(), self.doing.get(plugin.id()).copied());
        let runs = self.runs.get(&id).is_some_and(|run| run == "running");
        let button = if runs { Button::new("stop").icon(lucide("square")).label("Stop") } else { Button::new("start").icon(lucide("play")).label("Start") };
        button.outline().small().loading(matches!(doing, Some(Doing::Starting | Doing::Stopping))).disabled(doing.is_some()).on_click(cx.listener(move |this, _, window, cx| match runs {
            true => this.act(Doing::Stopping, vec![(id.clone(), Request::StopPluginProcess { id: id.clone() })], window, cx),
            false => this.act(Doing::Starting, vec![(id.clone(), Request::RestartPluginProcess { id: id.clone() })], window, cx),
        }))
    }

    fn middle(&self, plugin: &Plugin, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let name = SharedString::from(plugin.name().to_owned());
        let title = div().id("open-plugin").role(Role::Heading).aria_label(name.clone()).flex_1().min_w_0().truncate().font_semibold().child(name).test_support();
        let back = Button::new("back").ghost().small().icon(lucide("arrow-left")).accessibility_label("Back").tooltip("Back").on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)));
        let get = (plugin.installed.is_none() || plugin.update().is_some()).then(|| self.get_button(plugin, "get".into(), true, cx));
        let bar = parts::bar(cx).children(self.is_from_store.then_some(back)).child(title).children(plugin.installed.is_some().then(|| self.run(plugin, cx))).children(get);
        let about = div().flex_1().min_w_0().text_sm().text_color(muted).line_clamp(3).text_ellipsis().child(plugin.summary().to_owned());
        let head = h_flex().flex_shrink_0().p_6().pb_4().gap_4().child(picture(plugin, px(56.), cx)).child(about);
        let parts = self.parts(plugin);
        let at = parts.iter().position(|(part, _)| *part == self.part).unwrap_or_default();
        let several = parts.len() > 1;
        let tabs = TabBar::new("parts").segmented().small().selected_index(at).children(parts.iter().map(|(_, name)| Tab::new().label(*name)));
        let tabs = tabs.on_click(cx.listener(move |this, at: &usize, window, cx| this.turn(parts[*at].0, window, cx)));
        let what = match self.part {
            Part::Readme => self.readme(plugin.installed.is_none() && plugin.offer.is_none(), cx).into_any_element(),
            Part::Actions => actions(plugin, cx).into_any_element(),
            Part::Log => self.log(cx).into_any_element(),
        };
        let page = div().id("part").size_full().px_6().pb_6().track_scroll(&self.page).overflow_y_scroll().child(what);
        let copy = (self.part == Part::Log).then(|| {
            let log = self.log.clone().and_then(Result::ok).unwrap_or_default();
            Button::new("copy-log").ghost().small().icon(lucide("copy")).label("Copy").disabled(log.is_empty()).on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(log.to_string())))
        });
        v_flex()
            .track_focus(&self.inside)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.is_from_store && event.keystroke.key == "escape" {
                    this.go_back(window, cx);
                    cx.stop_propagation();
                }
            }))
            .flex_1()
            .min_w_0()
            .h_full()
            .child(bar)
            .child(head)
            .child(h_flex().flex_shrink_0().px_6().pb_4().justify_between().children(several.then_some(tabs)).children(copy))
            .child(div().relative().flex_1().min_h_0().child(page).vertical_scrollbar(&self.page))
    }

    /// Those there is something in.
    fn parts(&self, plugin: &Plugin) -> Vec<(Part, &'static str)> {
        PARTS.into_iter().filter(|(part, _)| *part == Part::Readme || plugin.installed.is_some()).collect()
    }

    /// `is_foreign`: it is only known from the community's list.
    fn readme(&self, is_foreign: bool, cx: &App) -> Div {
        let quiet = |text: String| div().text_sm().text_color(cx.theme().muted_foreground).child(text);
        match &self.readme {
            None => div(),
            Some(Err(e)) => quiet(format!("The readme can't be read: {e}")),
            Some(Ok(text)) if text.trim().is_empty() && is_foreign => quiet("There is more about it where its source code is.".into()),
            Some(Ok(text)) if text.trim().is_empty() => quiet("This plugin has no readme.".into()),
            // Whoever made the plugin wrote it: it can only show text, and lead to the web.
            Some(Ok(text)) => {
                let text = TextView::markdown("readme", text.clone()).markdown_extensions(MarkdownExtensions::default().raw_html(false)).selectable(true);
                let text = text.link(|link, _| is_web(&link.url).then(|| link.clone())).image_source(|_| ImageSource::Custom(std::sync::Arc::new(|_, _| None)));
                div().max_w(px(720.)).text_sm().child(text)
            }
        }
    }

    fn log(&self, cx: &App) -> Div {
        let muted = cx.theme().muted_foreground;
        let (text, quiet) = match &self.log {
            None => (SharedString::default(), true),
            Some(Err(e)) => (format!("The log can't be read: {e}").into(), true),
            Some(Ok(log)) if log.is_empty() => ("Nothing yet.".into(), true),
            Some(Ok(log)) => (last_lines(log, LOG_LINES).to_owned().into(), false),
        };
        div().when(quiet, |log| log.text_sm().text_color(muted)).when(!quiet, |log| log.text_xs().font_family(cx.theme().mono_font_family.clone())).child(text)
    }

    /// What there is to know of it, and the way to be rid of it.
    fn side(&self, plugin: &Plugin, cx: &mut Context<Self>) -> impl IntoElement {
        let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
        let run = match self.runs.get(plugin.id()).map(String::as_str) {
            _ if plugin.installed.is_none() => None,
            Some("running") => Some("Running"),
            Some("crashed") => Some("Crashed"),
            Some("outdated") => Some("Too old for this NerveDeck"),
            _ => Some("Not running"),
        };
        let facts = [("Status", run.map(str::to_owned)), ("Version", plugin.version().map(str::to_owned)), ("Made by", Some(plugin.author().to_owned()).filter(|author| !author.is_empty()))];
        let facts = facts.into_iter().filter_map(|(name, is)| Some((name, is?))).enumerate().map(|(n, (name, is))| {
            let line = h_flex().h_9().gap_4().justify_between().text_sm().when(n > 0, |line| line.border_t_1().border_color(border));
            let line = line.id(name).role(Role::Group).aria_label(format!("{name}: {is}"));
            line.child(div().flex_shrink_0().text_color(muted).child(name)).child(div().min_w_0().truncate().child(is)).test_support()
        });
        let quiet = |text: &'static str| div().text_xs().text_color(muted).child(text);
        let rests = (run == Some("Not running")).then(|| quiet("It starts by itself when something of it is used."));
        let unpacked = plugin.installed.as_ref().is_some_and(|plugin| plugin.unpacked).then(|| quiet("It runs from the folder it was loaded from."));
        let source = plugin.source().map(str::to_owned).map(|url| {
            let source = Button::new("source").outline().small().icon(lucide("external-link")).label("Source code");
            h_flex().child(source.on_click(move |_, _, cx| drop(ask::<()>(Request::OpenExternal { url: url.clone() }, cx))))
        });
        let body = v_flex().gap_4().child(v_flex().children(facts.collect::<Vec<_>>())).children(rests).children(unpacked).children(source);
        let doing = self.doing.get(plugin.id()).copied();
        let remove = plugin.installed.is_some().then(|| {
            let remove = Button::new("remove").ghost().icon(lucide("trash-2")).label("Remove plugin").loading(doing == Some(Doing::Removing)).disabled(doing.is_some());
            parts::below(remove.on_click(cx.listener(|this, _, window, cx| this.ask_to_remove(window, cx))))
        });
        parts::settings("plugin-facts", "About the plugin", Some(body), &self.facts, cx).children(remove)
    }
}

impl Render for Plugins {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = h_flex().size_full().items_start().child(self.list(window, cx));
        match self.plugin() {
            Some(plugin) => page.child(self.middle(&plugin, cx)).child(self.side(&plugin, cx)),
            None => page.child(self.store_page(window, cx)),
        }
    }
}

/// Its icon, as large as said.
fn picture(plugin: &Plugin, size: Pixels, cx: &mut App) -> AnyElement {
    match plugin.picture() {
        Picture::Icon(icon) => icons::icon(Some(icon), "puzzle", size, cx),
        Picture::Registry(uuid) => icons::of_registry(uuid, "puzzle", size, cx),
        Picture::None => icons::icon(None, "puzzle", size, cx),
    }
}

fn actions(plugin: &Plugin, cx: &mut App) -> Div {
    let (muted, border) = (cx.theme().muted_foreground, cx.theme().border);
    let actions = plugin.installed.iter().flat_map(|plugin| &plugin.actions).enumerate().map(|(n, action)| {
        let kind = action.disabled.clone().unwrap_or_else(|| if action.dial { "Dial" } else { "Key" }.into());
        let line = h_flex().h_10().gap_3().text_sm().when(n > 0, |line| line.border_t_1().border_color(border));
        let line = line.child(icons::icon(action.icon.as_deref(), "puzzle", px(20.), cx)).child(div().flex_1().min_w_0().truncate().child(action.label.clone()));
        line.child(div().min_w_0().truncate().text_xs().text_color(muted).child(kind))
    });
    let actions: Vec<_> = actions.collect();
    let none = actions.is_empty().then(|| div().text_sm().text_color(muted).child("This plugin has no actions."));
    v_flex().max_w(px(720.)).children(none).children(actions)
}

fn is_web(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn last_lines(text: &str, count: usize) -> &str {
    let start = text.rmatch_indices('\n').nth(count - 1).map_or(0, |(at, _)| at + 1);
    &text[start..]
}

fn failed(e: String, window: &mut Window, cx: &mut Context<Plugins>) {
    window.push_notification((NotificationType::Error, SharedString::from(e)), cx);
}
