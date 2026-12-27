//! The dialog an icon is picked in: the ones picked last, the user's own, those of icon packs and Lucide's, with one
//! search over all of them.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use base64::Engine as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::NotificationType;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, v_virtual_list, ActiveTheme as _, Disableable as _, Sizable as _, VirtualListScrollHandle, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use nervedeck_api::{IconImage, Request};
use nervedeck_icons::lucide;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use url::Url;

use crate::engine::ask;
use crate::{files, icons, pictures, tile};
use crate::notices;

/// How many tiles are in a row, and how large each is.
const ACROSS: usize = 10;
const TILE: Pixels = px(52.);
const HEADING: Pixels = px(36.);
/// How tall the list is, and what else the window has to have room for.
const LIST: Pixels = px(440.);
const REST: Pixels = px(220.);
const RECENT: &str = "recent";

actions!(icon_picker, [Up, Down, Left, Right, Pick]);

/// The keyboard is on the icons.
const GRID: &str = "Icons";

pub fn init(cx: &mut App) {
    let grid = Some(GRID);
    cx.bind_keys([
        KeyBinding::new("down", Down, Some("IconPicker > Input")),
        KeyBinding::new("up", Up, grid),
        KeyBinding::new("down", Down, grid),
        KeyBinding::new("left", Left, grid),
        KeyBinding::new("right", Right, grid),
        KeyBinding::new("enter", Pick, grid),
        KeyBinding::new("space", Pick, grid),
    ]);
}

/// Have an icon picked in the place of `now`. `picked` hears which, or None for no icon; it hears nothing when the
/// user closes the dialog.
pub fn open(now: Option<String>, picked: impl Fn(Option<String>, &mut Window, &mut App) + 'static, window: &mut Window, cx: &mut App) {
    let picker = cx.new(|cx| Picker::new(now, window, cx));
    let heard = window.subscribe(&picker, cx, move |_, Picked(icon), window, cx| {
        window.close_dialog(cx);
        picked(icon.clone(), window, cx);
    });
    heard.detach();
    let search = picker.read(cx).search.clone();
    window.open_dialog(cx, move |dialog, _, _| {
        let closed = picker.downgrade();
        // Enter picks an icon, which closes it.
        let dialog = dialog.w(px(576.)).title("Choose an icon").on_ok(|_, _, _| false).child(picker.clone());
        dialog.on_close(move |_, _, cx| drop(closed.update(cx, |picker, _| picker.is_over = true)))
    });
    search.update(cx, |search, cx| search.focus(window, cx));
}

/// What the engine lists, besides Lucide's: the window has those itself.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Listed {
    recent: Vec<String>,
    imports: Vec<Import>,
    packs: Vec<Pack>,
}

#[derive(Deserialize)]
struct Import {
    value: String,
    animated: bool,
}

#[derive(Deserialize)]
struct Pack {
    id: String,
    name: String,
    author: Option<String>,
    version: Option<String>,
    url: Option<String>,
    icons: Vec<PackIcon>,
}

#[derive(Deserialize)]
struct PackIcon {
    value: String,
    name: String,
    #[serde(default)]
    tags: Vec<String>,
    animated: bool,
}

struct Section {
    id: String,
    name: SharedString,
    offers: Vec<Offer>,
    /// When they are a pack's.
    pack: Option<About>,
}

/// What there is to know of a pack.
#[derive(Clone)]
struct About {
    id: String,
    by: String,
    url: Option<String>,
}

#[derive(Clone)]
struct Offer {
    /// What a tile with it says. An icon that has several names is the same by each.
    icons: Vec<String>,
    name: SharedString,
    /// What it is found by, one on each line.
    words: String,
    animated: bool,
}

impl Offer {
    fn file(icon: &str, name: &str, also: &[&str], animated: bool) -> Self {
        let words: Vec<_> = std::iter::once(&name).chain(also).map(|text| words(text)).collect();
        Self { icons: vec![icon.to_owned()], name: name.to_owned().into(), words: words.join("\n"), animated }
    }

    fn icon(&self) -> &str {
        &self.icons[0]
    }

    fn is(&self, icon: &str) -> bool {
        self.icons.iter().any(|same| same == icon)
    }
}

/// Lucide's icons. It has renamed many, and both names stay: such a one is there once.
fn of_lucide() -> Vec<Offer> {
    let mut all: Vec<Vec<String>> = Vec::new();
    let mut drawn = HashMap::new();
    for name in lucide::names() {
        // The name is in the drawing too, before this.
        let drawing = lucide::svg(name).and_then(|svg| svg.split_once("xmlns")).map(|(_, drawing)| drawing);
        let at = *drawn.entry(drawing).or_insert(all.len());
        match all.get_mut(at) {
            Some(names) => names.push(name.to_owned()),
            None => all.push(vec![name.to_owned()]),
        }
    }
    let offer = |names: Vec<String>| Offer { name: names.join(", ").into(), words: names.iter().map(|name| words(name)).collect::<Vec<_>>().join("\n"), icons: names, animated: false };
    all.into_iter().map(offer).collect()
}

