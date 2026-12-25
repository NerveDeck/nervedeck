//! The external control API (layer 3, `nervedeck_protocol::control`): a local program opens a
//! menu, runs an item the user placed, lists profiles and plugins and follows events. Off by
//! default (`controlApi.enabled` in settings); see `docs/LOCAL_APIS_THREAT_MODEL.md`.
//!
//! Transport: newline-delimited JSON over a Unix socket (macOS, Linux; folder `0700`, socket
//! `0600`) or a named pipe that refuses remote clients (Windows). Never TCP. The first line must be
//! `hello` with the token from `control-token` in the data folder (`0600`, new on every start).
//!
//! A client that says `hello.assistant` acts for an AI assistant (`nervedeck-app mcp`, see
//! `mcp.rs`): it sees, opens and runs only profiles the user opened to assistants
//! (`"assistant": true` in the profile). Settings can turn the API off while running: it then
//! refuses new connections and answers every request with an error.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nervedeck_protocol::control::{self as ctl, commands, ClientMsg, ItemSummary, ListItems, PluginSummary, ProfileSummary, RunItem, ServerMsg, Subscribe};
use nervedeck_protocol::OpenOverlay;
use log::{info, warn};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest line a client may send.
const MAX_LINE: u64 = 64 * 1024;
/// `open_overlay` at most once per this long (all clients together).
const OPEN_OVERLAY_EVERY: Duration = Duration::from_secs(3);
/// `run_item` at most this many per second (all clients together).
const RUN_ITEM_PER_SEC: usize = 10;

/// What the API acts on. The app's side is [`AppBackend`]; tests use a fake.
pub trait ControlBackend: Send + Sync + 'static {
    fn open_overlay(&self, profile_id: Option<String>) -> Result<bool, String>;
    fn close_overlay(&self);
    fn run_item(&self, item: RunItem) -> Result<(), String>;
    fn profiles(&self) -> Vec<ProfileSummary>;
    fn plugins(&self) -> Vec<PluginSummary>;
    /// Every item on a profile, folders' items included (folders themselves too).
    fn items(&self, profile_id: &str) -> Result<Vec<ItemSummary>, String>;
}

/// Who is calling, from `hello`.
struct Caller {
    name: String,
    /// Acts for an AI assistant: limited to profiles opened to assistants.
    assistant: bool,
}

const OFF: &str = "NerveDeck's control API is off (Settings > Automation)";

struct Subscriber {
    conn: u64,
    events: HashSet<String>,
    tx: UnboundedSender<ServerMsg>,
}

pub struct ControlApi {
    token: String,
    host_version: String,
    backend: Arc<dyn ControlBackend>,
    subscribers: Mutex<Vec<Subscriber>>,
    next: AtomicU64,
    last_open: Mutex<Option<Instant>>,
    recent_runs: Mutex<Vec<Instant>>,
    enabled: AtomicBool,
}

impl ControlApi {
    pub fn new(token: String, host_version: String, backend: Arc<dyn ControlBackend>) -> Arc<ControlApi> {
        Arc::new(ControlApi {
            token,
            host_version,
            backend,
            subscribers: Default::default(),
            next: AtomicU64::new(1),
            last_open: Default::default(),
            recent_runs: Default::default(),
            enabled: AtomicBool::new(true),
        })
    }

    /// Settings turned the API on or off while NerveDeck runs.
    pub fn set_enabled(&self, on: bool) {
        if self.enabled.swap(on, Ordering::SeqCst) != on {
            info!("Control API {}", if on { "on" } else { "off" });
        }
    }

    pub fn enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// An assistant may act only on profiles the user opened to assistants.
    fn assistant_may(&self, caller: &Caller, profile_id: &str) -> Result<(), String> {
        if !caller.assistant {
            return Ok(());
        }
        match self.backend.profiles().into_iter().find(|p| p.id == profile_id) {
            Some(p) if p.assistant => Ok(()),
            Some(p) => Err(format!("profile \"{}\" is not open to AI assistants (turn on \"AI assistants\" in its properties)", p.name)),
            None => Err(format!("no profile \"{profile_id}\"")),
        }
    }

