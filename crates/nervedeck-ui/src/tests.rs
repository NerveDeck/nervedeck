//! The window with a made-up engine.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::{ActiveTheme as _, ThemeMode};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, AppContext as _, Entity, TestAppContext, WindowOptions};
use nervedeck_api::{Event, Outcome, ProfileEntry, Request};
use nervedeck_core::deck;
use nervedeck_core::deck_view::ViewState;
use nervedeck_core::profile_io::{self, ImportReport};
use nervedeck_core::profile_types::{self, Control, LayoutDecl, ProfileType};
use serde_json::{json, Value};

use crate::frame::{self, Frame};
use crate::profiles::{lines, Line};

mod about;
mod first_run;
mod goto;
mod notices;
mod add;
mod devices;
mod inspector;
mod picker;
mod plugin_settings;
mod plugins;
mod settings;
mod shortcut;
mod tour;

/// The engine's own layouts and one with keys, a display strip and dials.
fn layouts() -> Vec<ProfileType> {
    let matrix = vec![vec![Control::Key; 4], vec![Control::Key; 4], vec![Control::Strip; 4], vec![Control::Dial; 4]];
    profile_types::set_plugin_types("test", &[LayoutDecl { id: "plus".into(), label: "Plus".into(), matrix, screen: None, strip: None }]);
    profile_types::all()
}

fn key(id: &str, icon: &str) -> Value {
    json!({ "id": id, "label": id, "icon": icon, "kind": { "type": "key" } })
}

/// Something that holds cells: the profile's `slices`, or those of a folder or a dial.
fn cells(filled: Vec<(usize, Value)>) -> Value {
    let mut cells: Vec<Value> = (0..filled.iter().map(|(n, _)| n + 1).max().unwrap_or(0)).map(|_| json!({ "id": "", "kind": { "type": "empty" } })).collect();
    filled.into_iter().for_each(|(n, cell)| cells[n] = cell);
    json!(cells)
}

fn folder(id: &str, mut filled: Vec<(usize, Value)>) -> Value {
    filled.push((0, json!({ "id": format!("{id}-back"), "label": "Back", "icon": "arrow-left", "kind": { "type": "back" } })));
    json!({ "id": id, "label": id, "icon": "folder", "kind": { "type": "folder", "slices": cells(filled) } })
}

fn dial(id: &str, layout: &str, actions: &[&str]) -> Value {
    let action = |(n, id): (usize, &&str)| (n, json!({ "id": id, "label": id, "icon": "sun", "kind": { "type": "dial", "min": 0, "max": 10 } }));
    json!({ "id": id, "label": "", "kind": { "type": "dial_slot", "layout": layout, "slices": cells(actions.iter().enumerate().map(action).collect()) } })
}

fn profile(id: &str, name: &str, layout: &str, tags: &[&str], filled: Vec<(usize, Value)>) -> Value {
    json!({ "id": id, "name": name, "icon": "mic", "type": layout, "tags": tags, "show_labels": true, "slices": cells(filled) })
}

fn profiles() -> Vec<Value> {
    let plus = vec![(1, key("Lock", "lock")), (2, folder("Lights", vec![(9, dial("Lamps", "stack", &["Desk", "Wall"]))])), (8, dial("Sound", "single", &["Volume"])), (10, dial("Rooms", "stack", &["Hall", "Attic"]))];
    vec![
        profile("ring", "Quick actions", "radial", &["Work"], vec![(0, key("Play", "play")), (2, folder("Files", vec![(1, key("Home", "house"))]))]),
        profile("day", "Everyday", "grid", &[], vec![(0, key("Mute", "mic-off")), (1, folder("More", vec![(1, key("Mail", "mail")), (9, key("Chat", "message-circle"))])), (9, key("Clip", "scissors"))]),
        profile("gone", "Hardware", "com.example.gone:keys", &[], Vec::new()),
        profile("code", "Coding", "grid", &["work"], vec![(3, key("Build", "hammer"))]),
        profile("plus", "Studio", "test:plus", &[], plus),
    ]
}

fn index(profiles: &[Value]) -> Value {
    deck::deck_index(&json!({ "deck_profiles": profiles }))
}

fn shown(search: &str) -> Vec<String> {
    let list: Vec<ProfileEntry> = serde_json::from_value(index(&profiles())["profiles"].take()).unwrap();
    let types = layouts();
    let line = |line| match line {
        Line::Layout(name) => format!("# {name}"),
        Line::Profile(profile) => profile.id.clone(),
    };
    lines(&types, &list, search).into_iter().map(line).collect()
}

#[test]
fn profiles_are_listed_under_their_layouts() {
    assert_eq!(shown(""), ["# Grid", "day", "code", "# Radial", "ring", "# Plus", "plus", "# Plugin missing", "gone"]);
    assert_eq!(shown("WORK"), ["# Grid", "code", "# Radial", "ring"], "by tag");
    assert_eq!(shown(" work  cod "), ["# Grid", "code"], "every word");
    assert_eq!(shown("radial"), ["# Radial", "ring"], "by layout");
    assert_eq!(shown("nothing"), Vec::<String>::new());
}

type Then = Box<dyn FnOnce(Outcome) + Send>;

/// The engine's side. It keeps to the rules of the real one, which are the core's.
#[derive(Default)]
struct Fake {
    doc: Value,
    /// The settings, and whether NerveDeck starts by itself.
    settings: Value,
    starts: bool,
    /// What the system permits, and what comes of asking the user for more.
    permits: Value,
    password: Option<Outcome>,
    /// How it stands with updates, and what comes of having the engine do something about it.
    updates: Value,
    /// Today's log.
    log: String,
    applied: Option<Outcome>,
    /// Every request, oldest first.
    asked: Vec<Request>,
    /// Keep the answers back until they are let go.
    hold: bool,
    held: Vec<(Then, Outcome)>,
    /// The canvases: what each shows, and how often that was said.
    views: HashMap<String, (ViewState, u64)>,
    /// What it has to say to the window, and whether it keeps that back.
    news: Vec<Event>,
    quiet: bool,
    /// Why nothing can be saved.
    refuses: Option<String>,
    /// The plugin isn't set up yet.
    needs_setup: bool,
    /// The icon packs there are besides Lava, or without it.
    packs: Vec<String>,
    no_lava: bool,
    /// The plugin that knows which files are selected isn't running.
    no_files: bool,
    /// The recordings of a shortcut that were begun and aren't answered yet, oldest first.
    listening: Vec<Then>,
    /// The phones as the engine lists them, and the devices of plugins besides the menu.
    phones: Value,
    devices: Vec<Value>,
    /// What there is to say of this PC's addresses.
    gateway: Value,
    /// Plugins besides Lights, as the catalog has them, and how each runs.
    plugins: Vec<Value>,
    runs: Value,
    /// What the registry has, unless it can't be reached, and the UUIDs of those that can't be installed.
    offers: Vec<Value>,
    community: Vec<Value>,
    offline: bool,
    broken: Vec<String>,
    /// What the engine says of the license (`GetTermsStatus`). Null: the first run is over, and nothing is asked.
    terms: Value,
    /// The plugin's settings page as the engine reads it (`OpenPluginForm`). Null: it can't be opened.
    form: Value,
    /// The notices that are kept, as text. Empty: none.
    notices: String,
}

/// A PNG with one pixel.
const DOT: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

/// What an installed app is started by on this system.
fn app_file(name: &str) -> String {
    let ending = if cfg!(target_os = "macos") { "app" } else if cfg!(windows) { "exe" } else { "desktop" };
    format!("/apps/{name}.{ending}")
}

impl Fake {
    fn profile(&self, id: &str) -> &Value {
        self.doc["deck_profiles"].as_array().unwrap().iter().find(|profile| profile["id"] == id).unwrap()
    }

    /// What the engine says after each change.
    fn changed(&mut self) {
        let clients: Vec<String> = self.views.keys().cloned().collect();
        for client in clients {
            let view = self.view(&client);
            self.news.push(Event::DeckPreview { client, view });
        }
        self.news.push(Event::ProfilesChanged);
    }

    /// The phone or the device with this id.
    fn device(&mut self, id: &str) -> Result<&mut Value, String> {
        let phones = self.phones["approved"].as_array_mut().into_iter().flatten();
        phones.chain(&mut self.devices).find(|device| device["id"] == id).ok_or_else(|| format!("no such device '{id}'"))
    }

