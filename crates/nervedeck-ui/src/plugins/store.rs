//! The store: cards of the plugins that can be installed, from the registry or the community, and of those there is a
//! newer version of.

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, Disableable as _, Selectable as _, Sizable as _, StyledExt as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{CommunityPlugin, RegistryPlugin, Request};
use serde::de::DeserializeOwned;

use super::known::{self, Plugin};
use super::{picture, Doing, Plugins};
use crate::engine::ask;
use crate::parts;
use crate::tile::lucide;

/// How tall a row of cards is with the space below it, and how wide a card is at least.
const ROW: Pixels = px(140.);
const CARD: Pixels = px(300.);

/// A page of the store.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Store {
    Discover,
    Updates,
    /// Plugins nobody at NerveDeck has looked at.
    Community,
}

pub(super) const STORE: [(Store, &str, &str); 3] = [(Store::Discover, "Discover", "compass"), (Store::Updates, "Updates", "circle-arrow-up"), (Store::Community, "Community", "users")];

/// What the engine reads from the web.
#[derive(Default)]
pub(super) enum Offers<T> {
    #[default]
    Unknown,
    OnTheirWay,
    Failed(String),
    Here(Vec<T>),
}

impl<T> Offers<T> {
    pub fn all(&self) -> &[T] {
        if let Self::Here(all) = self { all } else { &[] }
    }

    fn read(answer: Result<String, String>) -> Self
    where
        T: DeserializeOwned,
    {
        match answer.and_then(|text| known::read(&text)) {
            Ok(all) => Self::Here(all),
            Err(e) => Self::Failed(e),
        }
    }

    /// Whether they are here, or why not. None: they are on their way.
    fn state(&self) -> Option<Result<(), &str>> {
        match self {
            Self::Unknown | Self::OnTheirWay => None,
            Self::Failed(e) => Some(Err(e)),
            Self::Here(_) => Some(Ok(())),
        }
    }
}

actions!(plugin_store, [ToCards]);

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("down", ToCards, Some("PluginStore > Input"))]);
}

impl Plugins {
    /// Show this page of the store.
    pub(super) fn visit(&mut self, store: Store, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        if store == Store::Community && matches!(self.community, Offers::Unknown) {
            self.look_up(store, window, cx);
        }
        if self.store != store {
            self.store = store;
            self.start_over(cx);
        }
        cx.notify();
    }