    /// Send a host event to the connections subscribed to it.
    pub fn publish(&self, event: &str, payload: &Value) {
        let mut subs = self.subscribers.lock().unwrap();
        subs.retain(|s| {
            !s.events.contains(event) || s.tx.send(ServerMsg::Event { event: event.into(), payload: payload.clone() }).is_ok()
        });
    }

    fn hello_ok(&self, msg: &ClientMsg) -> Result<Caller, String> {
        if !self.enabled() {
            return Err(OFF.into());
        }
        match msg {
            ClientMsg::Hello { protocol, token, client, assistant } => {
                if *protocol != ctl::CONTROL_PROTOCOL {
                    return Err(format!("control protocol {protocol} is not supported (this NerveDeck speaks {})", ctl::CONTROL_PROTOCOL));
                }
                let t = token.trim().as_bytes();
                let ok = t.len() == self.token.len() && t.iter().zip(self.token.as_bytes()).fold(0u8, |a, (x, y)| a | (x ^ y)) == 0;
                if !ok {
                    return Err("wrong token".into());
                }
                Ok(Caller { name: client.clone().unwrap_or_else(|| "unnamed client".into()), assistant: *assistant })
            }
            _ => Err("the first line must be hello".into()),
        }
    }

    /// Run one command (blocking; called off the async runtime).
    fn run(&self, conn: u64, caller: &Caller, cmd: &str, params: Value, tx: &UnboundedSender<ServerMsg>) -> Result<Value, String> {
        info!("Control API ({}{}): {cmd} {params}", caller.name, if caller.assistant { ", AI assistant" } else { "" });
        if !self.enabled() {
            return Err(OFF.into());
        }
        match cmd {
            commands::OPEN_OVERLAY => {
                let p: OpenOverlay = serde_json::from_value(params).map_err(|e| format!("open_overlay: bad params ({e})"))?;
                if caller.assistant {
                    let id = p.profile_id.as_deref().ok_or("open_overlay: an AI assistant must name a profile_id")?;
                    self.assistant_may(caller, id)?;
                }
                {
                    let mut last = self.last_open.lock().unwrap();
                    if last.is_some_and(|t| t.elapsed() < OPEN_OVERLAY_EVERY) {
                        return Err(format!("open_overlay refused: at most once every {} s", OPEN_OVERLAY_EVERY.as_secs()));
                    }
                    *last = Some(Instant::now());
                }
                self.backend.open_overlay(p.profile_id).map(Value::Bool)
            }
            commands::CLOSE_OVERLAY => {
                self.backend.close_overlay();
                Ok(Value::Null)
            }
            commands::RUN_ITEM => {
                let p: RunItem = serde_json::from_value(params).map_err(|e| format!("run_item: bad params ({e})"))?;
                self.assistant_may(caller, &p.profile_id)?;
                {
                    let mut runs = self.recent_runs.lock().unwrap();
                    runs.retain(|t| t.elapsed() < Duration::from_secs(1));
                    if runs.len() >= RUN_ITEM_PER_SEC {
                        return Err(format!("run_item refused: at most {RUN_ITEM_PER_SEC} per second"));
                    }
                    runs.push(Instant::now());
                }
                self.backend.run_item(p).map(|_| Value::Null)
            }
            commands::LIST_PROFILES => {
                let mut list = self.backend.profiles();
                if caller.assistant {
                    list.retain(|p| p.assistant);
                }
                Ok(serde_json::to_value(list).unwrap())
            }
            commands::LIST_ITEMS => {
                let p: ListItems = serde_json::from_value(params).map_err(|e| format!("list_items: bad params ({e})"))?;
                self.assistant_may(caller, &p.profile_id)?;
                Ok(serde_json::to_value(self.backend.items(&p.profile_id)?).unwrap())
            }
            commands::LIST_PLUGINS => Ok(serde_json::to_value(self.backend.plugins()).unwrap()),
            commands::SUBSCRIBE => {
                let p: Subscribe = serde_json::from_value(params).map_err(|e| format!("subscribe: bad params ({e})"))?;
                let allowed = [nervedeck_protocol::events::OVERLAY_OPENED, nervedeck_protocol::events::OVERLAY_CLOSED, nervedeck_protocol::events::PROFILES_CHANGED];
                if let Some(bad) = p.events.iter().find(|e| !allowed.contains(&e.as_str())) {
                    return Err(format!("unknown event \"{bad}\" (known: {})", allowed.join(", ")));
                }
                let mut subs = self.subscribers.lock().unwrap();
                subs.retain(|s| s.conn != conn);
                if !p.events.is_empty() {
                    subs.push(Subscriber { conn, events: p.events.into_iter().collect(), tx: tx.clone() });
                }
                Ok(Value::Null)
            }
            other => Err(format!("unknown command \"{other}\"")),
        }
    }

