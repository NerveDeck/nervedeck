//! Icons: Lucide (`nervedeck-icons`) plus custom images.
//!
//! A stored icon value is one of:
//!   - a Lucide name: `mic`, `volume-2`
//!   - an import, a path inside `%APPDATA%\NerveDeck\icons`: `imports/logo.png`
//!     (files, URLs, base64, app icons), or `imports/discord/mute.svg` for images
//!     a plugin ships (copied in at install)
//!   - a Stream Deck plugin's own image, read where it ships: `plugins/<folder>/<file>`
//!   - an icon pack's icon: `packs/<pack id>/icons/<file>` (`cmd_icon_packs`)
//!
//! Anything else (old `icon:` refs, glyphs, emoji) is migrated or dropped by
//! `migrate_icons_in`. Plugins may push a `data:` URI at runtime; the UI
//! renders those itself.

use super::*;
use nervedeck_api::IconImage;
use nervedeck_icons::lucide;

const IMAGE_EXTS: &[&str] = &["svg", "png", "jpg", "jpeg", "gif", "webp", "ico"];

pub(crate) fn image_ext(path: &str) -> Option<String> {
    let ext = std::path::Path::new(path)
        .extension()?
        .to_str()?
        .to_ascii_lowercase();
    IMAGE_EXTS.contains(&ext.as_str()).then_some(ext)
}

/// Where a custom icon value lives, or None if it isn't a safe relative image path (no `..`,
/// no drive, no root) inside `imports/` (anything that is not from an icon pack) or
/// `packs/<id>/` (an installed icon pack) or `plugins/<folder>/` (a plugin's own image).
pub fn custom_icon_path(value: &str) -> Option<std::path::PathBuf> {
    image_ext(value)?;
    let mut parts = value.split('/');
    let top = parts.next()?;
    let plugin = top == nervedeck_core::config::PLUGINS_DIR;
    let known = plugin || top == nervedeck_core::config::IMPORTS_DIR || top == nervedeck_core::config::PACKS_DIR;
    // A plugin's image is inside its folder: `plugins/<folder>/<file>` at least.
    if !known || parts.count() < if plugin { 2 } else { 1 } {
        return None;
    }
    let rel = std::path::Path::new(value);
    // `:` / `\` are rejected too, so a Windows-style `C:/x.png` or
    // `..\x.png` is refused on macOS as well (profiles move between OSes).
    if value.contains([':', '\\'])
        || !rel
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    if plugin {
        let rel = rel.strip_prefix(top).ok()?;
        let installed = nervedeck_core::config::plugins_dir().ok()?.join(rel);
        if installed.exists() {
            return Some(installed);
        }
        return Some(in_unpacked(&nervedeck_core::plugin::load_registry().unwrap_or_default(), rel).unwrap_or(installed));
    }
    Some(nervedeck_core::config::icons_dir().ok()?.join(rel))
}

/// `<folder>/<file>` of a plugin that is used where it is made (developer mode), wherever that folder is.
fn in_unpacked(plugins: &[nervedeck_core::plugin::RegistryEntry], rel: &std::path::Path) -> Option<std::path::PathBuf> {
    let folder = rel.components().next()?.as_os_str();
    let dir = plugins.iter().filter(|plugin| plugin.unpacked).map(|plugin| std::path::Path::new(&plugin.dir)).find(|dir| dir.file_name() == Some(folder))?;
    Some(dir.join(rel.strip_prefix(folder).ok()?))
}

pub fn is_icon_value(value: &str) -> bool {
    value.starts_with("data:") || lucide::svg(value).is_some() || custom_icon_path(value).is_some()
}

fn svg_data_uri(svg: &str) -> String {
    format!("data:image/svg+xml;base64,{}", base64_encode(svg.as_bytes()))
}

/// Resolve an icon value to a `data:` URI for a dark or light surface.
/// Single-colour SVGs (all of Lucide, and custom SVGs drawn in
/// `currentColor`) take the surface's inverse ink, so icons always contrast.
pub fn icon_data_uri_for(value: &str, dark: bool) -> Option<String> {
    let ink = if dark { "#f5f5f5" } else { "#111111" };
    if let Some(svg) = lucide::svg(value) {
        return Some(svg_data_uri(&svg.replace("currentColor", ink)));
    }
    let path = custom_icon_path(value)?;
    if image_ext(value)? == "svg" {
        let svg = std::fs::read_to_string(&path).ok()?;
        return Some(svg_data_uri(&svg.replace("currentColor", ink)));
    }
    icon_data_uri(&path)
}

