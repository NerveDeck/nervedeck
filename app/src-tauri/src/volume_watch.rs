//! Volume sliders follow the system volume: while a remote deck (the phone app) is connected and
//! some profile has a built-in Volume slider, a change made outside NerveDeck (volume keys, the OS
//! mixer, another app) is pushed to those sliders. Without this, a slider shows only what
//! NerveDeck itself set. Nothing runs otherwise (`nervedeck_core::volume_watch` for the per-OS
//! source).

use crate::web_clients::WebClients;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

static WATCH: Mutex<Option<nervedeck_core::volume_watch::VolumeWatch>> = Mutex::new(None);

fn wanted(app: &AppHandle) -> bool {
    let connected = app.try_state::<Arc<WebClients>>().is_some_and(|c| c.live_count() > 0);
    connected && !crate::cmd_actions::volume_dial_ids(app).is_empty()
}

/// Start or stop the watch to match the current clients and profiles. Call it when a
/// remote deck connects or disconnects and when profiles change.
pub fn update(app: &AppHandle) {
    let want = wanted(app);
    let mut slot = WATCH.lock().unwrap();
    if !want {
        if slot.take().is_some() {
            log::info!("Volume watch stopped");
        }
        return;
    }
    if slot.is_some() {
        return;
    }
    let app2 = app.clone();
    *slot = Some(nervedeck_core::volume_watch::watch(move |pct| crate::cmd_actions::push_volume_level(&app2, pct)));
    log::info!("Volume watch started");
}
