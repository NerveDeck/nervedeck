//! The config window and the Dock icon on macOS.

use tauri::AppHandle;

/// Show and focus the config window. This process has a Dock icon, the engine's has none.
pub fn show_main_window(app: &AppHandle) {
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if let Some(win) = crate::window::ensure_main_window(app) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}
