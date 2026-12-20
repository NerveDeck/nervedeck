//! Overlay storage commands. The overlay has its own files (`nervedeck_core::overlay`),
//! store (`OverlayStore`) and change event (`overlay-changed`); it shares nothing
//! with the deck's profile pipeline.

use super::*;
use nervedeck_core::overlay;

fn emit_overlay_changed(app: &AppHandle, profile_id: Option<&str>) {
    plugin_host::bus_emit(
        app,
        "overlay-changed",
        serde_json::json!({ "profile_id": profile_id }),
    );
    plugin_host::emit_plugin_event(app, nervedeck_protocol::events::PROFILES_CHANGED, serde_json::json!({}));
}

#[tauri::command]
pub fn get_overlay_index(app: AppHandle) -> Result<serde_json::Value, String> {
    Ok(app.state::<OverlayStore>().index.lock().unwrap().clone())
}

/// One profile tree, from the cache or disk (then cached). Shared, never copied: every press
/// and every open looks its profile up here.
#[tauri::command]
pub fn get_overlay_profile(id: String, app: AppHandle) -> Result<Arc<serde_json::Value>, String> {
    let store = app.state::<OverlayStore>();
    if let Some(profile) = store.profiles.lock().unwrap().get(&id) {
        return Ok(Arc::clone(profile));
    }
    let profile = Arc::new(overlay::read_overlay_profile(&id).map_err(|e| format!("{e:#}"))?);
    store.profiles.lock().unwrap().insert(id, Arc::clone(&profile));
    Ok(profile)
}

/// Save one profile tree; its summary (name, icon, keybind, auto-open) is
/// mirrored into the index.
#[tauri::command]
pub fn save_overlay_profile(profile: serde_json::Value, app: AppHandle) -> Result<(), String> {
    let id = profile["id"].as_str().unwrap_or_default().to_owned();
    let index = overlay::write_overlay_profile(&profile).map_err(|e| format!("{e:#}"))?;
    let store = app.state::<OverlayStore>();
    *store.index.lock().unwrap() = index;
    store.profiles.lock().unwrap().insert(id.clone(), Arc::new(profile));
    arm_overlay_triggers(&app);
    crate::signals::update(&app);
    push_plugin_instances_from_profiles(&app);
    emit_overlay_changed(&app, Some(&id));
    crate::deck_views::on_overlay_profile(&app, &id);
    Ok(())
}

/// Save the index: profile order, default profile and global keybind.
#[tauri::command]
pub fn save_overlay_index(index: serde_json::Value, app: AppHandle) -> Result<(), String> {
    overlay::write_overlay_index(&index).map_err(|e| format!("{e:#}"))?;
    *app.state::<OverlayStore>().index.lock().unwrap() = index;
    arm_overlay_triggers(&app);
    crate::signals::update(&app);
    emit_overlay_changed(&app, None);
    Ok(())
}

#[tauri::command]
pub fn delete_overlay_profile(id: String, app: AppHandle) -> Result<(), String> {
    let index = overlay::delete_overlay_profile(&id).map_err(|e| format!("{e:#}"))?;
    let store = app.state::<OverlayStore>();
    *store.index.lock().unwrap() = index;
    store.profiles.lock().unwrap().remove(&id);
    arm_overlay_triggers(&app);
    crate::signals::update(&app);
    push_plugin_instances_from_profiles(&app);
    emit_overlay_changed(&app, Some(&id));
    crate::deck_views::on_overlay_profile(&app, &id);
    Ok(())
}

// ── Execution ───────────────────────────────────────────────────────────────