    /// Change it as `with` says, and say so.
    fn set(&mut self, id: &str, with: Value) -> Outcome {
        let device = self.device(id)?.as_object_mut().unwrap();
        device.extend(with.as_object().unwrap().clone());
        self.news.push(Event::DevicesChanged);
        Ok(Value::Null)
    }

    /// Put this plugin in the place of the one with its id.
    fn install(&mut self, plugin: &Value, unpacked: bool) -> Value {
        // Its plugin starts at once, and its menu with it.
        if plugin["id"] == crate::first_run::RADIAL {
            let menu = json!({ "id": "ring", "plugin": plugin["id"], "plugin_name": "Radial Menu", "name": "", "label": "Radial Menu", "enabled": true, "connected": true, "on_demand": true, "profile_type": "radial", "keybind": null });
            self.devices.push(menu);
            self.news.push(Event::DevicesChanged);
        }
        let installed = json!({ "manifest": { "id": plugin["id"], "name": plugin["name"], "version": plugin["version"] }, "unpacked": unpacked, "actions": { "actions": [] } });
        self.plugins.retain(|other| other["manifest"]["id"] != plugin["id"]);
        self.plugins.push(installed.clone());
        self.news.push(Event::PluginCatalogChanged);
        json!(installed.to_string())
    }

    fn view(&mut self, client: &str) -> Value {
        let (state, rev) = self.views.get_mut(client).unwrap();
        *rev += 1;
        let mut view = json!(state.view(&self.doc, *rev, &|_| None));
        for tile in view["tiles"].as_array_mut().unwrap() {
            if let Some(icon) = tile["icon"].as_str() {
                tile["icon"] = json!({ "id": icon, "w": 1, "h": 1, "frames": 1 });
            }
        }
        view
    }

