//! Share, back up and import overlay or deck profiles through native file dialogs (the
//! file format and the import rules are in nervedeck_core::profile_io). Both config
//! windows call these: Share in the toolbar exports the open profile, Backup on the
//! Settings pages exports them all, Import (sidebar) and Load (Settings) add a file's.
//! Every export lists the plugins its profiles use; an import reports the ones this
//! app lacks so the window can install them from the registry.

use crate::cmd_config::edit_deck_doc;
use crate::{OverlayStore, ProfileStore};
use crate::plugins::PluginManager;
use nervedeck_core::profile_io::{self, Existing, ImportReport, Kind, PluginRef};
use std::sync::Arc;
use nervedeck_core::deck;
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

fn kind(s: &str) -> Result<Kind, String> {
    Kind::parse(s).map_err(|e| e.to_string())
}

/// Every profile of `kind`, full trees, in the sidebar's order.
fn all_profiles(app: &AppHandle, kind: Kind) -> Result<Vec<serde_json::Value>, String> {
    match kind {
        Kind::Overlay => {
            let index = app.state::<OverlayStore>().index.lock().unwrap().clone();
            index["profiles"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| p["id"].as_str())
                .map(|id| crate::cmd_overlay::get_overlay_profile(id.to_owned(), app.clone()).map(|p| (*p).clone()))
                .collect()
        }
        Kind::Deck => Ok(app.state::<ProfileStore>().snapshot()["deck_profiles"].as_array().cloned().unwrap_or_default()),
    }
}

/// The plugin a tile runs, if it is one.
fn sd_plugin_of(mgr: &PluginManager, tile: &serde_json::Value) -> Option<String> {
    let action = tile["kind"]["action_type"].as_str()?;
    let plugin = mgr.plugin_for_action(action)?;
    mgr.lookup(&plugin).filter(|(m, _)| m.runtime.is_sd_plugin()).map(|_| plugin)
}

/// Export: put each Stream Deck tile's settings in the tile (`kind.inputs.sd_settings`), so they
/// travel with the profile. Plugin-wide (global) settings stay behind: they hold accounts and tokens.
fn attach_tile_settings(app: &AppHandle, profiles: &mut [serde_json::Value]) {
    let mgr = app.state::<Arc<PluginManager>>();
    for p in profiles {
        profile_io::for_each_tile(p, &mut |tile| {
            let Some(plugin) = sd_plugin_of(&mgr, tile) else { return };
            let Some(settings) = tile["id"].as_str().and_then(|id| crate::plugin_runtime::tile_settings(&plugin, id)) else { return };
            if !tile["kind"]["inputs"].is_object() {
                tile["kind"]["inputs"] = serde_json::json!({});
            }
            tile["kind"]["inputs"][profile_io::OA_SETTINGS] = settings;
        });
    }
}

/// Import: move each tile's carried settings (under its new id) to the plugin that runs it, and
/// take them out of the saved profile. A tile whose plugin isn't installed keeps them in the
/// profile, so they are not lost: [`apply_carried_tile_settings`] hands them over once it is
/// installed. Returns how many tiles handed theirs over.
fn take_tile_settings(app: &AppHandle, profiles: &mut [serde_json::Value]) -> usize {
    let mgr = app.state::<Arc<PluginManager>>();
    let mut moved = 0;
    for p in profiles {
        profile_io::for_each_tile(p, &mut |tile| {
            if tile["kind"]["inputs"].get(profile_io::OA_SETTINGS).is_none() {
                return;
            }
            let (Some(plugin), Some(id)) = (sd_plugin_of(&mgr, tile), tile["id"].as_str().map(str::to_owned)) else { return };
            if let Some(settings) = tile["kind"]["inputs"].as_object_mut().and_then(|i| i.remove(profile_io::OA_SETTINGS)) {
                crate::plugin_runtime::set_tile_settings(&plugin, &id, settings);
                moved += 1;
            }
        });
    }
    moved
}