/// "volume-2" and "discord/mute.svg" are "volume 2" and "discord mute".
fn words(text: &str) -> String {
    let text = text.trim().to_lowercase();
    let name = match text.rsplit_once('.') {
        Some((name, ending)) if !name.is_empty() && !ending.is_empty() && ending.chars().all(|c| c.is_ascii_alphanumeric()) => name,
        _ => &text,
    };
    name.split(|c: char| c.is_whitespace() || "-_/".contains(c)).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Where the files of a pack are.
fn folder(pack: &str) -> String {
    format!("packs/{pack}/")
}

/// What adds the picture that was copied: itself, its file, its address or its text.
fn copied(item: &ClipboardItem) -> Option<Request> {
    let file = item.entries().iter().find_map(|entry| if let ClipboardEntry::ExternalPaths(files) = entry { files.paths().first() } else { None });
    if let Some(path) = file.cloned() {
        return Some(Request::ImportIcon { path });
    }
    let image = item.entries().iter().find_map(|entry| if let ClipboardEntry::Image(image) = entry { Some(&image.bytes) } else { None });
    if let Some(bytes) = image.filter(|bytes| !bytes.is_empty()) {
        return Some(Request::ImportBase64Icon { data: base64::engine::general_purpose::STANDARD.encode(bytes) });
    }
    let text = item.text()?.trim().to_owned();
    // A file manager says a file's path or address, one in each line.
    let line = text.lines().next().unwrap_or_default();
    let file = if line.starts_with("file://") { Url::parse(line).ok()?.to_file_path().ok() } else { Some(PathBuf::from(line)).filter(|path| path.is_absolute()) };
    match file {
        Some(path) => Some(Request::ImportIcon { path }),
        _ if text.is_empty() => None,
        _ if text.starts_with("http://") || text.starts_with("https://") => Some(Request::ImportUrlIcon { url: text }),
        _ => Some(Request::ImportBase64Icon { data: text }),
    }
}

const CANT_ADD: &str = "It can't be added";

async fn answer<T: DeserializeOwned + 'static>(request: Request, cx: &mut AsyncWindowContext) -> Result<T, String> {
    cx.update(|_, cx| ask::<T>(request, cx)).map_err(|e| e.to_string())?.await
}

/// The window has pictures of a pack that is another one now, or none, whether the dialog is still there or not.
fn forget(pack: &str, cx: &mut AsyncWindowContext) -> Result<(), String> {
    cx.update(|_, cx| icons::forget(&folder(pack), cx)).map_err(|e| e.to_string())
}

fn sections(listed: Listed) -> Vec<Section> {
    let own = listed.imports.iter().map(|import| Offer::file(&import.value, import.value.strip_prefix("imports/").unwrap_or(&import.value), &[], import.animated));
    let mut all = vec![Section { id: "own".into(), name: "Your icons".into(), offers: own.collect(), pack: None }];
    all.extend(listed.packs.into_iter().map(|pack| {
        // A pack's name finds all that is in it.
        let also = |icon: &PackIcon| icon.tags.iter().chain([&pack.name, &pack.id]).cloned().collect::<Vec<_>>();
        let offer = |icon: &PackIcon| Offer::file(&icon.value, &icon.name, &also(icon).iter().map(|text| &**text).collect::<Vec<_>>(), icon.animated);
        let offers = pack.icons.iter().map(offer).collect();
        let by = [pack.author.map(|author| format!("By {author}")), pack.version.map(|version| format!("Version {version}"))];
        let about = About { by: by.into_iter().flatten().collect::<Vec<_>>().join(" · "), url: pack.url.filter(|url| url.starts_with("http")), id: pack.id };
        Section { offers, id: folder(&about.id), name: pack.name.into(), pack: Some(about) }
    }));
    all.push(Section { id: "lucide".into(), name: "Lucide".into(), offers: of_lucide(), pack: None });
    let known = |icon: &String| all.iter().flat_map(|section| &section.offers).find(|offer| offer.is(icon)).cloned();
    let recent = listed.recent.iter().filter_map(known).collect();
    all.insert(0, Section { id: RECENT.into(), name: "Recently used".into(), offers: recent, pack: None });
    all.retain(|section| !section.offers.is_empty());
    all
}

