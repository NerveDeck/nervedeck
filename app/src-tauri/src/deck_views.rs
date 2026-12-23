//! The deck each device shows, resolved here (plans/DUMB_TERMINAL_PLAN.md): the phone is a
//! dumb terminal. It opens a view for the grid it draws (`deck_view_open`), sends what the user
//! did (`deck_view_intent`) and draws what comes back; every rule (what a tile shows, folders,
//! links, the lock, the PC's auto-open pick, dynamic actions) is `nervedeck_core::deck_view`.
//!
//! Per device (its paired id): where it is ([`ViewState`]), kept for as long as the app runs so a
//! phone coming back lands where it was; the lock is kept with the paired device on disk. While a
//! view is open, state pushes and profile edits reach it as `deck-tiles` (only the changed tiles)
//! or `deck-view` (the whole view, when its layout changed).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use nervedeck_core::deck_view::{self, AsDeck, Deck, DeckView, Effect, Intent, ProcessedProfile, SliceRuntime, ViewState};
use log::warn;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager};

use crate::plugin_host::StateCache;
use crate::web_clients::{self, WebClients};
use crate::ProfileStore;

#[derive(Default)]
pub struct DeckViews {
    inner: Mutex<Inner>,
    /// State pushes for the views, handled on their own thread ([`on_state`]).
    pushes: std::sync::OnceLock<std::sync::mpsc::Sender<String>>,
    /// "What is on screen may have changed", handled on its own thread ([`visibility_changed`]).
    on_screen: std::sync::OnceLock<std::sync::mpsc::Sender<()>>,
}

/// The one processed copy of every deck profile (all their folders, dial slots and tiles, final
/// titles and icons), kept current as profiles and live state change. A client does not hold
/// one of its own: it points at a page of this (its active profile, its open folder or slot).
#[derive(Default)]
struct Snap {
    profiles: HashMap<String, Arc<ProcessedProfile>>,
    /// The document each processed profile was made from or checked against. A state change patches
    /// a profile's pages only when this is the document being read; otherwise the profile is
    /// processed whole from it (an `Arc` is kept, so an address can never be mistaken for another
    /// document's).
    at: HashMap<String, Arc<Value>>,
    /// Profiles processed whole so far, and pages made (tests: what a save or a state push really did).
    processed: u64,
    pages: u64,
}

impl Snap {
    /// The processed profile `id`, made now when it has not been yet.
    fn profile(&mut self, doc: &Arc<Value>, rt: &dyn Live, id: &str) -> Option<Arc<ProcessedProfile>> {
        if let Some(p) = self.profiles.get(id) {
            return Some(Arc::clone(p));
        }
        let made = Arc::new(deck_view::process_profile(deck_view::profile_by_id(doc, id)?, &|i: &str| rt.get(i)));
        self.profiles.insert(id.to_owned(), Arc::clone(&made));
        self.at.insert(id.to_owned(), Arc::clone(doc));
        Some(made)
    }

    /// The deck document was replaced: process the profiles that changed again and forget the
    /// removed ones. `old` is the document that was replaced; a profile equal to its old self, and
    /// processed from or checked against it, is left alone (live state reaches it through
    /// [`Snap::update`]); one never processed is made when first read. None: process every profile
    /// again. The ids of the profiles that came out different.
    fn rebuild(&mut self, doc: &Arc<Value>, rt: &dyn Live, old: Option<&Arc<Value>>) -> std::collections::HashSet<String> {
        let ids: Vec<String> = deck_view::profile_ids(doc);
        let mut changed = std::collections::HashSet::new();
        self.profiles.retain(|id, _| ids.contains(id));
        self.at.retain(|id, _| ids.contains(id));
        for id in ids {
            let held = self.profiles.contains_key(&id);
            let same = old.is_some_and(|old| {
                deck_view::profile_by_id(old, &id).is_some_and(|before| Some(before) == deck_view::profile_by_id(doc, &id))
                    && (!held || self.at.get(&id).is_some_and(|at| Arc::ptr_eq(at, old)))
            });
            if same {
                if held {
                    self.at.insert(id, Arc::clone(doc));
                }
                continue;
            }
            if self.reprocess(doc, rt, &id) {
                changed.insert(id);
            }
        }
        changed
    }

    /// Process profile `id` again, whole; true when it differs from what was held.
    fn reprocess(&mut self, doc: &Arc<Value>, rt: &dyn Live, id: &str) -> bool {
        let Some(profile) = deck_view::profile_by_id(doc, id) else {
            self.at.remove(id);
            return self.profiles.remove(id).is_some();
        };
        let made = deck_view::process_profile(profile, &|i: &str| rt.get(i));
        self.processed += 1;
        self.at.insert(id.to_owned(), Arc::clone(doc));
        if self.profiles.get(id).is_some_and(|old| **old == made) {
            return false;
        }
        self.profiles.insert(id.to_owned(), Arc::new(made));
        true
    }

    /// The live state of `ids` changed. Each profile that holds one of them is brought up to date:
    /// only the pages made from them are made again when the profile is the one held (the common
    /// case, a plugin ticking), the whole profile otherwise. The ids of those that came out different.
    fn update(&mut self, doc: &Arc<Value>, rt: &dyn Live, ids: &std::collections::HashSet<String>) -> std::collections::HashSet<String> {
        let touched: Vec<String> = self.profiles.iter().filter(|(_, p)| p.instances.iter().any(|i| ids.contains(i))).map(|(id, _)| id.clone()).collect();
        let mut changed = std::collections::HashSet::new();
        for id in touched {
            let current = self.at.get(&id).is_some_and(|at| Arc::ptr_eq(at, doc));
            let patched = current
                .then(|| {
                    let profile = deck_view::profile_by_id(doc, &id)?;
                    self.profiles[&id].reprocess(profile, ids, &|i: &str| rt.get(i))
                })
                .flatten();
            match patched {
                Some((next, made)) => {
                    self.pages += made as u64;
                    if next != *self.profiles[&id] {
                        self.profiles.insert(id.clone(), Arc::new(next));
                        changed.insert(id);
                    }
                }
                None => {
                    if self.reprocess(doc, rt, &id) {
                        changed.insert(id);
                    }
                }
            }
        }
        changed
    }
}

/// What an overlay profile shows: every item's final view (the one resolver, `resolve_slice_view`).
/// The overlay's counterpart of a processed deck profile; the host keeps one per profile in use.
#[derive(Default, PartialEq)]
struct OverlayProcessed {
    views: HashMap<String, deck_view::SliceView>,
    /// The ids plugins know its actions by.
    actions: std::collections::HashSet<String>,
}

/// An overlay client: the overlay window, or the overlay editor's canvas. It points at one profile
/// and the ink its icons are drawn in.
struct OverlayClient {
    profile: String,
    ink: String,
}

#[derive(Default)]
struct Inner {
    snap: Snap,
    overlay: HashMap<String, Arc<OverlayProcessed>>,
    overlay_clients: HashMap<String, OverlayClient>,
    devices: HashMap<String, Entry>,
    /// Devices whose link announced `icon_atlas` (this connection): their views carry icon
    /// descriptors, not refs.
    atlas: std::collections::HashSet<String>,
}

/// What a device may show: the profiles of its type it may use, and its own default
/// (Devices → the device → Profiles). The device's view only ever sees the deck through this.
struct Scope {
    profile_type: String,
    profiles: Option<Vec<String>>,
    default: Option<String>,
}

/// The profile of `doc` (a device's scoped deck) whose auto-open rule matches `signals` best;
/// None when no rule matches (the device then shows its own default). Rules are tested against the
/// device's own profiles only, so each device resolves within what it may show. The deck has no
/// pointer, so screen-area rules never match here.
fn pick_for(doc: &impl AsDeck, signals: &nervedeck_events::Snapshot) -> Option<String> {
    let deck = doc.deck();
    let ctx = nervedeck_core::auto_open::Context { signals: Some(signals), pointer: None };
    nervedeck_core::auto_open::pick(deck.profiles(), &ctx).and_then(|p| p["id"].as_str()).map(str::to_owned)
}