/// After a plugin is installed: tiles of imported profiles that still carry settings (their
/// plugin wasn't installed when they were imported) hand them to it now, and the profiles that
/// changed are saved without them.
pub fn apply_carried_tile_settings(app: &AppHandle) {
    let Ok(overlay) = all_profiles(app, Kind::Overlay) else { return };
    for mut p in overlay {
        if take_tile_settings(app, std::slice::from_mut(&mut p)) > 0 {
            if let Err(e) = crate::cmd_overlay::save_overlay_profile(p, app.clone()) {
                log::warn!("Saving an overlay profile after handing over its tile settings failed: {e}");
            }
        }
    }
    let mut deck = all_profiles(app, Kind::Deck).unwrap_or_default();
    if take_tile_settings(app, &mut deck) > 0 {
        let saved = edit_deck_doc(app, |doc| deck.into_iter().try_for_each(|p| deck::put_profile(doc, p)));
        if let Err(e) = saved {
            log::warn!("Saving deck profiles after handing over their tile settings failed: {e}");
        }
    }
}

/// Plugin ids every install has, which an export never lists and an import never
/// installs: `nervedeck-actions` (the built-in actions; the catalog files them under it
/// for the palette's filter, and items store it) and each OS's bundled tools plugin. A
/// profile made on Linux names `linux-tools`; a Mac has `mac-tools` in its place.
const SHIPS_WITH_APP: &[&str] = &["nervedeck-actions", "mac-tools", "win-tools", "linux-tools"];

fn ships_with_app(id: &str) -> bool {
    SHIPS_WITH_APP.contains(&id)
}

/// The installable plugins `profiles` use: named on items, or owning an action
/// they run. Built-in actions and bundled plugins are left out (every app has them).
fn plugins_used(app: &AppHandle, profiles: &[serde_json::Value]) -> Vec<PluginRef> {
    let mgr = app.state::<Arc<PluginManager>>();
    let (mut ids, actions) = profile_io::referenced_actions(profiles);
    for action in actions {
        if crate::native_compiler::compile_native(&action, &serde_json::json!({})).is_some() {
            continue;
        }
        if let Some(id) = mgr.plugin_for_action(&action) {
            ids.insert(id);
        }
    }
    ids.into_iter()
        .filter(|id| !ships_with_app(id))
        .map(|id| {
            let name = mgr.lookup(&id).map(|(m, _)| m.name).unwrap_or_else(|| id.clone());
            PluginRef { id, name }
        })
        .collect()
}

/// A file name from a profile name: no path separators or characters Windows refuses.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '-' } else { c })
        .collect();
    let clean = clean.trim().trim_matches('.');
    if clean.is_empty() { "NerveDeck profile".into() } else { clean.into() }
}

/// Save profiles of `kind` to a file the user picks: just `profile_id` (Share), or
/// all of them (Backup). The path written, or `None` when cancelled.
#[tauri::command(async)]
pub fn export_profiles(kind: String, profile_id: Option<String>, app: AppHandle) -> Result<Option<String>, String> {
    crate::blocking(move || {
        let kind = self::kind(&kind)?;
        let mut profiles = all_profiles(&app, kind)?;
        let name = match &profile_id {
            Some(id) => {
                profiles.retain(|p| p["id"].as_str() == Some(id.as_str()));
                let p = profiles.first().ok_or_else(|| format!("profile '{id}' not found"))?;
                format!("{}.json", file_name(p["name"].as_str().unwrap_or_default()))
            }
            None => match kind {
                Kind::Overlay => "NerveDeck overlay profiles.json".into(),
                Kind::Deck => "NerveDeck deck profiles.json".into(),
            },
        };
        attach_tile_settings(&app, &mut profiles);
        let plugins = plugins_used(&app, &profiles);
        let images = embedded_images(&profiles);
        let mut file = profile_io::bundle(kind, profiles, plugins);
        if !images.is_empty() {
            file["images"] = serde_json::Value::Object(images);
        }
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        let Some(picked) = app.dialog().file().add_filter("NerveDeck profiles", &["json"]).set_file_name(&name).blocking_save_file()
        else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
        log::info!("Exported {} profiles to {}", kind.as_str(), path.display());
        Ok(Some(path.display().to_string()))
    })
}

