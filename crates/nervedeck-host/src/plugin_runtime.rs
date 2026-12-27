//! Stream Deck plugins: the native plugin runtime.
//!
//! The host starts a plugin's program and speaks the Stream Deck plugin contract to it over a
//! WebSocket (registration, `willAppear`, `keyDown`, `dialRotate`, `setTitle`, `setSettings` and
//! the rest; Stream Deck speaks the same one). The contract **is** the host's model: this module's
//! [`Session`] (one per connected plugin) keeps the plugin's contexts, settings and Property
//! Inspector sessions, turns the host's [`Cmd`]s into events for the plugin, and applies what the
//! plugin sends (`setTitle`, `setImage`, `setState`, `setFeedback`, `showAlert`) straight to the
//! state the screens draw, as an [`Effect`]. There are no intermediate frames, acks or timeouts.
//!
//! One loopback listener serves every plugin. A plugin proves which one it is with a random token
//! it receives as `-pluginUUID`.

use std::collections::{HashMap, HashSet};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use nervedeck_core::sd_manifest::{action_map, feedback_percent, feedback_text, feedback_title, ActionInfo};
use nervedeck_core::plugin::Manifest;
use log::{info, warn};
use nervedeck_api::pipe::ToWindow;
use serde_json::{json, Value};
use crate::host::Host;

use crate::plugin_host::{Cmd, Effect, Flash};
use tungstenite::{Message, WebSocket};

pub mod forms;

const DEVICE: &str = "nervedeck-device";
const COLUMNS: usize = 5;
const ROWS: usize = 3;

/// Where a plugin's effects land: the app's state cache, or (in tests) a channel.
#[derive(Clone)]
enum Sink {
    App(Host),
    #[cfg(test)]
    Chan(Sender<(String, Effect)>),
}

impl Sink {
    fn app(&self) -> Option<&Host> {
        match self {
            Sink::App(app) => Some(app),
            #[cfg(test)]
            Sink::Chan(_) => None,
        }
    }

    fn apply(&self, context: &str, e: Effect) {
        match self {
            Sink::App(app) => crate::plugin_host::apply(app, context, e),
            #[cfg(test)]
            Sink::Chan(tx) => {
                let _ = tx.send((context.to_string(), e));
            }
        }
    }
}

/// What a spawned plugin's connection needs, held until the plugin registers.
struct Bridge {
    plugin: String,
    /// Which process of the plugin this is (a restart gets a new one).
    gen: u64,
    host_rx: Receiver<Cmd>,
    /// The host's way in, registered with the plugin host once the plugin has registered.
    host_tx: Sender<Cmd>,
    data_dir: PathBuf,
    /// The plugin's package folder: what a picture path is relative to.
    dir: PathBuf,
    actions: HashMap<String, ActionInfo>,
    /// `ApplicationsToMonitor` for this OS.
    monitor: Vec<String>,
    sink: Sink,
}

static PENDING: OnceLock<Mutex<HashMap<String, Bridge>>> = OnceLock::new();
static PORT: OnceLock<u16> = OnceLock::new();

fn pending() -> &'static Mutex<HashMap<String, Bridge>> {
    PENDING.get_or_init(Default::default)
}

fn token() -> String {
    let mut b = [0u8; 12];
    getrandom::getrandom(&mut b).expect("os randomness");
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// The listener's port, starting it on first use.
fn port() -> Result<u16, String> {
    if let Some(p) = PORT.get() {
        return Ok(*p);
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| format!("plugin server: {e}"))?;
    let p = listener.local_addr().map_err(|e| e.to_string())?.port();
    if PORT.set(p).is_err() {
        return Ok(*PORT.get().unwrap());
    }
    std::thread::Builder::new()
        .name("plugin-accept".into())
        .spawn(move || {
            for s in listener.incoming().flatten() {
                let _ = std::thread::Builder::new().name("plugin-conn".into()).spawn(move || dispatch(s));
            }
        })
        .map_err(|e| e.to_string())?;
    info!("plugin server on 127.0.0.1:{p}");
    Ok(p)
}

fn info_param(manifest: &Manifest, wine: bool) -> Value {
    let platform = if wine || cfg!(windows) { "windows" } else if cfg!(target_os = "macos") { "mac" } else { "linux" };
    nervedeck_core::sd_manifest::registration_info(&manifest.id, &manifest.version.clone().unwrap_or_default(), platform, DEVICE, COLUMNS as u32, ROWS as u32)
}

/// Start an plugin: the program, its socket and the frames between it and the host.
pub fn spawn(app: &Host, id: &str, manifest: &Manifest, dir: &str, data_dir: &Path, gen: u64) -> Result<Child, String> {
    let code = manifest.runtime.executable.clone().ok_or_else(|| format!("plugin '{id}' has no program"))?;
    let lower = code.to_lowercase();
    let is_js = lower.ends_with(".js") || lower.ends_with(".mjs") || lower.ends_with(".cjs");
    let port = port()?;
    let (actions, monitor) = {
        let text = std::fs::read_to_string(Path::new(dir).join("manifest.json")).map_err(|e| e.to_string())?;
        let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let (_, a) = nervedeck_core::sd_manifest::load(Path::new(dir), &v).map_err(|e| e.to_string())?;
        (action_map(&a), nervedeck_core::sd_manifest::monitored_apps(&v))
    };

    let tok = token();
    let args = [
        "-port".to_string(), port.to_string(), "-pluginUUID".into(), tok.clone(), "-registerEvent".into(), "registerPlugin".into(),
        "-info".into(), info_param(manifest, manifest.runtime.wine).to_string(),
    ];
    let program = Path::new(dir).join(&code);
    let mut cmd = if is_js {
        let mut c = Command::new("node");
        c.arg(&program);
        c
    } else if manifest.runtime.wine {
        let mut c = Command::new("wine");
        c.arg(&program);
        c
    } else {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Ok(md) = std::fs::metadata(&program) {
                let mut perm = md.permissions();
                perm.set_mode(perm.mode() | 0o755);
                let _ = std::fs::set_permissions(&program, perm);
            }
        }
        Command::new(&program)
    };
    cmd.current_dir(dir)
        .args(args)
        .env("NERVEDECK_PLUGIN_DATA", data_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }

    let (host_tx, host_rx) = channel::<Cmd>();
    pending().lock().unwrap().insert(
        tok.clone(),
        Bridge { plugin: id.to_string(), gen, host_rx, host_tx, data_dir: data_dir.to_path_buf(), dir: PathBuf::from(dir), actions, monitor, sink: Sink::App(app.clone()) },
    );
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            pending().lock().unwrap().remove(&tok);
            let hint = if manifest.runtime.wine { " (this is a Windows plugin: Wine has to be installed)" } else if is_js { " (Node.js has to be installed)" } else { "" };
            return Err(format!("spawn '{id}': {e}{hint}"));
        }
    };
    crate::plugin_host::attach(app, id, gen, &mut child, data_dir);
    // A plugin that never registers must not leave its bridge behind, and is a plugin that exited.
    let (t, app, id) = (tok, app.clone(), id.to_string());
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(60));
        if pending().lock().unwrap().remove(&t).is_some() {
            warn!("Plugin '{id}' never registered");
            crate::plugin_host::connection_ended(&app, &id, gen);
        }
    });
    Ok(child)
}

/// A settings page's session: what its window shows and who it talks to.
struct PiSession {
    plugin: String,
    dir: PathBuf,
    data_dir: PathBuf,
    action_uuid: String,
    controller: String,
    context: String,
    file: String,
    manifest: Manifest,
    /// The pages that are connected now, and since when none is. A session without a page works for [`LINGER`]
    /// more, then its address leads nowhere.
    pages: usize,
    idle_since: std::time::Instant,
}

/// How long a settings page's address works with no page of it open: long enough to load it, and to load it again.
const LINGER: Duration = Duration::from_secs(180);

impl PiSession {
    fn is_live(&self) -> bool {
        self.pages > 0 || self.idle_since.elapsed() < LINGER
    }
}

static PI_SESSIONS: OnceLock<Mutex<HashMap<String, PiSession>>> = OnceLock::new();
static CTRL: OnceLock<Mutex<HashMap<String, (u64, Sender<Ctrl>)>>> = OnceLock::new();
static PI_IDS: AtomicU64 = AtomicU64::new(1);