/// Resolve icon values to `data:` URIs for `theme` ("dark" | "light").
/// With "inline", Lucide icons come back as raw SVG markup that keeps
/// `currentColor` (it is drawn in the ink of the screen); everything else
/// is a dark-surface `data:` URI. Unknown values are left out. Also served
/// to phones over the gateway.
///
/// With `urls` (the app's own windows), custom images come back as `nervedeck-icon:` URLs the
/// webview loads and caches itself, instead of base64 text in this reply and the page's heap.
pub fn get_icons_for_refs(
    refs: Vec<String>,
    theme: Option<String>,
    urls: Option<bool>,
) -> Result<String, String> {
    let inline = theme.as_deref() == Some("inline");
    let dark = inline || theme.as_deref() == Some("dark");
    let urls = urls == Some(true);
    let map: serde_json::Map<String, serde_json::Value> = refs
        .into_iter()
        .filter_map(|v| {
            if urls && lucide::svg(&v).is_none() {
                custom_icon_path(&v)?.is_file().then_some(())?;
                return Some((v.clone(), icon_url(&v, dark).into()));
            }
            let uri = match lucide::svg(&v) {
                Some(svg) if inline => svg.to_owned(),
                _ => icon_data_uri_for(&v, dark)?,
            };
            Some((v, uri.into()))
        })
        .collect();
    serde_json::to_string(&map).map_err(|e| e.to_string())
}

/// A redrawn vector's size in the config window: sharp in its largest keycap on a 2x display.
const CHROME_PX: u32 = 128;

/// Origin of the `nervedeck-icon` scheme as the webview sees it (WebView2 maps custom
/// schemes to `http://<scheme>.localhost`).
const ICON_ORIGIN: &str = if cfg!(windows) { "http://nervedeck-icon.localhost" } else { "nervedeck-icon://localhost" };

/// The URL a custom icon is served at (`lib.rs` answers it with [`icon_response`]), with the
/// surface's ink: for an SVG's `currentColor`, and for a plain glyph that would be lost there.
fn icon_url(value: &str, dark: bool) -> String {
    let path: Vec<String> = value.split('/').map(percent_encode).collect();
    let ink = if dark { "?ink=f5f5f5" } else { "?ink=111111" };
    format!("{ICON_ORIGIN}/{}{ink}", path.join("/"))
}

/// Where a processed icon (`icon_assets`) is served: `/~/<id>.png`, immutable.
pub fn processed_url(id: &str) -> String {
    format!("{ICON_ORIGIN}/~/{id}.png")
}

fn percent_encode(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The picture behind an icon: `~/<id>` (`.png` or not) for one the pipeline rendered, else an icon value.
pub fn get_icon_image(icon: &str, ink: Option<&str>) -> Result<IconImage, String> {
    use base64::Engine as _;
    let image = |bytes: &[u8], mime: &str, forever| IconImage { mime: mime.into(), base64: base64::engine::general_purpose::STANDARD.encode(bytes), forever };
    if let Some(id) = icon.strip_prefix("~/") {
        let png = crate::icon_assets::png_for(id.trim_end_matches(".png")).ok_or("no such icon")?;
        return Ok(image(&png, "image/png", true));
    }
    // A file can be replaced in place (an app's icon that is read again).
    let (bytes, mime) = crate::blocking(|| icon_file(icon, ink))?;
    Ok(image(&bytes, mime, false))
}

/// An icon value's file. Only images inside the icons folder are served (the same check as stored values);
/// `ink` recolours a single-colour SVG, and redraws a white glyph on a light surface or a black one on a dark one
/// (`nervedeck_icons::keep_visible`). Key art comes back as its glyph, as every screen draws it.
fn icon_file(value: &str, ink: Option<&str>) -> Result<(Vec<u8>, &'static str), String> {
    let path = custom_icon_path(value).ok_or("not an icon")?;
    let ext = image_ext(value).ok_or("not an image")?;
    let mut bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    if let Some(ink) = ink.filter(|c| is_hex_color(c)) {
        let small = bytes.len() <= crate::icon_assets::MAX_DATA_BYTES;
        if let Some(mut atlas) = small.then(|| nervedeck_icons::key_art_glyph(&bytes, ext == "svg", Some(ink))).flatten() {
            nervedeck_icons::keep_visible(&mut atlas, ink);
            return Ok((atlas.encode_png(), "image/png"));
        }
        let drawn = if ext == "svg" {
            if let Ok(svg) = String::from_utf8(bytes.clone()) {
                bytes = svg.replace("currentColor", ink).into_bytes();
            }
            std::str::from_utf8(&bytes).ok().and_then(|svg| nervedeck_icons::render_svg(svg, None, CHROME_PX).ok())
        } else if ext == "png" && small {
            nervedeck_icons::decode(&bytes).ok()
        } else {
            None
        };
        if let Some(mut atlas) = drawn {
            if nervedeck_icons::keep_visible(&mut atlas, ink) {
                return Ok((atlas.encode_png(), "image/png"));
            }
        }
    }
    Ok((bytes, mime_for(&ext)))
}

/// Small pictures of `icons` for a list to choose from, as PNG in base64. None: it can't be drawn.
pub fn get_icon_thumbnails(icons: &[String], ink: &str) -> Vec<Option<String>> {
    let draw = |icon: &String| {
        let path = custom_icon_path(icon)?;
        let bytes = std::fs::read(path).ok().filter(|bytes| bytes.len() <= crate::icon_assets::MAX_DATA_BYTES)?;
        let drawn = nervedeck_icons::still(&bytes, image_ext(icon)? == "svg", ink);
        drawn.inspect_err(|e| log::debug!("{icon} can't be drawn: {e}")).ok().map(|atlas| base64_encode(&atlas.encode_png()))
    };
    crate::blocking(|| icons.iter().map(draw).collect())
}

pub fn mime_for_ext(ext: &str) -> &'static str {
    mime_for(ext)
}

