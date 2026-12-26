//! Push mode: a phone that asks the host for nothing (`hello.caps.push`, nervedeck-link COMPAT.md).
//!
//! A client is a dumb terminal: it shows what the host sends and sends back what the user does. So
//! the state a phone used to *ask* for is pushed instead, when it connects and whenever it changes:
//!
//! * `theme`: this PC's mode (`appearance`), for a phone that has none of its own and shows that look, and the
//!   picture chosen for this phone in Devices, named by its SHA-256 and sent as an asset frame just
//!   before the event when the phone does not keep it;
//! * `power-info`: this PC's adapters, for Wake-on-LAN.
//!
//! The phone says what it keeps in its hello (`have`), so an image it has is never sent again.
//! Deck views push their icon images with their events (`deck_views`).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use nervedeck_link_protocol::binary;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

use crate::web_clients::{self, WebClients};

/// Devices in push mode and what each keeps (this connection).
fn devices() -> &'static Mutex<HashMap<String, HashSet<String>>> {
    static D: OnceLock<Mutex<HashMap<String, HashSet<String>>>> = OnceLock::new();
    D.get_or_init(Default::default)
}

pub fn is_push(device: &str) -> bool {
    devices().lock().unwrap().contains_key(device)
}

/// What a push device keeps (it said so in its hello).
pub fn have_of(device: &str) -> HashSet<String> {
    devices().lock().unwrap().get(device).cloned().unwrap_or_default()
}

/// A connection of `device` opened in push mode: send it its state.
pub fn session_opened(app: &AppHandle, device: &str, have: Vec<String>) {
    devices().lock().unwrap().insert(device.to_owned(), have.into_iter().collect());
    look(app, device);
    power_info(app, device);
}

pub fn session_closed(device: &str) {
    devices().lock().unwrap().remove(device);
}

fn spawn(f: impl std::future::Future<Output = ()> + Send + 'static) {
    tauri::async_runtime::spawn(f);
}

fn send_event(app: &AppHandle, device: &str, event: &str, payload: Value) {
    let frame = json!({ "event": event, "payload": payload }).to_string();
    app.state::<Arc<WebClients>>().send_to(device, &frame);
}

/// The `theme` event. Always one of the two looks every phone has built in, never one that follows the
/// phone's own setting: a phone that shows it says no mode of its own, so its icons are drawn for this PC's
/// and the keys behind them must be too. A phone that says its mode only takes the picture.
fn look_of(dark: bool, background: Option<&str>) -> Value {
    let id = if dark { "nervedeck-dark" } else { "nervedeck-light" };
    json!({ "event": "theme", "payload": { "id": id, "version": null, "preset": null, "background": background } })
}

/// Tell `device` its look.
pub fn look(app: &AppHandle, device: &str) {
    let background = web_clients::load_approved().into_iter().find(|c| c.id == device).and_then(|c| c.background);
    let frame = look_of(crate::appearance::is_dark(), background.as_deref()).to_string();
    let clients = app.state::<Arc<WebClients>>();
    if !is_push(device) {
        clients.send_to(device, &frame);
        return;
    }
    // The picture goes as a frame of its own, then the event, both on the raw channel so they keep
    // their order (the phone has the picture before it shows it).
    if let Some(hash) = background.filter(|h| !have_of(device).contains(h)) {
        if let Some(picture) = crate::cmd_system::read_phone_background(&hash).and_then(|bytes| binary::asset(&hash, false, &bytes)) {
            clients.send_bytes_to(device, &picture);
            devices().lock().unwrap().get_mut(device).map(|have| have.insert(hash));
        }
    }
    if let Some(event) = binary::event_with_assets(&frame, &[]) {
        clients.send_bytes_to(device, &event);
    }
}

/// Tell every connected phone its look: this PC's mode changed.
pub fn look_all(app: &AppHandle) {
    let Some(clients) = app.try_state::<Arc<WebClients>>() else { return };
    for device in clients.connected() {
        look(app, &device);
    }
}

/// This PC's adapters, for the phone's Wake-on-LAN.
pub fn power_info(app: &AppHandle, device: &str) {
    let (app, device) = (app.clone(), device.to_owned());
    spawn(async move {
        let adapters = tokio::task::spawn_blocking(crate::wake::adapters).await.unwrap_or_default();
        send_event(&app, &device, "power-info", json!({ "adapters": adapters }));
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_phone_is_told_one_of_its_two_looks_and_its_own_picture() {
        let look = super::look_of(false, Some("ab"));
        assert_eq!((look["event"].as_str(), look["payload"]["id"].as_str(), look["payload"]["background"].as_str()), (Some("theme"), Some("nervedeck-light"), Some("ab")));
        let look = super::look_of(true, None);
        assert!(look["payload"]["id"] == "nervedeck-dark" && look["payload"]["background"].is_null());
    }
}