impl Scope {
    fn of(c: &web_clients::ApprovedClient) -> Scope {
        Scope { profile_type: c.profile_type().to_owned(), profiles: c.deck_profiles.clone(), default: c.deck_default.clone() }
    }

    fn of_device(r: &crate::plugin_devices::DeviceRecord) -> Scope {
        Scope { profile_type: r.profile_type.clone(), profiles: r.deck_profiles.clone(), default: r.deck_default.clone() }
    }

    /// The scope of device `id` (a plugin device or a paired phone) and its lock; the grid for a stranger.
    fn lookup(id: &str) -> (Scope, Option<String>) {
        if let Some(r) = crate::plugin_devices::record(id) {
            return (Scope::of_device(&r), r.deck_lock);
        }
        match web_clients::load_approved().into_iter().find(|c| c.id == id) {
            Some(c) => (Scope::of(&c), c.deck_lock),
            None => (Scope::grid(), None),
        }
    }

    fn grid() -> Scope {
        Scope { profile_type: nervedeck_core::deck::GRID_TYPE.to_owned(), profiles: None, default: None }
    }

    /// The deck as this device sees it: its profiles, borrowed from the document.
    fn deck<'a>(&'a self, doc: &'a Value) -> Deck<'a> {
        Deck::of(doc, &self.profile_type, self.profiles.as_deref(), self.default.as_deref())
    }
}

struct Entry {
    scope: Scope,
    state: ViewState,
    rev: u64,
    /// The view the device has (what a patch is made against).
    sent: Option<DeckView>,
    /// A session of the device has the view open.
    open: bool,
    /// The device draws icon descriptors (`icon_atlas`); the ink (`#rrggbb`) of its tiles' icons and
    /// of its profile cards' icons. None = refs.
    wire_tint: Option<(String, String)>,
    /// The image each item of the device's view shows now (`tiles:<id>` / `profiles:<id>` → image id):
    /// what the device keeps. An image it has is never sent again; one it lacks goes with the event.
    icons: HashMap<String, String>,
    /// An editor's canvas (`preview:<id>`): its ink. It gets the view as an event of the config window.
    preview: Option<String>,
}

/// The live state of instances, asked one at a time. A plugin's reader threads write the one state
/// cache; the resolver reads only what a profile holds, so it asks for those instances and never
/// copies the whole map. A state that changes meanwhile is not lost: every change queues another
/// update (`on_state`) of the profiles that hold it.
trait Live {
    fn get(&self, id: &str) -> Option<SliceRuntime>;
}

/// Tests keep their state in a plain map.
#[cfg(test)]
type Runtime = HashMap<String, SliceRuntime>;

#[cfg(test)]
impl Live for Runtime {
    fn get(&self, id: &str) -> Option<SliceRuntime> {
        HashMap::get(self, id).cloned()
    }
}

/// The state cache the plugins write (`plugin_host::StateCache`).
struct Cache<'a>(&'a StateCache);

impl Live for Cache<'_> {
    fn get(&self, id: &str) -> Option<SliceRuntime> {
        self.0.lock().unwrap().get(id).cloned()
    }
}

fn runtime(app: &AppHandle) -> Cache<'_> {
    Cache(app.state::<StateCache>().inner())
}

fn views(app: &AppHandle) -> tauri::State<'_, Arc<DeckViews>> {
    app.state::<Arc<DeckViews>>()
}


impl Entry {
    /// `doc`: the whole deck document; the view is made of this device's part of it.
    fn build(&mut self, doc: &Arc<Value>, snap: &mut Snap, rt: &dyn Live) -> DeckView {
        self.rev += 1;
        let processed = self.state.profile.as_deref().and_then(|id| snap.profile(doc, rt, id));
        let doc = self.scope.deck(doc);
        self.state.view_of(&doc, self.rev, processed.as_deref())
    }
}

/// The wire form of a view for `entry`'s device: icon descriptors when it asked for them, and the
/// images of the icons it does not have yet. The device keeps the image of every tile it shows, so a
/// tile that did not change names an image it already has and nothing is sent for it. `full`: `view`
/// is the whole view (the device now shows exactly its icons); else a tile patch (the other tiles keep theirs).
fn wire(entry: &mut Entry, mut view: Value, full: bool) -> (Value, Vec<nervedeck_link_protocol::binary::Asset>) {
    let Some((tint, card_tint)) = &entry.wire_tint else { return (view, Vec::new()) };
    let patched: Vec<String> = if full {
        Vec::new()
    } else {
        view["tiles"].as_array().into_iter().flatten().filter_map(|t| t["id"].as_str().map(|id| format!("tiles:{id}"))).collect()
    };
    let named = crate::icon_assets::wire_view(&mut view, tint, card_tint);
    let have: std::collections::HashSet<String> = entry.icons.values().cloned().collect();
    if full {
        entry.icons.clear();
    }
    for key in &patched {
        entry.icons.remove(key);
        // and the icons of its dial actions (`<key>#<n>`)
        let nested = format!("{key}#");
        entry.icons.retain(|k, _| !k.starts_with(&nested));
    }
    let mut seen = std::collections::HashSet::new();
    let assets: Vec<_> = named
        .iter()
        .map(|(_, id)| id)
        .filter(|id| !have.contains(*id) && seen.insert(*id))
        .filter_map(|id| crate::icon_assets::asset_of(id))
        .collect();
    entry.icons.extend(named);
    (view, assets)
}

/// The images as frames sent just before the answer to a command.
/// Lock device `id`'s deck to `profile` (None: unlocked), wherever the device is kept.
fn set_lock(id: &str, profile: Option<String>) {
    if crate::plugin_devices::record(id).is_some() {
        crate::plugin_devices::set_deck_lock(id, profile);
    } else {
        web_clients::set_deck_lock(id, profile);
    }
}

fn asset_frames(assets: &[nervedeck_link_protocol::binary::Asset]) -> Vec<Vec<u8>> {
    assets.iter().filter_map(|a| nervedeck_link_protocol::binary::asset(&a.name, a.live, &a.bytes)).collect()
}

/// The device announced (or did not) `icon_atlas` for its new connection.
pub fn set_atlas(app: &AppHandle, device: &str, on: bool) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let mut inner = views.inner.lock().unwrap();
    if on {
        inner.atlas.insert(device.to_owned());
    } else {
        inner.atlas.remove(device);
    }
}

/// Send an event of the deck view; with the images it names as one frame when it has any.
fn send(app: &AppHandle, device: &str, event: &str, (payload, assets): (Value, Vec<nervedeck_link_protocol::binary::Asset>)) {
    // A device a plugin brought gets it as a `device_event` frame, the images inside it.
    if crate::plugin_devices::owner(app, device).is_some() {
        crate::plugin_devices::send_event(app, device, event, payload, assets.into_iter().map(|a| (a.name, a.bytes)).collect());
        return;
    }
    let frame = json!({ "event": event, "payload": payload }).to_string();
    log::debug!("deck view: {event} to {device}: {} B + images {:?}", frame.len(), assets.iter().map(|a| a.name.as_str()).collect::<Vec<_>>());
    let clients = app.state::<Arc<WebClients>>();
    match (assets.is_empty(), nervedeck_link_protocol::binary::event_with_assets(&frame, &assets)) {
        (false, Some(bundle)) => clients.send_bytes_to(device, &bundle),
        _ => clients.send_to(device, &frame),
    }
}

/// Send `device` what changed since the view it has: nothing, a tile patch, or the whole view.
/// An editor's canvas gets the whole view as an event of the config window, its icons drawn in
/// its own ink.
fn push(app: &AppHandle, device: &str, entry: &mut Entry, snap: &mut Snap, doc: &Arc<Value>, rt: &dyn Live) {
    if !entry.open {
        return;
    }
    let rev = entry.rev;
    let view = entry.build(doc, snap, rt);
    if let Some(ink) = entry.preview.clone() {
        if entry.sent.as_ref().is_some_and(|old| *old == view) {
            entry.rev = rev;
            return;
        }
        emit_preview(app, device, &view, &ink);
        entry.sent = Some(view);
        visibility_changed(app);
        return;
    }
    match &entry.sent {
        Some(old) if deck_view::same_layout(old, &view) => {
            let tiles = deck_view::changed_tiles(old, &view);
            if tiles.is_empty() {
                entry.rev = rev; // nothing new: the device keeps its rev
                return;
            }
            let wired = wire(entry, json!({ "rev": view.rev, "base": old.rev, "tiles": tiles }), false);
            send(app, device, "deck-tiles", wired);
        }
        _ => {
            let wired = wire(entry, serde_json::to_value(&view).unwrap_or_default(), true);
            send(app, device, "deck-view", wired);
            // Another layout: other actions are on screen (a tile patch keeps the same ones).
            visibility_changed(app);
        }
    }
    entry.sent = Some(view);
}

