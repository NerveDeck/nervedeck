//! Shared event types delivered by the input backend.
//!
//! The backend reports trigger presses, plus the menu's keys while a menu is
//! open (its window may not have the focus, so they reach it this way).

/// Events emitted by the input backend and consumed by the app.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum InputEvent {
    /// Trigger combo pressed (Hold mode: open; Toggle mode: toggle). The `u16`
    /// is the hotkey id the app armed it with.
    TriggerDown(u16),
    /// Trigger combo released (Hold mode: close; Toggle mode: ignored).
    /// Carries the same hotkey id as the matching `TriggerDown`.
    TriggerUp(u16),
    /// One of the menu's keys pressed or released while key forwarding is on (a menu is
    /// open). `vk` is the side-agnostic virtual-key code.
    Key { vk: u32, down: bool },
}

/// A mouse button, as used in trigger ids.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Whether the trigger is held or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TriggerState {
    #[default]
    Released,
    Held,
}

/// A binding captured by `capture_binding`: the input ids pressed together,
/// plus a human label for each (same order).
#[derive(Debug, Clone, Default)]
pub struct CapturedBinding {
    pub inputs: Vec<String>,
    pub labels: Vec<String>,
}