fn mime_for(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn is_hex_color(c: &str) -> bool {
    c.strip_prefix('#')
        .is_some_and(|h| matches!(h.len(), 3 | 6) && h.chars().all(|ch| ch.is_ascii_hexdigit()))
}

/// How many of the icons that were picked last are kept.
const RECENT: usize = 20;

/// The icons that were picked last, the last one first. One whose file is gone is left out.
fn recent_icons() -> Vec<String> {
    let text = nervedeck_core::config::recent_icons_path().ok().and_then(|path| std::fs::read_to_string(path).ok());
    let icons: Vec<String> = text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
    icons.into_iter().filter(|icon| lucide::svg(icon).is_some() || custom_icon_path(icon).is_some_and(|path| path.is_file())).collect()
}

/// `icon` was picked: it is the first of the recent ones now.
pub fn remember_icon(icon: String) -> Result<(), String> {
    let mut icons = recent_icons();
    icons.retain(|other| *other != icon);
    icons.insert(0, icon);
    icons.truncate(RECENT);
    let path = nervedeck_core::config::recent_icons_path().map_err(|e| e.to_string())?;
    nervedeck_core::config::atomic_write_text(path, &serde_json::json!(icons).to_string()).map_err(|e| e.to_string())
}

/// Every pickable icon: `{ lucide: [name], imports: [{value, animated}], packs: [pack], recent: [value] }`
/// (see `cmd_icon_packs::list_packs` for a pack).
pub fn list_icons() -> Result<String, String> {
    let root = nervedeck_core::config::icons_dir().map_err(|e| e.to_string())?;
    let imports_root = root.join(nervedeck_core::config::IMPORTS_DIR);
    let mut imports = Vec::new();
    let mut stack = vec![imports_root];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let Ok(rel) = path.strip_prefix(&root) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if image_ext(&rel).is_some() {
                imports.push(rel);
            }
        }
    }
    imports.sort();
    let imports: Vec<serde_json::Value> = imports
        .into_iter()
        .map(|v| serde_json::json!({ "animated": v.to_ascii_lowercase().ends_with(".gif"), "value": v }))
        .collect();
    let lucide: Vec<&str> = nervedeck_icons::lucide::names().collect();
    Ok(serde_json::json!({ "lucide": lucide, "imports": imports, "packs": crate::cmd_icon_packs::list_packs(), "recent": recent_icons() }).to_string())
}

/// Save image bytes as an import (`icons/imports/`) and return its value (`imports/<file>`). A same-named file with identical bytes is reused;
/// a different one is overwritten (`replace`) or gets a `-2`, `-3`… suffix.
pub fn save_custom_icon(file: &str, bytes: &[u8], replace: bool) -> Result<String, String> {
    let saved = save_original(file, bytes, replace)?;
    // The one pipeline: every import is processed once here (master + map), whichever door it
    // came through; screens only ever get the processed image.
    crate::icon_assets::on_imported(&saved);
    Ok(saved)
}