/// The view of an editor's canvas as the config window draws it: icons as descriptors in `ink`.
fn preview_json(view: &DeckView, ink: &str) -> Value {
    let mut v = serde_json::to_value(view).unwrap_or_default();
    crate::icon_assets::desktop_view(&mut v, ink);
    v
}

fn emit_preview(app: &AppHandle, device: &str, view: &DeckView, ink: &str) {
    let client = device.strip_prefix("preview:").unwrap_or(device);
    let _ = app.emit("deck-preview", json!({ "client": client, "view": preview_json(view, ink) }));
}

/// The ink of a hardware deck: its keys are lit screens, drawn on black whatever the theme is (a
/// light theme's dark ink would be lost on them).
const KEY_INK: &str = "#ffffff";

/// The ink a device's icons are drawn in, for tiles and profile cards alike: the theme's on a
/// phone, [`KEY_INK`] on a plugin's device. What the device names (`tint`, `card_tint`) is ignored:
/// the PC owns the ink.
fn wire_ink(device: &str) -> (String, String) {
    let ink = if crate::plugin_devices::record(device).is_some() { KEY_INK.to_owned() } else { crate::icon_assets::theme_ink() };
    (ink.clone(), ink)
}

/// `deck_view_open`: the device shows a `cols` × `rows` grid. Answers its view.
/// The images the view names come as frames before the answer. `_tint` is DEPRECATED (the PC owns
/// the ink); the phones already out still send it.
pub fn open(
    app: &AppHandle,
    device: &str,
    cols: usize,
    rows: usize,
    _tint: (Option<&str>, Option<&str>),
) -> Result<(Value, Vec<Vec<u8>>), String> {
    open_assets(app, device, cols, rows).map(|(v, assets)| (v, asset_frames(&assets)))
}

/// [`open`] for a plugin device: the images as (name, bytes).
pub fn open_raw(app: &AppHandle, device: &str, cols: usize, rows: usize) -> Result<(Value, Vec<(String, Vec<u8>)>), String> {
    open_assets(app, device, cols, rows).map(|(v, a)| (v, a.into_iter().map(|a| (a.name, a.bytes)).collect()))
}

fn open_assets(app: &AppHandle, device: &str, cols: usize, rows: usize) -> Result<(Value, Vec<nervedeck_link_protocol::binary::Asset>), String> {
    let whole = app.state::<ProfileStore>().snapshot();
    let doc = whole.clone();
    let rt = runtime(app);
    let (scope, lock) = Scope::lookup(device);
    let doc = scope.deck(&doc);
    let views = views(app);
    // This device's pick among its own profiles, from the signals' last values (in memory).
    let auto = pick_for(&doc, &crate::signals::bus(app).snapshot());
    let mut inner = views.inner.lock().unwrap();
    let old = inner.devices.remove(device);
    let rev = old.as_ref().map_or(0, |e| e.rev);
    let remembered = old.map(|e| e.state);
    let state = ViewState::open(&doc, remembered, lock.as_deref(), auto.as_deref(), cols, rows);
    if lock.is_some() && !state.locked {
        // Locked to a profile that is gone.
        set_lock(device, None);
    }
    let wire_tint = inner.atlas.contains(device).then(|| wire_ink(device));
    let mut entry = Entry { scope, state, rev, sent: None, open: true, wire_tint, icons: HashMap::new(), preview: None };
    let view = entry.build(&whole, &mut inner.snap, &rt);
    let (out, assets) = wire(&mut entry, serde_json::to_value(&view).map_err(|e| e.to_string())?, true);
    entry.sent = Some(view);
    inner.devices.insert(device.to_owned(), entry);
    drop(inner);
    visibility_changed(app);
    Ok((out, assets))
}

/// `deck_view_intent`: what the user did. Answers `{ view, refused? }`.
pub async fn intent(app: &AppHandle, device: &str, params: &Value) -> Result<(Value, Vec<Vec<u8>>), String> {
    intent_assets(app, device, params).await.map(|(v, assets)| (v, asset_frames(&assets)))
}

/// [`intent`] for a plugin device: the images as (name, bytes).
pub async fn intent_raw(app: &AppHandle, device: &str, params: &Value) -> Result<(Value, Vec<(String, Vec<u8>)>), String> {
    intent_assets(app, device, params).await.map(|(v, a)| (v, a.into_iter().map(|a| (a.name, a.bytes)).collect()))
}

async fn intent_assets(app: &AppHandle, device: &str, params: &Value) -> Result<(Value, Vec<nervedeck_link_protocol::binary::Asset>), String> {
    // Not a deck action: the device's theme changed its icon ink. Its view is sent again, the
    // icons re-rendered in it (their ids change with the tint, so nothing stale is reused).
    if params["intent"].as_str() == Some("set_tint") {
        return set_tint(app, device, (params["tint"].as_str(), params["card_tint"].as_str())).map(|(v, a)| (v, a));
    }
    let intent = Intent::from_params(params)?;
    let lock_change = matches!(intent, Intent::SetLock(_));
    let doc = app.state::<ProfileStore>().snapshot();
    let rt = runtime(app);
    let (effect, wired, lock) = {
        let views = views(app);
        let mut guard = views.inner.lock().unwrap();
        let inner = &mut *guard;
        let entry = inner.devices.get_mut(device).ok_or("the deck view is not open")?;
        let error_of = |id: &str| rt.get(id).is_some_and(|r| r.error.is_some());
        let mine = entry.scope.deck(&doc);
        let effect = entry.state.apply(&mine, intent, &error_of);
        entry.state.reconcile(&mine);
        let view = entry.build(&doc, &mut inner.snap, &rt);
        entry.sent = Some(view.clone());
        // Wired now, in the same step as `sent`: what the device keeps is what was last sent to it, in order.
        let wired = wire(entry, serde_json::to_value(&view).unwrap_or_default(), true);
        let lock = entry.state.locked.then(|| entry.state.profile.clone()).flatten();
        (effect, wired, lock)
    };
    if lock_change {
        set_lock(device, lock);
    }
    visibility_changed(app);
    let mut refused = Value::Null;
    match effect {
        Effect::None | Effect::Changed => {}
        Effect::Refused { reason, tile } => refused = json!({ "reason": reason, "tile": tile }),
        Effect::ClearError(id) => crate::plugin_host::clear_error(app, &id),
        Effect::Execute { profile, slice, trigger, value } => {
            let app = app.clone();
            tokio::task::spawn_blocking(move || crate::cmd_actions::execute_slice_impl(profile, slice, trigger.to_owned(), value, app))
                .await
                .map_err(|e| e.to_string())??;
        }
        Effect::ExecuteItem { slice, trigger, value } => {
            let app = app.clone();
            tokio::task::spawn_blocking(move || crate::cmd_actions::run_slice(&slice, trigger, value, &app))
                .await
                .map_err(|e| e.to_string())??;
        }
    }
    let (wire_view, assets) = wired;
    let mut out = json!({ "view": wire_view });
    if !refused.is_null() {
        out["refused"] = refused;
    }
    Ok((out, assets))
}

/// The view `entry`'s device already has, sent again as a whole, when nothing it draws changed: its
/// ink is still the theme's (or it draws no ink at all) and a view was sent. None: rebuild it.
fn resend_if_current(entry: &mut Entry, ink: Option<&(String, String)>) -> Option<(Value, Vec<nervedeck_link_protocol::binary::Asset>)> {
    if ink.is_some_and(|ink| entry.wire_tint.as_ref() != Some(ink)) {
        return None;
    }
    let sent = entry.sent.as_ref()?;
    let view = serde_json::to_value(sent).ok()?;
    Some(wire(entry, view, true))
}

