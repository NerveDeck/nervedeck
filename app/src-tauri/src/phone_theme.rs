//! The theme a phone shows, chosen on this PC.

use super::*;

// ── Theme registry (static files on nervedeck-registry's GitHub Pages, synced from nervedeck-themes) ──

const THEMES_BASE: &str = "https://nervedeck.github.io/nervedeck-registry/themes/";
const THEMES_RELEASES: &str = "https://github.com/NerveDeck/nervedeck-themes/releases/download/";

/// The theme registry (`{ tag, themes: [{ id, name, author, version, zipUrl, sha256, preview }] }`) as JSON text.
async fn fetch_overlay_theme_registry() -> Result<String, String> {
    let bytes = super::cmd_plugins::http_get(&format!("{THEMES_BASE}registry.json"), 1 << 20).await?;
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .map_err(|e| format!("theme registry returned invalid JSON: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

// ── The phone counterpart, kept by this PC ──────────────────────────────────
//
// The phone is a dumb terminal (plans/DUMB_TERMINAL_PLAN.md): it asks this PC for its theme
// (`get_theme_spec` / `get_theme_image`) and never talks to the internet itself. The PC fetches
// a theme's phone counterpart (`<id>.phone.json` and the images its presets show, release assets
// of the themes repo, SHA-256 checked against the registry) when a phone first asks, and keeps
// it in the theme's folder as `phone/`.

const PHONE_DIR: &str = "phone";
const MAX_PHONE_JSON: usize = 256 * 1024;
const MAX_PHONE_IMAGE: usize = 4 << 20;

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn phone_dir(id: &str) -> Result<std::path::PathBuf, String> {
    if !nervedeck_core::overlay_themes::is_valid_theme_id(id) || nervedeck_core::overlay_themes::BUILTIN_THEMES.contains(&id) {
        return Err(format!("'{id}' has no phone theme on this PC"));
    }
    let dir = nervedeck_core::overlay_themes::themes_dir().map_err(|e| format!("{e:#}"))?.join(id);
    if !dir.is_dir() {
        return Err(format!("theme '{id}' is not installed"));
    }
    Ok(dir.join(PHONE_DIR))
}

fn installed_version(id: &str) -> Option<String> {
    nervedeck_core::overlay_themes::list_overlay_themes()
        .ok()?
        .into_iter()
        .find(|t| t["id"].as_str() == Some(id))
        .and_then(|t| t["version"].as_str().map(str::to_owned))
}

fn read_cached_spec(dir: &std::path::Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&std::fs::read(dir.join("phone.json")).ok()?).ok()
}

/// `get_theme_spec`: `{ id, version, spec }` for installed theme `id`, fetched and kept on first use
/// (and again when the installed theme is newer than the kept counterpart).
pub async fn phone_theme_spec(id: String) -> Result<serde_json::Value, String> {
    let dir = phone_dir(&id)?;
    let installed = installed_version(&id);
    let cached = read_cached_spec(&dir);
    let current = cached.as_ref().is_some_and(|s| installed.is_none() || s["version"].as_str() == installed.as_deref());
    let spec = match cached {
        Some(spec) if current => spec,
        cached => match download_phone_spec(&id).await {
            Ok(spec) => {
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                std::fs::write(dir.join("phone.json"), serde_json::to_vec(&spec).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
                spec
            }
            // Offline, or not in the registry (an imported theme): the kept copy if there is one.
            Err(e) => cached.ok_or(e)?,
        },
    };
    Ok(serde_json::json!({ "id": id, "version": spec["version"], "spec": spec }))
}

async fn download_phone_spec(id: &str) -> Result<serde_json::Value, String> {
    let registry: serde_json::Value = serde_json::from_str(&fetch_overlay_theme_registry().await?).map_err(|e| e.to_string())?;
    let entry = registry["themes"]
        .as_array()
        .and_then(|l| l.iter().find(|t| t["id"].as_str() == Some(id)))
        .ok_or_else(|| format!("'{id}' is not in the theme registry"))?;
    let url = entry["phone"]["url"]
        .as_str()
        .filter(|u| u.starts_with(THEMES_RELEASES))
        .ok_or_else(|| format!("'{id}' has no phone version in the registry"))?;
    let bytes = super::cmd_plugins::http_get(url, MAX_PHONE_JSON).await?;
    if sha256_hex(&bytes) != entry["phone"]["sha256"].as_str().unwrap_or_default().to_ascii_lowercase() {
        return Err(format!("the phone theme of '{id}' failed its checksum"));
    }
    let spec: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("phone theme of '{id}': {e}"))?;
    if spec["format"] != 1 || !spec["colors"].is_object() || !spec["cell"].is_object() || !spec["background"].is_object() {
        return Err(format!("'{id}': not a phone theme"));
    }
    Ok(spec)
}

/// The images a phone spec shows (its own and its presets'), with their checksums.
fn spec_images(spec: &serde_json::Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut add = |bg: &serde_json::Value| {
        if let (Some(url), Some(sha)) = (bg["image"].as_str(), bg["imageSha256"].as_str()) {
            out.push((url.to_owned(), sha.to_ascii_lowercase()));
        }
    };
    add(&spec["background"]);
    for preset in spec["presets"].as_object().into_iter().flatten().map(|(_, p)| p) {
        add(&preset["background"]);
    }
    out
}

/// One image the kept spec of `id` names, checked: `(sha256, bytes)`.
pub async fn phone_theme_image_bytes(id: String, name: String) -> Result<(String, Vec<u8>), String> {
    let dir = phone_dir(&id)?;
    let spec = read_cached_spec(&dir).ok_or("ask for the theme first")?;
    let (url, sha) = spec_images(&spec).into_iter().find(|(u, _)| *u == name).ok_or("forbidden")?;
    if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("the theme names no checksum for that image".into());
    }
    let file = dir.join(format!("{}.img", &sha[..32]));
    let bytes = match std::fs::read(&file) {
        Ok(b) if sha256_hex(&b) == sha => b,
        _ => {
            if !url.starts_with(THEMES_RELEASES) {
                return Err("image not from the themes repo".into());
            }
            let b = super::cmd_plugins::http_get(&url, MAX_PHONE_IMAGE).await?;
            if sha256_hex(&b) != sha {
                return Err("theme image failed its checksum".into());
            }
            let _ = std::fs::write(&file, &b);
            b
        }
    };
    Ok((sha, bytes))
}

/// The image URLs of a phone spec with their checksums.
pub fn phone_spec_images(spec: &serde_json::Value) -> Vec<(String, String)> {
    spec_images(spec)
}

// ── The theme phones show ───────────────────────────────────────────────────

/// The theme this PC gives a phone (one theme styles the overlay and every phone on this PC):
/// `{ id, version, preset, background }` from `settings.theme` (`overlay.theme` / `overlay.themePresets`
/// before themes were app-wide). `version` is the installed copy's (null for the built-ins); the
/// phone downloads the theme's phone counterpart from the registry itself. `background`: the
/// SHA-256 of that phone's own background (Devices), null for the theme's.
pub fn phone_theme(settings: &serde_json::Value, background: Option<&str>) -> serde_json::Value {
    let (id, presets) = if settings["theme"].is_object() {
        (&settings["theme"]["id"], &settings["theme"]["presets"])
    } else {
        (&settings["overlay"]["theme"], &settings["overlay"]["themePresets"])
    };
    let id = id.as_str().filter(|s| !s.is_empty()).unwrap_or("nervedeck-auto").to_owned();
    let version = nervedeck_core::overlay_themes::list_overlay_themes()
        .ok()
        .and_then(|l| l.into_iter().find(|t| t["id"].as_str() == Some(id.as_str())))
        .and_then(|t| t["version"].as_str().map(str::to_owned));
    serde_json::json!({ "id": id, "version": version, "preset": presets[&id].as_str(), "background": background })
}

/// Send every connected phone its `theme` event (each with its own background).
pub fn push_phone_theme(app: &AppHandle, settings: &serde_json::Value) {
    // The hardware decks wear the theme's background too.
    crate::device_backgrounds::push_all(app);
    let backgrounds: HashMap<String, String> = crate::web_clients::load_approved()
        .into_iter()
        .filter_map(|c| Some((c.id, c.background?)))
        .collect();
    let base = phone_theme(settings, None);
    // A push client (it asks nothing) gets the whole theme with its images instead (phone_push).
    app.state::<Arc<crate::web_clients::WebClients>>().send_each(|client_id| {
        if crate::phone_push::is_push(client_id) {
            return None;
        }
        let mut payload = base.clone();
        payload["background"] = backgrounds.get(client_id).map_or(serde_json::Value::Null, |h| h.clone().into());
        Some(serde_json::json!({ "event": "theme", "payload": payload }).to_string())
    });
    crate::phone_push::theme_all(app, settings);
    crate::deck_views::refresh_ink(app);
}

/// After a settings save: tell the phones when the theme changed (id, preset or version).
pub fn broadcast_phone_theme(app: &AppHandle, settings: &serde_json::Value) {
    static LAST: Mutex<Option<serde_json::Value>> = Mutex::new(None);
    let theme = phone_theme(settings, None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.as_ref() == Some(&theme) {
        return;
    }
    *last = Some(theme);
    drop(last);
    push_phone_theme(app, settings);
}

#[cfg(test)]
mod tests {
    #[test]
    fn phone_theme_reads_the_app_wide_setting_then_the_old_overlay_one() {
        use serde_json::json;
        let t = super::phone_theme(&json!({ "theme": { "id": "nervedeck-light", "presets": { "nervedeck-light": "Rose" } } }), Some("ab"));
        assert_eq!((t["id"].as_str(), t["preset"].as_str(), t["version"].is_null(), t["background"].as_str()), (Some("nervedeck-light"), Some("Rose"), true, Some("ab")));
        let t = super::phone_theme(&json!({ "overlay": { "theme": "nervedeck-dark" } }), None);
        assert_eq!((t["id"].as_str(), t["preset"].is_null(), t["background"].is_null()), (Some("nervedeck-dark"), true, true));
        assert_eq!(super::phone_theme(&json!({}), None)["id"], "nervedeck-auto");
    }
}
