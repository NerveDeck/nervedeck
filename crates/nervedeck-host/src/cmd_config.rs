//! Config files: settings/profiles/notifications I/O.

use super::*;
use nervedeck_api::Event;
use nervedeck_core::deck;

// ── Job 3: File reader ────────────────────────────────────────────────────────

pub fn get_settings() -> Result<String, String> {
    config::read_settings().map_err(|e| e.to_string())
}

// ── Job 2: File writer (raw text, unparsed) ────────────────────────────────────

/// Write settings (editor UI prefs) to disk. Triggers no longer live here, so
/// this does not re-arm anything. The window hears of it ([`Event::SettingsChanged`]).
pub fn save_settings(text: String, app: Host) -> Result<(), String> {
    config::write_settings(&text).map_err(|e| e.to_string())?;
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
        nervedeck_core::placeholders::set_private(v["private_context"].as_bool().unwrap_or(false));
        plugin_host::wake_reaper(); // the developer option may have changed
        crate::app_log::apply_settings(&v);
        crate::control_api::apply_settings(&app, &v);
        crate::control_gateway::apply_settings(&app, &v);
        crate::appearance::apply_settings(&app, &v);
        app.to_window(Event::SettingsChanged(v));
    }
    Ok(())
}

/// Change some of the settings and keep the others, also those nothing here knows.
pub fn change_settings(changes: serde_json::Value, app: Host) -> Result<(), String> {
    let text = config::read_settings().map_err(|e| e.to_string())?;
    let mut all = serde_json::from_str(&text).map_err(|e| format!("The settings file can't be read, so nothing is changed: {e}"))?;
    merge(&mut all, changes);
    save_settings(serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?, app)
}

/// As in RFC 7386: an object changes what it names, null takes something away, and all else takes the place of
/// what was there.
fn merge(into: &mut serde_json::Value, changes: serde_json::Value) {
    let serde_json::Value::Object(changes) = changes else {
        *into = changes;
        return;
    };
    if !into.is_object() {
        *into = serde_json::json!({});
    }
    let Some(into) = into.as_object_mut() else { return };
    for (key, change) in changes {
        if change.is_null() {
            into.remove(&key);
        } else {
            merge(into.entry(key).or_insert_with(Default::default), change);
        }
    }
}

/// Edit the deck document: on the disk, in memory, and for everything that shows or uses it.
pub(crate) fn edit_deck_doc(
    app: &Host,
    edit: impl FnOnce(&mut serde_json::Value) -> Result<(), String>,
) -> Result<(), String> {
    let old = app.profiles.edit(|doc| {
        edit(doc)?;
        config::write_profiles(&doc.to_string()).map_err(|e| e.to_string())
    })?;
    push_plugin_instances_from_profiles(app);
    crate::deck_views::on_profiles(app, crate::deck_views::DeckChange::Doc(old));
    app.to_window(Event::ProfilesChanged);
    plugin_host::emit_plugin_event(app, nervedeck_protocol::events::PROFILES_CHANGED, serde_json::json!({}));
    crate::signals::update(app);
    crate::menu::update(app);
    crate::volume_watch::update(app);
    Ok(())
}

/// The profile types the host provides and the item kinds each supports (`nervedeck_core::profile_types`):
/// the editors offer only these kinds in a profile of that type.
pub fn get_profile_types() -> serde_json::Value {
    serde_json::json!(nervedeck_core::profile_types::all())
}

pub fn get_deck_index(app: Host) -> serde_json::Value {
    deck::deck_index(&app.profiles.snapshot())
}

pub fn get_deck_profile(id: String, app: Host) -> Result<serde_json::Value, String> {
    // Copy only the one profile, not the whole deck document.
    let doc = app.profiles.snapshot();
    doc["deck_profiles"]
        .as_array()
        .and_then(|list| list.iter().find(|p| p["id"].as_str() == Some(&id)))
        .cloned()
        .ok_or_else(|| format!("deck profile '{id}' not found"))
}

/// Replace or append one profile; a folder inside a folder is refused.
pub fn save_deck_profile(profile: serde_json::Value, app: Host) -> Result<(), String> {
    edit_deck_doc(&app, |doc| deck::put_profile(doc, profile))
}

/// Profile order and the default profile.
pub fn save_deck_index(index: serde_json::Value, app: Host) -> Result<(), String> {
    edit_deck_doc(&app, |doc| {
        deck::apply_index(doc, &index);
        Ok(())
    })
}

pub fn delete_deck_profile(id: String, app: Host) -> Result<(), String> {
    edit_deck_doc(&app, |doc| deck::remove_profile(doc, &id))
}

pub fn load_notifications() -> Result<String, String> {
    config::read_notifications().map_err(|e| e.to_string())
}

pub fn save_notifications(text: String) -> Result<(), String> {
    config::write_notifications(&text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_change_of_the_settings_leaves_the_others() {
        let mut all = json!({ "lanGateway": { "enabled": true, "later": 1 }, "appearance": "dark", "gone": [1] });
        super::merge(&mut all, json!({ "lanGateway": { "enabled": false }, "gone": null, "new": { "a": 1, "b": null }, "appearance": ["x"] }));
        assert_eq!(all, json!({ "lanGateway": { "enabled": false, "later": 1 }, "new": { "a": 1 }, "appearance": ["x"] }));
    }
}
