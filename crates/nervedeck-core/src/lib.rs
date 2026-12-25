//! NerveDeck core: the backend's minimal domain.
//!
//! The backend does four things and this crate supports two of them:
//!   - `action` — parse + execute a single action (the only JSON it interprets).
//!   - `config` — read/write the two opaque config files as raw text.
//!
//! Profiles, menus, folders, geometry, and colors are UI concerns and never
//! appear here.

pub mod action;
pub mod auto_open;
pub mod config;
pub mod deck;
pub mod deck_view;
pub mod overlay;
pub mod overlay_move;
pub mod profile_types;
pub mod overlay_themes;
#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod model;
pub mod sd_manifest;
pub mod placeholders;
pub mod plugin;
pub mod profile_io;
pub mod shortcut;
pub mod volume_watch;

pub use action::{execute, get_system_volume, send_keys};
pub use model::ActionDef;