    /// Serve one connection until it closes.
    pub async fn serve<S: AsyncRead + AsyncWrite + Send + 'static>(self: Arc<Self>, stream: S) {
        let conn = self.next.fetch_add(1, Ordering::Relaxed);
        let (read, mut write) = tokio::io::split(stream);
        let mut reader = BufReader::new(read);
        let line = match tokio::time::timeout(HELLO_TIMEOUT, read_line(&mut reader)).await {
            Ok(Ok(Some(l))) => l,
            _ => return,
        };
        let caller = match serde_json::from_str::<ClientMsg>(&line).map_err(|e| e.to_string()).and_then(|m| self.hello_ok(&m)) {
            Ok(c) => Arc::new(c),
            Err(reason) => {
                warn!("Control API refused a connection: {reason}");
                let _ = write_msg(&mut write, &ServerMsg::Refused { reason }).await;
                return;
            }
        };
        let client = caller.name.clone();
        info!("Control API: {client} connected{}", if caller.assistant { " (AI assistant)" } else { "" });
        let ready = ServerMsg::Ready {
            protocol: ctl::CONTROL_PROTOCOL,
            host_version: self.host_version.clone(),
            commands: commands::ALL.iter().map(|c| c.to_string()).collect(),
        };
        if write_msg(&mut write, &ready).await.is_err() {
            return;
        }
        // One writer: responses and events.
        let (tx, mut rx) = unbounded_channel::<ServerMsg>();
        let writer = tokio::spawn(async move {
            while let Some(m) = rx.recv().await {
                if write_msg(&mut write, &m).await.is_err() {
                    break;
                }
            }
        });
        loop {
            let line = match read_line(&mut reader).await {
                Ok(Some(l)) => l,
                Ok(None) => break,
                Err(e) => {
                    warn!("Control API ({client}): {e}");
                    break;
                }
            };
            match serde_json::from_str::<ClientMsg>(&line) {
                Ok(ClientMsg::Request { id, cmd, params }) => {
                    let (api, tx2, caller2) = (self.clone(), tx.clone(), caller.clone());
                    tokio::task::spawn_blocking(move || {
                        let out = api.run(conn, &caller2, &cmd, params, &tx2);
                        let msg = match out {
                            Ok(result) => ServerMsg::Response { id, ok: true, result: Some(result), error: None },
                            Err(error) => ServerMsg::Response { id, ok: false, result: None, error: Some(error) },
                        };
                        let _ = tx2.send(msg);
                    });
                }
                Ok(_) => {} // a second hello, or a line type from a newer client
                Err(e) => {
                    let _ = tx.send(ServerMsg::Response { id: String::new(), ok: false, result: None, error: Some(format!("not a control line: {e}")) });
                }
            }
        }
        self.subscribers.lock().unwrap().retain(|s| s.conn != conn);
        drop(tx);
        let _ = writer.await;
        info!("Control API: {client} disconnected");
    }
}

/// One line without its newline; `None` at end of stream; an error for a line over `MAX_LINE`.
async fn read_line<R: AsyncRead + Unpin>(reader: &mut BufReader<R>) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    let n = reader.take(MAX_LINE + 1).read_until(b'\n', &mut buf).await?;
    if n == 0 {
        return Ok(None);
    }
    if buf.last() != Some(&b'\n') && n as u64 > MAX_LINE {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "line too long"));
    }
    while matches!(buf.last(), Some(b'\n' | b'\r')) {
        buf.pop();
    }
    String::from_utf8(buf).map(Some).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

