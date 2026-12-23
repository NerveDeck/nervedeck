//! The icon pipeline's host side (plans/ICON_PIPELINE_PLAN.md): every icon ref becomes a
//! processed image (a PNG atlas) plus a descriptor, and a consumer only ever sees those.
//!
//! * Lucide (and `currentColor` SVGs) are rendered live at the tint and size the consumer asks
//!   for and never stored.
//! * Imported files stay where they are (the icons folder, so the picker lists them); each is
//!   processed once into a **master** (`icon-assets/<content hash>.png` + `.json`), keyed by the
//!   file's content hash, so a renamed or re-imported identical file reuses it and a replaced
//!   one gets a new master. `icon-assets/map.json` records which file maps to which hash.
//! * A `data:` image a plugin pushes goes through the same decode and caps, kept in memory only.
//! * Every image is [`nervedeck_icons::ICON_PX`] square and every consumer gets that same master. What
//!   is sent is kept in a bounded memory store, addressed by id (`nervedeck-icon://…/~/<id>.png`, and the phone's fetch by id).

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use nervedeck_icons::{bucket, content_hash, hash_id, Atlas, Descriptor, Mode, PIPELINE_VERSION};
use serde_json::{json, Value};

/// Bytes of rendered PNGs kept in memory.
const STORE_BUDGET: usize = 48 * 1024 * 1024;
/// Decoded masters kept in memory (a still is 20 KB decoded, a 20-frame animation 400 KB).
const MASTER_SLOTS: usize = 96;
/// A pushed `data:` image is held to the same size as an import.
pub const MAX_DATA_BYTES: usize = 1024 * 1024;

#[derive(Default)]
struct Store {
    /// id → rendered PNG and its descriptor.
    by_id: HashMap<String, (Arc<Vec<u8>>, Descriptor)>,
    order: VecDeque<String>,
    bytes: usize,
    /// Decoded masters by content hash.
    masters: HashMap<String, Arc<Atlas>>,
    master_order: VecDeque<String>,
    /// path → (modified, length, content hash): a file is only hashed again when it changed.
    files: HashMap<PathBuf, (SystemTime, u64, String)>,
    /// Ids of images that are not Lucide (imports, app icons, plugin pushes): a descriptor says so.
    images: std::collections::HashSet<String>,
    /// (content hash, tint) → the id made for it, so a known file is not read again.
    sized: HashMap<(String, String), String>,
}

fn store() -> &'static Mutex<Store> {
    static STORE: OnceLock<Mutex<Store>> = OnceLock::new();
    STORE.get_or_init(Default::default)
}

fn assets_dir() -> Option<PathBuf> {
    let dir = nervedeck_core::config::config_dir().ok()?.join("icon-assets");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir)
}

fn remember_master(hash: &str, atlas: Arc<Atlas>) {
    let mut s = store().lock().unwrap();
    if s.masters.insert(hash.to_owned(), atlas).is_none() {
        s.master_order.push_back(hash.to_owned());
        while s.master_order.len() > MASTER_SLOTS {
            if let Some(old) = s.master_order.pop_front() {
                s.masters.remove(&old);
            }
        }
    }
}

fn insert_rendered(png: Arc<Vec<u8>>, desc: Descriptor) {
    let mut s = store().lock().unwrap();
    if s.by_id.contains_key(&desc.id) {
        return;
    }
    s.bytes += png.len();
    s.order.push_back(desc.id.clone());
    s.by_id.insert(desc.id.clone(), (png, desc));
    while s.bytes > STORE_BUDGET && s.order.len() > 1 {
        if let Some(old) = s.order.pop_front() {
            if let Some((p, _)) = s.by_id.remove(&old) {
                s.bytes -= p.len();
            }
        }
    }
}

/// A rendered icon by id (what the `nervedeck-icon` scheme and the phone's fetch serve).
pub fn png_for(id: &str) -> Option<Arc<Vec<u8>>> {
    store().lock().unwrap().by_id.get(id).map(|(p, _)| p.clone())
}

fn descriptor_of(id: &str) -> Option<Descriptor> {
    store().lock().unwrap().by_id.get(id).map(|(_, d)| d.clone())
}

/// The descriptor as sent to a consumer.
pub fn descriptor_json(d: &Descriptor) -> Value {
    let mut v = json!({ "id": d.id, "w": d.w, "h": d.h, "frames": d.frames });
    // Not a Lucide glyph: a picture of its own (a tile with no title shows it full size).
    if store().lock().unwrap().images.contains(&d.id) {
        v["image"] = true.into();
    }
    if d.frames > 1 {
        v["delays_ms"] = json!(d.delays_ms);
        v["cols"] = d.cols.into();
    }
    if d.mode != Mode::Glyph {
        v["mode"] = d.mode.as_str().into();
        if let Some(f) = &d.fill {
            v["fill"] = f.clone().into();
        }
    }
    v
}

