//! The signals the OS gives NerveDeck itself (`core.*`), from `nervedeck-os`.
//!
//! | id | value | how |
//! |---|---|---|
//! | `core.window.app` | the app in front (exe, bundle id, window class) | watched |
//! | `core.window.title` | its window title | same |
//! | `core.window.state` | `normal`, `maximized`, `minimized`, `fullscreen` | same |
//!
//! There is no selected-text signal: no OS tells us when another app's selection changes, and
//! signals are never polled or read on demand.
//!
//! "The app in front" is `nervedeck_os::window::target()`: the frontmost window that isn't
//! NerveDeck's, so when a menu or the config window takes focus the signals keep the last app's
//! values. The window watcher reports the window as it starts and on every change, and runs only
//! while some rule uses a `core.window.*` signal.

use crate::{Bus, SignalDecl, SignalKind, CORE};
use nervedeck_os::window::{self, Window, WatchHandle};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub const WINDOW_APP: &str = "core.window.app";
pub const WINDOW_TITLE: &str = "core.window.title";
pub const WINDOW_STATE: &str = "core.window.state";

const WINDOW_IDS: [&str; 3] = [WINDOW_APP, WINDOW_TITLE, WINDOW_STATE];

fn state_name(s: window::WindowState) -> &'static str {
    if s.fullscreen {
        "fullscreen"
    } else if s.minimized {
        "minimized"
    } else if s.maximized {
        "maximized"
    } else {
        "normal"
    }
}

/// The three window signals for `w`, as `(id, value)`; `None` for no window.
pub fn window_values(w: Option<&Window>) -> [(&'static str, Option<Value>); 3] {
    [
        (WINDOW_APP, w.map(|w| json!(w.app_id)).filter(|_| w.is_some_and(|w| !w.app_id.is_empty()))),
        (WINDOW_TITLE, w.and_then(|w| w.title.as_ref()).map(|t| json!(t))),
        (WINDOW_STATE, w.map(|w| json!(state_name(w.state)))),
    ]
}

fn publish_window(bus: &Bus, w: Option<&Window>) {
    // Not its title: that may say what the user reads or writes.
    log::debug!("Signals: in front is {}", w.map_or("no app", |w| w.app_id.as_str()));
    for (id, v) in window_values(w) {
        match v {
            Some(v) => {
                let _ = bus.set(CORE, id, &v);
            }
            None => {
                bus.clear(CORE, id);
            }
        }
    }
}

/// Declare the `core.*` signals on `bus` and wire their sources.
pub fn install(bus: &Bus) {
    let decls = [
        SignalDecl::new(WINDOW_APP, "App in front", SignalKind::Text).description("The app of the window in front: its exe, bundle id or window class"),
        SignalDecl::new(WINDOW_TITLE, "Window title", SignalKind::Text),
        SignalDecl::choice(
            WINDOW_STATE,
            "Window state",
            &[("normal", "Normal"), ("maximized", "Maximized"), ("minimized", "Minimized"), ("fullscreen", "Fullscreen")],
        ),
    ];
    for d in decls {
        bus.declare(CORE, d).expect("core signals are well formed");
    }

    // One window watcher, only while a rule uses a window signal. It publishes the window as it
    // starts, so the values are there before the first change.
    let handle: Arc<Mutex<Option<WatchHandle>>> = Arc::default();
    let b = bus.clone();
    bus.on_demand(move |wanted| {
        let want = WINDOW_IDS.iter().any(|id| wanted.contains(*id));
        let mut slot = handle.lock().unwrap();
        if !want {
            if slot.take().is_some() {
                log::info!("Signals: window watcher stopped");
            }
            return;
        }
        if slot.is_some() {
            return;
        }
        let b2 = b.clone();
        match window::watch(move |w| publish_window(&b2, w)) {
            Ok(h) => {
                log::info!("Signals: window watcher started");
                *slot = Some(h);
            }
            Err(e) => log::warn!("Signals: no window watcher here: {e}"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_signals_are_declared() {
        let bus = Bus::new();
        install(&bus);
        let ids: Vec<String> = bus.declarations().into_iter().map(|d| d.decl.id).collect();
        assert_eq!(ids, ["core.window.app", "core.window.state", "core.window.title"]);
    }

    #[test]
    fn window_states_are_named() {
        let mut s = window::WindowState::default();
        assert_eq!(state_name(s), "normal");
        s.maximized = true;
        assert_eq!(state_name(s), "maximized");
        s.fullscreen = true;
        assert_eq!(state_name(s), "fullscreen");
    }
}