async fn write_msg<W: AsyncWrite + Unpin>(w: &mut W, m: &ServerMsg) -> std::io::Result<()> {
    let mut line = serde_json::to_string(m).expect("serializes");
    line.push('\n');
    w.write_all(line.as_bytes()).await?;
    w.flush().await
}

// ── The app's backend ───────────────────────────────────────────────────────

pub struct AppBackend(pub tauri::AppHandle);

impl ControlBackend for AppBackend {
    fn open_overlay(&self, profile_id: Option<String>) -> Result<bool, String> {
        crate::menu::open(&self.0, profile_id)
    }
    fn close_overlay(&self) {
        crate::menu::close(&self.0);
    }
    fn run_item(&self, item: RunItem) -> Result<(), String> {
        // A value turns a dial that many ticks; without one the item is pressed.
        let ticks = item.value.map(f64::round).filter(|t| *t != 0.0);
        let trigger = ticks.map_or("press", |t| if t < 0.0 { "left" } else { "right" });
        crate::cmd_actions::execute_slice_impl(item.profile_id, item.item_id, trigger.to_owned(), ticks.map(f64::abs), self.0.clone())
    }
    fn profiles(&self) -> Vec<ProfileSummary> {
        use tauri::Manager;
        let doc = self.0.state::<crate::ProfileStore>().snapshot();
        // What a menu opens when no rule matches.
        let default = crate::menu::default_profile(&doc);
        nervedeck_core::deck::deck_index(&doc)["profiles"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let id = p["id"].as_str()?.to_owned();
                Some(ProfileSummary {
                    name: p["name"].as_str().unwrap_or(&id).to_owned(),
                    default: default.as_deref() == Some(&id),
                    assistant: p["assistant"] == Value::Bool(true),
                    id,
                })
            })
            .collect()
    }
    fn plugins(&self) -> Vec<PluginSummary> {
        use tauri::Manager;
        self.0.state::<Arc<crate::plugins::PluginManager>>().summaries()
    }
    fn items(&self, profile_id: &str) -> Result<Vec<ItemSummary>, String> {
        use tauri::Manager;
        let doc = self.0.state::<crate::ProfileStore>().snapshot();
        let profile = nervedeck_core::deck_view::profile_by_id(&doc, profile_id).ok_or_else(|| format!("no profile with id \"{profile_id}\""))?;
        let mut out = Vec::new();
        item_summaries(&profile["slices"], None, &mut out);
        Ok(out)
    }
}

/// Flatten a profile's items; a folder's carry its label. What nothing runs (an empty place, Back, the
/// slot around some dials) is not an item.
fn item_summaries(items: &Value, folder: Option<&str>, out: &mut Vec<ItemSummary>) {
    for it in items.as_array().into_iter().flatten() {
        let Some(id) = it["id"].as_str() else { continue };
        let kind = &it["kind"];
        let kind_name = kind["type"].as_str().unwrap_or("key").to_owned();
        match kind_name.as_str() {
            "empty" | "back" => continue,
            "dial_slot" => {
                item_summaries(&kind["slices"], folder, out);
                continue;
            }
            _ => {}
        }
        let label = it["label"].as_str().filter(|l| !l.trim().is_empty()).unwrap_or(id).to_owned();
        let slider = kind_name == "dial";
        out.push(ItemSummary {
            id: id.to_owned(),
            label: label.clone(),
            plugin: kind["plugin"].as_str().map(str::to_owned),
            folder: folder.map(str::to_owned),
            min: kind["min"].as_f64().filter(|_| slider),
            max: kind["max"].as_f64().filter(|_| slider),
            unit: kind["unit"].as_str().filter(|u| slider && !u.is_empty()).map(str::to_owned),
            kind: kind_name,
        });
        if kind["slices"].is_array() {
            let path = match folder {
                Some(f) => format!("{f} / {label}"),
                None => label,
            };
            item_summaries(&kind["slices"], Some(&path), out);
        }
    }
}

// ── Listeners ───────────────────────────────────────────────────────────────