fn save_original(file: &str, bytes: &[u8], replace: bool) -> Result<String, String> {
    let dir = nervedeck_core::config::icons_dir().map_err(|e| e.to_string())?.join(nervedeck_core::config::IMPORTS_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = sanitize_filename(file);
    let named = image_ext(&name).ok_or_else(|| format!("not an image: {file}"))?;
    // The stored extension is what the bytes are (a favicon service answers PNG or ICO under
    // one name); a name's extension is only used when the bytes are not recognised.
    let ext = sniff_icon_ext(bytes).map(str::to_owned).unwrap_or(named);
    let stem = std::path::Path::new(&name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("icon")
        .to_owned();
    for n in 1..1000 {
        let candidate = if n == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem}-{n}.{ext}")
        };
        let dest = dir.join(&candidate);
        let candidate = format!("{}/{candidate}", nervedeck_core::config::IMPORTS_DIR);
        let same = std::fs::read(&dest).is_ok_and(|old| old == bytes);
        if same || replace || !dest.exists() {
            if !same {
                std::fs::write(&dest, bytes).map_err(|e| e.to_string())?;
            }
            return Ok(candidate);
        }
    }
    Err("too many icons with this name".into())
}

/// User imports (file or base64) are icons, not photos: cap bytes and pixels.
const MAX_IMPORT_BYTES: usize = 1024 * 1024;
const MAX_IMPORT_PX: u32 = 1024;
/// What the "Import icon" file picker offers.
const IMPORT_EXTS: &[&str] = nervedeck_api::files::ICON.1;

/// The image format from its first bytes: png, gif, ico or svg.
pub(crate) fn sniff_icon_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.starts_with(&[0, 0, 1, 0]) {
        Some("ico")
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]).to_ascii_lowercase();
        head.contains("<svg").then_some("svg")
    }
}

/// Reject an import that is too big, isn't the format it claims, or is
/// larger than MAX_IMPORT_PX on a side. ICO entries are ≤256px by format; SVG
/// is vector, so only its byte size counts.
fn check_icon_import(ext: &str, bytes: &[u8]) -> Result<(), String> {
    check_icon_header(ext, bytes)?;
    crate::icon_assets::validate(bytes)
}

fn check_icon_header(ext: &str, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("icon is larger than {} KB", MAX_IMPORT_BYTES / 1024));
    }
    if sniff_icon_ext(bytes) != Some(ext) {
        return Err(format!("not a valid .{ext} image"));
    }

    let (w, h) = match ext {
        "png" if bytes.len() >= 24 => (
            u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
            u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
        ),
        "gif" if bytes.len() >= 10 => (
            u16::from_le_bytes([bytes[6], bytes[7]]) as u32,
            u16::from_le_bytes([bytes[8], bytes[9]]) as u32,
        ),
        "png" | "gif" => return Err("image is truncated".into()),
        _ => return Ok(()),
    };
    if w > MAX_IMPORT_PX || h > MAX_IMPORT_PX {
        return Err(format!("icon is {w}×{h}; the limit is {MAX_IMPORT_PX}×{MAX_IMPORT_PX}"));
    }
    Ok(())
}

/// Decode a pasted image (base64, a `data:image/…` URI, or an SVG's own text) into
/// the custom icons. PNG, GIF (animated emotes too), ICO and SVG.
pub fn import_base64_icon(data: String) -> Result<String, String> {
    crate::blocking(move || {
        use base64::Engine;
        let data = data.trim();
        if data.starts_with('<') {
            return import_icon_bytes("pasted-icon", data.as_bytes());
        }
        let data = match data.strip_prefix("data:") {
            Some(uri) => match uri.split_once(',').ok_or("malformed data URI")? {
                (head, b64) if head.contains(";base64") => b64,
                (_, text) => return import_icon_bytes("pasted-icon", crate::icon_assets::percent_decode_str(text).as_bytes()),
            },
            None => data,
        };
        // Base64 is 4/3 of the bytes; refuse oversized pastes before decoding them.
        if data.len() > MAX_IMPORT_BYTES / 3 * 4 + 1024 {
            return Err(format!("icon is larger than {} KB", MAX_IMPORT_BYTES / 1024));
        }
        let clean: String = data.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(clean.trim_end_matches('='))
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(clean.trim_end_matches('=')))
            .map_err(|_| "not valid base64".to_string())?;
        import_icon_bytes("pasted-icon", &bytes)
    })
}