/// DEPRECATED, kept for the phones already out: a screen does not tell the PC its ink, the PC owns it
/// (`refresh_ink` sends every device its view again when the theme changes). What the phone names is
/// ignored. The answer is the view the device has, rebuilt only when its ink really is another one.
fn set_tint(app: &AppHandle, device: &str, _tint: (Option<&str>, Option<&str>)) -> Result<(Value, Vec<nervedeck_link_protocol::binary::Asset>), String> {
    {
        let views = views(app);
        let mut guard = views.inner.lock().unwrap();
        let inner = &mut *guard;
        let ink = inner.atlas.contains(device).then(|| wire_ink(device));
        let entry = inner.devices.get_mut(device).ok_or("the deck view is not open")?;
        if let Some((wired, assets)) = resend_if_current(entry, ink.as_ref()) {
            return Ok((json!({ "view": wired }), assets));
        }
    }
    let doc = app.state::<ProfileStore>().snapshot();
    let rt = runtime(app);
    let views = views(app);
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    let atlas = inner.atlas.contains(device);
    let entry = inner.devices.get_mut(device).ok_or("the deck view is not open")?;
    if atlas {
        entry.wire_tint = Some(wire_ink(device));
    }
    let view = entry.build(&doc, &mut inner.snap, &rt);
    entry.sent = Some(view.clone());
    let (wired, assets) = wire(entry, serde_json::to_value(&view).map_err(|e| e.to_string())?, true);
    Ok((json!({ "view": wired }), assets))
}

/// The theme changed: every open atlas device whose icons are drawn in another ink gets its view again.
pub fn refresh_ink(app: &AppHandle) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let doc = app.state::<ProfileStore>().snapshot();
    let rt = runtime(app);
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    let atlas = inner.atlas.clone();
    for (device, entry) in inner.devices.iter_mut() {
        if !entry.open || !atlas.contains(device) {
            continue;
        }
        let ink = Some(wire_ink(device));
        if entry.wire_tint == ink {
            continue;
        }
        entry.wire_tint = ink;
        let view = entry.build(&doc, &mut inner.snap, &rt);
        entry.sent = Some(view.clone());
        let wired = wire(entry, serde_json::to_value(&view).unwrap_or_default(), true);
        send(app, device, "deck-view", wired);
    }
}

/// A runtime state changed: devices showing that instance get its tile. Called from every state
/// write (plugin reader threads, actions), so it only queues: a thread of its own takes the
/// profile and view locks (never while an emitter holds one) and folds a burst into one push.
pub fn on_state(app: &AppHandle, instance: &str) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let tx = views.pushes.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        let app = app.clone();
        let spawned = std::thread::Builder::new().name("deck-view-push".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut ids = std::collections::HashSet::from([first]);
                // A burst (a plugin fanning out to many tiles) becomes one push per device.
                std::thread::sleep(std::time::Duration::from_millis(15));
                ids.extend(rx.try_iter());
                push_states(&app, &ids);
            }
        });
        if let Err(e) = spawned {
            warn!("deck view: no push thread: {e}");
        }
        tx
    });
    let _ = tx.send(instance.to_owned());
}

fn push_states(app: &AppHandle, ids: &std::collections::HashSet<String>) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    // Nothing to do (and no copy of the profiles to make) when no profile holds one of the ids.
    {
        let inner = views.inner.lock().unwrap();
        let in_profiles = inner.snap.profiles.values().any(|p| p.instances.iter().any(|i| ids.contains(i)));
        let in_overlay = inner.overlay.values().any(|p| p.views.keys().any(|i| ids.contains(i)));
        if !in_profiles && !in_overlay {
            return;
        }
    }
    let doc = app.state::<ProfileStore>().snapshot();
    let rt = runtime(app);
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    // The one processed copy of every profile follows first; clients then read their page of it.
    let changed = inner.snap.update(&doc, &rt, ids);
    overlay_refresh(app, inner, &rt, None, Some(ids));
    for (device, entry) in inner.devices.iter_mut() {
        if entry.open && (entry.state.profile.as_ref().is_some_and(|p| changed.contains(p)) ) {
            push(app, device, entry, &mut inner.snap, &doc, &rt);
        }
    }
}

/// The actions on screen now, on any client: every tile of every open view (devices, phones and
/// the editors' canvases) and every item of each overlay profile in use.
fn on_screen(inner: &Inner, doc: &Value) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    for view in inner.devices.values().filter(|e| e.open).filter_map(|e| e.sent.as_ref()) {
        let Some(profile) = view.profile.as_deref().and_then(|id| deck_view::profile_by_id(doc, id)) else { continue };
        let tiles: std::collections::HashSet<&str> = view.tiles.iter().map(|t| t.id.as_str()).collect();
        let mut slices = Vec::new();
        nervedeck_core::deck::walk_slices(&profile["slices"], &mut slices);
        for slice in slices.into_iter().filter(|s| s["id"].as_str().is_some_and(|id| tiles.contains(id))) {
            deck_view::action_ids(slice, &mut out);
        }
    }
    for client in inner.overlay_clients.values() {
        if let Some(p) = inner.overlay.get(&client.profile) {
            out.extend(p.actions.iter().cloned());
        }
    }
    out
}

/// What some client shows may have changed: the plugins are told what appeared and disappeared.
/// Returns at once (callers hold the views lock); a burst of changes is worked out once.
fn visibility_changed(app: &AppHandle) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let tx = views.on_screen.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let app = app.clone();
        let spawned = std::thread::Builder::new().name("deck-on-screen".into()).spawn(move || {
            while rx.recv().is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(30));
                while rx.try_recv().is_ok() {}
                let Some(views) = app.try_state::<Arc<DeckViews>>() else { continue };
                let doc = app.state::<ProfileStore>().snapshot();
                let visible = on_screen(&views.inner.lock().unwrap(), &doc);
                app.state::<Arc<crate::plugin_host::PluginHost>>().set_visible(visible);
            }
        });
        if let Err(e) = spawned {
            warn!("deck view: no on-screen thread: {e}");
        }
        tx
    });
    let _ = tx.send(());
}

/// The config window is gone, and with it its canvases.
pub fn close_editors(app: &AppHandle) {
    if let Some(views) = app.try_state::<Arc<DeckViews>>() {
        let mut inner = views.inner.lock().unwrap();
        inner.devices.retain(|_, e| e.preview.is_none());
        inner.overlay_clients.retain(|client, _| client == "overlay");
    }
    visibility_changed(app);
}

/// What changed when the deck's profiles are handled again.
pub enum DeckChange {
    /// The document was saved; the one it replaced. Only the profiles that differ are processed again.
    Doc(Arc<Value>),
    /// Only who may see what changed (a device's allowed profiles or default): the document is the
    /// same, so nothing is processed again.
    Scope,
    /// The profile types plugins provide changed: every profile is processed again.
    Types,
}

/// The deck profiles were saved, or who may see them changed: every open view follows.
pub fn on_profiles(app: &AppHandle, change: DeckChange) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let doc = app.state::<ProfileStore>().snapshot();
    let rt = runtime(app);
    // A device's profiles or default may have changed with the deck.
    let clients = web_clients::load_approved();
    let records = crate::plugin_devices::load();
    let signals = crate::signals::bus(app).snapshot();
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    match &change {
        DeckChange::Doc(old) => {
            inner.snap.rebuild(&doc, &rt, Some(old));
        }
        DeckChange::Types => {
            inner.snap.rebuild(&doc, &rt, None);
        }
        DeckChange::Scope => {}
    }
    for (device, entry) in inner.devices.iter_mut() {
        if entry.preview.is_some() {
            // An editor's canvas stays where the editor put it; its scope follows the profile's type.
            if let Some(p) = entry.state.profile.as_deref().and_then(|id| deck_view::profile_by_id(&doc, id)) {
                entry.scope = Scope { profile_type: nervedeck_core::deck::profile_type(p).to_owned(), profiles: None, default: None };
            }
            entry.state.reconcile(&entry.scope.deck(&doc));
            push(app, device, entry, &mut inner.snap, &doc, &rt);
            continue;
        }
        if let Some(r) = records.iter().find(|r| r.id == *device) {
            entry.scope = Scope::of_device(r);
        } else if let Some(c) = clients.iter().find(|c| c.id == *device) {
            entry.scope = Scope::of(c);
        }
        let was_locked = entry.state.locked;
        // A rule may have been edited: the device re-picks among its profiles.
        let mine = entry.scope.deck(&doc);
        entry.state.follow_auto(&mine, pick_for(&mine, &signals).as_deref());
        entry.state.reconcile(&mine);
        if was_locked && !entry.state.locked {
            set_lock(device, None);
        }
        push(app, device, entry, &mut inner.snap, &doc, &rt);
    }
    visibility_changed(app);
}