    fn answer(&mut self, request: Request) -> Outcome {
        Ok(match request {
            Request::GetProfileTypes {} => json!(layouts()),
            Request::GetPlugins {} => {
                let light = json!({ "id": "light", "label": "Light", "type": "key", "inputs": [{ "key": "", "type": "plugin_settings" }] });
                let lights = json!({ "manifest": { "id": "lights", "name": "Lights", "setup_required": self.needs_setup }, "actions": { "actions": [light] } });
                json!(json!({ "plugins": std::iter::once(&lights).chain(&self.plugins).collect::<Vec<_>>() }).to_string())
            }
            Request::GetPluginStatuses {} => if self.runs.is_null() { json!({}) } else { self.runs.clone() },
            Request::GetPluginReadme { plugin_id } => json!(format!("# {plugin_id}")),
            Request::GetPluginLog { .. } => json!("started\n"),
            Request::StopPluginProcess { .. } | Request::RestartPluginProcess { .. } | Request::RemovePlugin { .. } if self.refuses.is_some() => return Err(self.refuses.clone().unwrap()),
            Request::StopPluginProcess { id } | Request::RestartPluginProcess { id } => {
                self.runs[&id] = json!(if self.runs[&id] == "running" { "stopped" } else { "running" });
                self.news.push(Event::PluginStatuses(self.runs.clone()));
                Value::Null
            }
            Request::RemovePlugin { id } => {
                self.plugins.retain(|plugin| plugin["manifest"]["id"] != *id);
                self.news.push(Event::PluginCatalogChanged);
                Value::Null
            }
            Request::FetchPluginRegistry {} | Request::FetchOpenactionCatalogue {} | Request::FetchRegistryReadme { .. } | Request::GetRegistryIcon { .. } if self.offline => return Err("offline".into()),
            Request::FetchPluginRegistry {} => json!(json!(self.offers).to_string()),
            Request::FetchOpenactionCatalogue {} => json!(json!(self.community).to_string()),
            Request::FetchRegistryReadme { url } => json!(format!("From {url}")),
            Request::GetRegistryIcon { .. } => json!({ "mime": "image/png", "base64": DOT, "forever": true }),
            Request::InstallRegistryPlugin { uuid } | Request::InstallOpenactionPlugin { uuid } if self.broken.contains(&uuid) => return Err("the download doesn't match the registry's checksum; nothing was installed".into()),
            Request::InstallRegistryPlugin { uuid } => {
                let offer = self.offers.iter().find(|offer| offer["uuid"] == *uuid).ok_or("not in the registry")?.clone();
                self.install(&offer, false)
            }
            Request::InstallOpenactionPlugin { uuid } => {
                let plugin = self.community.iter().find(|plugin| plugin["uuid"] == *uuid).ok_or("not in the catalogue")?.clone();
                self.install(&plugin, false)
            }
            Request::InstallPlugin { .. } | Request::LoadUnpackedPlugin { .. } if self.refuses.is_some() => return Err(self.refuses.clone().unwrap()),
            Request::InstallPlugin { bundle_path } => self.install(&json!({ "id": "mine", "name": bundle_path, "version": "0.1.0" }), false),
            Request::LoadUnpackedPlugin { path } => self.install(&json!({ "id": "mine", "name": path, "version": "0.1.0" }), true),
            Request::ListInstalledApps {} => {
                let studio = json!({ "label": "Studio", "value": app_file("studio"), "working_dir": "/opt/studio" });
                json!(json!([{ "label": "Files", "value": app_file("files") }, studio]).to_string())
            }
            Request::ExtractAppIcon { exe_path } => json!(format!("{}.png", std::path::Path::new(&exe_path).file_stem().unwrap().to_str().unwrap())),
            Request::FetchUrlFavicon { .. } => json!("site.png"),
            Request::GetDeckIndex {} => deck::deck_index(&self.doc),
            Request::GetDeckProfile { id } => self.profile(&id).clone(),
            Request::SaveDeckProfile { profile } => {
                if let Some(why) = &self.refuses {
                    return Err(why.clone());
                }
                deck::put_profile(&mut self.doc, profile)?;
                self.changed();
                Value::Null
            }
            Request::CopyTileSettings { .. } => Value::Null,
            Request::NewDeckProfile { layout } => {
                let id = deck::new_profile(&mut self.doc, &layout, self.asked.len() as u128)?;
                self.changed();
                json!(id)
            }
            Request::CopyDeckProfile { id } => {
                let copy = profile_io::copy(&self.doc, self.profile(&id), self.asked.len() as u128);
                let copied = copy["id"].clone();
                deck::put_after(&mut self.doc, &id, copy)?;
                self.changed();
                copied
            }
            Request::DeleteDeckProfile { id } => {
                if let Some(why) = &self.refuses {
                    return Err(why.clone());
                }
                deck::remove_profile(&mut self.doc, &id)?;
                self.changed();
                Value::Null
            }
            Request::SaveDeckIndex { index } => {
                if let Some(why) = &self.refuses {
                    return Err(why.clone());
                }
                deck::apply_index(&mut self.doc, &index);
                self.changed();
                Value::Null
            }
            Request::ExportFileName { profile_id } => json!(profile_id.map_or("NerveDeck profiles.json".into(), |id| format!("{id}.json"))),
            Request::ExportProfiles { path, .. } => json!(path),
            Request::ImportProfiles { .. } => {
                deck::put_profile(&mut self.doc, profile("theirs", "Theirs", "radial", &[], Vec::new()))?;
                self.changed();
                json!(ImportReport { imported: vec!["Theirs".into()], ids: vec!["theirs".into()], ..Default::default() })
            }
            Request::DeckPreviewOpen { client, profile, container, .. } => {
                let rev = self.views.get(&client).map_or(0, |(_, rev)| *rev);
                self.views.insert(client.clone(), (ViewState::open_preview(&self.doc, &profile, container.as_deref()), rev));
                self.view(&client)
            }
            Request::DeckPreviewClose { client } => {
                self.views.remove(&client);
                Value::Null
            }
            Request::ListSignals {} => {
                let kinds = json!([{ "value": "png", "label": "PNG" }, { "value": "pdf", "label": "PDF" }]);
                let state = json!({ "id": "core.window.state", "label": "Window state", "kind": "enum", "options": [{ "value": "normal", "label": "Normal" }], "owner": "core", "owner_name": null, "value": null, "has_value": false });
                let files = json!({ "id": "files.kind", "label": "File type", "kind": "enum", "options": kinds, "owner": "files", "owner_name": "Files", "value": ["png"], "has_value": true });
                if self.no_files { json!([state]) } else { json!([state, files]) }
            }
            Request::ListPluginDevices {} => json!({ "devices": self.devices }),
            Request::ListWebClients {} => self.phones.clone(),
            Request::GetGatewayInfo {} => self.gateway.clone(),
            Request::ChangeSettings { changes } => {
                if let Some(why) = &self.refuses {
                    return Err(why.clone());
                }
                if let Some(on) = changes["lanGateway"].get("enabled") {
                    self.gateway["enabled"] = on.clone();
                }
                self.settings.as_object_mut().unwrap().extend(changes.as_object().unwrap().clone());
                self.news.push(Event::SettingsChanged(self.settings.clone()));
                Value::Null
            }
            Request::GetSettings {} => json!(self.settings.to_string()),
            Request::GetAutostart {} => json!(self.starts),
            Request::GetTermsStatus {} => self.terms.clone(),
            Request::OpenPluginForm { .. } if self.form.is_null() => return Err("the plugin isn't running".into()),
            Request::OpenPluginForm { .. } => self.form.clone(),
            Request::PluginFormSend { .. } | Request::ClosePluginForm { .. } => Value::Null,
            Request::PluginSettingsUrl { .. } => json!("http://127.0.0.1:1/pi/T/ui/a.html"),
            Request::StartAfterTerms {} => {
                let accepted = self.settings["terms_accepted"]["version"] == self.terms["terms_version"];
                self.terms["terms_ok"] = json!(accepted);
                self.terms.clone()
            }
            Request::GetMcpSetup {} => json!({ "command": "nervedeck-app", "running": true, "config": "{ \"mcpServers\": {} }", "claude_code": "claude mcp add nervedeck" }),
            Request::GetDiagnostics {} => json!({ "version": "0.6.0", "os": "Some Linux", "log_tail": "the end" }),
            Request::OpenExternal { .. } => Value::Null,
            Request::ReadAppLog {} if self.offline => return Err("no disk".into()),
            Request::ReadAppLog {} => json!({ "path": "/logs/today.log", "text": self.log, "truncated": false, "debug": false }),
            Request::AppLogFileName {} => json!("today.log"),
            Request::SaveAppLog { path } => json!(path),
            Request::GetUpdateStatus {} => self.updates.clone(),
            Request::CheckForUpdate {} | Request::ApplyUpdate {} => self.applied.clone().unwrap()?,
            Request::GetInputPermissions {} => self.permits.clone(),
            Request::RequestInputPermissions {} => self.password.clone().unwrap()?,
            Request::SetAutostart { .. } if self.refuses.is_some() => return Err(self.refuses.clone().unwrap()),
            Request::SetAutostart { enabled } => {
                self.starts = enabled;
                Value::Null
            }
            Request::ApproveWebClient { client_id } | Request::DenyWebClient { client_id } => {
                let pending = self.phones["pending"].as_array_mut().unwrap();
                let at = pending.iter().position(|phone| phone["id"] == *client_id).ok_or("no pending client")?;
                pending.remove(at);
                self.news.push(Event::DevicesChanged);
                Value::Null
            }
            Request::RenameWebClient { client_id, label } => self.set(&client_id, json!({ "label": label }))?,
            Request::SetWebClientDeck { client_id: device, profiles, default_profile } | Request::SetPluginDeviceDeck { device, profiles, default_profile } => {
                self.set(&device, json!({ "deck_profiles": profiles, "deck_default": default_profile }))?
            }
            Request::SetPluginDeviceEnabled { device, enabled } => self.set(&device, json!({ "enabled": enabled }))?,
            Request::RenamePluginDevice { device, name } => self.set(&device, json!({ "name": name }))?,
            Request::SetPluginDeviceKeybind { device, keybind } => self.set(&device, json!({ "keybind": keybind }))?,
            Request::RevokeWebClient { client_id } => {
                self.phones["approved"].as_array_mut().unwrap().retain(|phone| phone["id"] != *client_id);
                self.news.push(Event::DevicesChanged);
                Value::Null
            }
            Request::ForgetPluginDevice { device } => {
                self.devices.retain(|known| known["id"] != *device);
                self.news.push(Event::DevicesChanged);
                Value::Null
            }
            Request::SetDeviceBackground { client_id, data: None } => self.set(&client_id, json!({ "background": null }))?,
            Request::SetDeviceBackgroundFile { client_id, path } => self.set(&client_id, json!({ "background": path }))?,
            Request::SetPluginDeviceBackgroundFile { device, which, path } => self.set(&device, json!({ (if which == "strip" { "strip_background" } else { "background" }): path }))?,
            Request::GetDeviceBackground { client_id: id } | Request::GetPluginDeviceBackground { device: id, .. } => self.device(&id).map(|_| json!(format!("data:image/png;base64,{DOT}")))?,
            Request::CancelCaptureBinding {} => Value::Null,
            Request::ListOpenApps {} => json!([{ "id": "org.studio", "name": "Studio" }, { "id": "code", "name": "code" }]),
            Request::GetIconImage { .. } => json!({ "mime": "image/png", "base64": DOT, "forever": true }),
            Request::ListIcons {} => {
                let pack = |id: &str| json!({ "id": id, "name": id, "author": "Ada", "version": null, "url": "https://example.com", "icons": [{ "value": format!("packs/{id}/icons/fire.gif"), "name": "Fire", "tags": [], "animated": true }] });
                let packs: Vec<_> = (!self.no_lava).then(|| pack("lava")).into_iter().chain(self.packs.iter().map(|id| pack(id))).collect();
                json!(json!({ "lucide": [], "recent": ["mic"], "imports": [{ "value": "imports/logo.png", "animated": false }], "packs": packs }).to_string())
            }
            Request::ImportIcon { .. } | Request::ImportBase64Icon { .. } | Request::ImportUrlIcon { .. } | Request::InstallIconPack { .. } if self.refuses.is_some() => return Err(self.refuses.clone().unwrap()),
            Request::ImportIcon { path } => json!(format!("imports/{}", path.file_name().unwrap().display())),
            Request::ImportBase64Icon { .. } => json!("imports/pasted-icon.svg"),
            Request::ImportUrlIcon { .. } => json!("imports/loaded.png"),
            Request::InstallIconPack { path } => {
                let id = path.file_stem().unwrap().display().to_string();
                self.packs.push(id.clone());
                json!(id)
            }
            Request::RemoveIconPack { id } => {
                self.no_lava |= id == "lava";
                Value::Null
            }
            Request::GetIconThumbnails { icons, .. } => json!(vec![DOT; icons.len()]),
            Request::RememberIcon { .. } => Value::Null,
            Request::LoadNotifications {} => json!(if self.notices.is_empty() { "[]" } else { &self.notices }),
            Request::SaveNotifications { text } => {
                self.notices = text;
                Value::Null
            }
            other => return Err(format!("not in this test: {other:?}")),
        })
    }
}

struct Opened {
    window: AnyWindowHandle,
    frame: Entity<Frame>,
    fake: Rc<RefCell<Fake>>,
}

fn window(cx: &mut TestAppContext, settings: Value, profiles: Vec<Value>) -> Opened {
    with(cx, settings, Fake { doc: json!({ "deck_profiles": profiles }), ..Default::default() })
}

/// The window of this engine, which has the menu besides what it was given.
fn with(cx: &mut TestAppContext, settings: Value, mut fake: Fake) -> Opened {
    let menu = json!({ "id": "radial", "plugin": "menus", "plugin_name": "Menus", "name": "", "label": "Radial Menu", "enabled": true, "connected": true, "on_demand": true, "profile_type": "radial", "keybind": { "inputs": ["k:17", "k:18", "k:32"] } });
    fake.devices.push(menu);
    fake.settings = settings.clone();
    if fake.phones.is_null() {
        fake.phones = json!({ "approved": [], "pending": [] });
    }
    if fake.gateway.is_null() {
        fake.gateway = json!({ "enabled": true, "name": "Desk", "urls": ["http://192.168.1.5:7878"], "qr": "{\"http\":\"http://192.168.1.5:7878\"}" });
    }
    if fake.updates.is_null() {
        fake.updates = json!({ "phase": "idle", "current": "0.6.0", "version": null, "notes": null, "action": null, "url": null, "error": null, "move_to_applications": false, "supported": true });
    }
    let first_run = (!fake.terms.is_null()).then(|| crate::first_run::plan(&settings, &fake.terms)).flatten();
    let fake = Rc::new(RefCell::new(fake));
    layouts();
    let opened = cx.update(|cx| {
        gpui_kit::init(cx);
        frame::init(cx);
        let fake = fake.clone();
        crate::engine::connect(cx, move |request, then| {
            let mut engine = fake.borrow_mut();
            // The notices that are kept are their own tests' business.
            if !matches!(request, Request::LoadNotifications {} | Request::SaveNotifications { .. }) {
                engine.asked.push(request.clone());
            }
            if request == (Request::CaptureBinding {}) {
                return engine.listening.push(then);
            }
            let outcome = engine.answer(request);
            if engine.hold {
                return engine.held.push((then, outcome));
            }
            drop(engine);
            then(outcome);
        });
        gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| cx.new(|cx| Frame::new(&settings, first_run, window, cx)))
    });
    cx.run_until_parked();
    let (window, frame) = cx.foreground_executor().block_test(opened).unwrap();
    // Only in the window in front does a field hear that it lost the keyboard.
    cx.update_window(window, |_, window, _| window.activate_window()).unwrap();
    cx.run_until_parked();
    Opened { window, frame, fake }
}