/// `{ lucide? ... }` — a fitted size: the bucket the consumer's pixels round up to.
pub fn px_for(px: Option<u32>) -> u32 {
    bucket(px.unwrap_or(64))
}

/// Render the icon `value` at `tint` (`#rrggbb`, for vectors). `px` sizes a Lucide glyph only
/// (rounded up to a bucket): an image is always [`nervedeck_icons::ICON_PX`] square. None when the ref is not an icon or its file is missing/unreadable.
pub fn describe(value: &str, tint: &str, px: u32) -> Option<Descriptor> {
    let b = bucket(px);
    if let Some(svg) = crate::cmd_icons::lucide_svg(value) {
        let id = hash_id(&[b"lucide", value.as_bytes(), tint.as_bytes(), &b.to_be_bytes()]);
        if let Some(d) = descriptor_of(&id) {
            return Some(d);
        }
        let atlas = nervedeck_icons::render_svg(svg, Some(tint), b).ok()?;
        let png = Arc::new(atlas.encode_png());
        let d = atlas.descriptor(id);
        insert_rendered(png, d.clone());
        return Some(d);
    }
    if let Some(uri) = value.strip_prefix("data:") {
        // Drawn by the plugin as it runs (a gauge, a number): shown just as it is, since fitting what
        // each one happens to contain would make it jump in size.
        return describe_new(&decode_data_uri(uri)?, None, tint);
    }
    let path = crate::cmd_icons::custom_icon_path(value)?;
    let bytes_hash = file_hash(&path)?;
    let d = describe_file(&path, &bytes_hash, tint)?;
    note_used(value, &bytes_hash);
    Some(d)
}

fn decode_data_uri(rest: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let (head, data) = rest.split_once(',')?;
    if data.len() > MAX_DATA_BYTES / 3 * 4 + 1024 {
        return None;
    }
    if !head.contains(";base64") {
        // `data:image/svg+xml,<svg …>` (a plugin's inline vector), percent-encoded or plain.
        return Some(percent_decode_str(data).into_bytes());
    }
    base64::engine::general_purpose::STANDARD.decode(data.trim().trim_end_matches('=')).or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(data.trim().trim_end_matches('='))).ok().filter(|b| b.len() <= MAX_DATA_BYTES)
}