fn new_token() -> String {
    let mut bytes = [0u8; 24];
    getrandom::getrandom(&mut bytes).expect("OS randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write the token file so only this user can read it.
fn write_token(dir: &std::path::Path, token: &str) -> std::io::Result<()> {
    let path = dir.join(ctl::TOKEN_FILE);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(&path);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        f.write_all(token.as_bytes())
    }
    #[cfg(not(unix))]
    std::fs::write(&path, token)
}

#[cfg(unix)]
pub fn socket_path() -> std::path::PathBuf {
    nervedeck_core::config::socket_dir().join(ctl::UNIX_SOCKET)
}

#[cfg(unix)]
async fn listen(api: Arc<ControlApi>, path: std::path::PathBuf) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    info!("Control API on {}", path.display());
    loop {
        let (stream, _) = listener.accept().await?;
        tokio::spawn(api.clone().serve(stream));
    }
}

#[cfg(windows)]
pub fn pipe_name() -> String {
    let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
    let user: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
    format!("{}{user}{}", ctl::PIPE_PREFIX, nervedeck_core::config::instance_suffix())
}

#[cfg(windows)]
async fn listen(api: Arc<ControlApi>, name: String) -> std::io::Result<()> {
    use tokio::net::windows::named_pipe::ServerOptions;
    let mut server = ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).create(&name)?;
    info!("Control API on {name}");
    loop {
        server.connect().await?;
        let connected = server;
        server = ServerOptions::new().reject_remote_clients(true).create(&name)?;
        tokio::spawn(api.clone().serve(connected));
    }
}

/// `controlApi.enabled` from settings.
pub fn enabled_in(settings: &Value) -> bool {
    settings["controlApi"]["enabled"] == Value::Bool(true)
}

/// Settings changed: turn a running API on or off, or start it the first time it is turned on.
/// Only once the services run (terms accepted); until then `start_services` reads it.
pub fn apply_settings(app: &tauri::AppHandle, settings: &Value) {
    use tauri::Manager;
    let on = enabled_in(settings);
    if let Some(api) = app.try_state::<Arc<ControlApi>>() {
        api.set_enabled(on);
        return;
    }
    if !on || !crate::services_started() {
        return;
    }
    let Ok(dir) = nervedeck_core::config::config_dir() else { return };
    let backend = Arc::new(AppBackend(app.clone()));
    if let Some(api) = start(backend, &dir, env!("CARGO_PKG_VERSION"), settings) {
        app.manage(api);
    }
}