impl Opened {
    fn click(&self, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
        self.doing(cx, |window, cx| window.click(id, cx));
    }

    fn double_click(&self, id: (&'static str, usize), cx: &mut TestAppContext) {
        self.click(id, cx);
        self.doing(cx, |window, cx| window.double_click(id, cx));
    }

    fn press(&self, keys: &str, cx: &mut TestAppContext) {
        keys.split(' ').for_each(|key| self.doing(cx, |window, cx| window.press(key, cx)));
    }

    /// Do it with everything drawn, and let what follows from it happen.
    fn doing<T>(&self, cx: &mut TestAppContext, what: impl FnOnce(&mut gpui_kit::Window, &mut gpui_kit::App) -> T) -> T {
        let done = cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                what(window, cx)
            })
            .unwrap();
        cx.run_until_parked();
        while !self.fake.borrow().quiet {
            let news = std::mem::take(&mut self.fake.borrow_mut().news);
            if news.is_empty() {
                break;
            }
            cx.update_window(self.window, |_, window, cx| news.into_iter().for_each(|event| self.frame.update(cx, |frame, cx| frame.hear(event, window, cx)))).unwrap();
            cx.run_until_parked();
        }
        done
    }

    /// The items the engine has in a profile, or in the folder or dial at `cell` of it: their cells and labels.
    fn saved(&self, id: &str, cell: Option<usize>) -> Vec<(usize, String)> {
        let fake = self.fake.borrow();
        let profile = fake.profile(id);
        let cells = cell.map_or(&profile["slices"], |cell| &profile["slices"][cell]["kind"]["slices"]);
        let label = |(n, cell): (usize, &Value)| (!matches!(cell["kind"]["type"].as_str(), Some("empty" | "back"))).then(|| (n, cell["label"].as_str().unwrap().to_owned()));
        cells.as_array().unwrap().iter().enumerate().filter_map(label).collect()
    }

    fn drag(&self, from: impl Into<gpui_kit::ElementId>, to: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
        self.doing(cx, |window, cx| window.drag_to(from, to, cx));
    }

    fn later(&self, seconds: u64, cx: &mut TestAppContext) {
        cx.executor().advance_clock(std::time::Duration::from_secs(seconds));
        cx.run_until_parked();
    }

    /// Show the page with this number.
    fn go(&self, number: usize, cx: &mut TestAppContext) {
        self.press(&format!("{}-{number}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" }), cx);
    }

    fn label_of(&self, id: &'static str, cx: &mut TestAppContext) -> Option<String> {
        self.doing(cx, |window, _| Some(window.try_find(id)?.label()?.to_string()))
    }

    fn shows(&self, id: impl Into<gpui_kit::SharedString>, cx: &mut TestAppContext) -> bool {
        let id = id.into();
        self.doing(cx, |window, _| window.try_find(id).is_some())
    }

    fn notices(&self, cx: &mut TestAppContext) -> usize {
        self.doing(cx, |window, cx| gpui_kit::component::WindowExt::notifications(window, cx).len())
    }

    fn hear(&self, event: Event, cx: &mut TestAppContext) {
        self.doing(cx, |window, cx| self.frame.update(cx, |frame, cx| frame.hear(event, window, cx)));
    }

    /// The canvas: the filled cells by what is said of them, and the selected one.
    fn canvas(&self, cx: &mut TestAppContext) -> (Vec<(usize, String)>, Option<usize>) {
        self.doing(cx, |window, _| {
            let cells = (0..64).filter_map(|cell| Some((cell, window.try_find(("cell", cell))?)));
            let (mut filled, mut on) = (Vec::new(), Vec::new());
            for (cell, control) in cells {
                on.extend((control.selected() == Some(true)).then_some(cell));
                filled.extend(control.label().filter(|label| *label != "Empty").map(|label| (cell, label.to_string())));
            }
            assert!(on.len() < 2, "{on:?}");
            (filled, on.pop())
        })
    }

    /// The list: headings, then the names under them; the open one is marked.
    fn list(&self, cx: &mut TestAppContext) -> Vec<String> {
        let ids: Vec<String> = self.fake.borrow().doc["deck_profiles"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap().to_owned()).collect();
        self.doing(cx, |window, _| {
            let rows = ids.into_iter().filter_map(|id| window.try_find(gpui_kit::SharedString::from(id)));
            let mut rows: Vec<_> = rows.map(|row| (row.bounds().top(), format!("{}{}", if row.selected() == Some(true) { "> " } else { "" }, row.label().unwrap()))).collect();
            rows.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
            rows.into_iter().map(|(_, name)| name).collect()
        })
    }

    /// The names the engine has, in its order.
    fn names(&self) -> Vec<String> {
        self.fake.borrow().doc["deck_profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect()
    }

    fn is_naming(&self, cx: &mut TestAppContext) -> bool {
        self.doing(cx, |window, _| window.try_find("rename").is_some())
    }

    fn type_in(&self, text: &str, cx: &mut TestAppContext) {
        self.doing(cx, |window, cx| window.input(text, cx));
    }

    /// What the canvas was asked to show: profile and container.
    fn asked_to_show(&self) -> Vec<(String, Option<String>)> {
        let asked = &mut self.fake.borrow_mut().asked;
        asked.drain(..).filter_map(|request| if let Request::DeckPreviewOpen { profile, container, .. } = request { Some((profile, container)) } else { None }).collect()
    }
}

fn named(cells: &[(usize, &str)]) -> Vec<(usize, String)> {
    cells.iter().map(|(n, name)| (*n, (*name).to_owned())).collect()
}

#[gpui_kit::test]
fn a_profile_is_opened_with_the_mouse_and_the_keyboard(cx: &mut TestAppContext) {
    let Opened { window, .. } = window(cx, json!({}), profiles());
    let open = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            ["day", "code", "ring", "plus", "gone"].into_iter().filter(|id| window.try_find(*id).is_some_and(|row| row.selected() == Some(true))).collect::<Vec<_>>()
        })
        .unwrap()
    };
    assert_eq!(open(cx), ["day"], "the first in the list");
    cx.update_window(window, |_, window, cx| window.click("code", cx)).unwrap();
    assert_eq!(open(cx), ["code"]);
    for (key, opens) in [("down", "ring"), ("down", "plus"), ("down", "gone"), ("down", "gone"), ("home", "day"), ("up", "day"), ("end", "gone"), ("up", "plus")] {
        cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
        assert_eq!(open(cx), [opens], "{key}");
    }
    cx.update_window(window, |_, window, cx| {
        window.click("search", cx);
        window.input("work", cx);
    })
    .unwrap();
    assert_eq!(open(cx), Vec::<&str>::new(), "it isn't in the list");
    cx.update_window(window, |_, window, _| assert!(window.try_find("day").is_none())).unwrap();
}

