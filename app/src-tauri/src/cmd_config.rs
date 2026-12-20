//! Config files: settings/profiles/notifications I/O, overlay bootstrap and overlay window commands.

use super::*;
use nervedeck_core::deck;

// ── Job 3: File reader ────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_settings() -> Result<String, String> {
    config::read_settings().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_profiles() -> Result<String, String> {
    config::read_profiles().map_err(|e| e.to_string())
}

// ── Job 2: File writer (raw text, unparsed) ────────────────────────────────────

/// Write settings (editor UI prefs) to disk. Triggers no longer live here, so
/// this does not re-arm anything. Broadcasts "settings-changed" so every open
/// window (config / overlay / web) can live-apply changes like the UI theme.
#[tauri::command]
pub fn save_settings(text: String, app: AppHandle) -> Result<(), String> {
    config::write_settings(&text).map_err(|e| e.to_string())?;
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
        nervedeck_core::placeholders::set_private(v["private_context"].as_bool().unwrap_or(false));
        plugin_host::wake_reaper(); // the developer option may have changed
        crate::app_log::apply_settings(&v);
        crate::control_api::apply_settings(&app, &v);
        crate::control_gateway::apply_settings(&app, &v);
        crate::cmd_overlay::broadcast_phone_theme(&app, &v);
        let _ = plugin_host::bus_emit(&app, "settings-changed", v);
    }
    Ok(())
}

/// Write the deck profiles to disk and refresh the in-memory store.
#[tauri::command]
pub fn save_profiles(text: String, app: AppHandle) -> Result<(), String> {
    let v = serde_json::from_str::<serde_json::Value>(&text).map_err(|e| e.to_string())?;
    store_deck_doc(v, &app)
}

/// Persist the whole deck document, keep the in-memory store in sync (so
/// execute_slice never reads disk), re-arm plugin instances and tell web clients.
fn store_deck_doc(doc: serde_json::Value, app: &AppHandle) -> Result<(), String> {
    config::write_profiles(&doc.to_string()).map_err(|e| e.to_string())?;
    let old = app.state::<ProfileStore>().replace(doc);
    push_plugin_instances_from_profiles(app);
    let _ = plugin_host::bus_emit(app, "profiles-changed", serde_json::Value::Null);
    crate::deck_views::on_profiles(app, crate::deck_views::DeckChange::Doc(old));
    plugin_host::emit_plugin_event(app, nervedeck_protocol::events::PROFILES_CHANGED, serde_json::json!({}));
    crate::signals::update(app);
    crate::volume_watch::update(app);
    Ok(())
}

/// Edit a copy of the deck document and store it.
pub(crate) fn edit_deck_doc(
    app: &AppHandle,
    edit: impl FnOnce(&mut serde_json::Value) -> Result<(), String>,
) -> Result<(), String> {
    // The one deep copy: an edit changes a document of its own and then replaces the shared one.
    let mut doc = (*app.state::<ProfileStore>().snapshot()).clone();
    edit(&mut doc)?;
    store_deck_doc(doc, app)
}

// Deck storage behind the same five calls the overlay editor uses.

/// The profile types the host provides and the item kinds each supports (`nervedeck_core::profile_types`):
/// the editors offer only these kinds in a profile of that type.
#[tauri::command]
pub fn get_profile_types() -> serde_json::Value {
    serde_json::json!(nervedeck_core::profile_types::all())
}

#[tauri::command]
pub fn get_deck_index(app: AppHandle) -> serde_json::Value {
    deck::deck_index(&app.state::<ProfileStore>().snapshot())
}

#[tauri::command]
pub fn get_deck_profile(id: String, app: AppHandle) -> Result<serde_json::Value, String> {
    // Copy only the one profile, not the whole deck document.
    let doc = app.state::<ProfileStore>().snapshot();
    doc["deck_profiles"]
        .as_array()
        .and_then(|list| list.iter().find(|p| p["id"].as_str() == Some(&id)))
        .cloned()
        .ok_or_else(|| format!("deck profile '{id}' not found"))
}

/// Replace or append one profile; a folder inside a folder is refused.
#[tauri::command]
pub fn save_deck_profile(profile: serde_json::Value, app: AppHandle) -> Result<(), String> {
    edit_deck_doc(&app, |doc| deck::put_profile(doc, profile))
}

/// Profile order and the default profile.
#[tauri::command]
pub fn save_deck_index(index: serde_json::Value, app: AppHandle) -> Result<(), String> {
    edit_deck_doc(&app, |doc| {
        deck::apply_index(doc, &index);
        Ok(())
    })
}

#[tauri::command]
pub fn delete_deck_profile(id: String, app: AppHandle) -> Result<(), String> {
    edit_deck_doc(&app, |doc| deck::remove_profile(doc, &id))
}

#[tauri::command]
pub fn load_notifications() -> Result<String, String> {
    config::read_notifications().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn save_notifications(text: String) -> Result<(), String> {
    config::write_notifications(&text).map_err(|e| e.to_string())
}