/// Run an overlay item through the shared executor: found in the cached profile
/// tree (folders recursed). A workflow runs in order, each step awaited, so
/// this is `async` to keep that off the main thread. A dial turn passes `ticks` (signed, positive is
/// right); a key `trigger` (`press`, `down` or `up`, `press` when absent).
#[tauri::command(async)]
pub fn execute_overlay_item(
    profile_id: String,
    item_id: String,
    trigger: Option<String>,
    ticks: Option<i64>,
    keep_open: Option<bool>,
    app: AppHandle,
) -> Result<(), String> {
    crate::blocking(move || {
        log::debug!("Running overlay item '{item_id}' of '{profile_id}'");
        // A focus-stealing overlay gives focus back first, so sendkeys/paste and
        // foreground-window actions target the app the overlay opened over. Not when it
        // stays open (`keep_open`, a dial turn): over a game, giving focus back
        // lets the game capture the mouse again with the dial still in use.
        if keep_open != Some(true) && engine::return_focus(&app) {
            // Linux/macOS hand focus back asynchronously (the WM / window server
            // re-activates the app): let it land before keys are sent.
            engine::wait_focus_returned(&app);
        }
        let profile = get_overlay_profile(profile_id.clone(), app.clone())?;
        let item = find_item(&profile["items"], &item_id)
            .ok_or_else(|| format!("item '{item_id}' not found in overlay profile '{profile_id}'"))?;
        let (trigger, value) = match ticks.filter(|t| *t != 0) {
            Some(t) => (if t < 0 { "left" } else { "right" }, Some(t.unsigned_abs() as f64)),
            None => (trigger.as_deref().filter(|t| matches!(*t, "press" | "down" | "up")).unwrap_or("press"), None),
        };
        let calls = slice_calls(item, trigger, value);
        if item["kind"]["type"] == "multi" {
            run_multi(calls, &app);
        } else {
            for c in calls {
                dispatch_action(&c.action_type, &c.inputs, &c.id, &c.trigger, &app);
            }
        }
        // The built-in volume slider has no plugin to report its level: push the
        // applied one to every volume slider (the deck and phone remote included).
        if ticks.is_some() && crate::cmd_actions::is_native_volume_dial(item) {
            crate::cmd_actions::push_volume_state(&app);
        }
        Ok(())
    })
}

fn find_item<'a>(items: &'a serde_json::Value, id: &str) -> Option<&'a serde_json::Value> {
    items.as_array()?.iter().find_map(|it| {
        if it["id"].as_str() == Some(id) {
            Some(it)
        } else {
            find_item(&it["kind"]["items"], id)
        }
    })
}

// ── Themes ──────────────────────────────────────────────────────────────────

/// User themes (`{ id, name, author }`); built-ins ship with the app.
#[tauri::command]
pub fn list_overlay_themes() -> Result<Vec<serde_json::Value>, String> {
    nervedeck_core::overlay_themes::list_overlay_themes().map_err(|e| format!("{e:#}"))
}

/// Pick a theme folder (Kando's or ours) and copy it in. `None` when cancelled.
#[tauri::command(async)]
pub fn import_overlay_theme(app: AppHandle) -> Result<Option<String>, String> {
    crate::blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let Some(picked) = app.dialog().file().blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        nervedeck_core::overlay_themes::import_overlay_theme(&path)
            .map(Some)
            .map_err(|e| format!("{e:#}"))
    })
}

// ── Theme registry (static files on nervedeck-registry's GitHub Pages, synced from nervedeck-themes) ──

const THEMES_BASE: &str = "https://nervedeck.github.io/nervedeck-registry/themes/";
const THEMES_RELEASES: &str = "https://github.com/NerveDeck/nervedeck-themes/releases/download/";