/// The icons with every word of `text`, by section, the closest first. The recent ones are in other sections too, so
/// they are only there when nothing is searched.
fn find(sections: &[Section], text: &str) -> Vec<(usize, Vec<usize>)> {
    let text = words(text);
    let close = |words: &str| match words.find(&text) {
        Some(0) if words.len() == text.len() => 0,
        Some(0) => 1,
        Some(at) if words.as_bytes()[at - 1] == b' ' => 2,
        _ => 3,
    };
    let closeness = |offer: &Offer| offer.words.lines().map(close).min();
    let searched = sections.iter().enumerate().filter(|(_, section)| text.is_empty() || section.id != RECENT);
    let found = searched.map(|(n, section)| {
        let has = |(_, offer): &(usize, &Offer)| text.split(' ').all(|word| offer.words.contains(word));
        let mut found: Vec<usize> = section.offers.iter().enumerate().filter(has).map(|(n, _)| n).collect();
        found.sort_by_key(|n| closeness(&section.offers[*n]));
        (n, found)
    });
    found.filter(|(_, offers)| !offers.is_empty()).collect()
}

/// A line of the list.
#[derive(Debug, Clone, PartialEq)]
enum Line {
    /// The section, and how many there are in it.
    Heading(usize, usize),
    /// Which of the tiles.
    Tiles(Range<usize>),
}

/// Where the keyboard goes from tile `on`. None: up and out.
fn next(lines: &[Line], on: usize, by: Move) -> Option<usize> {
    let rows: Vec<&Range<usize>> = lines.iter().filter_map(|line| if let Line::Tiles(row) = line { Some(row) } else { None }).collect();
    let row = rows.iter().position(|row| row.contains(&on))?;
    let under = |row: &Range<usize>, from: &Range<usize>| (row.start + on - from.start).min(row.end - 1);
    match by {
        Move::Left => Some(on.saturating_sub(1)),
        Move::Right => Some((on + 1).min(rows.last()?.end - 1)),
        Move::Up => Some(under(rows.get(row.checked_sub(1)?)?, rows[row])),
        Move::Down => Some(rows.get(row + 1).map_or(on, |to| under(to, rows[row]))),
    }
}

#[derive(Debug, Clone, Copy)]
enum Move {
    Up,
    Down,
    Left,
    Right,
}

struct Picked(Option<String>);

struct Picker {
    now: Option<String>,
    /// None until the engine has said what there is.
    sections: Option<Vec<Section>>,
    search: Entity<InputState>,
    /// The sections that show only their heading.
    closed: HashSet<String>,
    /// What is listed: the lines, and the section and the number in it of each tile.
    lines: Vec<Line>,
    heights: Rc<Vec<Size<Pixels>>>,
    tiles: Vec<(usize, usize)>,
    /// The tile that Enter picks, and the one the mouse is on.
    on: Option<usize>,
    over: Option<usize>,
    grid: FocusHandle,
    scroll: VirtualListScrollHandle,
    /// Of the icons that are files. None: on its way, or it can't be drawn.
    pictures: HashMap<String, Option<Arc<RenderImage>>>,
    /// The one that plays because the mouse is on it.
    playing: Option<(String, Option<Arc<RenderImage>>)>,
    /// The colour the pictures are for.
    ink: String,
    /// The engine is adding something, and what was wrong with the last one.
    is_busy: bool,
    wrong: Option<SharedString>,
    /// One is picked, or the dialog was closed: it is fading out.
    is_over: bool,
}

impl EventEmitter<Picked> for Picker {}

impl Picker {
    fn new(now: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search icons"));
        cx.subscribe(&search, |this, _, event: &InputEvent, cx| match event {
            InputEvent::Change => {
                this.scroll.set_offset(Point::default());
                this.fill(cx);
            }
            InputEvent::PressEnter { .. } => this.pick_on(cx),
            _ => {}
        })
        .detach();
        let grid = cx.focus_handle();
        cx.on_focus(&grid, window, |this, _, cx| {
            this.on = this.on.or((!this.tiles.is_empty()).then_some(0));
            cx.notify();
        })
        .detach();
        cx.on_release(|this, cx| this.forget_pictures(cx)).detach();
        let this = Self {
            now,
            sections: None,
            search,
            closed: HashSet::new(),
            lines: Vec::new(),
            heights: Rc::default(),
            tiles: Vec::new(),
            on: None,
            over: None,
            grid,
            scroll: VirtualListScrollHandle::new(),
            pictures: HashMap::new(),
            playing: None,
            ink: icons::ink(cx),
            is_busy: false,
            wrong: None,
            is_over: false,
        };
        this.list(None, cx);
        this
    }

