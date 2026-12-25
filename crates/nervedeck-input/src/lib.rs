//! Cross-platform input abstraction for NerveDeck.
//!
//! The public API is the `InputBackend` trait + `InputEvent` enum. Trigger
//! matching (`matcher.rs`) and HID reading (`hid.rs`) are shared; each OS
//! module supplies the OS hooks plus `key_is_down` / `after_fire`.
//!
//! Every platform reports keys as side-agnostic **Windows virtual-key codes**
//! (`k:<vk>` ids), so saved bindings and a menu's key handling are the
//! same everywhere.

pub mod types;
mod hid;
mod matcher;
mod shared;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as platform;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;

pub use types::{CapturedBinding, InputEvent, MouseButton, TriggerState};

#[cfg(target_os = "windows")]
pub use windows::WindowsInputBackend as PlatformInputBackend;

#[cfg(target_os = "macos")]
pub use macos::{
    input_permissions, open_permission_settings, request_input_permissions,
    MacInputBackend as PlatformInputBackend,
};

#[cfg(target_os = "linux")]
pub use linux::{
    input_permissions, open_permission_settings, request_input_permissions,
    LinuxInputBackend as PlatformInputBackend,
};

/// Whether the OS lets NerveDeck see and swallow global input. Always granted on
/// Windows; on macOS this is Accessibility + Input Monitoring; on Linux
/// `accessibility` means `/dev/input` is readable and `input_monitoring` that
/// `/dev/uinput` is writable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct InputPermissions {
    pub accessibility: bool,
    pub input_monitoring: bool,
}

#[cfg(target_os = "windows")]
pub fn input_permissions() -> InputPermissions {
    InputPermissions { accessibility: true, input_monitoring: true }
}
#[cfg(target_os = "windows")]
pub fn request_input_permissions() -> Result<(), String> {
    Ok(())
}
#[cfg(target_os = "windows")]
pub fn open_permission_settings(_kind: &str) {}

/// Common interface for the platform input backend.
///
/// The backend detects trigger combos from any key, mouse button or HID
/// control (macro keys, vendor buttons). The pointer is never captured: a menu on the
/// screen (`devicesOnDemand`) gets ordinary mouse input. Its window may not have the
/// focus, so the few keys it knows are forwarded instead.
pub trait InputBackend: Send + 'static {
    /// Watch the keyboard, mouse buttons and HID controls. Nothing is hooked or opened before this;
    /// a no-op while it runs. Can be started again after [`InputBackend::stop`].
    fn start(&self) -> anyhow::Result<()>;

    /// Stop watching and wait until every hook is gone. Held keys and a running trigger are forgotten;
    /// the triggers stay set. A no-op while it doesn't run.
    fn stop(&self);

    /// Whether it is watching (between `start` and `stop`).
    fn is_running(&self) -> bool;

    /// Set the full set of trigger combos to watch. Each entry is
    /// `(hotkey_id, input_ids)`; the combo fires when every id is held. The
    /// `hotkey_id` is echoed back on `InputEvent::TriggerDown(id)` so the
    /// receiver knows what the combo opens. Replaces any previously-set triggers.
    fn set_triggers(&self, triggers: Vec<(u16, Vec<String>)>);

    /// While on (a menu is open), the menu's keys are reported as `InputEvent::Key` and hidden from
    /// other apps: 1 to 8 (row and number pad), the arrows, Enter, Backspace and Esc. Not when a
    /// modifier was pressed after the menu opened: that is a shortcut of the app in front. The
    /// modifiers themselves are reported and never hidden. No other key is reported.
    /// Linux hides nothing (evdev is read passively).
    fn set_forward_keys(&self, on: bool);

    /// Modifiers held right now, as Windows VKs (16, 17, 18, 91). A menu is told
    /// which ones were down when it opened; their releases arrive as forwarded keys.
    fn held_modifiers(&self) -> Vec<u32>;
}