/// Import a `data:` image under `stem`'s name (a shared profile's embedded image): the same
/// checks and processing as any import.
pub fn import_data_uri_icon(file: &str, uri: &str) -> Result<String, String> {
    use base64::Engine;
    let (_, b64) = uri.strip_prefix("data:").and_then(|u| u.split_once(',')).ok_or("malformed data URI")?;
    if b64.len() > MAX_IMPORT_BYTES / 3 * 4 + 1024 {
        return Err(format!("icon is larger than {} KB", MAX_IMPORT_BYTES / 1024));
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim_end_matches('=')).or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(b64.trim_end_matches('='))).map_err(|_| "not valid base64".to_string())?;
    let ext = sniff_icon_ext(&bytes).ok_or("not a PNG, GIF, ICO or SVG image")?;
    check_icon_import(ext, &bytes)?;
    let stem = std::path::Path::new(file).file_stem().and_then(|s| s.to_str()).unwrap_or("icon");
    save_custom_icon(&format!("{}.{ext}", sanitize_filename(stem)), &bytes, false)
}

/// Save pasted/downloaded bytes as `<stem>.<detected ext>` after the import checks.
fn import_icon_bytes(stem: &str, bytes: &[u8]) -> Result<String, String> {
    let ext = sniff_icon_ext(bytes).ok_or("not a PNG, GIF, ICO or SVG image")?;
    check_icon_import(ext, bytes)?;
    save_custom_icon(&format!("{stem}.{ext}"), bytes, false)
}

/// Download an image URL (http/https) into the custom icons, with the same
/// formats and limits as the other imports. Stops reading past the byte cap.
pub async fn import_url_icon(url: String) -> Result<String, String> {
    let url = url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("URL must start with http:// or https://".into());
    }
    let too_big = || format!("icon is larger than {} KB", MAX_IMPORT_BYTES / 1024);
    let mut resp = crate::http().get(url).timeout(std::time::Duration::from_secs(20)).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    if resp.content_length().is_some_and(|n| n > MAX_IMPORT_BYTES as u64) {
        return Err(too_big());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_IMPORT_BYTES {
            return Err(too_big());
        }
    }
    // Name it after the URL's file: ".../emojis/123.gif?size=48" → "123".
    let file = url.split(['?', '#']).next().unwrap_or(url).rsplit('/').next().unwrap_or("");
    let stem = sanitize_filename(file.rsplit_once('.').map_or(file, |(s, _)| s));
    import_icon_bytes(if stem.is_empty() { "url-icon" } else { &stem }, &bytes)
}

/// Add an image file to the custom icons. Returns the new icon value.
pub fn import_icon(src: std::path::PathBuf) -> Result<String, String> {
    crate::blocking(move || {
        let file = src
            .file_name()
            .ok_or_else(|| "selected path has no file name".to_string())?
            .to_string_lossy()
            .into_owned();
        let ext = image_ext(&file).filter(|e| IMPORT_EXTS.contains(&e.as_str())).ok_or("only PNG, ICO and SVG icons can be imported")?;
        if std::fs::metadata(&src).map_err(|e| e.to_string())?.len() > MAX_IMPORT_BYTES as u64 {
            return Err(format!("icon is larger than {} KB", MAX_IMPORT_BYTES / 1024));
        }
        let bytes = std::fs::read(&src).map_err(|e| format!("failed to import icon: {e}"))?;
        check_icon_import(&ext, &bytes)?;
        save_custom_icon(&file, &bytes, false)
    })
}

/// Map an icon stored by an older build (`icon:<pack>/<file>` refs, glyphs)
/// to the current format, or None to drop it.
pub fn migrate_icon_value(value: &str) -> Option<String> {
    // The old UI cached Lucide icons as `lucide_<name>.svg` files (kept as
    // names) and theSVG brand icons as `thesvg_<name>.svg` (theSVG is gone).
    let cached = |file: &str| -> Option<Option<String>> {
        if file.starts_with("thesvg_") {
            return Some(None);
        }
        let name = file.strip_prefix("lucide_")?.strip_suffix(".svg")?;
        lucide::svg(name).map(|_| Some(name.to_owned()))
    };
    let Some(rest) = value.strip_prefix("icon:") else {
        return cached(value).unwrap_or_else(|| is_icon_value(value).then(|| value.to_owned()));
    };
    if let Some(name) = rest
        .strip_prefix("lucide/")
        .or_else(|| rest.strip_prefix("thesvg/"))
    {
        let name = name.trim_end_matches(".svg");
        return lucide::svg(name).map(|_| name.to_owned());
    }
    if let Some(file) = rest.strip_prefix("cache/") {
        if let Some(known) = cached(file) {
            return known;
        }
        let cache = nervedeck_core::config::icon_cache_dir().ok()?;
        let src = ["light_", "", "dark_"]
            .iter()
            .map(|prefix| cache.join(format!("{prefix}{file}")))
            .find(|p| p.is_file())?;
        let bytes = std::fs::read(src).ok()?;
        return save_custom_icon(file, &bytes, false).ok();
    }
    custom_icon_path(rest)
        .filter(|p| p.is_file())
        .map(|_| rest.to_owned())
}