/// Add the profiles of a file the user picks (a shared profile or a backup). They go
/// to the file's own kind, whichever page `_kind` the import started from; the
/// report's `kind` says which, and its `plugins` are only those not installed here.
/// `None` when cancelled.
#[tauri::command(async)]
pub fn import_profiles(kind: String, app: AppHandle) -> Result<Option<ImportReport>, String> {
    crate::blocking(move || {
        let _ = self::kind(&kind)?;
        let Some(picked) = app.dialog().file().add_filter("NerveDeck profiles", &["json"]).blocking_pick_file() else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if meta.len() > 32 << 20 {
            return Err("that file is too large to be a profiles export".into());
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        let kind = profile_io::file_kind(&text).map_err(|e| format!("{e:#}"))?;
        let mut report = add_profiles(&app, kind, &text)?;
        let mgr = app.state::<Arc<PluginManager>>();
        // Files from before SHIPS_WITH_APP may still list the built-ins; never install those.
        report.plugins.retain(|p| !ships_with_app(&p.id) && mgr.lookup(&p.id).is_none());
        log::info!("Imported {} {} profiles from {}", report.imported.len(), kind.as_str(), path.display());
        Ok(Some(report))
    })
}

/// Every icon the profiles name that is an imported image of this PC (`imports/<file>`, not one a
/// plugin ships and not an icon pack's), as `{ file: data URI }`: Lucide icons travel as names, images travel
/// inside the file (plans/ICON_PIPELINE_PLAN.md, decision 11). Each is within the import size
/// limit; the file as a whole within `MAX_IMAGES_BYTES`.
fn embedded_images(profiles: &[serde_json::Value]) -> serde_json::Map<String, serde_json::Value> {
    const MAX_IMAGES_BYTES: usize = 8 << 20;
    fn refs(v: &serde_json::Value, out: &mut std::collections::BTreeSet<String>) {
        match v {
            serde_json::Value::Object(map) => {
                for (k, child) in map {
                    match child {
                        serde_json::Value::String(icon) if k == "icon" => {
                            out.insert(icon.clone());
                        }
                        _ => refs(child, out),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|c| refs(c, out)),
            _ => {}
        }
    }
    let mut named = std::collections::BTreeSet::new();
    profiles.iter().for_each(|p| refs(p, &mut named));
    let mut out = serde_json::Map::new();
    let mut total = 0usize;
    for name in named {
        // Only a file of the user's own imports travels. A plugin's image (`imports/<plugin>/…`)
        // comes with the plugin and a pack's icon (`packs/…`) only with the pack (its licence): both
        // go as the name, and the receiver unsets one it does not have.
        if !name.strip_prefix("imports/").is_some_and(|rest| !rest.contains('/')) {
            continue;
        }
        let Some(path) = crate::cmd_icons::custom_icon_path(&name) else { continue };
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
        if bytes.len() > 1024 * 1024 || total + bytes.len() > MAX_IMAGES_BYTES {
            continue;
        }
        total += bytes.len();
        out.insert(name, format!("data:{};base64,{}", crate::cmd_icons::mime_for_ext(&ext), crate::cmd_icons::base64_encode(&bytes)).into());
    }
    out
}

/// Is `icon` a file ref (`imports/…`, `packs/…`, `plugins/…`) that does not exist on this PC?
fn icon_file_missing(icon: &str) -> bool {
    let is_file_ref = icon.starts_with("imports/") || icon.starts_with("packs/") || icon.starts_with("plugins/");
    is_file_ref && crate::cmd_icons::custom_icon_path(icon).is_none_or(|p| !p.is_file())
}

/// Import the images an export file carries (`images`) like a local import: checked, processed
/// once, saved to the icons folder (an identical file is reused; a different one under the same
/// name gets a new one). Returns the file's text with `icon` refs renamed where a name changed.
fn import_embedded_images(text: &str) -> String {
    let Ok(mut file) = serde_json::from_str::<serde_json::Value>(text) else { return text.to_owned() };
    let images = file.get("images").and_then(|i| i.as_object()).cloned().unwrap_or_default();
    let mut renamed = std::collections::HashMap::new();
    for (name, uri) in images.iter().take(256) {
        let Some(uri) = uri.as_str() else { continue };
        match crate::cmd_icons::import_data_uri_icon(name, uri) {
            Ok(saved) if saved != *name => {
                renamed.insert(name.clone(), saved);
            }
            Ok(_) => {}
            Err(e) => log::warn!("Shared profile image '{name}' not imported: {e}"),
        }
    }
    fn rename(v: &mut serde_json::Value, map: &std::collections::HashMap<String, String>) {
        match v {
            serde_json::Value::Object(obj) => {
                for (k, child) in obj.iter_mut() {
                    match child {
                        serde_json::Value::String(icon) if k == "icon" => {
                            if let Some(new) = map.get(icon.as_str()) {
                                *icon = new.clone();
                            }
                        }
                        _ => rename(child, map),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(|c| rename(c, map)),
            _ => {}
        }
    }
    // An icon of a plugin or an icon pack travels as its name: kept when this PC has that file
    // (the plugin or pack is installed), unset when it does not.
    fn unset_missing(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(obj) => {
                for (k, child) in obj.iter_mut() {
                    match child {
                        serde_json::Value::String(icon) if k == "icon" => {
                            if icon_file_missing(icon) {
                                *child = serde_json::Value::Null;
                            }
                        }
                        _ => unset_missing(child),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(unset_missing),
            _ => {}
        }
    }
    if let Some(profiles) = file.get_mut("profiles") {
        rename(profiles, &renamed);
        unset_missing(profiles);
    }
    serde_json::to_string(&file).unwrap_or_else(|_| text.to_owned())
}

/// Add an export file's profiles of `kind` next to the existing ones (profile_io's rules).
fn add_profiles(app: &AppHandle, kind: Kind, text: &str) -> Result<ImportReport, String> {
    let text = &import_embedded_images(text);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default();
    match kind {
        Kind::Overlay => {
            let index = app.state::<OverlayStore>().index.lock().unwrap().clone();
            let (mut profiles, report) =
                profile_io::prepare_import(kind, text, &Existing::from_index(&index), stamp).map_err(|e| format!("{e:#}"))?;
            let _ = take_tile_settings(app, &mut profiles);
            for p in profiles {
                crate::cmd_overlay::save_overlay_profile(p, app.clone())?;
            }
            Ok(report)
        }
        Kind::Deck => {
            let index = deck::deck_index(&app.state::<ProfileStore>().snapshot());
            let (mut profiles, report) =
                profile_io::prepare_import(kind, text, &Existing::from_index(&index), stamp).map_err(|e| format!("{e:#}"))?;
            let _ = take_tile_settings(app, &mut profiles);
            edit_deck_doc(app, |doc| profiles.into_iter().try_for_each(|p| deck::put_profile(doc, p)))?;
            Ok(report)
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_own_imports_travel_and_missing_file_icons_are_unset() {
        // A plugin's image and a pack's icon go as names; Lucide and `data:` are not files at all.
        assert!(super::icon_file_missing("packs/nobody-has-this/icons/a.png"));
        assert!(super::icon_file_missing("imports/no-such-plugin/a.svg"));
        assert!(super::icon_file_missing("imports/no-such-file.png"));
        assert!(!super::icon_file_missing("mic"));
        assert!(!super::icon_file_missing("data:image/png;base64,AA"));
        let mut doc = serde_json::json!({ "profiles": [{ "icon": "packs/x/icons/a.png", "slices": [{ "icon": "mic" }, { "icon": "imports/gone/b.svg" }] }] });
        let text = super::import_embedded_images(&doc.to_string());
        doc = serde_json::from_str(&text).unwrap();
        assert_eq!(doc, serde_json::json!({ "profiles": [{ "icon": null, "slices": [{ "icon": "mic" }, { "icon": null }] }] }));
    }

    #[test]
    fn file_names_are_safe_on_every_os() {
        assert_eq!(super::file_name("Stream / Edit: OBS?"), "Stream - Edit- OBS-");
        assert_eq!(super::file_name("  ..  "), "NerveDeck profile");
        assert_eq!(super::file_name("Code"), "Code");
    }

    #[test]
    fn built_in_plugins_are_never_dependencies() {
        for id in ["nervedeck-actions", "mac-tools", "win-tools", "linux-tools"] {
            assert!(super::ships_with_app(id), "{id}");
        }
        assert!(!super::ships_with_app("spotify"));
    }
}