/// A signal some rule uses changed: each device re-picks among its own profiles and follows its
/// pick when it moved (unless locked). A device whose pick did not change is left alone, so a
/// profile it switched to by hand stays until a pick really changes, and nothing is sent.
pub fn on_signals(app: &AppHandle) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let signals = crate::signals::bus(app).snapshot();
    let doc = app.state::<ProfileStore>().snapshot();
    let mut rt: Option<Cache<'_>> = None;
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    for (device, entry) in inner.devices.iter_mut() {
        // An editor's canvas does not follow the PC's pick: the editor decides what it shows.
        if entry.preview.is_some() {
            continue;
        }
        let mine = entry.scope.deck(&doc);
        if !entry.state.follow_auto(&mine, pick_for(&mine, &signals).as_deref()) || !entry.open {
            continue;
        }
        entry.state.reconcile(&mine);
        let rt = rt.get_or_insert_with(|| runtime(app));
        push(app, device, entry, &mut inner.snap, &doc, &*rt);
    }
}

/// The device's connection closed: it keeps its place for the next one.
pub fn close(app: &AppHandle, device: &str) {
    if let Some(views) = app.try_state::<Arc<DeckViews>>() {
        if let Some(e) = views.inner.lock().unwrap().devices.get_mut(device) {
            e.open = false;
            e.sent = None;
        }
    }
    visibility_changed(app);
}

/// The device was removed.
pub fn forget(app: &AppHandle, device: &str) {
    if let Some(views) = app.try_state::<Arc<DeckViews>>() {
        views.inner.lock().unwrap().devices.remove(device);
    }
    visibility_changed(app);
}

// ── The editors' canvases ─────────────────────────────────────────────────────
//
// A canvas is a client like a phone: it points at a profile and the folder or dial slot open in
// it, and gets that page of the one processed snapshot, again whenever it changes. What it adds is
// editing, which goes through the profile saves and not through here.

/// `deck_preview_open`: the canvas `client` shows `profile` (and `container`, a folder or a dial
/// slot of it), its icons drawn in `ink`. Answers the view; the same view follows as `deck-preview`
/// events while the profile or the state of anything in it changes.
#[tauri::command]
pub fn deck_preview_open(client: String, profile: String, container: Option<String>, ink: String, app: AppHandle) -> Result<Value, String> {
    let key = format!("preview:{client}");
    let doc = app.state::<ProfileStore>().snapshot();
    let rt = runtime(&app);
    let p = deck_view::profile_by_id(&doc, &profile).ok_or("no such profile")?;
    let ink = crate::icon_assets::valid_ink(&ink);
    let scope = Scope { profile_type: nervedeck_core::deck::profile_type(p).to_owned(), profiles: None, default: None };
    let state = ViewState::open_preview(&scope.deck(&doc), &profile, container.as_deref());
    let views = views(&app);
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    let rev = inner.devices.remove(&key).map_or(0, |e| e.rev);
    let mut entry = Entry { scope, state, rev, sent: None, open: true, wire_tint: None, icons: HashMap::new(), preview: Some(ink.clone()) };
    let view = entry.build(&doc, &mut inner.snap, &rt);
    let out = preview_json(&view, &ink);
    entry.sent = Some(view);
    inner.devices.insert(key, entry);
    visibility_changed(&app);
    Ok(out)
}

/// `deck_preview_close`: the canvas is gone.
#[tauri::command]
pub fn deck_preview_close(client: String, app: AppHandle) {
    if let Some(views) = app.try_state::<Arc<DeckViews>>() {
        views.inner.lock().unwrap().devices.remove(&format!("preview:{client}"));
    }
    visibility_changed(&app);
}

