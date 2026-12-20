//! First-run gate. Nothing that acts for the user (plugins, gateway, input, engine)
//! starts until the current license summary and privacy note have been read
//! (`app/src/legal`). NerveDeck is free software (AGPL): there is no account, trial
//! or activation.

use tauri::AppHandle;

pub const TERMS_VERSION: &str = "2026-12-19";

fn status_json() -> serde_json::Value {
    let accepted = nervedeck_core::config::settings_json()["terms_accepted"]["version"] == TERMS_VERSION;
    serde_json::json!({ "terms_version": TERMS_VERSION, "terms_ok": accepted })
}

/// Start the services if the terms are accepted. Safe to call as often as needed.
pub fn refresh_services(app: &AppHandle) -> serde_json::Value {
    let st = status_json();
    if st["terms_ok"] == true {
        crate::start_services(app);
    }
    st
}

#[tauri::command]
pub fn get_terms_status() -> serde_json::Value {
    status_json()
}

/// Called once the terms step has saved the acceptance.
#[tauri::command]
pub fn start_after_terms(app: AppHandle) -> serde_json::Value {
    refresh_services(&app)
}
