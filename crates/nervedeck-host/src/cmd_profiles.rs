//! Share, back up and import profiles through native file dialogs (the
//! file format and the import rules are in nervedeck_core::profile_io): Share in the toolbar exports the open profile, Backup on the
//! Settings pages exports them all, Import (sidebar) and Load (Settings) add a file's.
//! Every export lists the plugins its profiles use; an import reports the ones this
//! app lacks so the window can install them from the registry.

use crate::cmd_config::edit_deck_doc;
use crate::plugins::PluginManager;
use nervedeck_api::TileCopy;
use nervedeck_core::profile_io::{self, Existing, ImportReport, PluginRef};
use nervedeck_core::deck;
use std::path::PathBuf;
use crate::host::Host;

/// Every profile, full trees, in the sidebar's order.
fn all_profiles(app: &Host) -> Vec<serde_json::Value> {
    app.profiles.snapshot()["deck_profiles"].as_array().cloned().unwrap_or_default()
}

/// The Stream Deck plugin a tile runs, if it is one of those.
fn sd_plugin_of(mgr: &PluginManager, tile: &serde_json::Value) -> Option<String> {
    sd_plugin_for(mgr, tile["kind"]["action_type"].as_str()?)
}

fn sd_plugin_for(mgr: &PluginManager, action: &str) -> Option<String> {
    let plugin = mgr.plugin_for_action(action)?;
    mgr.lookup(&plugin).filter(|(m, _)| m.runtime.is_sd_plugin()).map(|_| plugin)
}

/// A copied tile starts with the settings of the one it is a copy of, as they are now. That one may be gone: a
/// plugin keeps them.
pub fn copy_tile_settings(copies: &[TileCopy], app: &Host) {
    for TileCopy { action, from, to } in copies {
        let Some(plugin) = sd_plugin_for(&app.plugins, action) else { continue };
        if let Some(settings) = crate::plugin_runtime::tile_settings(&plugin, from) {
            crate::plugin_runtime::set_tile_settings(&plugin, to, settings);
        }
    }
}

/// Export: put each Stream Deck tile's settings in the tile (`kind.inputs.sd_settings`), so they
/// travel with the profile. Plugin-wide (global) settings stay behind: they hold accounts and tokens.
fn attach_tile_settings(app: &Host, profiles: &mut [serde_json::Value]) {
    let mgr = &app.plugins;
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
fn take_tile_settings(app: &Host, profiles: &mut [serde_json::Value]) -> usize {
    let mgr = &app.plugins;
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
pub fn apply_carried_tile_settings(app: &Host) {
    let mut moved = 0;
    let saved = edit_deck_doc(app, |doc| {
        moved = doc["deck_profiles"].as_array_mut().map_or(0, |deck| take_tile_settings(app, deck));
        // An edit that fails saves nothing.
        if moved > 0 { Ok(()) } else { Err("no tile carries settings".into()) }
    });
    match saved {
        Err(e) if moved > 0 => log::warn!("Saving profiles after handing over their tile settings failed: {e}"),
        _ => {}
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
fn plugins_used(app: &Host, profiles: &[serde_json::Value]) -> Vec<PluginRef> {
    let mgr = &app.plugins;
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

/// The profiles an export holds: just `id` (Share), or all of them (Backup).
fn profiles_to_export(id: Option<&str>, app: &Host) -> Result<Vec<serde_json::Value>, String> {
    let mut profiles = all_profiles(app);
    if let Some(id) = id {
        profiles.retain(|p| p["id"].as_str() == Some(id));
        if profiles.is_empty() {
            return Err(format!("profile '{id}' not found"));
        }
    }
    Ok(profiles)
}

/// Makes the ids of new profiles unique.
fn stamp() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or_default()
}

pub fn new_deck_profile(layout: String, app: Host) -> Result<String, String> {
    if nervedeck_core::profile_types::get(&layout).is_none() {
        return Err(format!("no plugin here brings the layout '{layout}'"));
    }
    let mut id = Err("nothing was added".into());
    edit_deck_doc(&app, |doc| {
        id = deck::new_profile(doc, &layout, stamp());
        id.clone().map(drop)
    })?;
    id
}

/// What Stream Deck plugins keep for the profile's tiles is copied too.
pub fn copy_deck_profile(id: String, app: Host) -> Result<String, String> {
    let mut original = profiles_to_export(Some(&id), &app)?;
    attach_tile_settings(&app, &mut original);
    let mut copies = [profile_io::copy(&app.profiles.snapshot(), &original[0], stamp())];
    let _ = take_tile_settings(&app, &mut copies);
    let [copy] = copies;
    let copied = copy["id"].as_str().unwrap_or_default().to_owned();
    edit_deck_doc(&app, |doc| deck::put_after(doc, &id, copy))?;
    Ok(copied)
}

/// The name to suggest for an export's file.
pub fn export_file_name(profile_id: Option<String>, app: Host) -> Result<String, String> {
    let Some(id) = profile_id else { return Ok("NerveDeck profiles.json".into()) };
    let profiles = profiles_to_export(Some(&id), &app)?;
    Ok(format!("{}.json", file_name(profiles[0]["name"].as_str().unwrap_or_default())))
}

/// Save profiles to a file. Returns the path written.
pub fn export_profiles(profile_id: Option<String>, path: PathBuf, app: Host) -> Result<String, String> {
    crate::blocking(move || {
        let mut profiles = profiles_to_export(profile_id.as_deref(), &app)?;
        attach_tile_settings(&app, &mut profiles);
        let plugins = plugins_used(&app, &profiles);
        let images = embedded_images(&profiles);
        let mut file = profile_io::bundle(profiles, plugins);
        if !images.is_empty() {
            file["images"] = serde_json::Value::Object(images);
        }
        let text = serde_json::to_string_pretty(&file).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
        log::info!("Exported profiles to {}", path.display());
        Ok(path.display().to_string())
    })
}

/// Add the profiles of a file (a shared profile or a backup). The report's
/// `plugins` are only those not installed here.
pub fn import_profiles(path: PathBuf, app: Host) -> Result<ImportReport, String> {
    crate::blocking(move || {
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if meta.len() > 32 << 20 {
            return Err("that file is too large to be a profiles export".into());
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        let mut report = add_profiles(&app, &text)?;
        let mgr = &app.plugins;
        // Files from before SHIPS_WITH_APP may still list the built-ins; never install those.
        report.plugins.retain(|p| !ships_with_app(&p.id) && mgr.lookup(&p.id).is_none());
        log::info!("Imported {} profiles from {}", report.imported.len(), path.display());
        Ok(report)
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

/// Add an export file's profiles next to the existing ones (profile_io's rules).
fn add_profiles(app: &Host, text: &str) -> Result<ImportReport, String> {
    let text = &import_embedded_images(text);
    let index = deck::deck_index(&app.profiles.snapshot());
    let devices = crate::plugin_devices::load();
    let existing = Existing::from_index(&index, devices.iter().filter_map(|d| d.keybind.as_ref()));
    let (mut profiles, report) = profile_io::prepare_import(text, &existing, stamp()).map_err(|e| format!("{e:#}"))?;
    let _ = take_tile_settings(app, &mut profiles);
    edit_deck_doc(app, |doc| profiles.into_iter().try_for_each(|p| deck::put_profile(doc, p)))?;
    Ok(report)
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