fn percent_decode_str(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A file's content hash, read again only when its mtime or length changed.
fn file_hash(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let key = (meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len());
    if let Some((m, l, h)) = store().lock().unwrap().files.get(path) {
        if (*m, *l) == key {
            return Some(h.clone());
        }
    }
    let bytes = std::fs::read(path).ok()?;
    let h = content_hash(&bytes);
    store().lock().unwrap().files.insert(path.to_owned(), (key.0, key.1, h.clone()));
    Some(h)
}

fn is_svg(bytes: &[u8]) -> bool {
    String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase().contains("<svg")
}

/// Process raw bytes into a master atlas: a vector once at the still master size, anything
/// else decoded (a GIF with all its frames).
fn process(bytes: &[u8]) -> Result<Atlas, String> {
    if bytes.len() > MAX_DATA_BYTES {
        return Err(format!("icon is larger than {} KB", MAX_DATA_BYTES / 1024));
    }
    // A vector never gets a master (it is drawn at request time, in the consumer's tint).
    nervedeck_icons::decode(bytes).map_err(|e| e.to_string())
}

/// Import check for a raster image: it must decode within the caps. The master it makes is
/// kept, so [`on_imported`] right after does not decode again.
pub fn validate(bytes: &[u8]) -> Result<(), String> {
    if is_svg(bytes) {
        return nervedeck_icons::render_image_svg(std::str::from_utf8(bytes).map_err(|_| "not valid SVG text")?, None).map(|_| ()).map_err(|e| e.to_string());
    }
    let hash = content_hash(bytes);
    if store().lock().unwrap().masters.contains_key(&hash) {
        return Ok(());
    }
    let atlas = process(bytes)?;
    remember_master(&hash, Arc::new(atlas));
    Ok(())
}

fn describe_file(path: &Path, hash: &str, tint: &str) -> Option<Descriptor> {
    let key = (hash.to_owned(), tint.to_owned());
    let known = store().lock().unwrap().sized.get(&key).cloned();
    if let Some(d) = known.and_then(|id| descriptor_of(&id)) {
        return Some(d);
    }
    // A vector that draws in `currentColor` takes the tint, as Lucide does; it is read from the
    // file when its id is new (cheap: <1 ms), never stored tinted.
    let bytes = std::fs::read(path).ok()?;
    let d = describe_new(&bytes, Some(hash), tint)?;
    store().lock().unwrap().sized.insert(key, d.id.clone());
    Some(d)
}

/// Keep `atlas` as `id` (unless it is there) and describe it. `picture`: an image of its own, which
/// a screen may fill a key with; a glyph is sized like a Lucide icon.
fn keep(id: String, atlas: &Atlas, picture: bool) -> Descriptor {
    if picture {
        store().lock().unwrap().images.insert(id.clone());
    }
    if let Some(d) = descriptor_of(&id) {
        return d;
    }
    let d = atlas.descriptor(id);
    insert_rendered(Arc::new(atlas.encode_png()), d.clone());
    d
}

/// The descriptor for image bytes: a file's (with its content hash), or pushed ones.
fn describe_new(bytes: &[u8], file: Option<&str>, tint: &str) -> Option<Descriptor> {
    let hash = file.map_or_else(|| content_hash(bytes), str::to_owned);
    if let Some(mut atlas) = file.and_then(|_| nervedeck_icons::key_art_glyph(bytes, is_svg(bytes), Some(tint))) {
        // A glyph may be drawn again in the ink of the screen it is on: one with a colour must not.
        let coloured = !nervedeck_icons::is_plain(&atlas);
        nervedeck_icons::keep_visible(&mut atlas, tint);
        return Some(keep(hash_id(&[b"glyph", hash.as_bytes(), tint.as_bytes()]), &atlas, coloured));
    }
    if is_svg(bytes) {
        let text = std::str::from_utf8(bytes).ok()?;
        // Known by its id before it is drawn: a plugin's gauge comes again and again.
        let id = hash_id(&[b"svg", hash.as_bytes(), tint.as_bytes()]);
        if let Some(d) = descriptor_of(&id) {
            return Some(d);
        }
        let mut atlas = nervedeck_icons::render_image_svg(text, Some(tint)).ok()?;
        nervedeck_icons::keep_visible(&mut atlas, tint);
        return Some(keep(id, &atlas, true));
    }
    let mut master = master_for(&hash, bytes)?;
    // One master, one id: the same bytes for every screen, but for a glyph redrawn in the ink.
    let id = if !master.is_animated() && nervedeck_icons::keep_visible(Arc::make_mut(&mut master), tint) {
        hash_id(&[b"img", hash.as_bytes(), tint.as_bytes()])
    } else {
        hash_id(&[b"img", hash.as_bytes()])
    };
    Some(keep(id, &master, true))
}

/// The master for a content hash: memory, then the assets folder (same pipeline version), else
/// processed now from `bytes` and saved.
fn master_for(hash: &str, bytes: &[u8]) -> Option<Arc<Atlas>> {
    if let Some(m) = store().lock().unwrap().masters.get(hash) {
        return Some(m.clone());
    }
    if let Some(m) = load_master(hash) {
        let m = Arc::new(m);
        remember_master(hash, m.clone());
        return Some(m);
    }
    let atlas = process(bytes).ok()?;
    save_master(hash, &atlas);
    let m = Arc::new(atlas);
    remember_master(hash, m.clone());
    Some(m)
}

fn load_master(hash: &str) -> Option<Atlas> {
    let dir = assets_dir()?;
    let meta: Value = serde_json::from_slice(&std::fs::read(dir.join(format!("{hash}.json"))).ok()?).ok()?;
    if meta["ver"].as_u64()? != PIPELINE_VERSION as u64 {
        return None;
    }
    let png = std::fs::read(dir.join(format!("{hash}.png"))).ok()?;
    let delays = meta["delays_ms"].as_array()?.iter().filter_map(|d| d.as_u64().map(|d| d as u32)).collect();
    let frames = meta["frames"].as_u64()? as u32;
    let cols = meta["cols"].as_u64().map_or(frames, |c| c as u32);
    Atlas::from_png(&png, frames, cols, delays, Mode::parse(meta["mode"].as_str().unwrap_or("glyph")), meta["fill"].as_str().map(str::to_owned)).ok()
}

fn save_master(hash: &str, atlas: &Atlas) {
    let Some(dir) = assets_dir() else { return };
    let meta = json!({
        "ver": PIPELINE_VERSION,
        "frames": atlas.frames.len(),
        "cols": nervedeck_icons::atlas_cols(atlas.size().0, atlas.frames.len() as u32),
        "delays_ms": atlas.delays_ms,
        "mode": atlas.mode.as_str(),
        "fill": atlas.fill,
    });
    let _ = std::fs::write(dir.join(format!("{hash}.png")), atlas.encode_png());
    let _ = std::fs::write(dir.join(format!("{hash}.json")), meta.to_string());
}

/// Called after an import saved `file` (a path under the icons folder): process it once and
/// record `file → hash` in the map, so picking it later reuses the master. Best effort.
pub fn on_imported(file: &str) {
    let Some(path) = crate::cmd_icons::custom_icon_path(file) else { return };
    let Ok(bytes) = std::fs::read(&path) else { return };
    let hash = content_hash(&bytes);
    if !is_svg(&bytes) {
        let _ = master_for(&hash, &bytes);
    }
    note_used(file, &hash);
}

/// `map.json`, loaded once: the files known to have a master (`file → content hash`).
fn map_lock() -> &'static Mutex<Option<serde_json::Map<String, Value>>> {
    static MAP: OnceLock<Mutex<Option<serde_json::Map<String, Value>>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

fn read_map() -> serde_json::Map<String, Value> {
    let Some(dir) = assets_dir() else { return Default::default() };
    std::fs::read(dir.join("map.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).and_then(|v| v.as_object().cloned()).unwrap_or_default()
}

fn update_map<R>(f: impl FnOnce(&mut serde_json::Map<String, Value>) -> R) -> R {
    let mut guard = map_lock().lock().unwrap();
    let map = guard.get_or_insert_with(read_map);
    let before = map.clone();
    let out = f(map);
    if *map != before {
        if let Some(dir) = assets_dir() {
            let _ = std::fs::write(dir.join("map.json"), Value::Object(map.clone()).to_string());
        }
    }
    out
}

/// An icon was used: record `file → hash` in the map (its master was made by the pipeline). Only
/// writes when the entry is new or changed. Icons that are never used never get an entry.
fn note_used(file: &str, hash: &str) {
    update_map(|m| {
        if m.get(file).and_then(Value::as_str) != Some(hash) {
            m.insert(file.to_owned(), hash.into());
        }
    });
}

/// Forget everything processed from the files under `prefix` (`packs/<id>/`): their map entries,
/// and each master that no other file in the map still uses (two files with identical bytes
/// share one). Called when an icon pack is removed or replaced.
pub fn forget_prefix(prefix: &str) {
    let hashes: Vec<String> = update_map(|m| {
        let keys: Vec<String> = m.keys().filter(|k| k.starts_with(prefix)).cloned().collect();
        let gone: Vec<String> = keys.iter().filter_map(|k| m.remove(k)).filter_map(|v| v.as_str().map(str::to_owned)).collect();
        let still: std::collections::HashSet<&str> = m.values().filter_map(Value::as_str).collect();
        let mut gone: Vec<String> = gone.into_iter().filter(|h| !still.contains(h.as_str())).collect();
        gone.sort();
        gone.dedup();
        gone
    });
    let dir = assets_dir();
    let mut s = store().lock().unwrap();
    if let Ok(root) = nervedeck_core::config::icons_dir() {
        let base = root.join(prefix.trim_end_matches('/'));
        s.files.retain(|p, _| !p.starts_with(&base));
    }
    for h in hashes {
        if let Some(dir) = &dir {
            let _ = std::fs::remove_file(dir.join(format!("{h}.png")));
            let _ = std::fs::remove_file(dir.join(format!("{h}.json")));
        }
        s.masters.remove(&h);
        s.master_order.retain(|x| *x != h);
        let ids: Vec<String> = s.sized.iter().filter(|((hh, _), _)| *hh == h).map(|(_, id)| id.clone()).collect();
        s.sized.retain(|(hh, _), _| *hh != h);
        for id in ids {
            s.images.remove(&id);
            s.order.retain(|x| *x != id);
            if let Some((png, _)) = s.by_id.remove(&id) {
                s.bytes -= png.len();
            }
        }
    }
}

/// Phone default when it names no tint (a dark deck's ink).
pub const DEFAULT_TINT: &str = "#f5f5f5";
/// The size a Lucide glyph is drawn at for a device (a bucket). Images are not sized here: each is
/// [`nervedeck_icons::ICON_PX`].
pub const PHONE_PX: u32 = 256;
/// The size a Lucide glyph is drawn at for the app's own windows (a bucket).
pub const ICON_PX: u32 = 128;

// ── The theme's icon ink ────────────────────────────────────────────────────

static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

/// Remember the app handle (Auto follows the system appearance).
pub fn attach(app: tauri::AppHandle) {
    let _ = APP.set(app);
}

fn system_is_dark() -> bool {
    APP.get()
        .and_then(|app| tauri::Manager::webview_windows(app).into_values().find_map(|w| w.theme().ok()))
        .is_none_or(|t| t == tauri::Theme::Dark)
}

/// `#rrggbb` of a CSS colour a theme names: `#rgb`, `#rrggbb`, `rgb()` / `rgba()` (alpha dropped).
fn css_hex(css: &str) -> Option<String> {
    let css = css.trim();
    if nervedeck_icons::is_hex_color(css) {
        return Some(match css.len() {
            4 => format!("#{}", css[1..].chars().flat_map(|c| [c, c]).collect::<String>()),
            _ => css[..7].to_ascii_lowercase(),
        });
    }
    let inner = css.strip_prefix("rgba(").or_else(|| css.strip_prefix("rgb("))?.strip_suffix(')')?;
    let mut c = inner.split([',', ' ', '/']).filter(|p| !p.is_empty()).take(3).map(|p| p.parse::<f32>().ok());
    let (r, g, b) = (c.next()??, c.next()??, c.next()??);
    Some(format!("#{:02x}{:02x}{:02x}", r.round().clamp(0.0, 255.0) as u8, g.round().clamp(0.0, 255.0) as u8, b.round().clamp(0.0, 255.0) as u8))
}

/// The ink in a theme's `colors`: `icon-ink`, else the colour it gives icons / text.
fn ink_in(doc: &Value, key: &str) -> Option<String> {
    doc["colors"][key].as_str().and_then(css_hex)
}

fn ink_of(theme: &Value, preset: Option<&Value>) -> Option<String> {
    ["icon-ink", "icon-color", "text-color"].into_iter().find_map(|k| preset.and_then(|p| ink_in(p, k)).or_else(|| ink_in(theme, k)))
}

/// Built-in overlay themes (their files ship in the app bundle, so they are embedded here too).
fn builtin(id: &str, preset: Option<&str>) -> Option<(Value, Option<Value>)> {
    let theme = match id {
        "nervedeck-dark" => include_str!("../../public/overlay-themes/nervedeck-dark/theme.json"),
        "nervedeck-light" => include_str!("../../public/overlay-themes/nervedeck-light/theme.json"),
        _ => return None,
    };
    let preset = match (id, preset) {
        ("nervedeck-dark", Some("Amber")) => Some(include_str!("../../public/overlay-themes/nervedeck-dark/presets/Amber.json")),
        ("nervedeck-dark", Some("Ice")) => Some(include_str!("../../public/overlay-themes/nervedeck-dark/presets/Ice.json")),
        ("nervedeck-dark", Some("Mono")) => Some(include_str!("../../public/overlay-themes/nervedeck-dark/presets/Mono.json")),
        ("nervedeck-dark", Some("Rose")) => Some(include_str!("../../public/overlay-themes/nervedeck-dark/presets/Rose.json")),
        ("nervedeck-dark", Some("Violet")) => Some(include_str!("../../public/overlay-themes/nervedeck-dark/presets/Violet.json")),
        _ => None,
    };
    Some((serde_json::from_str(theme).ok()?, preset.and_then(|p| serde_json::from_str(p).ok())))
}

/// The ink of the theme the settings choose (the colour every Lucide icon on the overlay and
/// the phone decks is drawn in): the theme's `colors."icon-ink"`, a preset overriding it.
pub fn ink_for(settings: &Value, system_dark: bool) -> String {
    let (id, presets) = if settings["theme"].is_object() {
        (&settings["theme"]["id"], &settings["theme"]["presets"])
    } else {
        (&settings["overlay"]["theme"], &settings["overlay"]["themePresets"])
    };
    let id = id.as_str().filter(|s| !s.is_empty()).unwrap_or("nervedeck-auto");
    let id = if id == "nervedeck-auto" { if system_dark { "nervedeck-dark" } else { "nervedeck-light" } } else { id };
    let preset = presets[id].as_str().filter(|p| !p.is_empty() && !p.contains(['/', '\\']) && !p.contains(".."));
    let docs = builtin(id, preset).or_else(|| {
        if !nervedeck_core::overlay::is_valid_profile_id(id) {
            return None;
        }
        let dir = nervedeck_core::overlay_themes::themes_dir().ok()?.join(id);
        let theme = serde_json::from_slice(&std::fs::read(dir.join("theme.json")).ok()?).ok()?;
        let preset = preset.and_then(|p| serde_json::from_slice(&std::fs::read(dir.join("presets").join(format!("{p}.json"))).ok()?).ok());
        Some((theme, preset))
    });
    docs.and_then(|(theme, preset)| ink_of(&theme, preset.as_ref())).unwrap_or_else(|| DEFAULT_TINT.to_owned())
}

/// The ink icons are drawn in now, for the theme the user picked.
pub fn theme_ink() -> String {
    ink_for(&nervedeck_core::config::settings_json(), system_is_dark())
}

/// Swap every `icon` ref of a deck view (`tiles`, `profiles`) for its descriptor, in place: what
/// a device that asked for `icon_atlas` is sent. An icon that can't be processed is dropped.
/// Returns what the view names: `("tiles:<id>" | "profiles:<id>", image id)` for each item that kept an icon.
pub fn wire_view(view: &mut Value, tint: &str, card_tint: &str) -> Vec<(String, String)> {
    let mut named = Vec::new();
    for (key, tint) in [("tiles", tint), ("profiles", card_tint)] {
        let Some(list) = view.get_mut(key).and_then(Value::as_array_mut) else { continue };
        for item in list {
            let Some(obj) = item.as_object_mut() else { continue };
            let item_id = obj.get("id").and_then(Value::as_str).unwrap_or_default().to_owned();
            // A dial slot's actions each carry an icon of their own (`dial.all`: the device keeps which is in front).
            if let Some(items) = obj.get_mut("dial").and_then(|d| d.get_mut("all")).and_then(Value::as_array_mut) {
                for (k, entry) in items.iter_mut().enumerate() {
                    let Some(e) = entry.as_object_mut() else { continue };
                    let Some(Value::String(icon)) = e.get("icon").cloned() else { continue };
                    match describe(&icon, tint, PHONE_PX) {
                        Some(d) => {
                            named.push((format!("{key}:{item_id}#{k}"), d.id.clone()));
                            e.insert("icon".into(), descriptor_json(&d));
                        }
                        None => {
                            e.remove("icon");
                        }
                    }
                }
            }
            let Some(Value::String(icon)) = obj.get("icon").cloned() else { continue };
            match describe(&icon, tint, PHONE_PX) {
                Some(d) => {
                    let j = descriptor_json(&d);
                    named.push((format!("{key}:{item_id}"), d.id.clone()));
                    obj.insert("icon".into(), j);
                }
                None => {
                    obj.remove("icon");
                }
            }
        }
    }
    named
}

/// A deck view as the config window draws it: every tile's `icon` (and those of its dial actions)
/// swapped for the descriptor of its processed image, vectors drawn in `ink`.
pub fn desktop_view(view: &mut Value, ink: &str) {
    let tint = valid_ink(ink);
    let swap = |holder: &mut Value| {
        let Some(Value::String(icon)) = holder.get("icon").cloned() else { return };
        match describe(&icon, &tint, ICON_PX) {
            Some(d) => holder["icon"] = desktop_json(&d),
            None => {
                holder.as_object_mut().map(|o| o.remove("icon"));
            }
        }
    };
    for tile in view["tiles"].as_array_mut().into_iter().flatten() {
        swap(tile);
        // Only a tile that has a dial display: indexing would make an empty one on every tile.
        let items = tile.get_mut("dial").and_then(|d| d.get_mut("items")).and_then(Value::as_array_mut);
        for item in items.into_iter().flatten() {
            swap(item);
        }
    }
}

/// The image of `id` as a link asset, if the store has it.
pub fn asset_of(id: &str) -> Option<nervedeck_link_protocol::binary::Asset> {
    png_for(id).map(|png| nervedeck_link_protocol::binary::Asset { name: id.to_owned(), live: false, bytes: (*png).clone() })
}

/// The descriptor for the app's own windows: with the URL the webview loads it from.
pub fn desktop_json(d: &Descriptor) -> Value {
    let mut v = descriptor_json(d);
    v["url"] = crate::cmd_icons::processed_url(&d.id).into();
    v
}

/// `resolve_icons`: `{ ref: descriptor }` for the refs that are icons, as the app's windows
/// draw them (vectors are drawn in `tint`, the theme's ink when none is given; images ignore it).
#[tauri::command]
pub fn resolve_icons(refs: Vec<String>, tint: Option<String>, px: Option<u32>) -> Value {
    let tint = tint.map_or_else(theme_ink, |t| valid_ink(&t));
    let px = px_for(px);
    let map: serde_json::Map<String, Value> =
        refs.into_iter().filter_map(|r| describe(&r, &tint, px).map(|d| (r, desktop_json(&d)))).collect();
    Value::Object(map)
}

/// An ink the app sends is `#rrggbb` / `#rgb`; anything else (it is spliced into markup) is the default.
pub fn valid_ink(tint: &str) -> String {
    if nervedeck_icons::is_hex_color(tint) { tint.to_owned() } else { DEFAULT_TINT.to_owned() }
}

/// The views the app's own windows draw: each slice's resolved view with its `icon` ref swapped
/// for a descriptor.
pub fn resolve_views(views: HashMap<String, nervedeck_core::deck_view::SliceView>, tint: &str, px: u32) -> Value {
    let tint = valid_ink(tint);
    let map: serde_json::Map<String, Value> = views
        .into_iter()
        .map(|(id, view)| {
            let mut v = serde_json::to_value(&view).unwrap_or_default();
            if let Some(obj) = v.as_object_mut() {
                if let Some(Value::String(icon)) = obj.get("icon").cloned() {
                    match describe(&icon, &tint, px) {
                        Some(d) => obj.insert("icon".into(), desktop_json(&d)),
                        None => obj.remove("icon"),
                    };
                }
            }
            (id, v)
        })
        .collect();
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_theme_names_its_icon_ink() {
        use serde_json::json;
        let theme = json!({ "colors": { "icon-ink": "#FF9F2E", "icon-color": "#111111" } });
        assert_eq!(ink_of(&theme, None).as_deref(), Some("#ff9f2e"));
        let preset = json!({ "colors": { "icon-ink": "#5fd4ff" } });
        assert_eq!(ink_of(&theme, Some(&preset)).as_deref(), Some("#5fd4ff"));
        // A preset that only recolours the accent keeps the theme's ink.
        assert_eq!(ink_of(&theme, Some(&json!({ "colors": { "accent-color": "#fff" } }))).as_deref(), Some("#ff9f2e"));
        // Without one: the icon colour, alpha dropped, then the text colour.
        assert_eq!(ink_of(&json!({ "colors": { "icon-color": "rgba(255, 255, 255, 0.82)" } }), None).as_deref(), Some("#ffffff"));
        assert_eq!(ink_of(&json!({ "colors": { "text-color": "#abc" } }), None).as_deref(), Some("#aabbcc"));
        assert_eq!(ink_of(&json!({ "colors": {} }), None), None);
    }

    #[test]
    fn built_in_themes_have_an_ink_and_auto_follows_the_system() {
        let auto = serde_json::json!({});
        assert_eq!(ink_for(&auto, true), "#f2f2f2");
        assert_eq!(ink_for(&auto, false), "#2e2e2e");
        assert_eq!(ink_for(&serde_json::json!({ "theme": { "id": "nervedeck-dark" } }), false), "#f2f2f2");
    }

    use super::*;

    #[test]
    fn lucide_is_rendered_live_per_tint_and_size() {
        let a = describe("mic", "#ff0000", 60).unwrap();
        assert_eq!((a.frames, a.w.max(a.h)), (1, 64), "rounded up to a bucket");
        assert_eq!(describe("mic", "#ff0000", 60).unwrap().id, a.id, "same inputs, same id");
        assert_ne!(describe("mic", "#0000ff", 60).unwrap().id, a.id, "a theme change is a new id");
        assert_ne!(describe("mic", "#ff0000", 128).unwrap().id, a.id);
        let png = png_for(&a.id).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png.len() < 8 * 1024, "{}", png.len());
        assert!(describe("no-such-icon-for-test", "#fff", 64).is_none());
    }

    #[test]
    fn a_pushed_data_uri_goes_through_the_same_path() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="#00ff00"/></svg>"##;
        let uri = format!("data:image/svg+xml;base64,{}", crate::cmd_icons::base64_encode(svg.as_bytes()));
        let d = describe(&uri, "#fff", 32).unwrap();
        let j = descriptor_json(&d);
        assert_eq!(j["image"], true, "not a Lucide glyph");
        assert!(j.get("delays_ms").is_none());
        // Too big a push is refused, a non-image too.
        assert!(describe(&format!("data:image/png;base64,{}", "A".repeat(MAX_DATA_BYTES * 2)), "#fff", 32).is_none());
        assert!(describe("data:image/png;base64,aGVsbG8=", "#fff", 32).is_none());
    }

    /// The colour of the most opaque pixel of what is served for `d`.
    fn ink_of_image(d: &Descriptor) -> [u8; 3] {
        let img = nervedeck_icons::Atlas::from_png(&png_for(&d.id).unwrap(), 1, 1, vec![], Default::default(), None).unwrap();
        let p = img.frames[0].pixels().max_by_key(|p| p.0[3]).unwrap().0;
        [p[0], p[1], p[2]]
    }

    #[test]
    fn a_files_key_art_is_a_glyph_unless_it_has_a_colour() {
        let art = |fill: &str| format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72"><circle cx="36" cy="24" r="15" fill="{fill}"/></svg>"##);
        let of = |svg: &str, tint: &str| describe_new(svg.as_bytes(), Some(&content_hash(svg.as_bytes())), tint).unwrap();
        let white = of(&art("#fff"), "#111111");
        assert!(descriptor_json(&white).get("image").is_none(), "sized and inked like a Lucide icon");
        assert_eq!(ink_of_image(&white), [17, 17, 17]);
        // A device draws a glyph in its own ink: a colour must not go as one.
        let green = of(&art("#1db954"), "#111111");
        assert_eq!(descriptor_json(&green)["image"], true);
        assert_eq!(ink_of_image(&green), [0x1d, 0xb9, 0x54]);
        // The same art pushed by a running plugin keeps its place in the frame.
        let pushed = describe_new(art("#fff").as_bytes(), None, "#ffffff").unwrap();
        assert_ne!(pushed.id, white.id);
        assert_eq!(descriptor_json(&pushed)["image"], true);
    }

    #[test]
    fn white_art_stays_white_in_a_hardware_keys_ink() {
        let full = r##"<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72"><circle cx="36" cy="36" r="30" fill="none" stroke="#fff" stroke-width="4"/></svg>"##;
        let of = |tint: &str| describe_new(full.as_bytes(), Some(&content_hash(full.as_bytes())), tint).unwrap();
        assert_eq!(ink_of_image(&of("#ffffff")), [255, 255, 255]);
        assert_eq!(ink_of_image(&of("#2a2a2a")), [0x2a, 0x2a, 0x2a], "on a light theme's screens");
    }

    #[test]
    fn views_swap_refs_for_descriptors_and_drop_unknowns() {
        let mut view = json!({ "rev": 1, "tiles": [{ "id": "a", "icon": "mic" }, { "id": "b", "icon": "nope-nope-nope" }, { "id": "c" }], "profiles": [{ "id": "p", "icon": "play" }] });
        wire_view(&mut view, "#ffffff", "#000000");
        assert!(view["tiles"][0]["icon"]["id"].is_string() && view["tiles"][0]["icon"]["frames"] == 1);
        assert!(view["tiles"][1].get("icon").is_none() && view["tiles"][2].get("icon").is_none());
        assert!(view["profiles"][0]["icon"]["w"].is_number());
        // Every id in the view is in the store, to be sent with the event that names it.
        let id = view["tiles"][0]["icon"]["id"].as_str().unwrap().to_owned();
        assert!(asset_of(&id).is_some() && asset_of("unknown").is_none());
    }

    #[test]
    fn inks_are_only_hex_colours() {
        assert_eq!(valid_ink("#a1B2c3"), "#a1B2c3");
        assert_eq!(valid_ink("red\"/><script>"), DEFAULT_TINT);
    }

    #[test]
    fn data_uri_decoding() {
        assert_eq!(decode_data_uri("image/svg+xml,%3Csvg%2F%3E").unwrap(), b"<svg/>");
        assert_eq!(decode_data_uri("image/png;base64,aGVsbG8=").unwrap(), b"hello");
        assert!(decode_data_uri("no comma").is_none());
    }
}

#[cfg(test)]
mod desktop_view_tests {
    /// A tile with no dial display must not get one: the canvas draws a tile that has `dial` as a
    /// dial's strip section, so every key would shrink.
    #[test]
    fn a_tile_without_a_dial_display_does_not_get_one() {
        let mut v = serde_json::json!({ "tiles": [
            { "id": "key", "icon": "rocket" },
            { "id": "dial", "icon": "volume-2", "dial": { "layout": "wheel", "items": [{ "title": "A", "icon": "sun" }, null] } },
        ] });
        super::desktop_view(&mut v, "#e6e6e6");
        assert!(v["tiles"][0].get("dial").is_none(), "{}", v["tiles"][0]);
        assert!(v["tiles"][0]["icon"]["url"].is_string(), "its icon is a processed image");
        assert!(v["tiles"][1]["dial"]["items"][0]["icon"]["url"].is_string(), "a dial's actions too");
        assert!(v["tiles"][1]["dial"]["items"][1].is_null());
    }
}