fn pi_sessions() -> &'static Mutex<HashMap<String, PiSession>> {
    PI_SESSIONS.get_or_init(Default::default)
}

/// The running plugins' sessions, each with the process (`gen`) it belongs to.
fn ctrl() -> &'static Mutex<HashMap<String, (u64, Sender<Ctrl>)>> {
    CTRL.get_or_init(Default::default)
}

/// Process `gen` of `plugin` went away. A newer one that has taken its place stays.
fn forget_session(plugin: &str, gen: u64) {
    let mut sessions = ctrl().lock().unwrap();
    if sessions.get(plugin).is_some_and(|(g, _)| *g == gen) {
        sessions.remove(plugin);
    }
}

/// Settings-page traffic handed to a plugin's session.
enum Ctrl {
    /// The programs running now (from the watcher thread).
    Apps(HashSet<String>),
    /// Settings set from outside (a profile import): store them and tell the plugin.
    Settings { context: String, value: Value },
    Open { pi: u64, context: String, action_uuid: String, tx: Sender<String> },
    Msg { pi: u64, text: String },
    Close { pi: u64 },
    /// A headless plugin's device call finished (`deviceResult`).
    DeviceResult { id: String, result: Result<Value, String> },
}

/// Open a plugin's settings page in its own window. `action_id` / `instance_id` name the tile it is
/// for; without them the page opens for the plugin as a whole (a stand-in action, no tile).
pub fn open_settings(app: &Host, plugin: &str, action_id: Option<&str>, instance_id: Option<&str>) -> Result<(), String> {
    let page = settings_page(app, plugin, action_id, instance_id)?;
    let page = ToWindow::OpenPage { id: format!("oa-pi-{}", &page.token[..8]), title: format!("{} — settings", page.name), url: page.url };
    app.window.send(page).then_some(()).ok_or_else(|| "no window is open".into())
}

pub struct SettingsPage {
    pub url: String,
    token: String,
    name: String,
}

/// An action's settings page (Property Inspector), ready to load: the plugin is running and the
/// page's session is open. The same page of the same context keeps its session, so an editor that
/// frames it on every selection doesn't pile them up.
pub fn settings_page(app: &Host, plugin: &str, action_id: Option<&str>, instance_id: Option<&str>) -> Result<SettingsPage, String> {
    let (manifest, dir) = app
        .plugins
        .lookup(plugin)
        .ok_or_else(|| format!("plugin '{plugin}' not found"))?;
    if !manifest.runtime.is_sd_plugin() {
        return Err("this plugin has no settings page of this kind".into());
    }
    let text = std::fs::read_to_string(Path::new(&dir).join("manifest.json")).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let (_, a) = nervedeck_core::sd_manifest::load(Path::new(&dir), &v).map_err(|e| e.to_string())?;
    let map = action_map(&a);
    let mut ids: Vec<&String> = map.keys().collect();
    ids.sort();
    let chosen = action_id
        .and_then(|i| map.get(i).map(|x| (i.to_string(), x.clone())))
        .or_else(|| ids.iter().find(|k| map[**k].pi.is_some()).map(|k| ((*k).clone(), map[*k].clone())))
        .ok_or("this plugin has no actions")?;
    let file = chosen.1.pi.clone().ok_or("this action has no settings page")?;
    app.plugins.ensure_running(plugin)?;
    let data_dir = nervedeck_core::config::plugin_data_dir(plugin).map_err(|e| e.to_string())?;
    let session = PiSession {
        plugin: plugin.into(),
        dir: PathBuf::from(&dir),
        data_dir,
        action_uuid: chosen.1.uuid.clone(),
        controller: chosen.1.controller.clone(),
        context: instance_id.map(str::to_owned).unwrap_or_else(|| "settings".into()),
        file: file.clone(),
        manifest: manifest.clone(),
        pages: 0,
        idle_since: std::time::Instant::now(),
    };
    let tok = {
        let mut sessions = pi_sessions().lock().unwrap();
        sessions.retain(|_, session| session.is_live());
        let tok = sessions
            .iter()
            .find(|(_, s)| s.plugin == session.plugin && s.context == session.context && s.action_uuid == session.action_uuid)
            .map(|(t, _)| t.clone())
            .unwrap_or_else(token);
        // A page that is open stays counted.
        let pages = sessions.get(&tok).map_or(0, |was| was.pages);
        sessions.insert(tok.clone(), PiSession { pages, ..session });
        tok
    };
    let url = format!("http://127.0.0.1:{}/pi/{tok}/{}", port()?, file.replace('\\', "/"));
    Ok(SettingsPage { url, token: tok, name: manifest.name.clone() })
}

fn settings_path(plugin: &str) -> Option<PathBuf> {
    nervedeck_core::config::plugin_data_dir(plugin).ok().map(|d| d.join("plugin-settings.json"))
}

/// The settings a plugin holds for one placed tile (`None` when it has saved none).
pub fn tile_settings(plugin: &str, instance_id: &str) -> Option<Value> {
    let text = std::fs::read_to_string(settings_path(plugin)?).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v["instances"].get(instance_id).filter(|s| s.as_object().is_some_and(|o| !o.is_empty())).cloned()
}

/// Give a tile settings (an imported profile's). A running plugin hears about them at once.
pub fn set_tile_settings(plugin: &str, instance_id: &str, value: Value) {
    if let Some((_, tx)) = ctrl().lock().unwrap().get(plugin) {
        if tx.send(Ctrl::Settings { context: instance_id.to_string(), value: value.clone() }).is_ok() {
            return;
        }
    }
    let Some(path) = settings_path(plugin) else { return };
    let mut doc: Value = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}));
    if !doc["instances"].is_object() {
        doc["instances"] = json!({});
    }
    doc["instances"][instance_id] = value;
    if let Err(e) = nervedeck_core::config::atomic_write_text(path, &doc.to_string()) {
        log::warn!("{plugin}: tile settings not saved: {e:#}");
    }
}

/// `setImage` as an icon value. Stream Deck takes a data URL, an SVG document, or the path of a
/// picture in the plugin's folder (the extension may be left out). A picture it ships stays a file
/// (`plugins/<folder>/<path>`), processed once and drawn like the action's own icon; one drawn as the
/// plugin runs is a data URL, and so is a file of a plugin that lives outside the plugins folder.
fn picture(dir: &Path, image: &str) -> Option<String> {
    if image.starts_with("data:") {
        return Some(image.to_string());
    }
    let data = |ext: &str, bytes: &[u8]| format!("data:{};base64,{}", crate::cmd_icons::mime_for_ext(ext), crate::cmd_icons::base64_encode(bytes));
    if image.trim_start().starts_with('<') {
        return Some(data("svg", image.as_bytes()));
    }
    if Path::new(image).components().any(|c| !matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir)) {
        return None;
    }
    ["", ".svg", "@2x.png", ".png"].iter().find_map(|suffix| {
        let path = dir.join(format!("{image}{suffix}"));
        let ext = path.extension()?.to_str()?.to_lowercase();
        if !matches!(ext.as_str(), "svg" | "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp") {
            return None;
        }
        let plugins = nervedeck_core::config::plugins_dir().ok()?;
        if let Some(file) = own_file(&plugins, dir, &path).filter(|_| path.is_file()) {
            return Some(file);
        }
        Some(data(&ext, &std::fs::read(&path).ok()?))
    })
}

/// The icon value of `path`, a picture in the plugin folder `dir`, if that is one of those in `plugins`
/// (a plugin may be run from elsewhere).
fn own_file(plugins: &Path, dir: &Path, path: &Path) -> Option<String> {
    if dir.parent() != Some(plugins) {
        return None;
    }
    let parts: Vec<_> = path.strip_prefix(dir).ok()?.components().filter_map(|c| match c {
        std::path::Component::Normal(p) => p.to_str(),
        _ => None,
    }).collect();
    let value = format!("{}/{}/{}", nervedeck_core::config::PLUGINS_DIR, dir.file_name()?.to_str()?, parts.join("/"));
    crate::cmd_icons::custom_icon_path(&value).map(|_| value)
}

/// `event` as the answer to `request`: it carries the request's `id`, which is how a plugin tells
/// an answer from a change.
fn answering(mut event: Value, request: &Value) -> Value {
    if !request["id"].is_null() {
        event["id"] = request["id"].clone();
    }
    event
}