/// Start the API on its own thread when `controlApi.enabled` is set. Returns it for `publish`.
pub fn start(backend: Arc<dyn ControlBackend>, data_dir: &std::path::Path, host_version: &str, settings: &Value) -> Option<Arc<ControlApi>> {
    if !enabled_in(settings) {
        info!("Control API off (settings: controlApi.enabled)");
        return None;
    }
    let token = new_token();
    if let Err(e) = write_token(data_dir, &token) {
        warn!("Control API: could not write the token file, not starting: {e}");
        return None;
    }
    let api = ControlApi::new(token, host_version.to_string(), backend);
    let served = api.clone();
    std::thread::Builder::new()
        .name("nervedeck-control-api".into())
        .spawn(move || {
            let Some(rt) = crate::service_runtime("nervedeck-control-api") else { return };
            #[cfg(unix)]
            let where_ = socket_path();
            #[cfg(windows)]
            let where_ = pipe_name();
            if let Err(e) = rt.block_on(listen(served, where_)) {
                warn!("Control API stopped: {e}");
            }
        })
        .ok()?;
    Some(api)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeBackend {
        log: Mutex<Vec<String>>,
    }

    impl ControlBackend for FakeBackend {
        fn open_overlay(&self, profile_id: Option<String>) -> Result<bool, String> {
            self.log.lock().unwrap().push(format!("open {profile_id:?}"));
            Ok(true)
        }
        fn close_overlay(&self) {
            self.log.lock().unwrap().push("close".into());
        }
        fn run_item(&self, item: RunItem) -> Result<(), String> {
            if item.item_id == "missing" {
                return Err("no such item".into());
            }
            self.log.lock().unwrap().push(format!("run {}/{} {:?}", item.profile_id, item.item_id, item.value));
            Ok(())
        }
        fn profiles(&self) -> Vec<ProfileSummary> {
            vec![
                ProfileSummary { id: "default".into(), name: "Default".into(), default: true, assistant: false },
                ProfileSummary { id: "stream".into(), name: "Stream".into(), default: false, assistant: true },
            ]
        }
        fn plugins(&self) -> Vec<PluginSummary> {
            vec![PluginSummary { id: "obs".into(), name: "OBS".into(), version: Some("1".into()), status: "running".into() }]
        }
        fn items(&self, profile_id: &str) -> Result<Vec<ItemSummary>, String> {
            let mut out = vec![];
            item_summaries(&serde_json::json!([{ "id": "mute", "label": profile_id, "kind": { "type": "key" } }]), None, &mut out);
            Ok(out)
        }
    }

    /// A client over an in-memory duplex pipe: send lines, read lines.
    struct Client {
        w: tokio::io::WriteHalf<tokio::io::DuplexStream>,
        r: BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    }

    impl Client {
        fn connect(api: &Arc<ControlApi>) -> Client {
            let (ours, theirs) = tokio::io::duplex(1 << 16);
            tokio::spawn(api.clone().serve(theirs));
            let (r, w) = tokio::io::split(ours);
            Client { w, r: BufReader::new(r) }
        }
        async fn send(&mut self, v: Value) {
            self.w.write_all(format!("{v}\n").as_bytes()).await.unwrap();
        }
        async fn recv(&mut self) -> Value {
            let line = tokio::time::timeout(Duration::from_secs(5), read_line(&mut self.r)).await.unwrap().unwrap().expect("closed");
            serde_json::from_str(&line).unwrap()
        }
        async fn closed(&mut self) -> bool {
            matches!(tokio::time::timeout(Duration::from_secs(5), read_line(&mut self.r)).await, Ok(Ok(None)) | Ok(Err(_)))
        }
    }

    fn api() -> (Arc<ControlApi>, Arc<FakeBackend>) {
        let backend = Arc::new(FakeBackend::default());
        (ControlApi::new("tok".into(), "9.9".into(), backend.clone()), backend)
    }

    async fn ready(api: &Arc<ControlApi>) -> Client {
        let mut c = Client::connect(api);
        c.send(serde_json::json!({"type": "hello", "protocol": 1, "token": "tok", "client": "test"})).await;
        assert_eq!(c.recv().await["type"], "ready");
        c
    }

    #[tokio::test]
    async fn the_token_is_required() {
        let (api, _) = api();
        let mut c = Client::connect(&api);
        c.send(serde_json::json!({"type": "hello", "protocol": 1, "token": "nope"})).await;
        assert_eq!(c.recv().await, serde_json::json!({"type": "refused", "reason": "wrong token"}));
        assert!(c.closed().await);

        let mut c = Client::connect(&api);
        c.send(serde_json::json!({"type": "request", "id": "1", "cmd": "close_overlay"})).await;
        assert_eq!(c.recv().await["reason"], "the first line must be hello");

        let mut c = Client::connect(&api);
        c.send(serde_json::json!({"type": "hello", "protocol": 2, "token": "tok"})).await;
        assert!(c.recv().await["reason"].as_str().unwrap().contains("protocol 2"));
    }

    #[tokio::test]
    async fn commands_run_and_answer() {
        let (api, backend) = api();
        let mut c = ready(&api).await;
        c.send(serde_json::json!({"type": "request", "id": "1", "cmd": "list_profiles", "params": {}})).await;
        assert_eq!(
            c.recv().await["result"],
            serde_json::json!([{"id": "default", "name": "Default", "default": true}, {"id": "stream", "name": "Stream", "default": false, "assistant": true}])
        );
        c.send(serde_json::json!({"type": "request", "id": "2", "cmd": "list_plugins"})).await;
        assert_eq!(c.recv().await["result"][0]["status"], "running");
        c.send(serde_json::json!({"type": "request", "id": "3", "cmd": "open_overlay", "params": {"profile_id": "default"}})).await;
        assert_eq!(c.recv().await, serde_json::json!({"type": "response", "id": "3", "ok": true, "result": true}));
        c.send(serde_json::json!({"type": "request", "id": "4", "cmd": "open_overlay", "params": {}})).await;
        assert!(c.recv().await["error"].as_str().unwrap().contains("at most once"), "rate limited");
        c.send(serde_json::json!({"type": "request", "id": "5", "cmd": "run_item", "params": {"profile_id": "default", "item_id": "vol", "value": 40}})).await;
        assert_eq!(c.recv().await["ok"], true);
        c.send(serde_json::json!({"type": "request", "id": "6", "cmd": "run_item", "params": {"profile_id": "default", "item_id": "missing"}})).await;
        assert_eq!(c.recv().await["error"], "no such item");
        c.send(serde_json::json!({"type": "request", "id": "7", "cmd": "send_keys", "params": {"keys": "ctrl+alt+del"}})).await;
        assert_eq!(c.recv().await["error"], "unknown command \"send_keys\"", "nothing outside the allow-list");
        c.send(serde_json::json!({"type": "request", "id": "8", "cmd": "close_overlay"})).await;
        assert_eq!(c.recv().await["ok"], true);
        assert_eq!(*backend.log.lock().unwrap(), ["open Some(\"default\")", "run default/vol Some(40.0)", "close"]);
    }

    #[tokio::test]
    async fn run_item_is_rate_limited() {
        let (api, _) = api();
        let mut c = ready(&api).await;
        let mut refused = 0;
        for i in 0..(RUN_ITEM_PER_SEC + 3) {
            c.send(serde_json::json!({"type": "request", "id": i.to_string(), "cmd": "run_item", "params": {"profile_id": "p", "item_id": "x"}})).await;
            if c.recv().await["ok"] == false {
                refused += 1;
            }
        }
        assert_eq!(refused, 3);
    }

    #[tokio::test]
    async fn subscribed_events_reach_only_subscribers() {
        let (api, _) = api();
        let mut a = ready(&api).await;
        let mut b = ready(&api).await;
        a.send(serde_json::json!({"type": "request", "id": "s", "cmd": "subscribe", "params": {"events": ["overlay_opened"]}})).await;
        assert_eq!(a.recv().await["ok"], true);
        b.send(serde_json::json!({"type": "request", "id": "s", "cmd": "subscribe", "params": {"events": ["companion_event"]}})).await;
        assert!(b.recv().await["error"].as_str().unwrap().contains("unknown event"), "only host events");
        api.publish("overlay_closed", &serde_json::json!({}));
        api.publish("overlay_opened", &serde_json::json!({"profile_id": "default"}));
        assert_eq!(a.recv().await, serde_json::json!({"type": "event", "event": "overlay_opened", "payload": {"profile_id": "default"}}));
        // b gets nothing: its next line is the answer to its next request.
        b.send(serde_json::json!({"type": "request", "id": "x", "cmd": "close_overlay"})).await;
        assert_eq!(b.recv().await["id"], "x");
    }

    #[tokio::test]
    async fn a_huge_line_closes_the_connection() {
        let (api, _) = api();
        let mut c = ready(&api).await;
        let big = "x".repeat(MAX_LINE as usize + 10);
        c.w.write_all(big.as_bytes()).await.unwrap();
        assert!(c.closed().await);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_unix_socket_and_token_file_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nervedeck-ctl-{}", std::process::id()));
        let sock = dir.join("nervedeck").join(ctl::UNIX_SOCKET);
        let (api, _) = api();
        tokio::spawn(listen(api.clone(), sock.clone()));
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&sock), 0o600);
        assert_eq!(mode(sock.parent().unwrap()), 0o700);
        // A real connection over the socket.
        let stream = tokio::net::UnixStream::connect(&sock).await.unwrap();
        let (r, mut w) = tokio::io::split(stream);
        let mut r = BufReader::new(r);
        w.write_all(b"{\"type\":\"hello\",\"protocol\":1,\"token\":\"tok\"}\n").await.unwrap();
        let line = read_line(&mut r).await.unwrap().unwrap();
        assert!(line.contains("\"ready\""), "{line}");

        write_token(&dir, "abc").unwrap();
        assert_eq!(mode(&dir.join(ctl::TOKEN_FILE)), 0o600);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn an_assistant_sees_and_runs_only_profiles_opened_to_it() {
        let (api, backend) = api();
        let mut c = Client::connect(&api);
        c.send(serde_json::json!({"type": "hello", "protocol": 1, "token": "tok", "client": "nervedeck-mcp", "assistant": true})).await;
        assert_eq!(c.recv().await["type"], "ready");
        c.send(serde_json::json!({"type": "request", "id": "1", "cmd": "list_profiles"})).await;
        let ids: Vec<Value> = c.recv().await["result"].as_array().unwrap().iter().map(|p| p["id"].clone()).collect();
        assert_eq!(ids, ["stream"]);
        for (id, cmd, params) in [
            ("2", "run_item", serde_json::json!({"profile_id": "default", "item_id": "x"})),
            ("3", "list_items", serde_json::json!({"profile_id": "default"})),
            ("4", "open_overlay", serde_json::json!({"profile_id": "default"})),
        ] {
            c.send(serde_json::json!({"type": "request", "id": id, "cmd": cmd, "params": params})).await;
            let r = c.recv().await;
            assert!(r["error"].as_str().unwrap().contains("not open to AI assistants"), "{cmd}: {r}");
        }
        c.send(serde_json::json!({"type": "request", "id": "5", "cmd": "open_overlay", "params": {}})).await;
        assert!(c.recv().await["error"].as_str().unwrap().contains("must name a profile_id"));
        c.send(serde_json::json!({"type": "request", "id": "6", "cmd": "list_items", "params": {"profile_id": "stream"}})).await;
        assert_eq!(c.recv().await["result"], serde_json::json!([{"id": "mute", "label": "stream", "kind": "key"}]));
        c.send(serde_json::json!({"type": "request", "id": "7", "cmd": "run_item", "params": {"profile_id": "stream", "item_id": "mute"}})).await;
        assert_eq!(c.recv().await["ok"], true);
        assert_eq!(*backend.log.lock().unwrap(), ["run stream/mute None"]);
    }

    #[tokio::test]
    async fn turning_it_off_refuses_connections_and_requests() {
        let (api, _) = api();
        let mut c = ready(&api).await;
        api.set_enabled(false);
        c.send(serde_json::json!({"type": "request", "id": "1", "cmd": "close_overlay"})).await;
        assert!(c.recv().await["error"].as_str().unwrap().contains("is off"));
        let mut d = Client::connect(&api);
        d.send(serde_json::json!({"type": "hello", "protocol": 1, "token": "tok"})).await;
        assert!(d.recv().await["reason"].as_str().unwrap().contains("is off"));
        api.set_enabled(true);
        ready(&api).await;
    }

    #[test]
    fn folders_flatten_with_their_path_and_dials_keep_their_range() {
        let items = serde_json::json!([
            { "id": "a", "label": "Mic", "kind": { "type": "key", "plugin": "discord" } },
            { "id": "f", "label": "Scenes", "kind": { "type": "folder", "slices": [
                { "id": "f-back", "label": "Back", "kind": { "type": "back" } },
                { "id": "b", "label": "", "kind": { "type": "key", "plugin": "obs", "min": 1 } },
                { "id": "s", "label": "Slot", "kind": { "type": "dial_slot", "slices": [
                    { "id": "c", "label": "Vol", "kind": { "type": "dial", "min": 0, "max": 200, "unit": "%" } }
                ] } },
                { "id": "f-empty", "label": "", "kind": { "type": "empty" } }
            ] } }
        ]);
        let mut out = vec![];
        item_summaries(&items, None, &mut out);
        let v = serde_json::to_value(&out).unwrap();
        assert_eq!(v, serde_json::json!([
            { "id": "a", "label": "Mic", "kind": "key", "plugin": "discord" },
            { "id": "f", "label": "Scenes", "kind": "folder" },
            { "id": "b", "label": "b", "kind": "key", "plugin": "obs", "folder": "Scenes" },
            { "id": "c", "label": "Vol", "kind": "dial", "folder": "Scenes", "min": 0.0, "max": 200.0, "unit": "%" }
        ]));
    }

    #[test]
    fn off_unless_enabled_in_settings() {
        let backend: Arc<dyn ControlBackend> = Arc::new(FakeBackend::default());
        let dir = std::env::temp_dir();
        assert!(start(backend.clone(), &dir, "1", &serde_json::json!({})).is_none());
        assert!(start(backend, &dir, "1", &serde_json::json!({"controlApi": {"enabled": "yes"}})).is_none());
    }
}