#[gpui_kit::test]
fn the_open_profile_stays_in_view(cx: &mut TestAppContext) {
    let many: Vec<_> = (0..100).map(|n| profile(&format!("p{n}"), "One of many", "grid", &[], Vec::new())).collect();
    let Opened { window, .. } = window(cx, json!({}), many);
    cx.update_window(window, |_, window, cx| window.click("p1", cx)).unwrap();
    let mut press = |key, row: &str| {
        cx.update_window(window, |_, window, cx| window.press(key, cx)).unwrap();
        cx.run_until_parked();
        cx.update_window(window, |_, window, cx| {
            window.render_frame(cx);
            let (row, list) = (window.find(row.to_owned()).bounds(), window.viewport_size());
            assert!(row.top() >= gpui_kit::px(0.) && row.bottom() <= list.height, "{key}: {row:?} of {list:?}");
            row.top()
        })
        .unwrap()
    };
    let end = press("end", "p99");
    assert!(press("up", "p98") < end, "the list stays where it is while the profile is in view");
    press("home", "p0");
}

#[gpui_kit::test]
fn the_window_follows_the_engine(cx: &mut TestAppContext) {
    let open = window(cx, json!({ "appearance": "light" }), profiles());
    let mode = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mode);
    let ink = || match open.fake.borrow().asked.iter().rev().find(|request| matches!(request, Request::DeckPreviewOpen { .. })) {
        Some(Request::DeckPreviewOpen { ink, .. }) => u32::from_str_radix(&ink[1..3], 16).unwrap(),
        _ => panic!("nothing is shown"),
    };
    assert_eq!(mode(cx), ThemeMode::Light);
    assert!(ink() < 0x40, "dark icons");
    open.hear(Event::SettingsChanged(json!({ "appearance": "dark" })), cx);
    assert_eq!(mode(cx), ThemeMode::Dark);
    assert!(ink() > 0xc0, "light icons");

    open.fake.borrow_mut().asked.clear();
    open.hear(Event::PluginCatalogChanged, cx);
    let asked = [Request::GetProfileTypes {}, Request::GetPlugins {}, Request::GetDeckIndex {}, Request::GetDeckProfile { id: "day".into() }];
    assert_eq!(open.fake.borrow().asked, asked, "a plugin may have brought a layout, or settings for a tile");
}

