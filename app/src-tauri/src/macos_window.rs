//! The config window and the Dock icon on macOS.

use tauri::AppHandle;

/// Dock icon only while the config window is open; the tray otherwise.
pub fn set_dock_visible(app: &AppHandle, visible: bool) {
    let policy = if visible {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    };
    let _ = app.set_activation_policy(policy);
}

/// Show and focus the config window (and the Dock icon with it).
pub fn show_main_window(app: &AppHandle) {
    set_dock_visible(app, true);
    if let Some(win) = crate::shell::ensure_main_window(app) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}