/// The theme registry (`{ tag, themes: [{ id, name, author, version, zipUrl, sha256, preview }] }`) as JSON text.
#[tauri::command]
pub async fn fetch_overlay_theme_registry() -> Result<String, String> {
    let bytes = super::cmd_plugins::http_get(&format!("{THEMES_BASE}registry.json"), 1 << 20).await?;
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .map_err(|e| format!("theme registry returned invalid JSON: {e}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Download a registry theme's zip (a release of the themes repo), check it against the registry's
/// SHA-256 and install (or update) it. The URL and checksum are read from the registry here, never
/// taken from the webview.
#[tauri::command]
pub async fn install_overlay_theme(id: String) -> Result<String, String> {
    use sha2::{Digest, Sha256};

    let registry: serde_json::Value = serde_json::from_str(&fetch_overlay_theme_registry().await?).map_err(|e| e.to_string())?;
    let entry = registry["themes"]
        .as_array()
        .and_then(|l| l.iter().find(|t| t["id"].as_str() == Some(id.as_str())))
        .ok_or_else(|| format!("'{id}' is not in the theme registry"))?;
    let url = entry["zipUrl"]
        .as_str()
        .filter(|u| u.starts_with(THEMES_RELEASES))
        .ok_or_else(|| format!("'{id}' has no download from the themes repo in the registry"))?;
    let expected = entry["sha256"]
        .as_str()
        .ok_or_else(|| format!("'{id}' has no checksum in the registry"))?
        .to_ascii_lowercase();
    let bytes = super::cmd_plugins::http_get(url, 32 << 20).await?;
    let actual: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected {
        return Err(format!("download of '{id}' failed its checksum; nothing was installed"));
    }
    let id = nervedeck_core::overlay_themes::install_overlay_theme_zip(&id, &bytes).map_err(|e| format!("{e:#}"))?;
    // The card shows the registry's GIF; keep a copy so it shows offline too. Best effort: the
    // Themes page falls back to the registry URL while it's missing.
    if let Some(preview) = entry["preview"].as_str().filter(|u| u.starts_with("https://")) {
        match super::cmd_plugins::http_get(preview, 16 << 20).await {
            Ok(gif) => {
                if let Err(e) = nervedeck_core::overlay_themes::save_overlay_theme_preview(&id, &gif) {
                    log::warn!("theme {id}: {e:#}");
                }
            }
            Err(e) => log::warn!("theme {id}: preview download failed: {e}"),
        }
    }
    Ok(id)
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
    if !nervedeck_core::overlay::is_valid_profile_id(id) || nervedeck_core::overlay_themes::BUILTIN_THEMES.contains(&id) {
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

#[tauri::command]
pub fn delete_overlay_theme(id: String) -> Result<(), String> {
    nervedeck_core::overlay_themes::delete_overlay_theme(&id).map_err(|e| format!("{e:#}"))
}

// ── Keybinds + window ───────────────────────────────────────────────────────

/// Arm the global keybind (hotkey id 1) and every profile keybind (2..) from
/// the in-memory index. Called at startup and after every index change.
pub fn arm_overlay_triggers(app: &AppHandle) {
    let index = app.state::<OverlayStore>().index.lock().unwrap().clone();
    let mut map = HashMap::new();
    let mut specs: Vec<(u16, Vec<String>)> = Vec::new();
    for (i, t) in overlay::overlay_triggers(&index).into_iter().enumerate() {
        // Global first when present; ids only need to be unique per arm.
        let id = i as u16 + 1;
        let mode = if t.toggle {
            engine::TriggerMode::Toggle
        } else {
            engine::TriggerMode::Hold
        };
        log::debug!(
            "arm overlay trigger: profile={:?} id={id} inputs={:?} toggle={}",
            t.profile_id,
            t.inputs,
            t.toggle
        );
        map.insert(id, (t.profile_id, mode));
        specs.push((id, t.inputs));
    }
    app.state::<engine::OverlayControl>().set_hotkeys(map);
    if let Some(backend) = app.try_state::<Arc<PlatformInputBackend>>() {
        backend.set_triggers(specs);
    }
}

/// The overlay page booted, or handled the last `overlay-open`.
#[tauri::command]
pub fn overlay_ready(app: AppHandle) {
    let ctrl = app.state::<engine::OverlayControl>();
    ctrl.mark_ready();
    // The menu is drawn: from now on the overlay takes the pointer (it opened click-through).
    if ctrl.is_open() {
        if let Some(win) = app.get_webview_window(engine::OVERLAY_LABEL) {
            let _ = win.set_ignore_cursor_events(false);
        }
    }
}

/// Close the overlay (selection done, cancelled, or clicked outside).
#[tauri::command]
pub fn overlay_close(app: AppHandle) {
    engine::close_overlay(&app);
}

/// Kando's edge-clamp warp: move the pointer by a logical offset.
#[tauri::command]
pub fn overlay_warp_pointer(dx: f64, dy: f64, window: tauri::WebviewWindow) {
    let scale = window.scale_factor().unwrap_or(1.0);
    nervedeck_input::warp_pointer(dx, dy, scale);
}

#[tauri::command]
pub fn reload_overlay_window(app: AppHandle) {
    engine::reload_overlay_window(&app);
}

#[tauri::command]
pub fn open_overlay_devtools(app: AppHandle) -> Result<(), String> {
    #[cfg(debug_assertions)]
    {
        let win = app
            .get_webview_window(engine::OVERLAY_LABEL)
            .ok_or("overlay window not found")?;
        win.open_devtools();
        Ok(())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = app;
        Err("overlay devtools are disabled in production builds".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::find_item;
    use serde_json::json;

    #[test]
    fn find_item_recurses_into_folders() {
        let items = json!([
            {"id": "a", "kind": {"type": "key"}},
            {"id": "f", "kind": {"type": "folder", "items": [
                {"id": "g", "kind": {"type": "folder", "items": [{"id": "deep", "kind": {"type": "multi"}}]}}]}}
        ]);
        assert_eq!(find_item(&items, "deep").unwrap()["kind"]["type"], "multi");
        assert_eq!(find_item(&items, "a").unwrap()["id"], "a");
        assert!(find_item(&items, "nope").is_none());
    }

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
