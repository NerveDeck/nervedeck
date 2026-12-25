//! Push mode: a phone that asks the host for nothing (`hello.caps.push`, nervedeck-link COMPAT.md).
//!
//! A client is a dumb terminal: it shows what the host sends and sends back what the user does. So
//! the state a phone used to *ask* for is pushed instead, when it connects and whenever it changes:
//!
//! * `theme`: the theme's id, version, preset and the phone spec (`phone.json`), then the images
//!   the phone does not keep (named by their SHA-256, as asset frames sent just before the event);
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
    theme(app, device);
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

/// The phone's theme: the spec, the images it lacks, then the event naming them.
pub fn theme(app: &AppHandle, device: &str) {
    let (app, device) = (app.clone(), device.to_owned());
    spawn(async move {
        let settings = nervedeck_core::config::settings_json();
        let background = web_clients::load_approved().into_iter().find(|c| c.id == device).and_then(|c| c.background);
        let mut payload = crate::phone_theme::phone_theme(&settings, background.as_deref());
        let mut images: Vec<(String, Vec<u8>)> = Vec::new();
        if let Some(id) = payload["id"].as_str().map(str::to_owned) {
            // A built-in theme has no phone counterpart: the phone has it built in.
            if let Ok(answer) = crate::phone_theme::phone_theme_spec(id.clone()).await {
                payload["spec"] = answer["spec"].clone();
                let mut seen = HashSet::new();
                for (url, sha) in crate::phone_theme::phone_spec_images(&answer["spec"]) {
                    if !seen.insert(sha.clone()) || have_of(&device).contains(&sha) {
                        continue;
                    }
                    match crate::phone_theme::phone_theme_image_bytes(id.clone(), url).await {
                        Ok((sha, bytes)) => images.push((sha, bytes)),
                        Err(e) => log::warn!("phone theme {id}: image not sent: {e}"),
                    }
                }
            }
        }
        if let Some(hash) = background.as_deref() {
            if !have_of(&device).contains(hash) {
                if let Some(bytes) = crate::cmd_system::read_phone_background(hash) {
                    images.push((hash.to_owned(), bytes));
                }
            }
        }
        let clients = app.state::<Arc<WebClients>>();
        // The images go as their own frames, then the event, all on the raw channel so they keep
        // their order (the phone has every image before it applies the theme).
        for (name, bytes) in &images {
            if let Some(frame) = binary::asset(name, false, bytes) {
                clients.send_bytes_to(&device, &frame);
            }
            devices().lock().unwrap().get_mut(&device).map(|h| h.insert(name.clone()));
        }
        let frame = json!({ "event": "theme", "payload": payload }).to_string();
        if let Some(bundle) = binary::event_with_assets(&frame, &[]) {
            clients.send_bytes_to(&device, &bundle);
        }
    });
}

/// Every push device gets the (changed) theme.
pub fn theme_all(app: &AppHandle, _settings: &Value) {
    let ids: Vec<String> = devices().lock().unwrap().keys().cloned().collect();
    for id in ids {
        theme(app, &id);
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
