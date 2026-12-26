//! Dark or light, said once for the whole host: the `appearance` setting ("system", "dark" or "light",
//! system when it is missing), where system is what the operating system says
//! (`nervedeck_core::system_mode`). A phone has a mode of its own and says it with the deck
//! (`deck_views`); one that says none is told this PC's and gets its icons for it, so its keys and its
//! icons always match.

use std::sync::Mutex;

use serde_json::Value;
use tauri::AppHandle;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    /// The user's choice, None for "system".
    chosen: Option<bool>,
    /// What the system said last: dark until it has answered.
    system: bool,
}

impl Mode {
    const fn dark(self) -> bool {
        match self.chosen {
            Some(dark) => dark,
            None => self.system,
        }
    }
}

static MODE: Mutex<Mode> = Mutex::new(Mode { chosen: None, system: true });

/// The `appearance` in the settings or in what a phone says: dark (true) or light. None: the system's,
/// none said, or one nobody knows.
pub fn named(from: &Value) -> Option<bool> {
    match from["appearance"].as_str() {
        Some("dark") => Some(true),
        Some("light") => Some(false),
        _ => None,
    }
}

pub fn is_dark() -> bool {
    MODE.lock().unwrap_or_else(|e| e.into_inner()).dark()
}

/// The colour a Lucide icon is drawn in on a screen of this PC's mode: near white on dark, near black
/// on light (the text colours of the phone's two looks).
pub fn ink() -> &'static str {
    ink_on(is_dark())
}

/// [`ink`] on a phone that shows `dark`; on one that did not say, this PC's.
pub fn phone_ink(dark: Option<bool>) -> &'static str {
    ink_on(dark.unwrap_or_else(is_dark))
}

const fn ink_on(dark: bool) -> &'static str {
    if dark { "#f2f2f2" } else { "#2e2e2e" }
}

/// Read the setting and follow the system. Call it in the app's setup, on the main thread.
pub fn start(app: &AppHandle) {
    change(app, |m| m.chosen = named(&nervedeck_core::config::settings_json()));
    let app = app.clone();
    nervedeck_core::system_mode::watch(move |dark| change(&app, |m| m.system = dark));
}

/// The settings were saved.
pub fn apply_settings(app: &AppHandle, settings: &Value) {
    change(app, |m| m.chosen = named(settings));
}

/// Change the mode; when it is the other one now, every phone is told, and one that said no mode of its own
/// gets its icons in the new ink.
fn change(app: &AppHandle, set: impl FnOnce(&mut Mode)) {
    let turned = {
        let mut mode = MODE.lock().unwrap_or_else(|e| e.into_inner());
        let before = mode.dark();
        set(&mut mode);
        (mode.dark() != before).then_some(mode.dark())
    };
    if let Some(dark) = turned {
        log::info!("This PC is {} now", if dark { "dark" } else { "light" });
        crate::phone_push::look_all(app);
        crate::deck_views::refresh_ink(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_setting_wins_over_the_system() {
        let mode = |setting: &str, system: bool| Mode { chosen: named(&json!({ "appearance": setting })), system }.dark();
        assert!(mode("system", true) && !mode("system", false));
        assert!(mode("dark", false) && !mode("light", true));
        assert!(mode("nonsense", true) && !mode("nonsense", false), "an unknown value is the system's");
        assert_eq!(named(&json!({ "theme": { "id": "nervedeck-light" } })), None, "the theme of an older version has no say");
    }

    #[test]
    fn the_ink_stands_out_in_both_modes() {
        assert_eq!((ink_on(true), ink_on(false)), ("#f2f2f2", "#2e2e2e"));
        assert_eq!((phone_ink(Some(true)), phone_ink(Some(false)), phone_ink(None)), (ink_on(true), ink_on(false), ink()));
        assert!(nervedeck_icons::is_hex_color(ink_on(true)) && nervedeck_icons::is_hex_color(ink_on(false)));
    }
}
