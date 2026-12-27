//! A plugin's settings page drawn by the window as a form (`nervedeck-pi`). To the plugin nothing changes: the
//! window speaks for the page, and its messages take the way a page's socket takes ([`super::serve_pi`]).

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use nervedeck_api::{Event, PluginForm};
use serde_json::Value;

use super::{ctrl, pi_sessions, settings_page, Ctrl, PI_IDS};
use crate::host::Host;

/// An open form: the plugin's session, once it is there, and what was said before.
struct Open {
    to: Option<Sender<Ctrl>>,
    pi: u64,
    waiting: Vec<String>,
}

static OPEN: OnceLock<Mutex<HashMap<String, Open>>> = OnceLock::new();

fn open() -> &'static Mutex<HashMap<String, Open>> {
    OPEN.get_or_init(Default::default)
}

/// How long the plugin may take to start before the form gives up.
const STARTING: Duration = Duration::from_secs(10);

/// The form of an action's settings page, or why it opens in the browser.
pub fn open_form(app: &Host, plugin: &str, action_id: Option<&str>, instance_id: Option<&str>) -> Result<PluginForm, String> {
    let page = settings_page(app, plugin, action_id, instance_id)?;
    let (dir, file, data_dir, context, action_uuid) = {
        let sessions = pi_sessions().lock().unwrap();
        let session = sessions.get(&page.token).ok_or("the settings page is gone")?;
        (session.dir.clone(), session.file.clone(), session.data_dir.clone(), session.context.clone(), session.action_uuid.clone())
    };
    let read = read_page(&dir, &file);
    let settings = std::fs::read_to_string(data_dir.join("plugin-settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|all| all["instances"].get(&context).cloned())
        .unwrap_or_else(|| serde_json::json!({}));
    let form = match read {
        Ok(form) => form,
        Err(why) => {
            log::info!("The settings page {file} of {plugin} opens in the browser: {why}");
            return Ok(PluginForm { id: page.token, settings, form: None, why: Some(why) });
        }
    };
    let id = format!("{}-{}", page.token, PI_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let pi = PI_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    open().lock().unwrap().insert(id.clone(), Open { to: None, pi, waiting: Vec::new() });
    let (app, plugin, form_id) = (app.clone(), plugin.to_owned(), id.clone());
    std::thread::Builder::new()
        .name("plugin-form".into())
        .spawn(move || speak(|event| app.to_window(event), &plugin, form_id, pi, context, action_uuid))
        .map_err(|e| e.to_string())?;
    Ok(PluginForm { id, settings, form: Some(form), why: None })
}

/// The page `file` in the plugin's folder `dir`, as a form. Its script is read beside it.
fn read_page(dir: &Path, file: &str) -> Result<nervedeck_pi::Form, String> {
    let path = dir.join(file);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let here = path.parent().unwrap_or(dir).to_path_buf();
    nervedeck_pi::read(&text, |src| {
        let src = Path::new(src);
        let plain = src.components().all(|part| matches!(part, std::path::Component::Normal(_)));
        plain.then(|| std::fs::read(here.join(src)).ok()).flatten()
    })
}

/// Be the page to the plugin's session until one of them ends. `tell`: to the window.
fn speak(tell: impl Fn(Event), plugin: &str, id: String, pi: u64, context: String, action_uuid: String) {
    let mut session = None;
    let started = std::time::Instant::now();
    while session.is_none() && started.elapsed() < STARTING {
        session = ctrl().lock().unwrap().get(plugin).map(|(_, to)| to.clone());
        if session.is_none() {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let Some(to) = session else {
        log::warn!("{plugin} didn't start, so its settings can't be shown");
        open().lock().unwrap().remove(&id);
        return tell(Event::PluginFormClosed { id });
    };
    let (to_page, heard) = channel::<String>();
    let _ = to.send(Ctrl::Open { pi, context, action_uuid, tx: to_page });
    {
        let mut all = open().lock().unwrap();
        // Closed before the plugin was there.
        let Some(form) = all.get_mut(&id) else {
            let _ = to.send(Ctrl::Close { pi });
            return;
        };
        for text in form.waiting.drain(..) {
            let _ = to.send(Ctrl::Msg { pi, text });
        }
        form.to = Some(to);
    }
    // The session lets go of the page when the window closes it, or when the plugin ends.
    for text in heard {
        match serde_json::from_str(&text) {
            Ok(message) => tell(Event::PluginForm { id: id.clone(), message }),
            Err(e) => log::warn!("{plugin} said something to its settings that isn't JSON: {e}"),
        }
    }
    if open().lock().unwrap().remove(&id).is_some() {
        tell(Event::PluginFormClosed { id });
    }
}

/// What the page would send: the event and its payload. The session adds which action it is.
pub fn send(id: &str, message: Value) -> Result<(), String> {
    let text = message.to_string();
    let mut all = open().lock().unwrap();
    let form = all.get_mut(id).ok_or("these settings were closed")?;
    match &form.to {
        Some(to) => to.send(Ctrl::Msg { pi: form.pi, text }).map_err(|_| "the plugin has stopped".to_owned()),
        None => {
            form.waiting.push(text);
            Ok(())
        }
    }
}

pub fn close(id: &str) {
    if let Some(Open { to: Some(to), pi, .. }) = open().lock().unwrap().remove(id) {
        let _ = to.send(Ctrl::Close { pi });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use nervedeck_api::Event;
    use serde_json::json;
    use tungstenite::Message;

    use super::super::tests::{bridge, connect, read};
    use super::super::{port, PI_IDS};
    use super::{close, open, read_page, send, speak, Open};

    #[test]
    fn the_window_speaks_for_the_page() {
        let port = port().unwrap();
        let (_host_tx, _effects) = bridge("TOKF", "Keypad");
        // Said before the plugin is there: it waits.
        let pi = PI_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        open().lock().unwrap().insert("F1".into(), Open { to: None, pi, waiting: Vec::new() });
        send("F1", json!({ "event": "sendToPlugin", "payload": { "event": "lights" } })).unwrap();
        let (told, heard) = channel();
        let speaking = std::thread::spawn(move || speak(move |event| drop(told.send(event)), "oa-TOKF", "F1".into(), pi, "tile".into(), "x.act".into()));
        let mut plugin = connect(port);
        plugin.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOKF"}).to_string())).unwrap();
        let wanted = loop {
            let v = read(&mut plugin);
            if v["event"] == "sendToPlugin" {
                break v;
            }
        };
        assert_eq!((wanted["context"].as_str(), wanted["payload"]["event"].as_str()), (Some("tile"), Some("lights")));

        // The plugin answers the page; the page saves.
        let items = json!({ "event": "lights", "items": [{ "value": "1", "label": "Desk" }] });
        plugin.send(Message::text(json!({"event": "sendToPropertyInspector", "context": "tile", "payload": items}).to_string())).unwrap();
        let Event::PluginForm { id, message } = heard.recv_timeout(std::time::Duration::from_secs(5)).unwrap() else { panic!("not the page's") };
        assert_eq!((id.as_str(), &message["payload"]), ("F1", &items));
        send("F1", json!({ "event": "getSettings" })).unwrap();
        let Event::PluginForm { message, .. } = heard.recv_timeout(std::time::Duration::from_secs(5)).unwrap() else { panic!("not the page's") };
        assert_eq!(message["event"], "didReceiveSettings");

        // Closed by the window: nothing more is said, and the thread ends.
        close("F1");
        speaking.join().unwrap();
        assert!(heard.try_recv().is_err(), "a closed page isn't told that it closed");
        assert_eq!(send("F1", json!({})).unwrap_err(), "these settings were closed");
    }

    #[test]
    fn a_page_of_its_own_making_opens_in_the_browser() {
        let dir = std::env::temp_dir().join(format!("nd-form-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        std::fs::write(dir.join("ui/a.html"), "<html><head><script src=\"pi.js\"></script></head><body></body></html>").unwrap();
        std::fs::write(dir.join("ui/pi.js"), "// another script").unwrap();
        assert!(read_page(&dir, "ui/a.html").unwrap_err().contains("isn't a known pi.js"));
        std::fs::write(dir.join("ui/b.html"), "<html><head><script src=\"../../secret.js\"></script></head><body></body></html>").unwrap();
        assert_eq!(read_page(&dir, "ui/b.html").unwrap_err(), "the script ../../secret.js isn't there");
        let _ = std::fs::remove_dir_all(dir);
    }
}