    /// Something else is looked for: from the first card on.
    pub(super) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.on = 0;
        self.cards.scroll_to_item(0, ScrollStrategy::Top);
        self.fill(cx);
    }

    /// Read what the registry has, or the community's list.
    pub(super) fn look_up(&mut self, store: Store, window: &mut Window, cx: &mut Context<Self>) {
        let community = store == Store::Community;
        let request = match community {
            true => Request::FetchOpenactionCatalogue {},
            false => Request::FetchPluginRegistry {},
        };
        match community {
            true => self.community = Offers::OnTheirWay,
            false => self.offers = Offers::OnTheirWay,
        }
        let answer = ask::<String>(request, cx);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| {
                match community {
                    true => this.community = Offers::read(answer),
                    false => this.offers = Offers::read(answer),
                }
                this.fill(cx);
                // The registry may have a readme for one that has none itself.
                if !community && this.open.is_some() && !matches!(&this.readme, Some(Ok(text)) if !text.is_empty()) {
                    this.fetch(window, cx);
                }
            })
        })
        .detach();
        cx.notify();
    }

    /// List what the page shows of the store.
    pub(super) fn fill(&mut self, cx: &mut Context<Self>) {
        let update = |plugin: &known::Installed| self.find(&plugin.id).is_some_and(|plugin| plugin.update().is_some());
        self.updates = self.installed.iter().flatten().filter(|plugin| update(plugin)).map(|plugin| plugin.id.clone()).collect();
        let text = self.search.read(cx).value();
        let is_kind = |offer: &&RegistryPlugin| self.kind.as_ref().is_none_or(|kind| offer.tags.contains(kind));
        let all: Vec<String> = match self.store {
            Store::Discover => known::offered(self.offers.all()).into_iter().filter(is_kind).map(|offer| offer.id.clone()).collect(),
            Store::Updates => self.updates.clone(),
            Store::Community => self.community.all().iter().map(|plugin| plugin.id.clone()).collect(),
        };
        self.found = all.into_iter().filter(|id| self.find(id).is_some_and(|plugin| plugin.is_found(&text))).collect();
        self.on = self.on.min(self.found.len().saturating_sub(1));
        cx.notify();
    }

    /// Install it, or its newer version.
    pub(super) fn get(&mut self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let request = |id: String| {
            let uuid = self.find(&id)?.offer?.uuid;
            Some((id, Request::InstallRegistryPlugin { uuid }))
        };
        let what = ids.into_iter().filter_map(request).collect();
        self.act(Doing::Installing, what, window, cx);
    }

    /// Install one, after a question when nobody has looked at it.
    fn want(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        // The button may be gone afterwards, and the keyboard with it.
        if self.open.is_some() {
            self.inside.focus(window, cx);
        } else {
            self.stand_on(id);
            self.grid.focus(window, cx);
        }
        match self.find(id) {
            Some(Plugin { offer: None, community: Some(plugin), .. }) => self.ask_to_trust(plugin, window, cx),
            _ => self.get(vec![id.to_owned()], window, cx),
        }
    }

    fn ask_to_trust(&mut self, plugin: CommunityPlugin, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id, uuid) = (this.clone(), plugin.id.clone(), plugin.uuid.clone());
            alert
                .title(format!("Install “{}”?", plugin.name))
                .description("This is a community plugin that NerveDeck hasn't reviewed. Once installed it runs as a program on this computer, with the same access you have. Only install plugins you trust.")
                .ok_text("Install")
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    let what = vec![(id.clone(), Request::InstallOpenactionPlugin { uuid: uuid.clone() })];
                    drop(this.update(cx, |this, cx| this.act(Doing::Installing, what, window, cx)));
                    true
                })
        });
    }

    /// Show a plugin of the page that is open. Its way back leads here.
    pub(super) fn enter(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.stand_on(&id);
        self.choose(id, window, cx);
        self.is_from_store = true;
        self.inside.focus(window, cx);
    }

    /// The keyboard is on this card, or will be when it comes back to them.
    fn stand_on(&mut self, id: &str) {
        self.on = self.found.iter().position(|found| found == id).unwrap_or_default();
    }

    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = None;
        self.grid.focus(window, cx);
        cx.notify();
    }

    fn to_cards(&mut self, _: &ToCards, window: &mut Window, cx: &mut Context<Self>) {
        if !self.found.is_empty() {
            self.grid.focus(window, cx);
        }
    }

    /// The keyboard is on the cards, of which so many are in a row.
    fn on_card_key(&mut self, event: &KeyDownEvent, across: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (key, last) = (event.keystroke.key.as_str(), self.found.len().saturating_sub(1));
        if event.keystroke.modifiers.modified() || self.found.is_empty() {
            return;
        }
        match key {
            "enter" | "space" => return self.enter(self.found[self.on].clone(), window, cx),
            "up" if self.on < across => self.search.update(cx, |search, cx| search.focus(window, cx)),
            "up" => self.on -= across,
            // The last row may be shorter.
            "down" if self.on / across < last / across => self.on = (self.on + across).min(last),
            "down" => {}
            "left" => self.on = self.on.saturating_sub(1),
            "right" => self.on = (self.on + 1).min(last),
            "home" => self.on = 0,
            "end" => self.on = last,
            _ => return,
        }
        self.cards.scroll_to_item(self.on / across, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn store_page(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let muted = cx.theme().muted_foreground;
        let (_, name, _) = STORE.into_iter().find(|(store, ..)| *store == self.store).unwrap_or(STORE[0]);
        let all = (self.store == Store::Updates && !self.updates.is_empty()).then(|| {
            let is_busy = self.updates.iter().all(|id| self.doing.contains_key(id));
            let all = Button::new("update-all").primary().small().label("Update all").loading(is_busy).disabled(is_busy);
            all.on_click(cx.listener(|this, _, window, cx| this.get(this.updates.clone(), window, cx)))
        });
        let search = div().w(px(260.)).child(Input::new(&self.search).id("search-plugins").small().prefix(lucide("search").small().text_color(muted)).cleanable(true));
        let bar = parts::bar(cx).child(div().flex_1().min_w_0().truncate().font_semibold().child(name)).child(search).children(all);
        let note = (self.store == Store::Community).then(|| div().flex_shrink_0().px_6().pt_4().text_sm().text_color(muted).child("Open-source plugins from the OpenAction catalogue, made by the community. NerveDeck doesn't review them."));
        let page = v_flex().flex_1().min_w_0().h_full().key_context("PluginStore").on_action(cx.listener(Self::to_cards));
        page.child(bar).children(self.kinds(cx)).children(note).child(self.offered(window, cx))
    }

    /// The kinds there are, to see only those.
    fn kinds(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let kinds = known::kinds(self.offers.all());
        if self.store != Store::Discover || kinds.is_empty() {
            return None;
        }
        let kinds = std::iter::once(None).chain(kinds.into_iter().map(Some)).enumerate().map(|(n, kind)| {
            let on = self.kind == kind;
            let button = Button::new(("kind", n)).small().label(kind.clone().unwrap_or_else(|| "All".into())).selected(on);
            button.when(on, |button| button.secondary()).when(!on, |button| button.ghost()).on_click(cx.listener(move |this, _, _, cx| {
                this.kind = kind.clone();
                this.start_over(cx);
            }))
        });
        // In a small window they take two rows.
        Some(h_flex().id("kinds").role(Role::Group).aria_label("Kinds of plugins").flex_shrink_0().flex_wrap().gap_1().px_6().pt_4().children(kinds.collect::<Vec<_>>()))
    }

    /// The cards, or why there are none.
    fn offered(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let quiet = |text: SharedString| div().text_sm().text_color(muted).child(text);
        let (store, state) = (self.store, if self.store == Store::Community { self.community.state() } else { self.offers.state() });
        let instead = match state {
            None => quiet("Looking for plugins…".into()),
            Some(Err(e)) => {
                let retry = Button::new("retry").outline().small().label("Try again").on_click(cx.listener(move |this, _, window, cx| {
                    crate::icons::try_again(cx);
                    this.look_up(store, window, cx);
                }));
                let what = match store {
                    Store::Community => "The community's plugins can't be read. What is installed goes on working.",
                    _ => "The plugin registry can't be read. What is installed goes on working.",
                };
                let what = div().id("store-failed").role(Role::Alert).aria_label(what).text_sm().child(what).test_support();
                v_flex().items_start().gap_2().child(what).child(quiet(e.to_owned().into()).text_xs()).child(retry.mt_2())
            }
            Some(Ok(())) if !self.found.is_empty() => return self.cards(window, cx).into_any_element(),
            Some(Ok(())) if store == Store::Updates && self.updates.is_empty() => quiet("All plugins are up to date.".into()),
            Some(Ok(())) => quiet("Nothing is found.".into()),
        };
        div().flex_1().p_6().child(instead).into_any_element()
    }

    fn cards(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Beside the list at the left. That it is a little less with a shadow around the window doesn't matter.
        let across = ((window.viewport_size().width - px(220.)) / CARD).floor().max(1.) as usize;
        let rows = self.found.len().div_ceil(across);
        let focused = self.grid.is_focused(window) && window.last_input_was_keyboard();
        let cards = cx.processor(move |this: &mut Self, shown: std::ops::Range<usize>, _: &mut Window, cx| {
            let row = |row: usize| {
                let cards = (row * across..(row + 1) * across).map(|n| match this.found.get(n).and_then(|id| this.find(id)) {
                    Some(plugin) => this.card(&plugin, focused && this.on == n, cx).into_any_element(),
                    // As wide as those above, which their padding and border are part of.
                    None => div().flex_1().p_3().border_1().border_color(transparent_black()).into_any_element(),
                });
                h_flex().w_full().h(ROW).px_6().pb_3().gap_3().items_stretch().children(cards.collect::<Vec<_>>())
            };
            shown.map(row).collect::<Vec<_>>()
        });
        let cards = uniform_list("cards", rows, cards).track_scroll(&self.cards).size_full();
        let grid = div().id("store").role(Role::ListBox).aria_label("Plugins to choose from").track_focus(&self.grid).tab_index(0).size_full();
        let grid = grid.on_key_down(cx.listener(move |this, event, window, cx| this.on_card_key(event, across, window, cx)));
        div().relative().flex_1().min_h_0().mt_4().child(grid.child(cards)).vertical_scrollbar(&self.cards)
    }

    fn card(&self, plugin: &Plugin, on: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme, id) = (cx.theme(), plugin.id().to_owned());
        let (muted, border, ring, accent, radius) = (theme.muted_foreground, theme.border, theme.ring, theme.accent, theme.radius_lg);
        let update = plugin.update();
        let below = match (self.store, update) {
            (Store::Updates, Some(new)) => format!("Version {new}. You have {}.", plugin.version().unwrap_or("an older one")),
            _ => plugin.author().to_owned(),
        };
        let says = [plugin.name(), if update.is_some() { "update available" } else if plugin.installed.is_some() { "installed" } else { "" }];
        let says = says.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(", ");
        let name = v_flex().flex_1().min_w_0().child(div().text_sm().font_medium().truncate().child(plugin.name().to_owned())).child(div().text_xs().text_color(muted).truncate().child(below));
        let top = h_flex().gap_3().child(picture(plugin, px(36.), cx)).child(name).child(self.offer(plugin, cx));
        let open = id.clone();
        v_flex()
            .id(SharedString::from(format!("card-{id}")))
            .role(Role::ListBoxOption)
            .aria_label(says)
            .aria_selected(on)
            .flex_1()
            .min_w_0()
            .p_3()
            .gap_3()
            .rounded(radius)
            .border_1()
            .border_color(if on { ring } else { border })
            .hover(|card| card.bg(accent.opacity(0.5)))
            .child(top)
            .child(div().text_sm().text_color(muted).line_clamp(2).text_ellipsis().child(plugin.summary().to_owned()))
            .on_click(cx.listener(move |this, _, window, cx| this.enter(open.clone(), window, cx)))
            .test_support()
    }

    /// The button that installs or updates it, or that there is nothing to do. The keyboard gets to it on the plugin's
    /// own page.
    fn offer(&self, plugin: &Plugin, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        if plugin.installed.is_some() && plugin.update().is_none() && !self.doing.contains_key(plugin.id()) {
            return div().flex_shrink_0().text_xs().text_color(muted).child("Installed").into_any_element();
        }
        let button = self.get_button(plugin, SharedString::from(format!("get-{}", plugin.id())).into(), false, cx).tab_stop(false);
        // A click on it doesn't open the card too.
        div().id("offer").flex_shrink_0().on_click(|_, _, cx| cx.stop_propagation()).child(button).into_any_element()
    }

    /// `whole`: it says which version there is.
    pub(super) fn get_button(&self, plugin: &Plugin, name: ElementId, whole: bool, cx: &mut Context<Self>) -> Button {
        let (id, update, doing) = (plugin.id().to_owned(), plugin.update(), self.doing.get(plugin.id()).copied());
        let label = match update {
            Some(new) if whole => format!("Update to {new}"),
            Some(_) => "Update".into(),
            None => "Get".into(),
        };
        let button = Button::new(name).small().label(label).loading(doing == Some(Doing::Installing)).disabled(doing.is_some());
        button.when(whole, |button| button.primary()).when(!whole, |button| button.secondary()).on_click(cx.listener(move |this, _, window, cx| this.want(&id, window, cx)))
    }
}