    /// Ask what there is. `show`: the section to go to.
    fn list(&self, show: Option<String>, cx: &mut Context<Self>) {
        let answer = ask::<String>(Request::ListIcons {}, cx);
        cx.spawn(async move |this, cx| {
            let answer = answer.await;
            let read = cx.background_executor().spawn(async move { sections(answer.and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string())).inspect_err(|e| log::error!("The icons aren't known: {e}")).unwrap_or_default()) });
            let sections = read.await;
            this.update(cx, |this, cx| {
                this.sections = Some(sections);
                this.fill(cx);
                let shown = |line: &Line| matches!(line, Line::Heading(n, _) if this.sections.as_ref().is_some_and(|all| Some(&all[*n].id) == show.as_ref()));
                if let Some(line) = this.lines.iter().position(shown) {
                    this.scroll.scroll_to_item(line, ScrollStrategy::Center);
                }
            })
        })
        .detach_and_log_err(cx);
    }

    /// List what is searched.
    fn fill(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(sections) = &self.sections else { return };
        let text = self.search.read(cx).value();
        let searched = !words(&text).is_empty();
        let (mut lines, mut tiles) = (Vec::new(), Vec::new());
        for (section, offers) in find(sections, &text) {
            lines.push(Line::Heading(section, offers.len()));
            if searched || !self.closed.contains(&sections[section].id) {
                let start = tiles.len();
                tiles.extend(offers.into_iter().map(|offer| (section, offer)));
                lines.extend((start..tiles.len()).step_by(ACROSS).map(|at| Line::Tiles(at..tiles.len().min(at + ACROSS))));
            }
        }
        self.heights = Rc::new(lines.iter().map(|line| size(px(0.), if matches!(line, Line::Heading(..)) { HEADING } else { TILE })).collect());
        self.on = (searched && !tiles.is_empty()).then_some(0);
        self.over = None;
        (self.lines, self.tiles) = (lines, tiles);
    }

    fn offer(&self, tile: usize) -> Option<&Offer> {
        let (section, offer) = *self.tiles.get(tile)?;
        self.sections.as_ref()?.get(section)?.offers.get(offer)
    }

    /// Show what is in a section, or only its heading.
    fn turn(&mut self, section: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.sections.as_ref().and_then(|all| all.get(section)).map(|section| section.id.clone()) else { return };
        if !self.closed.remove(&id) {
            self.closed.insert(id);
        }
        // The click took the keyboard away from it.
        self.search.update(cx, |search, cx| search.focus(window, cx));
        self.fill(cx);
    }

    /// What is typed while the keyboard is on the icons is searched too.
    fn type_on(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Keystroke { key_char, modifiers, .. } = &event.keystroke;
        let Some(typed) = key_char.clone().filter(|typed| !modifiers.control && !modifiers.alt && !modifiers.platform && !typed.trim().is_empty()) else { return };
        self.search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.replace(typed, window, cx);
        });
        cx.stop_propagation();
    }

    fn go(&mut self, by: Move, window: &mut Window, cx: &mut Context<Self>) {
        if !self.grid.is_focused(window) {
            return self.grid.focus(window, cx);
        }
        let Some(on) = self.on else { return };
        self.on = next(&self.lines, on, by);
        match self.on {
            Some(on) => {
                let row = self.lines.iter().position(|line| matches!(line, Line::Tiles(row) if row.contains(&on)));
                row.into_iter().for_each(|row| self.scroll.scroll_to_item(row, ScrollStrategy::Top));
            }
            None => self.search.update(cx, |search, cx| search.focus(window, cx)),
        }
        cx.notify();
    }

    fn pick_on(&mut self, cx: &mut Context<Self>) {
        if let Some(icon) = self.on.and_then(|on| self.offer(on)).map(|offer| offer.icon().to_owned()) {
            self.pick(Some(icon), cx);
        }
    }

    fn pick(&mut self, icon: Option<String>, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.is_over, true) {
            return;
        }
        if let Some(icon) = icon.clone() {
            drop(ask::<()>(Request::RememberIcon { icon }, cx));
        }
        cx.emit(Picked(icon));
    }

    /// Do `work`, and go on with what comes of it. None: there was nothing to do after all. If it fails, that is said
    /// after `cant`, in the window when the dialog was closed meanwhile.
    fn work<T: 'static>(
        &mut self,
        work: impl AsyncFnOnce(&mut AsyncWindowContext) -> Result<Option<T>, String> + 'static,
        cant: &'static str,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        (self.is_busy, self.wrong) = (true, None);
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let done = work(cx).await.map_err(|e| SharedString::from(format!("{cant}: {e}")));
            cx.update(|window, cx| match (this.upgrade().filter(|this| !this.read(cx).is_over), done) {
                (Some(this), done) => this.update(cx, |this, cx| {
                    this.is_busy = false;
                    match done {
                        Ok(Some(done)) => then(this, done, window, cx),
                        Ok(None) => {}
                        Err(e) => this.wrong = Some(e),
                    }
                    cx.notify();
                }),
                (None, Err(e)) => notices::tell(NotificationType::Error, e, window, cx),
                (None, Ok(_)) => {}
            })
        })
        .detach();
    }

    /// Add an icon and pick it.
    fn add(&mut self, request: impl AsyncFnOnce(&mut AsyncWindowContext) -> Result<Option<Request>, String> + 'static, window: &mut Window, cx: &mut Context<Self>) {
        let work = async |cx: &mut AsyncWindowContext| match request(cx).await? {
            Some(request) => answer::<String>(request, cx).await.map(Some),
            None => Ok(None),
        };
        self.work(work, CANT_ADD, |this, icon, _, cx| this.pick(Some(icon), cx), window, cx);
    }

    fn add_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add(async |cx: &mut AsyncWindowContext| Ok(files::open(cx).await?.map(|path| Request::ImportIcon { path })), window, cx);
    }

    fn add_copied(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match cx.read_from_clipboard().as_ref().and_then(copied) {
            Some(request) => self.add(async |_: &mut AsyncWindowContext| Ok(Some(request)), window, cx),
            None => {
                self.wrong = Some("There is no picture in the clipboard. Copy one, or its web address, SVG code or base64 text.".into());
                cx.notify();
            }
        }
    }

    fn add_pack(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let work = async |cx: &mut AsyncWindowContext| {
            let Some(path) = files::open(cx).await? else { return Ok(None) };
            let id = answer::<String>(Request::InstallIconPack { path }, cx).await?;
            forget(&id, cx)?;
            Ok(Some(id))
        };
        let then = |this: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            this.search.update(cx, |search, cx| search.set_value("", window, cx));
            this.closed.remove(&folder(&id));
            this.pack_changed(&id, cx);
        };
        self.work(work, CANT_ADD, then, window, cx);
    }

    /// A pack was added, replaced or removed.
    fn pack_changed(&mut self, id: &str, cx: &mut Context<Self>) {
        let folder = folder(id);
        let gone: Vec<_> = self.pictures.extract_if(|icon, _| icon.starts_with(&folder)).filter_map(|(_, image)| image).collect();
        gone.into_iter().for_each(|image| cx.drop_image(image, None));
        self.list(Some(folder), cx);
    }

    fn ask_to_remove(&mut self, name: SharedString, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let (this, id) = (this.clone(), id.clone());
            alert
                .title(format!("Remove “{name}”?"))
                .description("Tiles that use its icons will have none. This can't be undone.")
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .show_cancel(true)
                .on_ok(move |_, window, cx| {
                    drop(this.update(cx, |this, cx| this.remove_pack(id.clone(), window, cx)));
                    true
                })
        });
    }

    fn remove_pack(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = async move |cx: &mut AsyncWindowContext| {
            answer::<()>(Request::RemoveIconPack { id: id.clone() }, cx).await?;
            forget(&id, cx)?;
            Ok(Some(id))
        };
        self.work(work, "It can't be removed", |this, id, _, cx| this.pack_changed(&id, cx), window, cx);
    }

    /// The mouse is on a tile, or not any more.
    fn hover(&mut self, tile: usize, over: bool, cx: &mut Context<Self>) {
        if !over && self.over != Some(tile) {
            return;
        }
        self.over = over.then_some(tile);
        cx.notify();
        if let Some((_, Some(image))) = self.playing.take() {
            cx.drop_image(image, None);
        }
        let Some(icon) = self.over.and_then(|over| self.offer(over)).filter(|offer| offer.animated).map(|offer| offer.icon().to_owned()) else { return };
        self.playing = Some((icon.clone(), None));
        let answer = ask::<IconImage>(Request::GetIconImage { icon: icon.clone(), ink: Some(self.ink.clone()) }, cx);
        cx.spawn(async move |this, cx| {
            let svg = cx.update(|cx| cx.svg_renderer());
            let image = match answer.await {
                Ok(answer) => cx.background_executor().spawn(async move { icons::decode(&answer)?.to_image_data(svg).map_err(|e| e.to_string()) }).await,
                Err(e) => Err(e),
            };
            this.update(cx, |this, cx| match (image, &mut this.playing) {
                (Ok(image), Some((now, playing @ None))) if *now == icon => {
                    *playing = Some(image);
                    cx.notify();
                }
                (Ok(_), _) => {}
                (Err(e), _) => log::warn!("The icon {icon} can't be played: {e}"),
            })
        })
        .detach();
    }

    /// Have the pictures of these lines drawn, unless they are here.
    fn fetch(&mut self, lines: &[Line], cx: &mut Context<Self>) {
        let tiles = lines.iter().flat_map(|line| if let Line::Tiles(row) = line { row.clone() } else { 0..0 });
        let offers = tiles.filter_map(|tile| self.offer(tile));
        let mut icons: Vec<String> = offers.map(Offer::icon).filter(|icon| lucide::svg(icon).is_none() && !self.pictures.contains_key(*icon)).map(str::to_owned).collect();
        icons.sort();
        icons.dedup();
        if icons.is_empty() {
            return;
        }
        self.pictures.extend(icons.iter().map(|icon| (icon.clone(), None)));
        let ink = self.ink.clone();
        let answer = ask::<Vec<Option<String>>>(Request::GetIconThumbnails { icons: icons.clone(), ink: ink.clone() }, cx);
        cx.spawn(async move |this, cx| {
            let drawn = match answer.await {
                Ok(drawn) => cx.background_executor().spawn(async move { drawn.into_iter().map(|png| pictures::still(&png?).ok().map(Arc::new)).collect::<Vec<_>>() }).await,
                Err(e) => return log::warn!("The icons can't be shown: {e}"),
            };
            drop(this.update(cx, |this, cx| {
                if this.ink == ink {
                    this.pictures.extend(icons.into_iter().zip(drawn));
                    cx.notify();
                }
            }));
        })
        .detach();
    }

    fn forget_pictures(&mut self, cx: &mut App) {
        let playing = self.playing.take().and_then(|(_, image)| image);
        for image in self.pictures.drain().filter_map(|(_, image)| image).chain(playing) {
            cx.drop_image(image, None);
        }
    }

    fn line(&self, line: &Line, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        match line {
            Line::Heading(section, count) => div().children(self.heading(*section, *count, cx)).into_any_element(),
            Line::Tiles(row) => h_flex().h(TILE).children(row.clone().filter_map(|tile| self.tile(tile, window, cx)).collect::<Vec<_>>()).into_any_element(),
        }
    }

    fn heading(&self, section: usize, count: usize, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let Section { id, name, pack, .. } = self.sections.as_ref()?.get(section)?;
        // While something is searched, everything that was found is shown.
        let closed = self.closed.contains(id) && self.tiles.iter().all(|(of, _)| *of != section);
        let heading = h_flex().id(("section", section)).role(Role::Button).aria_label(name.clone()).aria_expanded(!closed).h(HEADING).flex_1().min_w_0().px_2().gap_2().rounded(cx.theme().radius).cursor_pointer();
        let heading = heading.text_sm().text_color(cx.theme().muted_foreground).hover(|heading| heading.text_color(cx.theme().foreground));
        let arrow = tile::lucide(if closed { "chevron-right" } else { "chevron-down" }).size(px(16.));
        let heading = heading.child(arrow).child(div().flex_1().min_w_0().truncate().child(name.clone())).child(format!("{count}"));
        let heading = heading.on_click(cx.listener(move |this, _, window, cx| this.turn(section, window, cx))).test_support();
        let more = pack.clone().map(|pack| {
            let (this, name) = (cx.weak_entity(), name.clone());
            let button = Button::new(("pack", section)).ghost().xsmall().icon(tile::lucide("ellipsis")).accessibility_label(format!("More of {name}"));
            button.dropdown_menu_with_anchor(Anchor::TopRight, move |menu: PopupMenu, _, _| {
                let About { id, by, url } = pack.clone();
                let (this, name) = (this.clone(), name.clone());
                let menu = menu.when(!by.is_empty(), |menu| menu.label(by));
                let menu = menu.when_some(url, |menu, url| {
                    menu.item(PopupMenuItem::new("Website").icon(tile::lucide("external-link")).on_click(move |_, _, cx| drop(ask::<()>(Request::OpenExternal { url: url.clone() }, cx))))
                });
                let remove = move |_: &ClickEvent, window: &mut Window, cx: &mut App| drop(this.update(cx, |this, cx| this.ask_to_remove(name.clone(), id.clone(), window, cx)));
                menu.item(PopupMenuItem::new("Remove…").icon(tile::lucide("trash-2")).danger().on_click(remove))
            })
        });
        Some(h_flex().gap_1().child(heading).children(more))
    }

    /// The ways to bring one's own.
    fn ways_to_add(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let button = Button::new("add-icons").ghost().icon(tile::lucide("plus")).label("Add").accessibility_label("Add icons").disabled(self.is_busy).loading(self.is_busy);
        button.dropdown_menu_with_anchor(Anchor::BottomRight, move |menu: PopupMenu, _, _| {
            let way = |name: &'static str, icon, does: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                let this = this.clone();
                PopupMenuItem::new(name).icon(tile::lucide(icon)).on_click(move |_, window, cx| drop(this.update(cx, |this, cx| does(this, window, cx))))
            };
            menu.item(way("Icon from a file…", "image", Self::add_file))
                .item(way("Icon from the clipboard", "clipboard-paste", Self::add_copied))
                .separator()
                .item(way("Icon pack…", "package", Self::add_pack))
        })
    }

    fn tile(&self, tile: usize, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let offer = self.offer(tile)?;
        let theme = cx.theme();
        let (icon, now) = (offer.icon().to_owned(), self.now.as_ref().is_some_and(|now| offer.is(now)));
        // What Enter picks.
        let on = self.on == Some(tile) && (!self.grid.is_focused(window) || window.last_input_was_keyboard());
        let playing = self.playing.as_ref().filter(|(playing, _)| self.over == Some(tile) && *playing == icon).and_then(|(_, image)| image.clone());
        let picture = match lucide::svg(&icon) {
            Some(_) => Some(tile::lucide(&icon).size(px(24.)).into_any_element()),
            None => playing.or_else(|| self.pictures.get(&icon)?.clone()).map(|image| img(ImageSource::Render(image)).id("frames").size(px(36.)).object_fit(ObjectFit::Contain).into_any_element()),
        };
        let moves = offer.animated.then(|| div().absolute().bottom_1().right_1().text_color(theme.muted_foreground).child(tile::lucide("play").size(px(10.))));
        Some(
            div()
                .id(("icon", tile))
                .role(Role::ListBoxOption)
                .aria_label(offer.name.clone())
                .aria_selected(now)
                .when(self.on == Some(tile), |cell| cell.aria_active_descendant())
                .relative()
                .size(TILE)
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .rounded(theme.radius)
                .border_2()
                .border_color(if on { theme.ring } else { theme.transparent })
                .when(now, |cell| cell.bg(theme.secondary_active))
                .cursor_pointer()
                .hover(|cell| cell.bg(theme.secondary_hover))
                .children(picture)
                .children(moves)
                .on_hover(cx.listener(move |this, over: &bool, _, cx| this.hover(tile, *over, cx)))
                .on_click(cx.listener(move |this, _, _, cx| this.pick(Some(icon.clone()), cx)))
                .test_support(),
        )
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = icons::ink(cx);
        if self.ink != ink {
            self.forget_pictures(cx);
            self.ink = ink;
        }
        let (muted, danger) = (cx.theme().muted_foreground, cx.theme().danger);
        let lines = v_virtual_list(cx.entity(), "lines", self.heights.clone(), |this, shown, window, cx| {
            let lines = this.lines.get(shown).unwrap_or_default().to_vec();
            this.fetch(&lines, cx);
            lines.iter().map(|line| this.line(line, window, cx)).collect::<Vec<_>>()
        });
        let nothing = (self.sections.is_some() && self.lines.is_empty()).then(|| div().p_2().text_sm().text_color(muted).child("No icon has that name."));
        let name = self.over.or(self.on).and_then(|tile| self.offer(tile)).map(|offer| offer.name.clone());
        v_flex()
            .key_context("IconPicker")
            .on_action(cx.listener(|this, _: &Up, window, cx| this.go(Move::Up, window, cx)))
            .on_action(cx.listener(|this, _: &Down, window, cx| this.go(Move::Down, window, cx)))
            .on_action(cx.listener(|this, _: &Left, window, cx| this.go(Move::Left, window, cx)))
            .on_action(cx.listener(|this, _: &Right, window, cx| this.go(Move::Right, window, cx)))
            .on_action(cx.listener(|this, _: &Pick, _, cx| this.pick_on(cx)))
            .gap_3()
            .child(Input::new(&self.search).id("search-icons").prefix(tile::lucide("search").small().text_color(muted)).cleanable(true))
            .child(
                div()
                    .id("icons")
                    .role(Role::ListBox)
                    .aria_label("Icons")
                    .key_context(GRID)
                    .track_focus(&self.grid)
                    .tab_index(0)
                    .on_key_down(cx.listener(Self::type_on))
                    .relative()
                    .h(LIST.min(window.viewport_size().height - REST))
                    .map(|list| match nothing {
                        Some(nothing) => list.child(nothing),
                        // The scrollbar is beside them: it takes every click on what is under it.
                        None => list.child(lines.track_scroll(&self.scroll).w(TILE * ACROSS as f32)).vertical_scrollbar(&self.scroll),
                    }),
            )
            .children(self.wrong.clone().map(|wrong| div().id("wrong").role(Role::Alert).aria_label(wrong.clone()).text_sm().text_color(danger).child(wrong).test_support()))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_sm().text_color(muted).children(name))
                    .child(self.ways_to_add(cx))
                    .child(Button::new("no-icon").ghost().label("No icon").disabled(self.now.is_none()).on_click(cx.listener(|this, _, _, cx| this.pick(None, cx)))),
            )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    // Not all of it: GPUI has a `test` too.
    use super::{copied, find, next, sections, words, ClipboardItem, Image, ImageFormat, Line, Move, Request, Section};

    fn all() -> Vec<Section> {
        let icon = |name: &str, tags: &[&str]| json!({ "value": format!("packs/lava/icons/{name}.gif"), "name": name, "tags": tags, "animated": true });
        let pack = json!({ "id": "lava", "name": "Lava Light", "author": null, "icons": [icon("Gift", &["present"]), icon("Mic", &[])] });
        let listed = json!({
            "lucide": ["mic"],
            "recent": ["packs/lava/icons/Mic.gif", "gone.png", "mic"],
            "imports": [{ "value": "imports/discord/mute.svg", "animated": false }],
            "packs": [pack],
        });
        sections(serde_json::from_value(listed).unwrap())
    }

    /// The names that are found, by section.
    fn found(text: &str, most: usize) -> Vec<(String, Vec<String>)> {
        let all = all();
        let named = |(section, offers): (usize, Vec<usize>)| (all[section].name.to_string(), offers.into_iter().take(most).map(|n| all[section].offers[n].name.to_string()).collect());
        find(&all, text).into_iter().map(named).collect()
    }

    fn is(of: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        of.iter().map(|(name, icons)| ((*name).to_owned(), icons.iter().map(|icon| (*icon).to_owned()).collect())).collect()
    }

    #[test]
    fn icons_are_found_by_every_word_and_the_closest_is_first() {
        assert_eq!([words("volume-2"), words("discord/Mute.SVG"), words(" My  icon ")], ["volume 2", "discord mute", "my icon"]);
        let everything = found("", 2);
        assert_eq!(everything.iter().map(|(name, _)| &**name).collect::<Vec<_>>(), ["Recently used", "Your icons", "Lava Light", "Lucide"]);
        assert_eq!(everything[0].1, ["Mic", "mic"], "without the one that is gone");
        assert_eq!(found("mic", 2), is(&[("Lava Light", &["Mic"]), ("Lucide", &["mic", "mic-2, mic-vocal"])]), "the recent ones not twice");
        assert_eq!(found("circle-alert", 1), is(&[("Lucide", &["alert-circle, circle-alert, circle-exclamation-point"])]), "by each of its names");
        assert_eq!(found("present", 9)[0], is(&[("Lava Light", &["Gift"])])[0], "by a tag");
        assert_eq!(found("light lava", 9), is(&[("Lava Light", &["Gift", "Mic"])]), "all of a pack");
        assert_eq!(found("discord mute", 9), is(&[("Your icons", &["discord/mute.svg"])]));
        assert_eq!(found("vocal mic", 9), is(&[("Lucide", &["mic-2, mic-vocal"])]));
        assert!(found("no such icon", 9).is_empty());
    }

    #[test]
    fn what_was_copied_is_a_picture_an_address_or_text() {
        let text = |text: &str| copied(&ClipboardItem::new_string(text.to_owned()));
        assert_eq!(text(" https://example.com/a.png\n"), Some(Request::ImportUrlIcon { url: "https://example.com/a.png".into() }));
        assert_eq!(text("<svg/>"), Some(Request::ImportBase64Icon { data: "<svg/>".into() }));
        assert_eq!(text(" \n"), None);
        #[cfg(unix)]
        for copied in ["file:///tmp/my%20cat.png\nfile:///tmp/dog.png", "/tmp/my cat.png\n"] {
            assert_eq!(text(copied), Some(Request::ImportIcon { path: "/tmp/my cat.png".into() }));
        }
        let image = |bytes: &[u8]| copied(&ClipboardItem::new_image(&Image::from_bytes(ImageFormat::Png, bytes.to_vec())));
        assert_eq!((image(b"abc"), image(b"")), (Some(Request::ImportBase64Icon { data: "YWJj".into() }), None));
    }

    #[test]
    fn the_keyboard_goes_from_row_to_row_past_the_headings() {
        let lines = [Line::Heading(0, 3), Line::Tiles(0..3), Line::Heading(1, 12), Line::Tiles(3..13), Line::Tiles(13..15)];
        let go = |on: usize, by: Move| next(&lines, on, by);
        assert_eq!([go(1, Move::Down), go(8, Move::Down), go(13, Move::Down)], [Some(4), Some(14), Some(13)]);
        assert_eq!([go(14, Move::Up), go(9, Move::Up), go(2, Move::Up)], [Some(4), Some(2), None]);
        assert_eq!([go(0, Move::Left), go(3, Move::Left), go(2, Move::Right), go(14, Move::Right)], [Some(0), Some(2), Some(3), Some(14)]);
    }
}