/// Tell WebSocket connections from page requests; both arrive on the one loopback port.
fn dispatch(stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut head = [0u8; 4096];
    let mut n = 0;
    for _ in 0..50 {
        match stream.peek(&mut head) {
            Ok(k) if k > 0 => {
                n = k;
                if head[..k].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let text = String::from_utf8_lossy(&head[..n]).to_lowercase();
    if text.contains("upgrade: websocket") {
        serve(stream);
    } else if text.starts_with("get ") {
        serve_http(stream);
    }
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next().unwrap_or("").to_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn serve_http(mut stream: TcpStream) {
    use std::io::{BufRead, BufReader, Write};
    let port = PORT.get().copied().unwrap_or(0);
    let mut reader = BufReader::new(stream.try_clone().expect("clone"));
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut host_ok = false;
    for _ in 0..64 {
        let mut l = String::new();
        if reader.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
            break;
        }
        if let Some(h) = l.to_lowercase().strip_prefix("host:") {
            let h = h.trim();
            host_ok = h == format!("127.0.0.1:{port}") || h == format!("localhost:{port}");
        }
    }
    let respond = |stream: &mut TcpStream, code: &str, ctype: &str, body: &[u8]| {
        let _ = write!(stream, "HTTP/1.1 {code}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
        let _ = stream.write_all(body);
    };
    // The Host check stops a web page from reaching this port through a rebound name.
    let path = request.split_whitespace().nth(1).unwrap_or("").split(['?', '#']).next().unwrap_or("").to_string();
    let rest = path.strip_prefix("/pi/").map(pct_decode);
    let (Some(rest), true) = (rest, host_ok) else { return respond(&mut stream, "404 Not Found", "text/plain", b"not found") };
    let (tok, file) = rest.split_once('/').unwrap_or((&rest, ""));
    let mut sessions = pi_sessions().lock().unwrap();
    // An address that was closed a while ago leads nowhere, even if it was copied.
    sessions.retain(|_, session| session.is_live());
    let Some(sess) = sessions.get_mut(tok) else { return respond(&mut stream, "404 Not Found", "text/plain", b"not found") };
    if sess.pages == 0 {
        sess.idle_since = std::time::Instant::now();
    }
    let sess = &*sess;
    let rel = Path::new(file);
    if file.is_empty() || rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        return respond(&mut stream, "404 Not Found", "text/plain", b"not found");
    }
    let Ok(mut body) = std::fs::read(sess.dir.join(rel)) else { return respond(&mut stream, "404 Not Found", "text/plain", b"not found") };
    if file == sess.file {
        let settings = std::fs::read_to_string(sess.data_dir.join("plugin-settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| v["instances"].get(&sess.context).cloned())
            .unwrap_or_else(|| json!({}));
        let (col, row) = (0, 0);
        let action_info = json!({"action": sess.action_uuid, "context": sess.context, "device": DEVICE,
            "payload": {"controller": sess.controller, "coordinates": {"column": col, "row": row}, "isInMultiAction": false, "settings": settings}});
        let lit = |v: &Value| serde_json::to_string(&v.to_string()).unwrap().replace("</", "<\\/");
        let script = format!(
            // Framed in the editor, the page also reports its height so the frame fits it: as it is
            // laid out, and on any change to it (a frame that isn't being drawn is not laid out).
            "<script>window.addEventListener('load',function(){{var f=window.connectOpenActionSocket||window.connectElgatoStreamDeckSocket;if(f)f({port},\"{tok}\",\"registerPropertyInspector\",{},{});if(parent!==window){{var r=document.documentElement,was=0,tell=function(){{var h=Math.ceil(r.getBoundingClientRect().height);if(h!==was)parent.postMessage({{ndPiHeight:was=h}},'*')}};new ResizeObserver(tell).observe(r);new MutationObserver(tell).observe(r,{{subtree:true,childList:true,attributes:true,characterData:true}});r.addEventListener('load',tell,true);tell()}}}});</script>",
            lit(&info_param(&sess.manifest, false)),
            lit(&action_info),
        );
        let mut html = String::from_utf8_lossy(&body).into_owned();
        match html.rfind("</body>") {
            Some(at) => html.insert_str(at, &script),
            None => html.push_str(&script),
        }
        body = html.into_bytes();
    }
    let ctype = content_type(file);
    drop(sessions);
    respond(&mut stream, "200 OK", ctype, &body);
}

fn serve(stream: TcpStream) {
    let _ = stream.set_nodelay(true);
    let Ok(mut ws) = tungstenite::accept(stream) else { return };
    // The first frame names the connection: {"event": "registerPlugin" | "registerPropertyInspector", "uuid": <token>}.
    let _ = ws.get_mut().set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(Message::Text(first)) = ws.read() else { return };
    let Ok(v) = serde_json::from_str::<Value>(&first) else { return };
    let tok = v["uuid"].as_str().unwrap_or("").to_string();
    if v["event"] == "registerPropertyInspector" {
        return serve_pi(ws, &tok);
    }
    let Some(bridge) = pending().lock().unwrap().remove(&tok) else {
        warn!("plugin runtime: a connection with an unknown token was refused");
        return;
    };
    let plugin = bridge.plugin.clone();
    let gen = bridge.gen;
    info!("plugin '{plugin}' registered");
    if let Some(app) = bridge.sink.app() {
        crate::plugin_host::registered(app, &plugin, gen, &bridge.host_tx);
    }
    let (ctrl_tx, ctrl_rx) = channel();
    ctrl().lock().unwrap().insert(plugin.clone(), (gen, ctrl_tx.clone()));
    let device_tx = ctrl_tx.clone();
    if !bridge.monitor.is_empty() {
        watch_apps(ctrl_tx);
    }
    let sink = bridge.sink.clone();
    Session::new(bridge, ctrl_rx, device_tx).run(ws);
    forget_session(&plugin, gen);
    if let Some(app) = sink.app() {
        crate::plugin_host::connection_ended(app, &plugin, gen);
    }
    info!("plugin '{plugin}' disconnected");
}

/// A settings page's socket: its messages go to the plugin's translator, the session's to it.
fn serve_pi(ws: WebSocket<TcpStream>, tok: &str) {
    let (plugin, context, action_uuid) = {
        let mut s = pi_sessions().lock().unwrap();
        let Some(sess) = s.get_mut(tok).filter(|sess| sess.is_live()) else { return };
        sess.pages += 1;
        (sess.plugin.clone(), sess.context.clone(), sess.action_uuid.clone())
    };
    serve_pi_session(ws, &plugin, context, action_uuid);
    if let Some(sess) = pi_sessions().lock().unwrap().get_mut(tok) {
        sess.pages = sess.pages.saturating_sub(1);
        sess.idle_since = std::time::Instant::now();
    }
}

/// The page's messages to the plugin's session, and the session's to it, until one of them ends.
fn serve_pi_session(mut ws: WebSocket<TcpStream>, plugin: &str, context: String, action_uuid: String) {
    // The plugin may still be starting.
    let mut tx = None;
    for _ in 0..200 {
        if let Some((_, t)) = ctrl().lock().unwrap().get(plugin).cloned() {
            tx = Some(t);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let Some(ctrl_tx) = tx else { return };
    let pi = PI_IDS.fetch_add(1, Ordering::Relaxed);
    let (to_pi, from_session) = channel::<String>();
    let _ = ctrl_tx.send(Ctrl::Open { pi, context, action_uuid, tx: to_pi });
    let _ = ws.get_mut().set_read_timeout(Some(Duration::from_millis(3)));
    loop {
        while let Ok(m) = from_session.try_recv() {
            if ws.send(Message::text(m)).is_err() {
                let _ = ctrl_tx.send(Ctrl::Close { pi });
                return;
            }
        }
        match ws.read() {
            Ok(Message::Text(t)) => {
                let _ = ctrl_tx.send(Ctrl::Msg { pi, text: t.to_string() });
            }
            Ok(Message::Ping(p)) => {
                let _ = ws.send(Message::Pong(p));
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    let _ = ctrl_tx.send(Ctrl::Close { pi });
}

/// Report the running programs to a plugin's session every few seconds, until it is gone.
fn watch_apps(tx: Sender<Ctrl>) {
    let _ = std::thread::Builder::new().name("plugin-apps".into()).spawn(move || loop {
        if tx.send(Ctrl::Apps(nervedeck_core::sd_manifest::running_programs())).is_err() {
            return;
        }
        std::thread::sleep(Duration::from_secs(3));
    });
}

/// Open a web address in the system browser (`openUrl`). Only http and https.
fn open_external(url: &str) {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        warn!("plugin runtime: refused to open {url:?}");
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Err(e) = Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).creation_flags(0x0800_0000).spawn() {
            warn!("plugin runtime: could not open {url}: {e}");
        }
    }
    // On its own thread: the opener is waited for, and this one runs the plugin's session.
    #[cfg(not(windows))]
    {
        let url = url.to_owned();
        std::thread::spawn(move || {
            if let Err(e) = nervedeck_core::action::open_target(&url) {
                warn!("plugin runtime: could not open {url}: {e:#}");
            }
        });
    }
}

struct Inst {
    info: ActionInfo,
    state: usize,
    pos: usize,
    title: String,
    show_title: bool,
    multi: bool,
}

struct PiConn {
    context: String,
    action_uuid: String,
    tx: Sender<String>,
}

struct Session {
    /// Which monitored programs were running at the last report (`None` before the first).
    apps_up: Option<HashSet<String>>,
    ctrl_rx: Receiver<Ctrl>,
    /// Where a device call's answer comes back to this loop.
    ctrl_tx: Sender<Ctrl>,
    pis: HashMap<u64, PiConn>,
    b: Bridge,
    /// Every placed context, on screen or not: what the plugin does to any of them is applied.
    insts: HashMap<String, Inst>,
    /// The contexts on screen somewhere, as the host last said.
    visible: Arc<HashSet<String>>,
    /// Those the plugin has been told appeared.
    shown: HashSet<String>,
    /// Dials whose press is held: a turn then says `pressed`.
    held: HashSet<String>,
    instance_settings: HashMap<String, Value>,
    global: Value,
    /// `setResources`: file paths by name, per context.
    resources: HashMap<String, Value>,
    /// A menu's device calls, done one after the other ([`Session::device_call`]). None: hardware.
    in_order: std::cell::OnceCell<Option<Sender<DeviceCall>>>,
}

/// A plugin's `deviceAttach`, `deviceDetach` or `deviceCommand`.
struct DeviceCall {
    event: String,
    id: String,
    params: Value,
}

impl DeviceCall {
    fn run(self, app: &crate::host::Host, plugin: &str, answer: &Sender<Ctrl>) {
        let result = match self.event.as_str() {
            "deviceAttach" => crate::plugin_devices::attach(app, plugin, self.params),
            "deviceDetach" => crate::plugin_devices::detach(app, plugin, self.params),
            _ => crate::plugin_devices::command(app, plugin, self.params),
        };
        let _ = answer.send(Ctrl::DeviceResult { id: self.id, result });
    }
}

enum Flow {
    Go,
    Stop,
}

impl Session {
    fn new(b: Bridge, ctrl_rx: Receiver<Ctrl>, ctrl_tx: Sender<Ctrl>) -> Self {
        let saved = std::fs::read_to_string(b.data_dir.join("plugin-settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .unwrap_or_default();
        let map = |key: &str| -> HashMap<String, Value> { saved[key].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default() };
        let (instance_settings, resources, global) = (map("instances"), map("resources"), saved["global"].clone());
        Self { apps_up: None, ctrl_rx, ctrl_tx, pis: HashMap::new(), b, insts: HashMap::new(), visible: Default::default(), shown: HashSet::new(), held: HashSet::new(), instance_settings, global: if global.is_null() { json!({}) } else { global }, resources, in_order: Default::default() }
    }

    fn save(&self) {
        let body = json!({"instances": self.instance_settings, "global": self.global, "resources": self.resources});
        // A crash mid-write must not lose every tile's settings: write a temp file, then rename.
        if let Err(e) = nervedeck_core::config::atomic_write_text(self.b.data_dir.join("plugin-settings.json"), &body.to_string()) {
            log::warn!("{}: settings not saved: {e:#}", self.b.plugin);
        }
    }

    /// Apply what the plugin did to the context's state.
    fn fx(&self, context: &str, e: Effect) {
        self.b.sink.apply(context, e);
    }

    fn settings(&self, ctx: &str) -> Value {
        self.instance_settings.get(ctx).cloned().unwrap_or_else(|| json!({}))
    }

    fn run(mut self, mut ws: WebSocket<TcpStream>) {
        let _ = ws.get_mut().set_read_timeout(Some(Duration::from_millis(3)));
        self.send(&mut ws, json!({"event": "deviceDidConnect", "device": DEVICE,
            "deviceInfo": {"name": "NerveDeck", "size": {"columns": COLUMNS, "rows": ROWS}, "type": 0}}));
        let mut last_tick = std::time::SystemTime::now();
        loop {
            // This loop turns every few milliseconds, so a gap this long means the computer slept.
            let now = std::time::SystemTime::now();
            if now.duration_since(last_tick).is_ok_and(|gap| gap > Duration::from_secs(15)) {
                self.send(&mut ws, json!({"event": "systemDidWakeUp"}));
            }
            last_tick = now;
            loop {
                match self.b.host_rx.try_recv() {
                    Ok(line) => {
                        if let Flow::Stop = self.from_host(&mut ws, line) {
                            let _ = ws.close(None);
                            return;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            while let Ok(c) = self.ctrl_rx.try_recv() {
                self.from_pi(&mut ws, c);
            }
            match ws.read() {
                Ok(Message::Text(t)) => self.from_plugin(&mut ws, &t),
                Ok(Message::Ping(p)) => {
                    let _ = ws.send(Message::Pong(p));
                }
                Ok(Message::Close(_)) => return,
                Ok(_) => {}
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
                Err(_) => return,
            }
        }
    }

    fn resources(&self, ctx: &str) -> Value {
        self.resources.get(ctx).cloned().unwrap_or_else(|| json!({}))
    }

    fn global_settings_event(&self) -> Value {
        json!({"event": "didReceiveGlobalSettings", "payload": {"settings": self.global}})
    }

    fn to_pis(&self, ctx: &str, v: Value) {
        for pi in self.pis.values().filter(|p| p.context == ctx) {
            let _ = pi.tx.send(v.to_string());
        }
    }

    fn to_all_pis(&self, v: Value) {
        for pi in self.pis.values() {
            let _ = pi.tx.send(v.to_string());
        }
    }

    fn pi_settings_event(&self, ctx: &str, action_uuid: &str) -> Value {
        let (col, row, controller) = self.insts.get(ctx).map(|i| (i.pos % COLUMNS, i.pos / COLUMNS, i.info.controller.clone())).unwrap_or((0, 0, "Keypad".into()));
        json!({"event": "didReceiveSettings", "action": action_uuid, "context": ctx, "device": DEVICE,
               "payload": {"settings": self.settings(ctx), "resources": self.resources(ctx), "coordinates": {"column": col, "row": row}, "isInMultiAction": false, "controller": controller}})
    }

    /// A settings page opened, spoke or closed.
    fn from_pi(&mut self, ws: &mut WebSocket<TcpStream>, c: Ctrl) {
        match c {
            Ctrl::Apps(running) => {
                let up: HashSet<String> = self
                    .b
                    .monitor
                    .iter()
                    .filter(|m| running.iter().any(|r| nervedeck_core::sd_manifest::app_matches(r, m)))
                    .cloned()
                    .collect();
                if let Some(before) = self.apps_up.take() {
                    for m in up.difference(&before) {
                        self.send(ws, json!({"event": "applicationDidLaunch", "payload": {"application": m}}));
                    }
                    for m in before.difference(&up) {
                        self.send(ws, json!({"event": "applicationDidTerminate", "payload": {"application": m}}));
                    }
                }
                self.apps_up = Some(up);
            }
            Ctrl::Settings { context, value } => {
                self.instance_settings.insert(context.clone(), value);
                self.save();
                if self.insts.contains_key(&context) {
                    self.send(ws, self.event("didReceiveSettings", &context, &self.insts[&context]));
                }
            }
            Ctrl::Open { pi, context, action_uuid, tx } => {
                // A settings page is a screen showing its context: it appears first.
                self.pis.insert(pi, PiConn { context: context.clone(), action_uuid: action_uuid.clone(), tx });
                self.reconcile(ws);
                if self.insts.contains_key(&context) {
                    self.send(ws, json!({"event": "propertyInspectorDidAppear", "action": action_uuid, "context": context, "device": DEVICE}));
                }
            }
            Ctrl::DeviceResult { id, result } => {
                let frame = match result {
                    Ok(value) => json!({"event": "deviceResult", "id": id, "ok": true, "value": value}),
                    Err(error) => json!({"event": "deviceResult", "id": id, "ok": false, "error": error}),
                };
                self.send(ws, frame);
            }
            Ctrl::Close { pi } => {
                if let Some(p) = self.pis.remove(&pi) {
                    if self.insts.contains_key(&p.context) {
                        self.send(ws, json!({"event": "propertyInspectorDidDisappear", "action": p.action_uuid, "context": p.context, "device": DEVICE}));
                    }
                    self.reconcile(ws);
                }
            }
            Ctrl::Msg { pi, text } => {
                let Some((ctx, uuid, tx)) = self.pis.get(&pi).map(|p| (p.context.clone(), p.action_uuid.clone(), p.tx.clone())) else { return };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
                let p = &v["payload"];
                match v["event"].as_str().unwrap_or("") {
                    "getSettings" => {
                        let _ = tx.send(answering(self.pi_settings_event(&ctx, &uuid), &v).to_string());
                    }
                    "setSettings" => {
                        self.instance_settings.insert(ctx.clone(), p.clone());
                        self.save();
                        if self.insts.contains_key(&ctx) {
                            self.send(ws, self.event("didReceiveSettings", &ctx, &self.insts[&ctx]));
                        }
                    }
                    "getGlobalSettings" => {
                        let _ = tx.send(answering(self.global_settings_event(), &v).to_string());
                    }
                    "setGlobalSettings" => {
                        self.global = p.clone();
                        self.save();
                        for (_, other) in self.pis.iter().filter(|(id, _)| **id != pi) {
                            let _ = other.tx.send(self.global_settings_event().to_string());
                        }
                        self.send(ws, self.global_settings_event());
                    }
                    "sendToPlugin" => {
                        self.send(ws, json!({"event": "sendToPlugin", "action": uuid, "context": ctx, "payload": p}));
                    }
                    "openUrl" => open_external(p["url"].as_str().unwrap_or("")),
                    "logMessage" => info!("settings page '{}': {}", self.b.plugin, p["message"].as_str().unwrap_or("")),
                    _ => {}
                }
            }
        }
    }

    fn send(&self, ws: &mut WebSocket<TcpStream>, v: Value) {
        let _ = ws.send(Message::text(v.to_string()));
    }

    fn payload(&self, ctx: &str, i: &Inst, settings: &Value) -> Value {
        let (col, row) = if i.info.controller == "Encoder" { (i.pos, 0) } else { (i.pos % COLUMNS, i.pos / COLUMNS) };
        json!({"controller": i.info.controller, "coordinates": {"column": col, "row": row}, "isInMultiAction": i.multi,
               "resources": self.resources(ctx), "settings": settings, "state": i.state})
    }

    fn event(&self, event: &str, ctx: &str, i: &Inst) -> Value {
        json!({"event": event, "action": i.info.uuid, "context": ctx, "device": DEVICE, "payload": self.payload(ctx, i, &self.settings(ctx))})
    }

    fn from_host(&mut self, ws: &mut WebSocket<TcpStream>, cmd: Cmd) -> Flow {
        match cmd {
            Cmd::Sync(list) => self.sync(ws, &list),
            Cmd::Visible(visible) => {
                self.visible = visible;
                self.reconcile(ws);
            }
            Cmd::Press { instance_id, trigger, ticks } => self.press(ws, &instance_id, &trigger, ticks),
            Cmd::Device(payload) => self.send(ws, json!({"event": "deviceEvent", "payload": payload})),
            Cmd::Shutdown => return Flow::Stop,
        }
        Flow::Go
    }

    fn sync(&mut self, ws: &mut WebSocket<TcpStream>, list: &[crate::plugin_host::Context]) {
        let mut seen = HashSet::new();
        let (mut keys, mut dials) = (0usize, 0usize);
        for n in list {
            let (iid, aid) = (n.id.as_str(), n.action_id.as_str());
            let Some(info) = self.b.actions.get(aid).cloned() else { continue };
            seen.insert(iid.to_string());
            let pos = if info.controller == "Encoder" { dials += 1; dials - 1 } else { keys += 1; keys - 1 };
            if !self.insts.contains_key(iid) {
                let i = Inst { info, state: 0, pos, title: n.title.clone(), show_title: n.show_title, multi: n.multi };
                self.insts.insert(iid.to_string(), i);
            } else if let Some(i) = self.insts.get_mut(iid) {
                (i.pos, i.multi) = (pos, n.multi);
                if i.title != n.title || i.show_title != n.show_title {
                    (i.title, i.show_title) = (n.title.clone(), n.show_title);
                    if self.shown.contains(iid) {
                        self.send(ws, self.title_event(iid, &self.insts[iid]));
                    }
                }
            }
        }
        let gone: Vec<String> = self.insts.keys().filter(|k| !seen.contains(*k)).cloned().collect();
        for g in gone {
            if self.shown.remove(&g) {
                self.send(ws, self.event("willDisappear", &g, &self.insts[&g]));
            }
            self.insts.remove(&g);
            self.held.remove(&g);
        }
        self.reconcile(ws);
    }

    fn title_event(&self, ctx: &str, i: &Inst) -> Value {
        let mut ev = self.event("titleParametersDidChange", ctx, i);
        ev["payload"]["title"] = i.title.clone().into();
        ev["payload"]["titleParameters"] = json!({"fontFamily": "", "fontSize": 12, "fontStyle": "", "fontUnderline": false,
            "showTitle": i.show_title, "titleAlignment": "bottom", "titleColor": "#ffffff"});
        ev
    }

    fn appear(&mut self, ws: &mut WebSocket<TcpStream>, ctx: &str) {
        let Some(i) = self.insts.get(ctx) else { return };
        if self.shown.insert(ctx.to_string()) {
            self.send(ws, self.event("willAppear", ctx, i));
            self.send(ws, self.title_event(ctx, i));
        }
    }

    /// Bring what the plugin was told in line with what is on screen.
    fn reconcile(&mut self, ws: &mut WebSocket<TcpStream>) {
        let wanted = |ctx: &String| self.visible.contains(ctx) || self.pis.values().any(|p| p.context == *ctx);
        let mut gone: Vec<String> = self.shown.iter().filter(|c| !wanted(c)).cloned().collect();
        let mut new: Vec<(usize, String)> = self.insts.iter().filter(|(c, _)| wanted(c) && !self.shown.contains(*c)).map(|(c, i)| (i.pos, c.clone())).collect();
        gone.sort();
        new.sort();
        for g in gone {
            self.shown.remove(&g);
            if let Some(i) = self.insts.get(&g) {
                self.send(ws, self.event("willDisappear", &g, i));
            }
        }
        for (_, ctx) in new {
            self.appear(ws, &ctx);
        }
    }

    /// A press on a context: `keyDown`/`keyUp` for a key, `dialDown`/`dialUp`/`dialRotate` for a dial.
    fn press(&mut self, ws: &mut WebSocket<TcpStream>, iid: &str, trigger: &str, ticks: i64) {
        if !self.insts.contains_key(iid) {
            return;
        }
        // An action can be run from where it is not on screen (a menu that closes, the control API):
        // it appears for the press.
        self.appear(ws, iid);
        // A strip tap is a dial's own event; to a key it is a press.
        let trigger = match trigger {
            "tap" if self.insts[iid].info.controller == "Encoder" => {
                let mut ev = self.event("touchTap", iid, &self.insts[iid]);
                // A device does not say where on its strip section it was touched: the middle of a
                // Stream Deck + section (200 x 100) stands in.
                ev["payload"]["tapPos"] = json!([100, 50]);
                ev["payload"]["hold"] = false.into();
                self.send(ws, ev);
                "tap"
            }
            "tap" => "press",
            other => other,
        };
        match trigger {
            "press" | "down" | "up" => {
                let encoder = self.insts[iid].info.controller == "Encoder";
                let (down, up) = if encoder { ("dialDown", "dialUp") } else { ("keyDown", "keyUp") };
                match trigger {
                    "down" if encoder => {
                        self.held.insert(iid.to_string());
                    }
                    "up" => {
                        self.held.remove(iid);
                    }
                    _ => {}
                }
                if trigger != "up" {
                    let ev = self.event(down, iid, &self.insts[iid]);
                    self.send(ws, ev);
                }
                if trigger != "down" {
                    if !encoder {
                        // Multi-state keys advance on their own on release, as on a Stream Deck.
                        if let Some(i) = self.insts.get_mut(iid) {
                            if i.info.auto_states {
                                i.state = (i.state + 1) % i.info.states;
                                let n = i.state;
                                self.fx(iid, Effect::State(n));
                            }
                        }
                    }
                    let ev = self.event(up, iid, &self.insts[iid]);
                    self.send(ws, ev);
                }
            }
            // A dial turn: the plugin hears one signed `dialRotate`, as on a Stream Deck.
            "left" | "right" => {
                let n = ticks.max(1);
                let mut ev = self.event("dialRotate", iid, &self.insts[iid]);
                // A whole number, as a Stream Deck sends it: plugins read it as an integer and drop an event with `1.0`.
                ev["payload"]["ticks"] = (if trigger == "left" { -n } else { n }).into();
                ev["payload"]["pressed"] = self.held.contains(iid).into();
                self.send(ws, ev);
            }
            _ => {}
        }
        // Held until its release; anything else is over.
        if trigger != "down" {
            self.reconcile(ws);
        }
    }

    fn from_plugin(&mut self, ws: &mut WebSocket<TcpStream>, text: &str) {
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        let ev = v["event"].as_str().unwrap_or("");
        let ctx = v["context"].as_str().unwrap_or("").to_string();
        let p = &v["payload"];
        let known = self.insts.contains_key(&ctx);
        match ev {
            "setTitle" if known => self.fx(&ctx, Effect::Title(p["title"].as_str().map(str::to_string))),
            "setImage" if known => match p["image"].as_str().filter(|s| !s.is_empty()) {
                None => self.fx(&ctx, Effect::Image(None)),
                Some(image) => match picture(&self.b.dir, image) {
                    Some(url) => self.fx(&ctx, Effect::Image(Some(url))),
                    None => warn!("plugin '{}': no picture at '{image}'", self.b.plugin),
                },
            },
            "setState" if known => {
                if let Some(n) = p["state"].as_u64() {
                    self.insts.get_mut(&ctx).unwrap().state = n as usize;
                    self.fx(&ctx, Effect::State(n as usize));
                }
            }
            "setFeedback" if known => {
                // The bar's number is what a dial shows; without a bar, its `value` text is.
                match (feedback_percent(p), feedback_text(p, "value")) {
                    (Some(pct), _) => self.fx(&ctx, Effect::Level(pct)),
                    (None, Some(text)) => self.fx(&ctx, Effect::Value(text)),
                    (None, None) => {}
                }
                if let Some(url) = feedback_text(p, "icon").and_then(|i| picture(&self.b.dir, &i)) {
                    self.fx(&ctx, Effect::Image(Some(url)));
                }
                if let Some(t) = feedback_title(p) {
                    self.fx(&ctx, Effect::Title(Some(t)));
                }
            }
            "showAlert" if known => self.fx(&ctx, Effect::Flash(Flash::Alert)),
            "showOk" if known => self.fx(&ctx, Effect::Flash(Flash::Ok)),
            "setSettings" if known => {
                self.instance_settings.insert(ctx.clone(), p.clone());
                self.save();
                self.to_pis(&ctx, self.event("didReceiveSettings", &ctx, &self.insts[&ctx]));
            }
            "sendToPropertyInspector" => {
                let msg = json!({"event": "sendToPropertyInspector", "action": v["action"], "context": ctx, "payload": p});
                self.to_pis(&ctx, msg);
            }
            "openUrl" => open_external(p["url"].as_str().unwrap_or("")),
            "getSettings" if known => self.send(ws, answering(self.event("didReceiveSettings", &ctx, &self.insts[&ctx]), &v)),
            "getResources" if known => self.send(ws, answering(self.event("didReceiveResources", &ctx, &self.insts[&ctx]), &v)),
            "setResources" if known => {
                self.resources.insert(ctx.clone(), p.clone());
                self.save();
            }
            "setGlobalSettings" => {
                self.global = p.clone();
                self.save();
                self.to_all_pis(self.global_settings_event());
            }
            "getGlobalSettings" => self.send(ws, answering(self.global_settings_event(), &v)),
            "logMessage" => info!("plugin '{}': {}", self.b.plugin, p["message"].as_str().unwrap_or("")),
            "deviceAttach" | "deviceDetach" | "deviceCommand" => self.device_call(ev, v["id"].as_str().unwrap_or("").to_string(), p.clone()),
            _ => {}
        }
    }

    /// A plugin's device call, off this loop (a deck command can take a moment); the answer comes back
    /// through `ctrl_tx`. Hardware's run side by side, so a slow action holds up no other key. A menu's run in
    /// order: its choice must be handled before its close.
    fn device_call(&self, ev: &str, id: String, params: Value) {
        let (plugin, tx) = (self.b.plugin.clone(), self.ctrl_tx.clone());
        let Some(app) = self.b.sink.app().cloned() else {
            let _ = tx.send(Ctrl::DeviceResult { id, result: Err("devices are not available".into()) });
            return;
        };
        let call = DeviceCall { event: ev.to_string(), id, params };
        let in_order = self.in_order.get_or_init(|| {
            let menu = app.plugins.lookup(&plugin).is_some_and(|(m, _)| m.is_on_demand());
            menu.then(|| {
                let (calls, waiting) = channel::<DeviceCall>();
                let (app, plugin, tx) = (app.clone(), plugin.clone(), tx.clone());
                std::thread::spawn(move || waiting.into_iter().for_each(|call| call.run(&app, &plugin, &tx)));
                calls
            })
        });
        match in_order {
            Some(calls) => {
                let _ = calls.send(call);
            }
            None => {
                std::thread::spawn(move || call.run(&app, &plugin, &tx));
            }
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_host::Context;

    /// A bridge for plugin `tok`; the test drives it with `Cmd`s and reads the plugin's effects.
    /// The plugin is named after its token: the running sessions are kept by plugin, and the tests run side by side.
    pub(super) fn bridge(tok: &str, controller: &str) -> (Sender<Cmd>, Receiver<(String, Effect)>) {
        let (host_tx, host_rx) = channel();
        let (fx_tx, fx_rx) = channel();
        let actions = HashMap::from([("a-1".to_string(), ActionInfo { uuid: "x.act".into(), controller: controller.into(), states: 2, auto_states: true, pi: None })]);
        pending().lock().unwrap().insert(
            tok.into(),
            Bridge { plugin: format!("oa-{tok}"), gen: 1, host_rx, host_tx: host_tx.clone(), data_dir: std::env::temp_dir(), dir: std::env::temp_dir(), actions, monitor: Vec::new(), sink: Sink::Chan(fx_tx) },
        );
        (host_tx, fx_rx)
    }

    fn inst(id: &str) -> Context {
        Context { id: id.into(), action_id: "a-1".into(), settings: json!({}), title: String::new(), show_title: true, multi: false }
    }

    /// Place `ids` and have them all on screen.
    fn place(tx: &Sender<Cmd>, ids: &[&str]) {
        tx.send(Cmd::Sync(ids.iter().map(|id| inst(id)).collect())).unwrap();
        tx.send(visible(ids)).unwrap();
    }

    fn visible(ids: &[&str]) -> Cmd {
        Cmd::Visible(Arc::new(ids.iter().map(|id| id.to_string()).collect()))
    }

    /// A context appearing: `willAppear`, then its title.
    fn appeared(ws: &mut WebSocket<impl std::io::Read + std::io::Write>) -> Value {
        let w = read(ws);
        assert_eq!(w["event"], "willAppear");
        assert_eq!(read(ws)["event"], "titleParametersDidChange");
        w
    }

    /// A plugin's or a page's connection. A message that never comes is a failure after a while, not a hang.
    pub(super) fn connect(port: u16) -> WebSocket<tungstenite::stream::MaybeTlsStream<TcpStream>> {
        let (ws, _) = tungstenite::connect(format!("ws://127.0.0.1:{port}")).unwrap();
        let tungstenite::stream::MaybeTlsStream::Plain(tcp) = ws.get_ref() else { unreachable!("ws:// has no TLS") };
        tcp.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
        ws
    }

    pub(super) fn read(ws: &mut WebSocket<impl std::io::Read + std::io::Write>) -> Value {
        loop {
            if let Message::Text(t) = ws.read().unwrap() {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }

    #[test]
    fn plugin_round_trip() {
        let port = port().unwrap();
        let (host_tx, effects) = bridge("TOK1", "Keypad");
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOK1"}).to_string())).unwrap();
        assert_eq!(read(&mut ws)["event"], "deviceDidConnect");
        place(&host_tx, &["i1"]);
        let w = appeared(&mut ws);
        assert_eq!((w["event"].as_str(), w["action"].as_str(), w["context"].as_str()), (Some("willAppear"), Some("x.act"), Some("i1")));
        host_tx.send(Cmd::Press { instance_id: "i1".into(), trigger: "press".into(), ticks: 1 }).unwrap();
        assert_eq!(read(&mut ws)["event"], "keyDown");
        let up = read(&mut ws);
        assert_eq!((up["event"].as_str(), up["payload"]["state"].as_u64()), (Some("keyUp"), Some(1)));
        // The key advanced to its second state on its own, as on a Stream Deck.
        assert_eq!(effects.recv_timeout(Duration::from_secs(5)).unwrap(), ("i1".into(), Effect::State(1)));
        // What the plugin sends is applied straight to the context.
        for m in [
            json!({"event": "setTitle", "context": "i1", "payload": {"title": "7"}}),
            json!({"event": "setImage", "context": "i1", "payload": {"image": "data:image/png;base64,AA"}}),
            json!({"event": "setState", "context": "i1", "payload": {"state": 0}}),
            json!({"event": "setFeedback", "context": "i1", "payload": {"indicator": 40, "title": "Vol"}}),
            json!({"event": "showAlert", "context": "i1"}),
            json!({"event": "setTitle", "context": "unknown", "payload": {"title": "x"}}),
        ] {
            ws.send(Message::text(m.to_string())).unwrap();
        }
        let got: Vec<Effect> = (0..6).map_while(|_| effects.recv_timeout(Duration::from_millis(500)).ok()).map(|(_, e)| e).collect();
        assert_eq!(got[0], Effect::Title(Some("7".into())));
        assert_eq!(got[1], Effect::Image(Some("data:image/png;base64,AA".into())));
        assert_eq!(got[2], Effect::State(0));
        assert!(matches!(got[3], Effect::Level(p) if (p - 40.0).abs() < 0.01), "{got:?}");
        assert_eq!(got[4], Effect::Title(Some("Vol".into())));
        assert_eq!(got[5], Effect::Flash(Flash::Alert));
        ws.send(Message::text(json!({"event": "setFeedback", "context": "i1", "payload": {"value": "21:05"}}).to_string())).unwrap();
        assert_eq!(effects.recv_timeout(Duration::from_secs(5)).unwrap().1, Effect::Value("21:05".into()));
        assert!(effects.recv_timeout(Duration::from_millis(300)).is_err(), "an unknown context changes nothing");
    }

    #[test]
    fn answers_carry_the_request_id_and_a_plugin_hears_nothing_of_its_own_saves() {
        let port = port().unwrap();
        let (host_tx, _effects) = bridge("TOKS", "Keypad");
        let mut ws = connect(port);
        let mut say = |v: Value| ws.send(Message::text(v.to_string())).unwrap();
        say(json!({"event": "registerPlugin", "uuid": "TOKS"}));
        place(&host_tx, &["s1"]);
        assert_eq!(read(&mut ws)["event"], "deviceDidConnect");
        appeared(&mut ws);
        let mut say = |v: Value| ws.send(Message::text(v.to_string())).unwrap();
        say(json!({"event": "setSettings", "context": "s1", "payload": {"n": 1}}));
        say(json!({"event": "setGlobalSettings", "context": "TOKS", "payload": {"g": 2}}));
        say(json!({"event": "setResources", "context": "s1", "payload": {"logo": "/tmp/a.png"}}));
        say(json!({"event": "getSettings", "context": "s1", "id": "a"}));
        say(json!({"event": "getGlobalSettings", "context": "TOKS", "id": "b"}));
        say(json!({"event": "getResources", "context": "s1", "id": "c"}));
        // The first thing back is the first answer: the three saves were not echoed.
        let a = read(&mut ws);
        assert_eq!((a["event"].as_str(), a["id"].as_str(), a["payload"]["settings"]["n"].as_i64()), (Some("didReceiveSettings"), Some("a"), Some(1)));
        let b = read(&mut ws);
        assert_eq!((b["id"].as_str(), b["payload"]["settings"]["g"].as_i64()), (Some("b"), Some(2)));
        let c = read(&mut ws);
        assert_eq!((c["event"].as_str(), c["id"].as_str(), c["payload"]["resources"]["logo"].as_str()), (Some("didReceiveResources"), Some("c"), Some("/tmp/a.png")));
    }

    #[test]
    fn a_picture_may_be_a_data_url_an_svg_or_a_path_in_the_plugin() {
        let dir = std::env::temp_dir().join(format!("nd-picture-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("icons")).unwrap();
        std::fs::write(dir.join("icons/on.svg"), "<svg/>").unwrap();
        assert_eq!(picture(&dir, "data:image/png;base64,AA").as_deref(), Some("data:image/png;base64,AA"));
        assert!(picture(&dir, "<svg/>").unwrap().starts_with("data:image/svg+xml;base64,"));
        assert_eq!(picture(&dir, "icons/on"), picture(&dir, "icons/on.svg"));
        assert!(picture(&dir, "icons/on").is_some());
        assert_eq!(picture(&dir, "icons/off"), None);
        assert_eq!(picture(&dir.join("icons"), "../icons/on"), None, "never outside the plugin");
        assert!(picture(&dir, "icons/on").unwrap().starts_with("data:"), "not an installed plugin's folder");
        // An installed plugin's picture is named, not copied.
        let (plugins, own) = (dir.join("plugins"), dir.join("plugins/oa-test"));
        assert_eq!(own_file(&plugins, &own, &own.join("./icons/keys/on.svg")).as_deref(), Some("plugins/oa-test/icons/keys/on.svg"));
        assert_eq!(own_file(&plugins, &dir, &dir.join("icons/on.svg")), None);
        assert_eq!(own_file(&plugins, &own, &own.join("icons/on.bmp")), None, "not a file an icon can be");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dial_hears_dial_rotate_and_dial_press() {
        let port = port().unwrap();
        let (host_tx, _effects) = bridge("TOKD", "Encoder");
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOKD"}).to_string())).unwrap();
        assert_eq!(read(&mut ws)["event"], "deviceDidConnect");
        place(&host_tx, &["i1"]);
        appeared(&mut ws);
        let turn = |t: &str, n: i64| Cmd::Press { instance_id: "i1".into(), trigger: t.into(), ticks: n };
        host_tx.send(turn("left", 3)).unwrap();
        let l = read(&mut ws);
        assert_eq!((l["event"].as_str(), l["payload"]["ticks"].as_i64()), (Some("dialRotate"), Some(-3)));
        assert!(l["payload"]["ticks"].is_i64(), "a whole number, not -3.0: plugins refuse the float");
        host_tx.send(turn("right", 1)).unwrap();
        assert_eq!(read(&mut ws)["payload"]["ticks"].as_i64(), Some(1));
        host_tx.send(turn("press", 0)).unwrap();
        assert_eq!(read(&mut ws)["event"], "dialDown");
        assert_eq!(read(&mut ws)["event"], "dialUp");
    }

    #[test]
    fn a_context_that_is_removed_disappears() {
        let port = port().unwrap();
        let (host_tx, _effects) = bridge("TOKG", "Keypad");
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOKG"}).to_string())).unwrap();
        assert_eq!(read(&mut ws)["event"], "deviceDidConnect");
        place(&host_tx, &["i1"]);
        appeared(&mut ws);
        host_tx.send(Cmd::Sync(vec![])).unwrap();
        let gone = read(&mut ws);
        assert_eq!((gone["event"].as_str(), gone["context"].as_str()), (Some("willDisappear"), Some("i1")));
        host_tx.send(Cmd::Device(json!({"device_id": "d1", "event": "ping"}))).unwrap();
        assert_eq!(read(&mut ws)["event"], "deviceEvent");
    }

    #[test]
    fn unknown_token_is_refused() {
        let port = port().unwrap();
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "NOPE"}).to_string())).unwrap();
        assert!(ws.read().is_err() || matches!(ws.read(), Ok(Message::Close(_)) | Err(_)));
    }

    #[test]
    fn settings_page_is_served_and_relayed() {
        use std::io::{Read, Write};
        let port = port().unwrap();
        let (_host_tx, _effects) = bridge("TOK2", "Keypad");
        let dir = std::env::temp_dir().join("oa-pi-test");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("pi.html"), "<html><body>hi</body></html>").unwrap();
        let manifest: Manifest = serde_json::from_value(json!({"id": "oa-TOK2", "name": "X", "runtime": {}})).unwrap();
        pi_sessions().lock().unwrap().insert("PITOK".into(), PiSession {
            plugin: "oa-TOK2".into(), dir: dir.clone(), data_dir: dir.clone(), action_uuid: "x.act".into(),
            controller: "Keypad".into(), context: "settings".into(), file: "pi.html".into(), manifest: manifest.clone(),
            pages: 0, idle_since: std::time::Instant::now(),
        });
        // One that nobody has opened for a while leads nowhere.
        pi_sessions().lock().unwrap().insert("OLDTOK".into(), PiSession {
            plugin: "oa-TOK2".into(), dir: dir.clone(), data_dir: dir.clone(), action_uuid: "x.act".into(),
            controller: "Keypad".into(), context: "old".into(), file: "pi.html".into(), manifest,
            pages: 0, idle_since: std::time::Instant::now() - LINGER - Duration::from_secs(1),
        });
        let get = |path: &str, host: &str| {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            write!(s, "GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).unwrap();
            out
        };
        let ok = get("/pi/PITOK/pi.html", &format!("127.0.0.1:{port}"));
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("registerPropertyInspector") && ok.contains("\"PITOK\""), "{ok}");
        assert!(get("/pi/PITOK/pi.html", "evil.example").starts_with("HTTP/1.1 404"));
        assert!(get("/pi/PITOK/../secret", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 404"));
        assert!(get("/pi/NOPE/pi.html", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 404"));
        assert!(get("/pi/OLDTOK/pi.html", &format!("127.0.0.1:{port}")).starts_with("HTTP/1.1 404"), "it expired");
        assert!(!pi_sessions().lock().unwrap().contains_key("OLDTOK"), "and is gone");

        // The plugin registers, then the page connects and saves global settings.
        let mut plugin = connect(port);
        plugin.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOK2"}).to_string())).unwrap();
        assert_eq!(read(&mut plugin)["event"], "deviceDidConnect");
        let mut page = connect(port);
        page.send(Message::text(json!({"event": "registerPropertyInspector", "uuid": "PITOK"}).to_string())).unwrap();
        page.send(Message::text(json!({"event": "setGlobalSettings", "context": "PITOK", "payload": {"client_id": "42"}}).to_string())).unwrap();
        page.send(Message::text(json!({"event": "sendToPlugin", "context": "settings", "action": "x.act", "payload": {"hello": 1}}).to_string())).unwrap();
        let mut seen = Vec::new();
        while seen.len() < 2 {
            let v = read(&mut plugin);
            if v["event"] == "didReceiveGlobalSettings" || v["event"] == "sendToPlugin" {
                seen.push(v);
            }
        }
        assert!(seen.iter().any(|v| v["payload"]["settings"]["client_id"] == "42"));
        assert!(seen.iter().any(|v| v["event"] == "sendToPlugin" && v["payload"]["hello"] == 1));
        assert_eq!(pi_sessions().lock().unwrap()["PITOK"].pages, 1, "an open page keeps its address working");
        drop(page);
        let closed = std::time::Instant::now();
        while pi_sessions().lock().unwrap()["PITOK"].pages > 0 {
            assert!(closed.elapsed() < Duration::from_secs(10), "the page's end isn't noticed");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_session_that_ends_late_leaves_the_one_that_replaced_it() {
        let (old, new) = (channel().0, channel().0);
        ctrl().lock().unwrap().insert("oa-late".into(), (1, old));
        ctrl().lock().unwrap().insert("oa-late".into(), (2, new));
        forget_session("oa-late", 1);
        assert_eq!(ctrl().lock().unwrap().get("oa-late").map(|(gen, _)| *gen), Some(2));
        forget_session("oa-late", 2);
        assert!(!ctrl().lock().unwrap().contains_key("oa-late"));
    }

    #[test]
    fn app_launch_and_exit_events() {
        let port = port().unwrap();
        let (host_tx, host_rx) = channel::<Cmd>();
        let (fx_tx, _fx_rx) = channel();
        pending().lock().unwrap().insert("TOK3".into(), Bridge { plugin: "oa-mon".into(), gen: 1, host_rx, host_tx, data_dir: std::env::temp_dir(), dir: std::env::temp_dir(), actions: HashMap::new(), monitor: vec!["Discord.exe".into()], sink: Sink::Chan(fx_tx) });
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOK3"}).to_string())).unwrap();
        let tx = loop {
            if let Some((_, t)) = ctrl().lock().unwrap().get("oa-mon").cloned() { break t; }
            std::thread::sleep(Duration::from_millis(10));
        };
        let set = |names: &[&str]| tx.send(Ctrl::Apps(names.iter().map(|n| n.to_string()).collect())).unwrap();
        let until = |ws: &mut WebSocket<_>, want: &str| loop {
            let v = read(ws);
            if v["event"] == want { return v; }
        };
        set(&[]); // the first report only learns what is running
        set(&["discord", "other"]);
        assert_eq!(until(&mut ws, "applicationDidLaunch")["payload"]["application"], "Discord.exe");
        set(&["other"]);
        assert_eq!(until(&mut ws, "applicationDidTerminate")["payload"]["application"], "Discord.exe");
    }

    #[test]
    fn a_plugin_hears_what_is_on_screen_and_still_reaches_what_is_not() {
        let port = port().unwrap();
        let (host_tx, effects) = bridge("TOKV", "Keypad");
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOKV"}).to_string())).unwrap();
        assert_eq!(read(&mut ws)["event"], "deviceDidConnect");
        // Placed but on no screen: nothing appears, yet what the plugin does to it is kept.
        host_tx.send(Cmd::Sync(vec![inst("a"), inst("b")])).unwrap();
        host_tx.send(visible(&["b"])).unwrap();
        assert_eq!(appeared(&mut ws)["context"], "b");
        ws.send(Message::text(json!({"event": "showOk", "context": "a"}).to_string())).unwrap();
        assert_eq!(effects.recv_timeout(Duration::from_secs(5)).unwrap(), ("a".into(), Effect::Flash(Flash::Ok)));
        host_tx.send(visible(&["a"])).unwrap();
        let gone = read(&mut ws);
        assert_eq!((gone["event"].as_str(), gone["context"].as_str()), (Some("willDisappear"), Some("b")));
        assert_eq!(appeared(&mut ws)["context"], "a");
        // A press from where it is not shown: it appears for the press only.
        host_tx.send(Cmd::Press { instance_id: "b".into(), trigger: "press".into(), ticks: 1 }).unwrap();
        assert_eq!(appeared(&mut ws)["context"], "b");
        let events: Vec<String> = (0..3).map(|_| read(&mut ws)["event"].as_str().unwrap().to_owned()).collect();
        assert_eq!(events, ["keyDown", "keyUp", "willDisappear"]);
    }

    #[test]
    fn a_dial_press_is_held_until_released_and_a_strip_tap_is_a_touch() {
        let port = port().unwrap();
        let (host_tx, _effects) = bridge("TOKH", "Encoder");
        let mut ws = connect(port);
        ws.send(Message::text(json!({"event": "registerPlugin", "uuid": "TOKH"}).to_string())).unwrap();
        assert_eq!(read(&mut ws)["event"], "deviceDidConnect");
        place(&host_tx, &["i1"]);
        appeared(&mut ws);
        let send = |t: &str| host_tx.send(Cmd::Press { instance_id: "i1".into(), trigger: t.into(), ticks: 2 }).unwrap();
        send("down");
        assert_eq!(read(&mut ws)["event"], "dialDown");
        send("right");
        assert_eq!(read(&mut ws)["payload"]["pressed"], true);
        send("up");
        assert_eq!(read(&mut ws)["event"], "dialUp");
        send("left");
        assert_eq!(read(&mut ws)["payload"]["pressed"], false);
        send("tap");
        let tap = read(&mut ws);
        assert_eq!((tap["event"].as_str(), tap["payload"]["hold"].as_bool()), (Some("touchTap"), Some(false)));
    }
}