/// Rewrite every `icon` field in a profiles document to the current format.
/// Returns whether anything changed. Idempotent.
pub fn migrate_icons_in(value: &mut serde_json::Value) -> bool {
    let mut changed = false;
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map.iter_mut() {
                match child {
                    serde_json::Value::String(icon) if key == "icon" => {
                        let next = migrate_icon_value(icon);
                        if next.as_deref() != Some(icon.as_str()) {
                            *child = next.map_or(serde_json::Value::Null, serde_json::Value::String);
                            changed = true;
                        }
                    }
                    _ => changed |= migrate_icons_in(child),
                }
            }
        }
        serde_json::Value::Array(items) => {
            for child in items {
                changed |= migrate_icons_in(child);
            }
        }
        _ => {}
    }
    changed
}

/// List installed applications for the "Launch App" action's "Installed"
/// dropdown: curated Windows built-ins + every app found via Start Menu
/// shortcuts. Returns a JSON array of `{ name, path }`.
pub fn list_installed_apps() -> Result<String, String> {
    crate::blocking(move || {
        serde_json::to_string(&nervedeck_os::apps::installed()).map_err(|e| e.to_string())
    })
}

/// Extract the icon embedded in an application executable and save it into
/// the custom icons. `exe_path` is the launch target (e.g. the path a
/// "Launch App" action points at). Returns the new `<name>.png`
/// ref, or an error string on failure (the caller then keeps the default icon).
///
/// The file name is derived from the exe stem, so re-picking the same app
/// overwrites its cached icon rather than piling up duplicates.
pub fn extract_app_icon(exe_path: String) -> Result<String, String> {
    crate::blocking(move || {
        let png = icon_extract::app_icon_png(&exe_path)?;

        // Derive a safe file stem from the exe name (fallback: "app").
        let stem = std::path::Path::new(&exe_path)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let safe: String = stem
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let file = format!("{}.png", if safe.is_empty() { "app".into() } else { safe });

        save_custom_icon(&file, &png, true)
    })
}

/// Fetch the favicon for a URL and save it into the custom icons.
///
/// Uses Google's S2 favicon service (`/s2/favicons?domain=…&sz=64`) which
/// reliably returns a 64×64 PNG for any public domain. Falls back to fetching
/// `/favicon.ico` directly from the origin if the request fails.
///
/// Returns an `<host>.png` icon value on success, or an error string.
pub async fn fetch_url_favicon(url: String) -> Result<String, String> {
    // Extract scheme + host from a URL like "https://example.com/path".
    let (scheme, host) =
        parse_url_origin(&url).ok_or_else(|| format!("could not parse URL: {url}"))?;

    // Safe filename: keep alphanumerics, dots, and hyphens; replace the rest.
    let safe: String = host
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let logical_file = format!("{safe}.png");

    // Try Google's favicon service first (returns a PNG directly).
    let google_url = format!("https://www.google.com/s2/favicons?domain={host}&sz=64");
    let bytes = match fetch_bytes(&google_url).await {
        Ok(b) if !b.is_empty() => b,
        _ => {
            // Fall back to fetching /favicon.ico directly from the origin.
            let ico_url = format!("{scheme}://{host}/favicon.ico");
            fetch_bytes(&ico_url).await?
        }
    };

    if bytes.is_empty() {
        return Err("favicon response was empty".into());
    }

    save_custom_icon(&logical_file, &bytes, true)
}

/// Extract `(scheme, host)` from a URL string. Handles `scheme://host/…`.
pub fn parse_url_origin(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    // Strip userinfo (user:pass@) if present.
    let authority = rest.split('/').next().unwrap_or(rest);
    let host_port = if let Some((_, after_at)) = authority.rsplit_once('@') {
        after_at
    } else {
        authority
    };
    // Drop port number.
    let host = host_port.split(':').next().unwrap_or(host_port);
    if host.is_empty() {
        return None;
    }
    Some((scheme, host))
}