/// `deck_preview_art`: the images of an editor's canvas of a hardware layout, drawn by the plugin
/// that owns the layout, as its device would show `profile` (and `container`) now. Null for a
/// layout no plugin draws.
#[tauri::command]
pub async fn deck_preview_art(profile: Value, container: Option<String>, app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let ty = nervedeck_core::profile_types::get(nervedeck_core::deck::profile_type(&profile));
        let Some((plugin, layout)) = ty.and_then(|t| Some((t.plugin.clone()?, t.id.split_once(':')?.1.to_owned()))) else {
            return Ok(Value::Null);
        };
        let id = profile["id"].as_str().ok_or("a profile has an id")?.to_owned();
        let doc = json!({ "deck_profiles": [profile.clone()] });
        let rt = runtime(&app);
        let processed = deck_view::process_profile(&profile, &|i: &str| rt.get(i));
        let state = ViewState::open_preview(&doc, &id, container.as_deref());
        let mut view = state.view_of(&doc, 1, Some(&processed));
        // A canvas's view holds only what is in front of each dial; a device is sent every action
        // (a wheel shows its neighbours, a stack its place), so the plugin is too.
        let key = container.as_deref().unwrap_or("");
        if let Some(page) = processed.pages.get(key).or_else(|| processed.pages.get("")) {
            for t in &mut view.tiles {
                if let (Some(d), Some(full)) = (t.dial.as_mut(), page.tiles.iter().find(|p| p.id == t.id).and_then(|p| p.dial.as_ref())) {
                    d.all = full.all.clone();
                }
            }
        }
        // The wire form a device gets, with every image it names, in the ink a device gets.
        let mut entry = Entry { scope: Scope::grid(), state, rev: 1, sent: None, open: true, wire_tint: Some((KEY_INK.into(), KEY_INK.into())), icons: HashMap::new(), preview: None };
        let (view, assets) = wire(&mut entry, serde_json::to_value(&view).map_err(|e| e.to_string())?, true);
        crate::plugin_devices::preview(&app, &plugin, &layout, view, assets.into_iter().map(|a| (a.name, a.bytes)).collect())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── The overlay ───────────────────────────────────────────────────────────────
//
// Overlay profiles are processed the same way: one processed copy per profile, kept current, and
// each client (the overlay window, the overlay editor's canvas) points at one profile and is sent
// its views again when they change.

fn overlay_process(app: &AppHandle, id: &str, rt: &dyn Live) -> Option<OverlayProcessed> {
    let profile = crate::cmd_overlay::get_overlay_profile(id.to_owned(), app.clone()).ok()?;
    let items = profile["items"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let mut actions = std::collections::HashSet::new();
    overlay_actions(items, &mut actions);
    Some(OverlayProcessed { views: resolve_with(items, rt, None), actions })
}

/// `old` after the live state of `ids` changed: only those items are resolved again, the others
/// keep the view they had (the profile itself did not change; a save goes through [`overlay_process`]).
fn overlay_update(app: &AppHandle, id: &str, old: &OverlayProcessed, rt: &dyn Live, ids: &std::collections::HashSet<String>) -> Option<OverlayProcessed> {
    let profile = crate::cmd_overlay::get_overlay_profile(id.to_owned(), app.clone()).ok()?;
    let mut views = old.views.clone();
    views.extend(resolve_with(profile["items"].as_array().map(Vec::as_slice).unwrap_or(&[]), rt, Some(ids)));
    Some(OverlayProcessed { views, actions: old.actions.clone() })
}

fn overlay_actions(items: &[Value], out: &mut std::collections::HashSet<String>) {
    for item in items {
        deck_view::action_ids(item, out);
        for nested in [&item["kind"]["slices"], &item["kind"]["items"]] {
            if let Some(list) = nested.as_array() {
                overlay_actions(list, out);
            }
        }
    }
}

fn overlay_json(p: &OverlayProcessed, ink: &str) -> Value {
    crate::icon_assets::resolve_views(p.views.clone(), ink, crate::icon_assets::ICON_PX)
}

/// The views client `client` shows now: it points at `profile` (None `ink`: the overlay theme's).
/// The same views follow as `overlay-views` events while anything in the profile changes.
pub fn overlay_open(app: &AppHandle, client: &str, profile: &str, ink: Option<&str>) -> Result<Value, String> {
    let ink = ink.map_or_else(crate::icon_assets::theme_ink, crate::icon_assets::valid_ink);
    let rt = runtime(app);
    let views = views(app);
    let mut guard = views.inner.lock().unwrap();
    let inner = &mut *guard;
    if !inner.overlay.contains_key(profile) {
        let made = overlay_process(app, profile, &rt).ok_or("no such profile")?;
        inner.overlay.insert(profile.to_owned(), Arc::new(made));
    }
    let out = overlay_json(&inner.overlay[profile], &ink);
    inner.overlay_clients.insert(client.to_owned(), OverlayClient { profile: profile.to_owned(), ink });
    visibility_changed(app);
    Ok(out)
}

#[tauri::command]
pub fn overlay_view_open(client: String, profile: String, ink: Option<String>, app: AppHandle) -> Result<Value, String> {
    overlay_open(&app, &client, &profile, ink.as_deref())
}

pub fn overlay_close(app: &AppHandle, client: &str) {
    if let Some(views) = app.try_state::<Arc<DeckViews>>() {
        views.inner.lock().unwrap().overlay_clients.remove(client);
    }
    visibility_changed(app);
}

#[tauri::command]
pub fn overlay_view_close(client: String, app: AppHandle) {
    overlay_close(&app, &client);
}

/// Process the overlay profiles again (`only`: those that hold one of these instances; None: the
/// profile `which`, it was saved or removed) and send the clients on the ones that came out different.
fn overlay_refresh(app: &AppHandle, inner: &mut Inner, rt: &dyn Live, which: Option<&str>, ids: Option<&std::collections::HashSet<String>>) {
    let touched: Vec<String> = match (which, ids) {
        (Some(id), _) => vec![id.to_owned()],
        (None, Some(ids)) => inner.overlay.iter().filter(|(_, p)| p.views.keys().any(|i| ids.contains(i))).map(|(id, _)| id.clone()).collect(),
        _ => Vec::new(),
    };
    for id in touched {
        // A state change makes again only the items it reached; a save, the whole profile.
        let made = match (which, ids, inner.overlay.get(&id)) {
            (None, Some(ids), Some(old)) => overlay_update(app, &id, old, rt, ids).or_else(|| overlay_process(app, &id, rt)),
            _ => overlay_process(app, &id, rt),
        };
        let same = match (&made, inner.overlay.get(&id)) {
            (Some(m), Some(old)) => **old == *m,
            (None, None) => true,
            _ => false,
        };
        if same {
            continue;
        }
        match made {
            Some(m) => {
                inner.overlay.insert(id.clone(), Arc::new(m));
            }
            None => {
                inner.overlay.remove(&id);
            }
        }
        for (client, c) in inner.overlay_clients.iter().filter(|(_, c)| c.profile == id) {
            let views = inner.overlay.get(&id).map_or_else(|| json!({}), |p| overlay_json(p, &c.ink));
            let _ = app.emit("overlay-views", json!({ "client": client, "profile": id, "views": views }));
        }
    }
}

/// An overlay profile was saved or deleted: its processed copy and its clients follow.
pub fn on_overlay_profile(app: &AppHandle, id: &str) {
    let Some(views) = app.try_state::<Arc<DeckViews>>() else { return };
    let rt = runtime(app);
    let mut guard = views.inner.lock().unwrap();
    overlay_refresh(app, &mut guard, &rt, Some(id), None);
    drop(guard);
    visibility_changed(app);
}

/// What each of `slices` shows against the live state (folders recursed): the one per-item resolver,
/// for an overlay profile's items. `only`: just those items (a state change reached them); the rest
/// of the tree is walked and not resolved.
fn resolve_with(slices: &[Value], rt: &dyn Live, only: Option<&std::collections::HashSet<String>>) -> HashMap<String, deck_view::SliceView> {
    let mut out = HashMap::new();
    fn walk(slices: &[Value], rt: &dyn Live, only: Option<&std::collections::HashSet<String>>, out: &mut HashMap<String, deck_view::SliceView>) {
        for s in slices {
            let Some(id) = s["id"].as_str() else { continue };
            if only.is_none_or(|only| only.contains(id)) {
                let live = rt.get(id);
                let mut view = deck_view::resolve_slice_view(s, live.as_ref());
                // The overlay draws no badge: an alert shows as its error does.
                if live.is_some_and(|r| r.flash == Some(deck_view::Flash::Alert)) {
                    view.error.get_or_insert_with(|| deck_view::ALERT_MESSAGE.to_owned());
                }
                out.insert(id.to_owned(), view);
            }
            for nested in [&s["kind"]["slices"], &s["kind"]["items"]] {
                if let Some(list) = nested.as_array() {
                    walk(list, rt, only, out);
                }
            }
        }
    }
    walk(slices, rt, only, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        let state = ViewState::open(&json!({}), None, None, None, 4, 4);
        Entry { scope: Scope::grid(), state, rev: 0, sent: None, open: true, wire_tint: Some(("#ffffff".into(), "#ffffff".into())), icons: HashMap::new(), preview: None }
    }

    /// A device picks among its own profiles only, from the signals' last values.
    #[test]
    fn a_device_picks_within_its_own_profiles() {
        let doc = json!({ "deck_profiles": [
            { "id": "code", "name": "Code", "auto_open": { "match": "code" } },
            { "id": "pdf", "name": "PDF", "auto_open": { "conditions": [{ "kind": "signal", "signal": "files.extension", "value": ["pdf"] }] } },
        ] });
        let snap = |pairs: &[(&str, Value)]| pairs.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<nervedeck_events::Snapshot>();
        let all = Scope { profile_type: nervedeck_core::deck::GRID_TYPE.to_owned(), profiles: None, default: None };
        let only_pdf = Scope { profile_type: nervedeck_core::deck::GRID_TYPE.to_owned(), profiles: Some(vec!["pdf".into()]), default: None };
        let on_code = snap(&[("core.window.app", json!("code"))]);
        assert_eq!(pick_for(&all.deck(&doc), &on_code).as_deref(), Some("code"));
        assert_eq!(pick_for(&only_pdf.deck(&doc), &on_code), None, "a device that can't open it has no pick: it shows its default");
        assert_eq!(pick_for(&all.deck(&doc), &snap(&[])), None, "no value: no rule holds");
        let pdf = snap(&[("files.extension", json!(["pdf"]))]);
        assert_eq!(pick_for(&only_pdf.deck(&doc), &pdf).as_deref(), Some("pdf"));
    }

    fn btn(id: &str, label: &str) -> Value {
        json!({ "id": id, "label": label, "show_title": true, "kind": { "type": "key", "plugin": "p", "action_type": id } })
    }

    /// An overlay profile's items are resolved one by one: resolving only the ones a state change
    /// reached gives the same views as resolving them all.
    #[test]
    fn resolving_only_the_changed_overlay_items_matches_resolving_them_all() {
        let items = vec![
            btn("a", "A"),
            json!({ "id": "dir", "label": "Dir", "kind": { "type": "folder", "items": [btn("b", "B"), btn("c", "C")] } }),
            btn("d", "D"),
        ];
        let mut rt = Runtime::new();
        rt.insert("b".into(), SliceRuntime { label: Some("Live B".into()), ..Default::default() });
        rt.insert("d".into(), SliceRuntime { error: Some("e".into()), ..Default::default() });
        let all = resolve_with(&items, &rt, None);
        assert_eq!(all.len(), 5, "every item, folders recursed");
        let only = resolve_with(&items, &rt, Some(&ids(&["b", "d", "nope"])));
        assert_eq!(only.len(), 2);
        for (id, view) in &only {
            assert_eq!(view, &all[id], "{id}");
        }
        assert_eq!(only["b"].label, "Live B");
    }

    fn deck(v: Value) -> Arc<Value> {
        Arc::new(v)
    }

    fn first_title(snap: &Snap, profile: &str) -> String {
        snap.profiles[profile].pages[""].tiles.iter().find(|t| t.col == 0 && t.row == 0).unwrap().title.clone()
    }

    fn ids(list: &[&str]) -> std::collections::HashSet<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    /// There is one processed copy of every profile; a state push reprocesses only the profiles that
    /// hold the instance, and says which ones really came out different.
    #[test]
    fn the_snapshot_follows_only_the_profiles_that_hold_a_changed_instance() {
        let doc = deck(json!({ "deck_profiles": [
            { "id": "a", "name": "A", "slices": [btn("x", "X")] },
            { "id": "b", "name": "B", "slices": [btn("y", "Y")] },
        ] }));
        let mut rt = Runtime::new();
        let mut snap = Snap::default();
        assert_eq!(snap.rebuild(&doc, &rt, None).len(), 2, "both are processed the first time");
        assert!(snap.rebuild(&doc, &rt, None).is_empty(), "nothing differs when nothing changed");
        assert_eq!(first_title(&snap, "a"), "X");

        rt.insert("x".into(), SliceRuntime { label: Some("Pushed".into()), ..Default::default() });
        assert_eq!(snap.update(&doc, &rt, &ids(&["x"])), ids(&["a"]), "only A holds x");
        assert_eq!(first_title(&snap, "a"), "Pushed", "the snapshot holds the final title");
        assert_eq!(first_title(&snap, "b"), "Y");
        assert!(snap.update(&doc, &rt, &ids(&["x"])).is_empty(), "the same state again changes nothing, so nothing is sent");

        // A profile removed from the deck leaves the snapshot.
        let only_b = deck(json!({ "deck_profiles": [doc["deck_profiles"][1].clone()] }));
        snap.rebuild(&only_b, &rt, Some(&doc));
        assert!(!snap.profiles.contains_key("a") && !snap.at.contains_key("a"));
    }

    /// A save processes the profiles that changed, not all of them; a change of who may see what
    /// processes none.
    #[test]
    fn a_save_processes_only_the_profiles_that_changed() {
        let profile = |id: &str, label: &str| json!({ "id": id, "name": id, "slices": [btn(&format!("{id}-b"), label)] });
        let all: Vec<Value> = ["a", "b", "c", "d", "e"].iter().map(|id| profile(id, "X")).collect();
        let old = deck(json!({ "deck_profiles": all }));
        let rt = Runtime::new();
        let mut snap = Snap::default();
        snap.rebuild(&old, &rt, None);
        assert_eq!(snap.processed, 5, "the first time: all");

        // Edit one of five: one is processed, and it is the one that comes out different.
        let mut edited = (*old).clone();
        edited["deck_profiles"][2] = profile("c", "Edited");
        let edited = deck(edited);
        let changed = snap.rebuild(&edited, &rt, Some(&old));
        assert_eq!(snap.processed, 6, "only the edited profile");
        assert_eq!(changed, ids(&["c"]));

        // The same document again (a save with no change): none.
        snap.rebuild(&edited, &rt, Some(&edited));
        assert_eq!(snap.processed, 6);

        // A profile added is processed; one removed is forgotten and nothing is processed for it.
        let mut added = (*edited).clone();
        added["deck_profiles"].as_array_mut().unwrap().push(profile("f", "New"));
        let added = deck(added);
        snap.rebuild(&added, &rt, Some(&edited));
        assert_eq!(snap.processed, 7);
        let mut removed = (*added).clone();
        removed["deck_profiles"].as_array_mut().unwrap().remove(0);
        let removed = deck(removed);
        snap.rebuild(&removed, &rt, Some(&added));
        assert_eq!(snap.processed, 7);
        assert!(!snap.profiles.contains_key("a"));

        // Reordering changes no profile: none processed (the order is read by each view).
        let mut reordered = (*removed).clone();
        reordered["deck_profiles"].as_array_mut().unwrap().reverse();
        snap.rebuild(&deck(reordered), &rt, Some(&removed));
        assert_eq!(snap.processed, 7);
    }

    /// Live state that arrived before a save is not lost by the save: a profile the save leaves
    /// alone keeps what its instances reported.
    #[test]
    fn a_profile_a_save_leaves_alone_keeps_its_live_state() {
        let doc = deck(json!({ "deck_profiles": [
            { "id": "a", "name": "A", "slices": [btn("x", "X")] },
            { "id": "b", "name": "B", "slices": [btn("y", "Y")] },
        ] }));
        let mut rt = Runtime::new();
        let mut snap = Snap::default();
        snap.rebuild(&doc, &rt, None);
        rt.insert("x".into(), SliceRuntime { label: Some("Pushed".into()), ..Default::default() });
        snap.update(&doc, &rt, &ids(&["x"]));
        let mut edited = (*doc).clone();
        edited["deck_profiles"][1]["name"] = json!("B2");
        let edited = deck(edited);
        snap.rebuild(&edited, &rt, Some(&doc));
        assert_eq!(first_title(&snap, "a"), "Pushed");
        // And it still follows state afterwards, from the new document.
        rt.insert("x".into(), SliceRuntime { label: Some("Again".into()), ..Default::default() });
        snap.update(&edited, &rt, &ids(&["x"]));
        assert_eq!(first_title(&snap, "a"), "Again");
    }

    /// A state push makes again only the pages that hold the instance; the profile is not processed whole.
    #[test]
    fn a_state_push_makes_only_the_page_that_holds_the_instance() {
        let folder = json!({ "id": "f", "label": "F", "show_title": true, "kind": { "type": "folder", "slices": [btn("inside", "I")] } });
        let doc = deck(json!({ "deck_profiles": [{ "id": "a", "name": "A", "slices": [btn("x", "X"), folder] }] }));
        let mut rt = Runtime::new();
        let mut snap = Snap::default();
        snap.rebuild(&doc, &rt, None);
        assert_eq!((snap.processed, snap.pages), (1, 0));
        rt.insert("inside".into(), SliceRuntime { label: Some("Live".into()), ..Default::default() });
        assert_eq!(snap.update(&doc, &rt, &ids(&["inside"])), ids(&["a"]));
        assert_eq!((snap.processed, snap.pages), (1, 1), "the folder's page, not the whole profile");
        assert_eq!(snap.profiles["a"].pages["f"].tiles.iter().find(|t| t.id == "inside").unwrap().title, "Live");
        assert_eq!(first_title(&snap, "a"), "X", "the profile's own page is the one it was");
    }

    /// A profile made from another document is processed whole, never patched: after a save whose
    /// rebuild has not run yet, or for a document that merely looks the same.
    #[test]
    fn a_profile_from_another_document_is_processed_whole() {
        let one = deck(json!({ "deck_profiles": [{ "id": "a", "name": "A", "slices": [btn("x", "X")] }] }));
        let two = deck(json!({ "deck_profiles": [{ "id": "a", "name": "A", "slices": [btn("x", "Renamed")] }] }));
        let mut rt = Runtime::new();
        let mut snap = Snap::default();
        snap.rebuild(&one, &rt, None);
        rt.insert("x".into(), SliceRuntime { state: Some("1".into()), ..Default::default() });
        // The document was replaced and the snapshot was not told yet: a state push reads the new one.
        snap.update(&two, &rt, &ids(&["x"]));
        assert_eq!(snap.processed, 2, "processed whole from the document it read");
        assert_eq!(first_title(&snap, "a"), "Renamed");
        // Now it is current for that document: the next push patches.
        snap.update(&two, &rt, &ids(&["x"]));
        assert_eq!(snap.processed, 2);
    }

    /// A rebuild does not trust a profile that was processed from some other document than the one
    /// it replaces.
    #[test]
    fn a_rebuild_reprocesses_a_profile_not_checked_against_the_old_document() {
        let one = deck(json!({ "deck_profiles": [{ "id": "a", "name": "A", "slices": [btn("x", "X")] }] }));
        let two = deck(json!({ "deck_profiles": [{ "id": "a", "name": "A", "slices": [btn("x", "Two")] }] }));
        let three = deck(two.as_ref().clone());
        let rt = Runtime::new();
        let mut snap = Snap::default();
        snap.rebuild(&one, &rt, None);
        // Saves two and three arrive out of order: the rebuild for three runs with `two` as the one it
        // replaced, but the profile was made from `one`. It must be processed, not skipped.
        snap.rebuild(&three, &rt, Some(&two));
        assert_eq!(first_title(&snap, "a"), "Two");
    }

    /// The state cache is read one instance at a time while plugin threads write it: nothing is lost,
    /// and after the last write the next update shows the last state.
    #[test]
    fn reading_the_state_cache_while_plugins_write_it_loses_nothing() {
        let doc = deck(json!({ "deck_profiles": [{ "id": "a", "slices": [btn("x", "X"), btn("y", "Y")] }] }));
        let cache: Arc<StateCache> = Arc::new(Mutex::new(HashMap::new()));
        let writer = {
            let cache = cache.clone();
            std::thread::spawn(move || {
                for i in 0..2000 {
                    let mut g = cache.lock().unwrap();
                    g.insert("x".into(), SliceRuntime { label: Some(format!("v{i}")), ..Default::default() });
                    g.insert("y".into(), SliceRuntime { state: Some(i.to_string()), ..Default::default() });
                }
            })
        };
        let mut snap = Snap::default();
        let both = ids(&["x", "y"]);
        snap.rebuild(&doc, &Cache(&cache), None);
        while !writer.is_finished() {
            snap.update(&doc, &Cache(&cache), &both);
        }
        writer.join().unwrap();
        snap.update(&doc, &Cache(&cache), &both);
        let tile = snap.profiles["a"].pages[""].tiles.iter().find(|t| t.id == "x").unwrap().title.clone();
        assert_eq!(tile, "v1999", "the last state is what the snapshot shows");
    }

    /// A client is only a pointer: two clients on the same profile read the same processed page.
    #[test]
    fn clients_read_their_page_of_the_one_snapshot() {
        let doc = deck(json!({ "deck_profiles": [{ "id": "a", "name": "A", "show_labels": true, "slices": [btn("x", "X")] }] }));
        let rt = Runtime::new();
        let mut snap = Snap::default();
        let mut phone = entry();
        phone.state = ViewState::open(&doc, None, None, Some("a"), 4, 4);
        let mut editor = entry();
        editor.state = ViewState::open_preview(&doc, "a", None);
        editor.preview = Some("#ffffff".into());
        let on_phone = phone.build(&doc, &mut snap, &rt);
        let in_editor = editor.build(&doc, &mut snap, &rt);
        assert_eq!(snap.profiles.len(), 1, "one processed copy, however many clients");
        assert_eq!((on_phone.cols, on_phone.rows, on_phone.tiles.len()), (4, 4, 16), "the phone is cut to its grid");
        assert_eq!((in_editor.cols, in_editor.rows, in_editor.tiles.len()), (8, 8, 64), "the editor sees the whole grid");
        let (p, e) = (&on_phone.tiles[0], &in_editor.tiles[0]);
        assert_eq!((p.title.as_str(), e.title.as_str()), ("X", "X"));
        assert_eq!((p.cell, e.cell), (None, Some(0)));
    }

    /// A theme signal from a device whose ink is the theme's changes nothing: the view it has comes
    /// back as it was, with no image and no rebuild. Another ink, or no view sent yet, rebuilds.
    #[test]
    fn a_tint_signal_that_changes_nothing_resends_the_view_it_has() {
        let ink = ("#ffffff".to_owned(), "#ffffff".to_owned());
        let mut e = entry();
        assert!(resend_if_current(&mut e, Some(&ink)).is_none(), "no view sent yet: build one");
        e.sent = Some(ViewState::default().view_of(&json!({}), 7, None));
        let (v, assets) = resend_if_current(&mut e, Some(&ink)).expect("the ink is the theme's");
        assert_eq!(v["rev"], 7, "the same view, not a new rev");
        assert!(assets.is_empty());
        let other = ("#000000".to_owned(), "#000000".to_owned());
        assert!(resend_if_current(&mut e, Some(&other)).is_none(), "the theme's ink changed: rebuild in it");
        // A device that draws no ink (refs): nothing depends on it.
        e.wire_tint = None;
        assert!(resend_if_current(&mut e, None).is_some());
    }

    fn view(icons: &[(&str, &str)]) -> Value {
        json!({ "rev": 1, "tiles": icons.iter().map(|(id, icon)| json!({ "id": id, "icon": icon })).collect::<Vec<_>>() })
    }

    /// The device keeps the image of each tile it shows: only an image it lacks is sent.
    #[test]
    fn only_images_the_device_lacks_are_sent() {
        let mut e = entry();
        // A whole view: both images (they differ).
        assert_eq!(wire(&mut e, view(&[("a", "mic"), ("b", "play")]), true).1.len(), 2);
        // The same view again (an intent answer): nothing.
        assert_eq!(wire(&mut e, view(&[("a", "mic"), ("b", "play")]), true).1.len(), 0);
        // A patch changing one tile: its new image only.
        assert_eq!(wire(&mut e, view(&[("a", "mic-off")]), false).1.len(), 1);
        // Back to the first icon: the device dropped it when the tile changed, so it is sent again.
        assert_eq!(wire(&mut e, view(&[("a", "mic")]), false).1.len(), 1);
        // A tile that shares an image another tile has needs nothing.
        assert_eq!(wire(&mut e, view(&[("c", "play")]), false).1.len(), 0);
        // A whole view that no longer shows "play" anywhere forgets it.
        assert_eq!(wire(&mut e, view(&[("a", "mic")]), true).1.len(), 0);
        assert_eq!(wire(&mut e, view(&[("b", "play")]), false).1.len(), 1);
    }

    #[test]
    fn on_screen_is_what_the_open_views_show_and_nothing_of_a_closed_one() {
        let key = |id: &str| json!({ "id": id, "label": id, "kind": { "type": "key" } });
        let folder = json!({ "id": "f", "label": "F", "kind": { "type": "folder", "slices": [key("inside")] } });
        let multi = json!({ "id": "m", "label": "M", "kind": { "type": "multi", "actions": [{ "cid": "step1" }, { "cid": "step2" }] } });
        let doc = Arc::new(json!({ "deck_profiles": [
            { "id": "a", "name": "A", "slices": [key("x"), folder, multi] },
            { "id": "b", "name": "B", "slices": [key("other")] },
        ] }));
        let rt = Runtime::default();
        let state = ViewState::open(doc.as_ref(), None, None, Some("a"), 4, 4);
        let sent = Some(state.view(doc.as_ref(), 1, &|_: &str| None));
        let mut inner = Inner::default();
        inner.devices.insert("phone".into(), Entry { scope: Scope::grid(), state, rev: 1, sent, open: true, wire_tint: None, icons: HashMap::new(), preview: None });
        let seen = |inner: &Inner| {
            let mut ids: Vec<String> = on_screen(inner, &doc).into_iter().collect();
            ids.sort();
            ids
        };
        // Not the folder's key (it is closed) nor the other profile's.
        assert_eq!(seen(&inner), ["step1", "step2", "x"]);
        inner.devices.get_mut("phone").unwrap().open = false;
        assert!(seen(&inner).is_empty());
        // An overlay client shows its profile's actions, folders included.
        let mut actions = std::collections::HashSet::new();
        overlay_actions(&[key("o1"), json!({ "id": "of", "kind": { "type": "folder", "items": [key("o2")] } })], &mut actions);
        inner.overlay.insert("ring".into(), Arc::new(OverlayProcessed { views: resolve_with(&[], &rt, None), actions }));
        inner.overlay_clients.insert("overlay".into(), OverlayClient { profile: "ring".into(), ink: String::new() });
        assert_eq!(seen(&inner), ["o1", "o2"]);
    }
}