#[gpui_kit::test]
fn the_number_keys_change_the_page(cx: &mut TestAppContext) {
    let Opened { window, .. } = window(cx, json!({}), profiles());
    let key = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    for (number, list) in [(2, false), (1, true), (3, false), (3, false), (1, true)] {
        cx.update_window(window, |_, window, cx| {
            window.press(&format!("{key}-{number}"), cx);
            window.render_frame(cx);
            assert_eq!(window.try_find("day").is_some(), list, "{number}");
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn the_canvas_shows_the_profile_and_goes_into_its_folders(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let day = named(&[(0, "Mute, Key"), (1, "More, Folder"), (9, "Clip, Key")]);
    assert_eq!(open.canvas(cx), (day.clone(), Some(0)));
    open.click(("cell", 1usize), cx);
    assert_eq!(open.canvas(cx), (day.clone(), Some(1)), "one click selects");
    open.double_click(("cell", 1), cx);
    let more = named(&[(0, "Back"), (1, "Mail, Key"), (9, "Chat, Key")]);
    assert_eq!(open.canvas(cx), (more.clone(), Some(1)), "the first action, not Back");
    // Out again, and the second click of an impatient hand doesn't go into the next thing.
    open.double_click(("cell", 0), cx);
    assert_eq!(open.canvas(cx), (day.clone(), Some(0)));
    open.double_click(("cell", 1), cx);
    open.click(("crumb", 0usize), cx);
    assert_eq!(open.canvas(cx), (day.clone(), Some(1)), "back on the folder");

    // The keyboard.
    open.press("enter down", cx);
    assert_eq!(open.canvas(cx), (more, Some(9)));
    open.press("escape", cx);
    assert_eq!(open.canvas(cx), (day, Some(1)));
    open.press("escape right down left", cx);
    assert_eq!(open.canvas(cx).1, Some(9));
    open.press("left", cx);
    assert_eq!(open.canvas(cx).1, Some(8), "an empty cell too");
    open.asked_to_show();
    open.click("code", cx);
    assert_eq!((open.canvas(cx), open.asked_to_show()), ((named(&[(3, "Build, Key")]), Some(3)), vec![("code".to_owned(), None)]));
}

#[gpui_kit::test]
fn every_layout_is_drawn_in_the_room_there_is(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    for (id, controls) in [("day", 64), ("ring", 8), ("plus", 12), ("gone", 64)] {
        open.click(id, cx);
        open.doing(cx, |window, _| {
            let room = window.find("canvas").bounds();
            let all: Vec<_> = (0..64usize).filter_map(|cell| window.try_find(("cell", cell))).map(|control| control.bounds()).collect();
            assert_eq!(all.len(), controls, "{id}");
            for (n, control) in all.iter().enumerate() {
                assert!(room.contains(&control.origin) && room.contains(&control.bottom_right()), "{id}: {control:?} of {room:?}");
                assert!(all[n + 1..].iter().all(|other| !control.intersects(other)), "{id}: {control:?} is on another");
            }
        });
    }
}

#[gpui_kit::test]
fn a_dial_with_several_actions_is_opened(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("plus", cx);
    let (all, _) = open.canvas(cx);
    assert_eq!(all, named(&[(1, "Lock, Key"), (2, "Lights, Folder"), (8, "Volume, Dial"), (10, "Hall, Dial")]));
    open.click(("cell", 8usize), cx);
    open.asked_to_show();
    open.press("enter", cx);
    assert_eq!(open.asked_to_show(), [], "a dial with one action has nothing inside");
    // By the display above it.
    open.double_click(("display", 10), cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Hall, Dial"), (1, "Attic, Dial")]), Some(0)));
    open.press("escape", cx);
    assert_eq!(open.canvas(cx), (all, Some(10)));
    // One in a folder.
    open.click(("cell", 2usize), cx);
    open.press("enter enter", cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Desk, Dial"), (1, "Wall, Dial")]), Some(0)));
    open.press("escape escape", cx);
    assert_eq!(open.canvas(cx).1, Some(2));
}

#[gpui_kit::test]
fn what_is_late_or_of_another_place_is_not_shown(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let code = named(&[(3, "Build, Key")]);
    // The answers come in the wrong order.
    open.fake.borrow_mut().hold = true;
    open.click("plus", cx);
    open.click("code", cx);
    let held = std::mem::take(&mut open.fake.borrow_mut().held);
    held.into_iter().rev().for_each(|(then, outcome)| then(outcome));
    cx.run_until_parked();
    open.fake.borrow_mut().hold = false;
    assert_eq!(open.canvas(cx).0, code);

    // A change is heard of before the answer that says how it was.
    open.click("day", cx);
    open.fake.borrow_mut().hold = true;
    open.click("code", cx);
    let client = open.fake.borrow().views.keys().next().unwrap().clone();
    open.fake.borrow_mut().doc["deck_profiles"][3]["slices"][3]["label"] = json!("Test");
    let view = open.fake.borrow_mut().view(&client);
    open.hear(Event::DeckPreview { client: client.clone(), view }, cx);
    let held = std::mem::take(&mut open.fake.borrow_mut().held);
    held.into_iter().for_each(|(then, outcome)| then(outcome));
    cx.run_until_parked();
    open.fake.borrow_mut().hold = false;
    let test = named(&[(3, "Test, Key")]);
    assert_eq!(open.canvas(cx).0, test);

    // On another page there is no canvas, and what was said to it before counts for nothing.
    let old = open.fake.borrow_mut().view(&client);
    let key = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    open.press(&format!("{key}-2"), cx);
    assert!(open.fake.borrow().views.is_empty());
    open.press(&format!("{key}-1"), cx);
    open.fake.borrow_mut().doc["deck_profiles"][3]["slices"][3]["label"] = json!("Ship");
    open.hear(Event::DeckPreview { client: client.clone(), view: old }, cx);
    let client = open.fake.borrow().views.keys().next().unwrap().clone();
    let view = open.fake.borrow_mut().view(&client);
    open.hear(Event::DeckPreview { client, view }, cx);
    assert_eq!(open.canvas(cx).0, named(&[(3, "Ship, Key")]));
}

/// Cmd on a Mac.
fn ctrl(keys: &str) -> String {
    keys.split(' ').map(|key| format!("{}-{key}", if cfg!(target_os = "macos") { "cmd" } else { "ctrl" })).collect::<Vec<_>>().join(" ")
}

#[gpui_kit::test]
fn a_tile_is_dragged_to_another_cell(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let ids = |open: &Opened| [0, 9, 10].map(|cell| open.fake.borrow().profile("day")["slices"][cell]["id"].clone());
    open.drag(("cell", 0usize), ("cell", 10usize), cx);
    assert_eq!(open.saved("day", None), named(&[(1, "More"), (9, "Clip"), (10, "Mute")]));
    assert_eq!(open.canvas(cx), (named(&[(1, "More, Folder"), (9, "Clip, Key"), (10, "Mute, Key")]), Some(10)));
    open.drag(("cell", 10usize), ("cell", 9usize), cx);
    assert_eq!(open.saved("day", None), named(&[(1, "More"), (9, "Mute"), (10, "Clip")]), "onto another one: they change places");
    assert_eq!(ids(&open)[1..], [json!("Mute"), json!("Clip")], "a plugin knows them by their ids");
    // An empty cell isn't dragged, and a drag that ends where it began is none.
    open.fake.borrow_mut().asked.clear();
    open.drag(("cell", 20usize), ("cell", 9usize), cx);
    open.drag(("cell", 9usize), ("cell", 9usize), cx);
    assert_eq!(open.fake.borrow().asked, []);

    // In a folder of a grid Back is moved like the others.
    open.double_click(("cell", 1), cx);
    open.drag(("cell", 0usize), ("cell", 1usize), cx);
    assert_eq!(open.canvas(cx).0, named(&[(0, "Mail, Key"), (1, "Back"), (9, "Chat, Key")]));
    open.click(("cell", 1usize), cx);
    assert_eq!(open.canvas(cx).1, Some(1), "and leads out");
    assert_eq!(open.canvas(cx).0.len(), 3);
    assert_eq!(open.saved("day", Some(1)), named(&[(0, "Mail"), (9, "Chat")]));
}

#[gpui_kit::test]
fn a_tile_goes_only_where_it_fits(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("plus", cx);
    let all = open.saved("plus", None);
    open.fake.borrow_mut().asked.clear();
    open.drag(("cell", 1usize), ("cell", 9usize), cx);
    open.drag(("display", 8usize), ("cell", 0usize), cx);
    assert_eq!((open.saved("plus", None), open.fake.borrow().asked.len()), (all, 0), "a key on a dial, a dial on a key");
    // By the displays above the dials.
    open.drag(("display", 8usize), ("display", 9usize), cx);
    assert_eq!(open.canvas(cx).0, named(&[(1, "Lock, Key"), (2, "Lights, Folder"), (9, "Volume, Dial"), (10, "Hall, Dial")]));
    // On a device Back is always the first key.
    open.double_click(("cell", 2), cx);
    open.drag(("cell", 0usize), ("cell", 1usize), cx);
    assert_eq!(open.canvas(cx).0, named(&[(0, "Back"), (9, "Desk, Dial")]));
}

#[gpui_kit::test]
fn escape_ends_a_drag_and_nothing_else(cx: &mut TestAppContext) {
    use gpui_kit::{point, px, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let open = window(cx, json!({}), profiles());
    open.double_click(("cell", 1), cx);
    let at = |cell: usize, cx: &mut TestAppContext| open.doing(cx, |window, _| window.find(("cell", cell)).bounds().center());
    let (from, to) = (at(1, cx), at(5, cx));
    open.doing(cx, |window, cx| window.dispatch_event(MouseDownEvent { button: MouseButton::Left, position: from, modifiers: Modifiers::default(), click_count: 1, first_mouse: false }.to_platform_input(), cx));
    for position in [point(from.x + px(20.), from.y), to] {
        open.doing(cx, |window, cx| window.dispatch_event(MouseMoveEvent { position, pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default() }.to_platform_input(), cx));
    }
    assert!(cx.update(|cx| cx.has_active_drag()));
    open.press("escape", cx);
    assert!(!cx.update(|cx| cx.has_active_drag()));
    open.doing(cx, |window, cx| window.dispatch_event(MouseUpEvent { button: MouseButton::Left, position: to, modifiers: Modifiers::default(), click_count: 1 }.to_platform_input(), cx));
    assert_eq!(open.canvas(cx).0, named(&[(0, "Back"), (1, "Mail, Key"), (9, "Chat, Key")]), "still in the folder, and nothing moved");
}

#[gpui_kit::test]
fn tiles_are_copied_moved_and_removed_with_the_keyboard(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click(("cell", 0usize), cx);
    open.press(&ctrl("c v"), cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Mute, Key"), (1, "More, Folder"), (2, "Mute, Key"), (9, "Clip, Key")]), Some(2)), "in the first free cell");
    open.press("right", cx);
    open.press(&ctrl("v"), cx);
    assert_eq!(open.canvas(cx).1, Some(3), "in the free cell that is selected");
    open.press("delete", cx);
    assert_eq!((open.saved("day", None).len(), open.canvas(cx).1), (4, Some(3)));
    open.press("delete backspace", cx);
    assert_eq!(open.saved("day", None).len(), 4, "there is nothing more in it");
    open.press("left", cx);
    open.press(&ctrl("right down"), cx);
    assert_eq!((open.saved("day", None), open.canvas(cx).1), (named(&[(0, "Mute"), (1, "More"), (9, "Clip"), (11, "Mute")]), Some(11)));
    open.press(&ctrl("d"), cx);
    assert_eq!(open.canvas(cx).1, Some(2));
    let ids: std::collections::HashSet<_> = [0, 2, 11].map(|cell| open.fake.borrow().profile("day")["slices"][cell]["id"].to_string()).into();
    assert_eq!(ids.len(), 3, "each its own");

    // Into another profile and into a folder there; what the place doesn't take is refused.
    open.click(("cell", 1usize), cx);
    open.press(&ctrl("x"), cx);
    assert_eq!(open.saved("day", None), named(&[(0, "Mute"), (2, "Mute"), (9, "Clip"), (11, "Mute")]));
    open.click("plus", cx);
    open.click(("cell", 5usize), cx);
    open.press(&ctrl("v"), cx);
    assert_eq!(open.canvas(cx).0[2], (5, "More, Folder".into()));
    open.press("enter", cx);
    let inside = open.canvas(cx);
    open.press(&ctrl("v"), cx);
    assert_eq!(open.canvas(cx), inside, "no folder in a folder");
    open.press("escape", cx);
    open.click(("cell", 8usize), cx);
    open.press(&ctrl("c"), cx);
    open.double_click(("cell", 10), cx);
    open.press(&ctrl("v"), cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Hall, Dial"), (1, "Attic, Dial"), (2, "Volume, Dial")]), Some(2)), "a dial's action, on a dial with several");
    assert_eq!(open.saved("plus", Some(10)), named(&[(0, "Hall"), (1, "Attic"), (2, "Volume")]));
}

#[gpui_kit::test]
fn a_copy_gets_what_a_plugin_keeps_for_the_tile(cx: &mut TestAppContext) {
    let mut lamp = key("lamp", "sun");
    lamp["kind"]["action_type"] = json!("light");
    let open = window(cx, json!({}), vec![profile("day", "Day", "grid", &[], vec![(0, lamp)])]);
    open.click(("cell", 0usize), cx);
    open.press(&ctrl("x"), cx);
    open.fake.borrow_mut().asked.clear();
    open.press(&ctrl("v"), cx);
    let fake = open.fake.borrow();
    let to = fake.profile("day")["slices"][0]["id"].as_str().unwrap().to_owned();
    let copy = nervedeck_api::TileCopy { action: "light".into(), from: "lamp".into(), to };
    let [Request::CopyTileSettings { copies }, Request::SaveDeckProfile { .. }, ..] = &fake.asked[..] else { panic!("{:?}", fake.asked) };
    assert_eq!(copies, &[copy], "the plugin has them before the tile is there");
}

#[gpui_kit::test]
fn the_menu_is_about_the_tile_under_the_mouse(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    assert_eq!(open.canvas(cx).1, Some(0));
    open.doing(cx, |window, cx| window.right_click(("cell", 9usize), cx));
    assert_eq!(open.canvas(cx).1, Some(9));
    open.press("up enter", cx);
    assert_eq!(open.saved("day", None), named(&[(0, "Mute"), (1, "More")]), "the last entry is Delete");
    open.press(&ctrl("z"), cx);
    assert_eq!(open.saved("day", None).len(), 3, "the canvas has the keyboard again");
}

#[gpui_kit::test]
fn edits_are_undone_where_they_were_done(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let before = open.saved("day", None);
    // A folder is copied and something in the copy removed.
    open.click(("cell", 1usize), cx);
    open.press(&format!("{} enter delete", ctrl("d")), cx);
    assert_eq!((open.saved("day", None).len(), open.saved("day", Some(2))), (4, named(&[(9, "Chat")])));
    open.press("escape", cx);
    open.click("undo", cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Back"), (1, "Mail, Key"), (9, "Chat, Key")]), Some(1)), "in the folder");
    open.press(&ctrl("z"), cx);
    assert_eq!((open.saved("day", None), open.canvas(cx).1), (before.clone(), Some(1)), "and out of it with the folder itself");
    open.press(&ctrl("z"), cx);
    assert_eq!(open.saved("day", None), before);
    open.press(&ctrl("shift-z"), cx);
    open.click("redo", cx);
    assert_eq!((open.saved("day", Some(2)), open.canvas(cx).0), (named(&[(9, "Chat")]), named(&[(0, "Back"), (9, "Chat, Key")])));

    // Each profile has its own way back, and so has a text field.
    open.click("code", cx);
    open.press(&ctrl("z"), cx);
    assert_eq!(open.saved("day", None).len(), 4);
    open.click("day", cx);
    open.click("search", cx);
    open.doing(cx, |window, cx| window.input("mo", cx));
    open.press(&ctrl("z"), cx);
    open.press(&ctrl("z"), cx);
    assert_eq!((open.saved("day", Some(2)), open.canvas(cx).0.len()), (named(&[(9, "Chat")]), 4), "that was the text, and then nothing");
    // Also when nothing in particular has the keyboard.
    open.press(&ctrl("2 1 z"), cx);
    assert_eq!(open.saved("day", Some(2)), named(&[(1, "Mail"), (9, "Chat")]));
}

#[gpui_kit::test]
fn what_can_not_be_saved_is_not_lost(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let shown = |cx: &mut TestAppContext| open.doing(cx, |window, _| window.try_find("save").is_some());
    let mute = |cells: &[(usize, String)]| cells.iter().filter(|(_, name)| name.starts_with("Mute")).count();
    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.click(("cell", 0usize), cx);
    open.press(&ctrl("d"), cx);
    assert!(shown(cx) && mute(&open.saved("day", None)) == 1);
    open.click("code", cx);
    assert!(!shown(cx), "it is about the other one");
    open.click("day", cx);
    open.click("save", cx);
    assert!(shown(cx) && mute(&open.saved("day", None)) == 1);
    open.fake.borrow_mut().refuses = None;
    open.click("save", cx);
    assert!(!shown(cx) && mute(&open.saved("day", None)) == 2);

    // A folder the engine hasn't got can't be shown before it has.
    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.click(("cell", 1usize), cx);
    open.press(&format!("{} enter", ctrl("d")), cx);
    open.fake.borrow_mut().refuses = None;
    open.click("save", cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Back"), (1, "Mail, Key"), (9, "Chat, Key")]), Some(1)));
    open.press("escape", cx);
    open.click(("cell", 2usize), cx);

    // By itself, once something else could be saved.
    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.press("delete", cx);
    open.click("code", cx);
    open.fake.borrow_mut().refuses = None;
    open.click(("cell", 3usize), cx);
    open.press(&ctrl("d"), cx);
    assert_eq!((open.saved("code", None).len(), mute(&open.saved("day", None))), (2, 1));
}

#[gpui_kit::test]
fn it_says_while_it_saves_and_once_it_has(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    assert_eq!(open.label_of("save-state", cx), None, "nothing was changed");
    open.click(("cell", 0usize), cx);
    open.fake.borrow_mut().hold = true;
    open.press(&ctrl("d"), cx);
    assert_eq!(open.label_of("save-state", cx).as_deref(), Some("Saving…"));
    let held = std::mem::take(&mut open.fake.borrow_mut().held);
    open.fake.borrow_mut().hold = false;
    held.into_iter().for_each(|(then, outcome)| then(outcome));
    cx.run_until_parked();
    assert_eq!(open.label_of("save-state", cx).as_deref(), Some("Saved"));
    open.later(2, cx);
    assert_eq!(open.label_of("save-state", cx), None, "it goes away");

    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.press(&ctrl("d"), cx);
    assert_eq!(open.label_of("save-state", cx), None, "what is wrong says so instead");
    assert!(open.shows("save", cx));
}

#[gpui_kit::test]
fn a_quick_hand_is_ahead_of_the_picture(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click(("cell", 1usize), cx);
    open.fake.borrow_mut().quiet = true;
    // The folder is moved and opened before the engine has said that it moved.
    open.press(&ctrl("right"), cx);
    open.press("enter", cx);
    open.fake.borrow_mut().quiet = false;
    assert_eq!(open.canvas(cx), (named(&[(0, "Back"), (1, "Mail, Key"), (9, "Chat, Key")]), Some(1)));
    open.press("escape", cx);
    assert_eq!(open.canvas(cx), (named(&[(0, "Mute, Key"), (2, "More, Folder"), (9, "Clip, Key")]), Some(2)));
}

#[gpui_kit::test]
fn a_new_profile_is_named_right_away(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("search", cx);
    open.type_in("cod", cx);
    open.click("code", cx);
    assert_eq!(open.list(cx), ["> Coding"]);
    open.press(&ctrl("n"), cx);
    assert!(open.is_naming(cx));
    open.type_in("  Second  ", cx);
    open.press("enter", cx);
    assert_eq!(open.list(cx), ["Everyday", "Coding", "> Second", "Quick actions", "Studio", "Hardware"], "the search would hide it");
    assert_eq!(open.names()[5], "Second");
    assert_eq!(open.fake.borrow().doc["deck_profiles"][5]["type"], "grid", "the layout of the one that was open");
    open.press("up", cx);
    assert_eq!(open.list(cx)[1], "> Coding", "the list has the keyboard again");

    // Of any layout, by the button. The first entry is the heading's first layout: Grid, Radial, Plus.
    open.click("add", cx);
    open.press("down down enter", cx);
    assert!(open.is_naming(cx));
    open.press("escape", cx);
    assert_eq!(open.list(cx), ["Everyday", "Coding", "Second", "Quick actions", "> New profile", "Studio", "Hardware"]);
    let fake = open.fake.borrow();
    let ring = fake.doc["deck_profiles"].as_array().unwrap().last().unwrap();
    assert_eq!((&ring["type"], &ring["show_labels"]), (&json!("radial"), &json!(true)));
    drop(fake);
    // From any page, and with no layout to go by: that of the open one is gone.
    open.click("gone", cx);
    open.press(&ctrl("2 n"), cx);
    open.press("enter", cx);
    assert_eq!(open.fake.borrow().doc["deck_profiles"].as_array().unwrap().last().unwrap()["type"], "grid");
    assert_eq!(open.list(cx)[3], "> New profile 2");
}

#[gpui_kit::test]
fn a_new_name_is_an_edit_like_the_others(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let crumb = |cx: &mut TestAppContext| open.doing(cx, |window, _| window.find(("crumb", 0usize)).label().map(|name| name.to_string()));
    open.click(("cell", 0usize), cx);
    open.press("delete", cx);
    open.click("day", cx);
    open.press("f2", cx);
    open.type_in("Daily", cx);
    open.press("enter", cx);
    assert_eq!((open.names()[1].as_str(), open.list(cx)[0].as_str()), ("Daily", "> Daily"));
    assert_eq!(crumb(cx).as_deref(), Some("Daily"));
    // The canvas saves the whole profile.
    open.click(("cell", 1usize), cx);
    open.press("delete", cx);
    assert_eq!((open.names()[1].as_str(), open.saved("day", None)), ("Daily", named(&[(9, "Clip")])));
    open.press(&ctrl("z z"), cx);
    assert_eq!((open.names()[1].as_str(), open.saved("day", None), open.list(cx)[0].as_str()), ("Everyday", named(&[(1, "More"), (9, "Clip")]), "> Everyday"));
    open.press(&ctrl("z"), cx);
    assert_eq!(open.saved("day", None).len(), 3, "and what was before it");

    // Escape leaves it, and so does nothing typed. A click elsewhere keeps what is typed.
    open.click("day", cx);
    for (typed, keys) in [("Other", "escape"), (" ", "enter")] {
        open.press("f2", cx);
        open.type_in(typed, cx);
        open.press(keys, cx);
        assert!(!open.is_naming(cx) && open.names()[1] == "Everyday");
    }
    open.doing(cx, |window, cx| window.double_click("day", cx));
    assert!(open.is_naming(cx));
    open.type_in("Mine", cx);
    open.click("code", cx);
    // The field hears that it lost the keyboard with the next picture.
    open.doing(cx, |_, _| ());
    assert_eq!((open.names()[1].as_str(), open.is_naming(cx)), ("Mine", false));
    assert_eq!(open.list(cx)[..2], ["Mine", "> Coding"]);

    // The keys are the text's while a name is typed, and another window in front doesn't end it.
    open.press("f2", cx);
    gpui_kit::VisualTestContext::from_window(open.window, cx).deactivate_window();
    open.doing(cx, |_, _| ());
    assert!(open.is_naming(cx));
    open.doing(cx, |window, _| window.activate_window());
    open.press(&ctrl("d"), cx);
    open.press("end delete backspace up down", cx);
    assert!(open.is_naming(cx));
    open.press("enter", cx);
    assert_eq!((open.names().len(), open.names()[3].as_str()), (5, "Codin"));
}

#[gpui_kit::test]
fn a_copy_is_next_to_its_original(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.press(&ctrl("d"), cx);
    assert_eq!(open.names().len(), 5, "that is about a tile, and none has the keyboard");
    open.click("day", cx);
    open.press(&ctrl("d"), cx);
    assert!(open.is_naming(cx));
    open.press("enter", cx);
    assert_eq!(open.list(cx)[..3], ["Everyday", "> Everyday copy", "Coding"]);
    assert_eq!(open.canvas(cx).0, named(&[(0, "Mute, Key"), (1, "More, Folder"), (9, "Clip, Key")]));
    // Of the one under the mouse.
    open.doing(cx, |window, cx| window.right_click("code", cx));
    open.press("down down down enter enter", cx);
    assert_eq!(open.list(cx)[..4], ["Everyday", "Everyday copy", "Coding", "> Coding copy"]);
}

#[gpui_kit::test]
fn profiles_are_put_in_order_within_their_layout(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("day", cx);
    open.press(&ctrl("up"), cx);
    assert_eq!(open.names(), ["Quick actions", "Everyday", "Hardware", "Coding", "Studio"], "it is the first one");
    open.press(&ctrl("down"), cx);
    assert_eq!(open.names(), ["Quick actions", "Hardware", "Coding", "Everyday", "Studio"], "past the one below, whatever is between them");
    assert_eq!(open.list(cx)[..3], ["Coding", "> Everyday", "Quick actions"]);
    open.press(&ctrl("down"), cx);
    assert_eq!(open.list(cx)[..3], ["Coding", "> Everyday", "Quick actions"]);
    open.press(&ctrl("up"), cx);
    assert_eq!(open.names(), ["Quick actions", "Hardware", "Everyday", "Coding", "Studio"]);

    // Two at once, before the engine has answered the first.
    open.press(&ctrl("d"), cx);
    open.press("enter up", cx);
    open.fake.borrow_mut().hold = true;
    open.press(&ctrl("down down"), cx);
    assert_eq!(open.list(cx)[..3], ["Everyday copy", "Coding", "> Everyday"]);
    let held = std::mem::take(&mut open.fake.borrow_mut().held);
    open.fake.borrow_mut().hold = false;
    held.into_iter().for_each(|(then, outcome)| then(outcome));
    open.press("tab", cx);
    assert_eq!(open.names(), ["Quick actions", "Hardware", "Everyday copy", "Coding", "Everyday", "Studio"]);
    assert_eq!(open.list(cx)[..3], ["Everyday copy", "Coding", "> Everyday"]);

    open.click("day", cx);
    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.press(&ctrl("up"), cx);
    assert_eq!(open.list(cx)[..3], ["Everyday copy", "Coding", "> Everyday"], "as the engine has it");
}

#[gpui_kit::test]
fn a_profile_is_deleted_after_a_question(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.click("day", cx);
    open.press("delete", cx);
    open.press("escape", cx);
    assert_eq!(open.names().len(), 5);
    open.press("delete", cx);
    open.click("ok", cx);
    assert_eq!(open.names(), ["Quick actions", "Hardware", "Coding", "Studio"]);
    assert_eq!(open.list(cx), ["> Coding", "Quick actions", "Studio", "Hardware"], "the next one of the layout is open");
    open.press("down", cx);
    assert_eq!(open.list(cx)[1], "> Quick actions", "the list has the keyboard again");

    // One with an edit that couldn't be saved doesn't come back with the next thing that is.
    open.click(("cell", 0usize), cx);
    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.press("delete", cx);
    open.click("ring", cx);
    open.press("delete", cx);
    open.click("ok", cx);
    assert_eq!(open.names().len(), 4, "it is still there");
    open.click("ring", cx);
    assert!(open.doing(cx, |window, _| window.try_find("save").is_some()), "with its edit");
    open.fake.borrow_mut().refuses = None;
    open.press("delete", cx);
    open.click("ok", cx);
    open.click(("cell", 3usize), cx);
    open.press("delete", cx);
    assert_eq!(open.names(), ["Hardware", "Coding", "Studio"]);

    // The last one stays.
    for left in [2, 1, 1] {
        let id = open.fake.borrow().doc["deck_profiles"][0]["id"].as_str().unwrap().to_owned();
        open.click(gpui_kit::SharedString::from(id), cx);
        open.press("delete", cx);
        if open.doing(cx, |window, _| window.try_find("ok").is_some()) {
            open.click("ok", cx);
        }
        assert_eq!(open.names().len(), left);
    }
}

#[gpui_kit::test]
fn profiles_are_shared_and_imported(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    let saved = |open: &Opened| open.fake.borrow().asked.iter().filter_map(|r| if let Request::ExportProfiles { profile_id, path } = r { Some((profile_id.clone(), path.clone())) } else { None }).collect::<Vec<_>>();
    let messages = |open: &Opened, cx: &mut TestAppContext| open.doing(cx, |window, cx| gpui_kit::component::WindowExt::notifications(window, cx).len());
    let share = |open: &Opened, cx: &mut TestAppContext| {
        open.doing(cx, |window, cx| window.right_click("code", cx));
        open.press("up up enter", cx);
        assert!(cx.did_prompt_for_new_path());
    };
    share(&open, cx);
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    assert_eq!((saved(&open), messages(&open, cx)), (vec![], 0), "thought better of it");
    share(&open, cx);
    cx.simulate_new_path_selection(|_| Some("/tmp/shared.json".into()));
    cx.run_until_parked();
    assert_eq!((saved(&open), messages(&open, cx)), (vec![(Some("code".into()), "/tmp/shared.json".into())], 1));
    open.click("add", cx);
    open.press("up enter", cx);
    cx.simulate_new_path_selection(|_| Some("/tmp/all.json".into()));
    cx.run_until_parked();
    assert_eq!(saved(&open)[1], (None, "/tmp/all.json".into()));

    open.click("add", cx);
    open.press("up up enter", cx);
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.multiple);
        Some(vec!["/tmp/theirs.json".into()])
    });
    cx.run_until_parked();
    assert_eq!(open.list(cx), ["Everyday", "Coding", "Quick actions", "> Theirs", "Studio", "Hardware"]);
    assert!(!open.is_naming(cx));
}

#[gpui_kit::test]
fn what_was_saved_at_last_is_saved_once(cx: &mut TestAppContext) {
    let open = window(cx, json!({}), profiles());
    open.fake.borrow_mut().refuses = Some("The disk is full.".into());
    open.click(("cell", 0usize), cx);
    open.press("delete", cx);
    // Something else changes: no reason to try again by itself.
    open.fake.borrow_mut().asked.clear();
    open.hear(Event::ProfilesChanged, cx);
    let saves = |open: &Opened| open.fake.borrow().asked.iter().filter(|r| matches!(r, Request::SaveDeckProfile { .. })).count();
    assert_eq!((saves(&open), open.canvas(cx).0.len()), (0, 3), "and what is on the canvas is the engine's");
    open.fake.borrow_mut().refuses = None;
    open.click("save", cx);
    assert_eq!((saves(&open), open.saved("day", None).len()), (1, 2));
    assert!(open.doing(cx, |window, _| window.try_find("save").is_none()));
    open.press(&ctrl("z"), cx);
    assert_eq!(open.saved("day", None).len(), 3, "the way back is still there");
}