pub async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let resp = crate::http().get(url).timeout(std::time::Duration::from_secs(30)).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    resp.bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

/// Sanitize a string into a safe file-name component: keep alphanumerics,
/// `-`, `_`, and `.`; replace everything else with `_`.
pub fn sanitize_filename(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Resolve the best available icon for a `.url` shortcut's `IconFile=` hint:
/// an http(s) URL is fetched directly; a local image file (`.ico`/`.png`/…) is
/// copied as-is; anything else (an `.exe`/`.dll`) has its embedded icon
/// extracted the same way "Launch App" does. Returns `None` on any failure so
/// the caller can fall back to a domain favicon.
pub async fn resolve_icon_hint(hint: &str) -> Option<String> {
    if hint.starts_with("http://") || hint.starts_with("https://") {
        let bytes = fetch_bytes(hint).await.ok()?;
        if bytes.is_empty() {
            return None;
        }
        let ext = std::path::Path::new(hint)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("ico");
        let stem = sanitize_filename(
            std::path::Path::new(hint)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("shortcut"),
        );
        return save_custom_icon(&format!("{stem}.{ext}"), &bytes, true).ok();
    }

    let p = std::path::Path::new(hint);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if IMAGE_EXTS.contains(&ext.as_str()) {
        let bytes = std::fs::read(p).ok()?;
        let file = sanitize_filename(p.file_name()?.to_str()?);
        return save_custom_icon(&file, &bytes, true).ok();
    }

    // Anything else (exe/dll) — extract its embedded icon like a normal app.
    extract_app_icon(hint.to_owned()).ok()
}

/// Resolve a `.lnk`/`.url` shortcut file's execution target and adopt an icon
/// for it into the custom icons — backs the "Launch Shortcut" action's
/// `shortcut_path` field. Returns a JSON string:
/// `{ "kind": "app"|"url", "target": "...", "icon": "<file>"|null }`.
///
/// `target` is shown to the user as a read-only preview of what the shortcut
/// resolves to; EXECUTION re-parses the shortcut file itself every run (see
/// `nervedeck_core::shortcut::resolve` / `builtin:launch-shortcut`), so editing
/// the shortcut later (e.g. re-pointing it at a different exe) takes effect
/// without re-picking it here.
pub async fn resolve_shortcut(path: String) -> Result<String, String> {
    let target = nervedeck_core::shortcut::resolve(&path).map_err(|e| e.to_string())?;
    let (kind, resolved_target, icon) = match target {
        nervedeck_core::shortcut::ShortcutTarget::App { path: exe, .. } => {
            let icon = extract_app_icon(exe.clone()).ok();
            ("app", exe, icon)
        }
        nervedeck_core::shortcut::ShortcutTarget::Url { url, icon_hint } => {
            let icon = match icon_hint {
                Some(hint) => match resolve_icon_hint(&hint).await {
                    Some(icon) => Some(icon),
                    None => fetch_url_favicon(url.clone()).await.ok(),
                },
                None => fetch_url_favicon(url.clone()).await.ok(),
            };
            ("url", url, icon)
        }
    };
    Ok(serde_json::json!({ "kind": kind, "target": resolved_target, "icon": icon }).to_string())
}

/// Read an image file and encode it as a `data:` URI. Returns None on failure.
pub fn icon_data_uri(path: &std::path::Path) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
    Some(format!("data:{};base64,{}", mime_for(&ext), base64_encode(&bytes)))
}

