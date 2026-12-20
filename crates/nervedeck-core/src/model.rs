//! The only data model the backend understands: a single executable action.
//!
//! Everything else (profiles, menus, slices, folders, overlay geometry, colors)
//! lives entirely in the UI as opaque JSON. The backend reads/writes those files
//! as raw text and never parses them. The *one* thing it parses is an action,
//! because it has to execute it.
//!
//! An action's JSON is sent by the overlay when the user commits a slice:
//!   { "executable": "builtin:launch", "params": ["notepad.exe"], "cwd": null }
//!
//! `id`, `name`, and `icon` are accepted (so the UI can send a whole action
//! object verbatim) but ignored by the executor.

use serde::{Deserialize, Serialize};

/// A plugin descriptor. Built-ins use `executable = "builtin:<verb>"`.
///
/// Verb mapping:
///   `builtin:launch`   → spawn exe at `params[0]` with args `params[1..]`.
///   `builtin:sendkeys` → send key combo `params[0]` via Win32 SendInput.
///   `builtin:run`      → run shell cmd `params[0]`; `params[1]=="visible"` → new console.
///
/// External plugins: `executable` = path to the plugin exe; `params` = argv;
/// `cwd` = working directory override (optional).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ActionDef {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    /// Working directory override. Applied to external plugin processes AND
    /// to `builtin:launch` / `builtin:launch-or-focus` — apps like OBS that
    /// resolve resources relative to their own install folder need this set
    /// to that folder rather than inheriting NerveDeck's own cwd. `None` leaves
    /// the OS default for actions that never had a meaningful one (presets
    /// like `wt.exe`, `calc.exe`, etc.).
    #[serde(default)]
    pub cwd: Option<String>,
    /// `"builtin:launch"` / `"builtin:sendkeys"` / `"builtin:run"` or an exe path.
    pub executable: String,
    /// Arguments / parameters forwarded to the plugin or interpreted by built-ins.
    #[serde(default)]
    pub params: Vec<String>,
}