/// Standard base64 (with padding).
pub fn base64_encode(input: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_hex_colors() {
        assert!(is_hex_color("#a1B2c3") && !is_hex_color("#12345") && !is_hex_color("0af"));
    }

    #[test]
    fn inline_mode_returns_raw_lucide_svg() {
        let map: serde_json::Value =
            serde_json::from_str(&get_icons_for_refs(vec!["mic".into()], Some("inline".into()), None).unwrap()).unwrap();
        let svg = map["mic"].as_str().unwrap();
        assert!(svg.starts_with("<svg") && svg.contains("currentColor"));
        let map: serde_json::Value =
            serde_json::from_str(&get_icons_for_refs(vec!["mic".into()], Some("dark".into()), None).unwrap()).unwrap();
        assert!(map["mic"].as_str().unwrap().starts_with("data:image/svg+xml"));
    }

    #[test]
    fn migrates_refs_and_drops_glyphs() {
        assert_eq!(migrate_icon_value("icon:lucide/mic").as_deref(), Some("mic"));
        assert_eq!(migrate_icon_value("icon:thesvg/github.svg").as_deref(), Some("github"));
        assert_eq!(migrate_icon_value("mic").as_deref(), Some("mic"));
        assert_eq!(migrate_icon_value("icon:cache/lucide_play.svg").as_deref(), Some("play"));
        assert_eq!(migrate_icon_value("lucide_play.svg").as_deref(), Some("play"));
        assert_eq!(migrate_icon_value("icon:cache/thesvg_azure.svg"), None);
        assert_eq!(migrate_icon_value("🎵"), None);
        let mut doc = serde_json::json!({ "slices": [{ "icon": "icon:lucide/mic" }, { "icon": "★" }] });
        assert!(migrate_icons_in(&mut doc));
        assert_eq!(doc, serde_json::json!({ "slices": [{ "icon": "mic" }, { "icon": null }] }));
        assert!(!migrate_icons_in(&mut doc));
    }

    #[test]
    fn custom_paths_stay_inside_the_icons_folder() {
        assert!(custom_icon_path("imports/logo.png").is_some());
        assert!(custom_icon_path("imports/discord/mute.svg").is_some());
        assert!(custom_icon_path("plugins/oa-x/actions/mute.svg").is_some());
        assert!(custom_icon_path("plugins/mute.svg").is_none());
        assert!(custom_icon_path("plugins/oa-x/../../secret.png").is_none());
        let plugin = |dir: &str, unpacked| nervedeck_core::plugin::RegistryEntry { id: "mine".into(), name: "Mine".into(), dir: dir.into(), unpacked };
        let file = |unpacked| super::in_unpacked(&[plugin("/home/me/mine.sdPlugin", unpacked)], std::path::Path::new("mine.sdPlugin/keys/on.svg"));
        assert_eq!((file(true), file(false)), (Some("/home/me/mine.sdPlugin/keys/on.svg".into()), None));
        assert!(custom_icon_path("packs/lava/icons/a.gif").is_some());
        assert!(custom_icon_path("logo.png").is_none(), "a bare file name is not an icon any more");
        assert!(custom_icon_path("imports").is_none() && custom_icon_path("other/logo.png").is_none());
        assert!(custom_icon_path("imports/../secret.png").is_none());
        assert!(custom_icon_path("../secret.png").is_none());
        assert!(custom_icon_path("C:/x.png").is_none());
        assert!(custom_icon_path("notes.txt").is_none());
    }

    #[test]
    fn icon_urls_encode_paths_and_name_the_ink() {
        assert_eq!(icon_url("imports/discord/mute.svg", true), format!("{ICON_ORIGIN}/imports/discord/mute.svg?ink=f5f5f5"));
        assert_eq!(icon_url("imports/my logo.png", false), format!("{ICON_ORIGIN}/imports/my%20logo.png?ink=111111"));
        assert_eq!(get_icon_image("../x.png", None), Err("not an icon".into()));
        assert!(get_icon_image("imports/missing-icon-for-test.png", None).is_err() && get_icon_image("~/nothing.png", None).is_err());
    }

    #[test]
    fn base64_matches_the_standard_alphabet() {
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_encode(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn icon_import_limits() {
        let png = |w: u32, h: u32| {
            let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
            b.extend(w.to_be_bytes());
            b.extend(h.to_be_bytes());
            b
        };
        assert!(check_icon_header("png", &png(256, 256)).is_ok());
        assert!(check_icon_header("png", &png(3840, 2160)).is_err());
        assert!(check_icon_header("svg", &png(256, 256)).is_err()); // wrong format
        let gif = [b"GIF89a".as_slice(), &[0x00, 0x05, 0x40, 0x00]].concat(); // 1280×64
        assert!(check_icon_header("gif", &gif).is_err());
        assert_eq!(sniff_icon_ext(b"<?xml version='1.0'?><svg/>"), Some("svg"));
        assert_eq!(sniff_icon_ext(&[0, 0, 1, 0, 1, 0]), Some("ico"));
        // Only the rejection paths: a successful import writes to the real icons dir.
        assert!(import_base64_icon("data:image/png;base64,@@@".into()).is_err());
        assert!(import_base64_icon("aGVsbG8=".into()).is_err()); // "hello", not an image
        assert!(import_base64_icon("<p>hello</p>".into()).unwrap_err().contains("not a PNG"));
        assert!(import_base64_icon("data:image/svg+xml,%3Cp%3E".into()).unwrap_err().contains("not a PNG"));
    }
}
