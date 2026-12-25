//! The companion hub: app-side companions (a Photoshop panel, a Blender add-on, a browser
//! extension…) overlay one loopback WebSocket here, and the hub relays them to the plugin they name.
//! Plugins never open ports. Contract: `nervedeck_protocol::companion` (layer 2) and the
//! `companion_*` events and host calls (layer 1, feature `companion_hub`).
//!
//! Who may connect (threat model: `docs/LOCAL_APIS_THREAT_MODEL.md`):
//! - loopback only, and the `Host` header must name loopback on the hub's port (DNS rebinding);
//! - a web page is refused: an `Origin` must be a browser-extension origin, or absent (native
//!   companions send none);
//! - a native companion must present the token from the discovery file (readable by this user
//!   only); an extension origin may connect without it, as the browser companion does today;
//! - the named plugin must be running and subscribed to `companion_connected`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        State,
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use futures_util::{SinkExt, StreamExt};
use nervedeck_protocol::companion::{
    self as c, ActionResult, CompanionInfo, CompanionMsg, HubMsg, Link, LinkEvent, LinkGone, LinkRequest,
};
use nervedeck_protocol::events;
use log::{info, warn};
use serde_json::Value;
use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

/// How long a new socket has to send `hello`.
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
/// `companion_request` timeouts: the default and the cap.
#[allow(dead_code)]
const REQUEST_TIMEOUT_DEFAULT_MS: u64 = 5_000;
#[allow(dead_code)]
const REQUEST_TIMEOUT_MAX_MS: u64 = 30_000;
/// Links one plugin may hold at once.
const MAX_LINKS_PER_PLUGIN: usize = 16;
/// The largest frame a companion may send.
const MAX_FRAME_BYTES: usize = 1 << 20;

/// Where the hub delivers to plugins. The app's side is the plugin host; tests use a fake.
pub trait PluginSide: Send + Sync + 'static {
    /// The plugin is running and subscribed to `companion_connected`.
    fn accepts(&self, plugin: &str) -> bool;
    /// Send one host event to one plugin.
    fn event(&self, plugin: &str, event: &str, payload: Value);
}

struct LinkEntry {
    plugin: String,
    info: Link,
    /// Frames to this link's socket.
    tx: UnboundedSender<HubMsg>,
    /// Which socket holds the link (a reconnect replaces it).
    conn: u64,
    /// Connection order, for "the most recent link".
    seq: u64,
}

struct Pending {
    link: String,
    tx: mpsc::Sender<ActionResult>,
}

pub struct Hub {
    token: String,
    host_version: String,
    side: Arc<dyn PluginSide>,
    links: Mutex<HashMap<String, LinkEntry>>,
    pending: Mutex<HashMap<String, Pending>>,
    next: AtomicU64,
}

impl Hub {
    pub fn new(token: String, host_version: String, side: Arc<dyn PluginSide>) -> Arc<Hub> {
        Arc::new(Hub {
            token,
            host_version,
            side,
            links: Default::default(),
            pending: Default::default(),
            next: AtomicU64::new(1),
        })
    }

    fn next_id(&self) -> u64 {
        self.next.fetch_add(1, Ordering::Relaxed)
    }

    /// Why `hello` is refused, or `Ok`.
    fn admit(&self, hello: &CompanionInfo, from_extension: bool) -> Result<(), String> {
        if hello.protocol != c::COMPANION_PROTOCOL {
            return Err(format!(
                "companion protocol {} is not supported (this NerveDeck speaks {})",
                hello.protocol,
                c::COMPANION_PROTOCOL
            ));
        }
        if hello.plugin.is_empty() || hello.instance.is_empty() || hello.app.is_empty() {
            return Err("hello needs plugin, instance and app".into());
        }
        match hello.token.as_deref() {
            Some(t) if constant_time_eq(t.as_bytes(), self.token.as_bytes()) => {}
            Some(_) => return Err("wrong token".into()),
            None if from_extension => {}
            None => return Err("a token is required (read it from the discovery file)".into()),
        }
        if !self.side.accepts(&hello.plugin) {
            return Err(format!("the NerveDeck plugin \"{}\" is not running or does not accept companions", hello.plugin));
        }
        let links = self.links.lock().unwrap();
        let held = links.values().filter(|l| l.plugin == hello.plugin && l.info.instance != hello.instance).count();
        if held >= MAX_LINKS_PER_PLUGIN {
            return Err(format!("too many companions for \"{}\"", hello.plugin));
        }
        Ok(())
    }

    /// Add a link for an admitted `hello`; a link with the same plugin and instance is replaced.
    fn register(&self, hello: &CompanionInfo, tx: UnboundedSender<HubMsg>) -> (String, u64) {
        let conn = self.next_id();
        let mut links = self.links.lock().unwrap();
        let replaced: Option<String> = links
            .iter()
            .find(|(_, l)| l.plugin == hello.plugin && l.info.instance == hello.instance)
            .map(|(id, _)| id.clone());
        let id = replaced.clone().unwrap_or_else(|| format!("{}-{}", slug(&hello.app), self.next_id()));
        let info = Link {
            link: id.clone(),
            instance: hello.instance.clone(),
            app: hello.app.clone(),
            app_version: hello.app_version.clone(),
            name: hello.name.clone(),
            version: hello.version.clone(),
            features: hello.features.clone(),
        };
        links.insert(id.clone(), LinkEntry { plugin: hello.plugin.clone(), info: info.clone(), tx, conn, seq: conn });
        drop(links);
        // The old socket's requests can't be answered any more.
        if let Some(old) = &replaced {
            self.fail_pending_for(old, "the companion reconnected");
        }
        self.side.event(&hello.plugin, events::COMPANION_CONNECTED, serde_json::to_value(info).unwrap());
        (id, conn)
    }

    /// Remove a link when its socket closes (unless a newer socket took it over).
    fn unregister(&self, link: &str, conn: u64) {
        let gone = {
            let mut links = self.links.lock().unwrap();
            match links.get(link) {
                Some(l) if l.conn == conn => links.remove(link),
                _ => None,
            }
        };
        if let Some(l) = gone {
            self.fail_pending_for(link, "the companion disconnected");
            let payload = serde_json::to_value(LinkGone { link: link.to_string() }).unwrap();
            self.side.event(&l.plugin, events::COMPANION_DISCONNECTED, payload);
        }
    }

    fn fail_pending_for(&self, link: &str, why: &str) {
        let mut pending = self.pending.lock().unwrap();
        let ids: Vec<String> = pending.iter().filter(|(_, p)| p.link == link).map(|(id, _)| id.clone()).collect();
        for id in ids {
            if let Some(p) = pending.remove(&id) {
                let _ = p.tx.send(ActionResult { id, ok: false, error: Some(why.into()), ..Default::default() });
            }
        }
    }

    /// The links of `plugin`, oldest first.
    pub fn links_for(&self, plugin: &str) -> Vec<Link> {
        let links = self.links.lock().unwrap();
        let mut v: Vec<&LinkEntry> = links.values().filter(|l| l.plugin == plugin).collect();
        v.sort_by_key(|l| l.seq);
        v.into_iter().map(|l| l.info.clone()).collect()
    }

    /// DORMANT until the companion extension of the contract lands (plans/OPENACTION_MIGRATION_PLAN.md §5): no Stream Deck
    /// plugin can call it today, the tests drive it. A plugin's `companion_request`: send the action and wait for the companion's answer. Blocks
    /// the calling thread (host calls run on their own thread).
    #[allow(dead_code)]
    pub fn request(&self, plugin: &str, req: LinkRequest) -> Result<ActionResult, String> {
        if req.action.is_empty() {
            return Err("companion_request needs an action".into());
        }
        let (link, tx) = {
            let links = self.links.lock().unwrap();
            let entry = match &req.link {
                Some(id) => links.get(id).filter(|l| l.plugin == plugin),
                None => links.values().filter(|l| l.plugin == plugin).max_by_key(|l| l.seq),
            };
            match entry {
                Some(l) => (l.info.link.clone(), l.tx.clone()),
                None if req.link.is_some() => return Err("that companion is not connected".into()),
                None => return Err("no companion is connected".into()),
            }
        };
        let id = self.next_id().to_string();
        let (answer_tx, answer_rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id.clone(), Pending { link: link.clone(), tx: answer_tx });
        if tx.send(HubMsg::Request { id: id.clone(), action: req.action, params: req.params }).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("the companion disconnected".into());
        }
        let wait = req.timeout_ms.unwrap_or(REQUEST_TIMEOUT_DEFAULT_MS).clamp(1, REQUEST_TIMEOUT_MAX_MS);
        match answer_rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(answer) => Ok(answer),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(format!("the companion did not answer within {} ms", wait))
            }
        }
    }

    /// A `response` from `link`: answer the request, if it was sent to that link.
    fn on_response(&self, link: &str, r: ActionResult) {
        let mut pending = self.pending.lock().unwrap();
        match pending.get(&r.id) {
            Some(p) if p.link == link => {
                let p = pending.remove(&r.id).unwrap();
                let _ = p.tx.send(r);
            }
            _ => {} // late, unknown or another link's id: ignored
        }
    }

    fn on_event(&self, link: &str, event: String, payload: Value) {
        let plugin = match self.links.lock().unwrap().get(link) {
            Some(l) => l.plugin.clone(),
            None => return,
        };
        let payload = serde_json::to_value(LinkEvent { link: link.to_string(), event, payload }).unwrap();
        self.side.event(&plugin, events::COMPANION_EVENT, payload);
    }
}

/// `app` as a link id prefix: lowercase letters, digits and `-`.
fn slug(app: &str) -> String {
    let s: String = app
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' })
        .take(24)
        .collect();
    if s.is_empty() { "companion".into() } else { s }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Whether the upgrade may proceed: `Ok(true)` for an extension origin, `Ok(false)` for a native
/// companion (no `Origin`), `Err` otherwise.
fn check_headers(headers: &HeaderMap, port: u16) -> Result<bool, &'static str> {
    let host = headers.get("host").and_then(|h| h.to_str().ok()).unwrap_or("");
    let loopback = [format!("127.0.0.1:{port}"), format!("localhost:{port}"), format!("[::1]:{port}")];
    if !loopback.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        return Err("Host must be loopback on the hub's port");
    }
    match headers.get("origin").map(|o| o.to_str().unwrap_or("")) {
        None => Ok(false),
        Some(o) if ["chrome-extension://", "moz-extension://", "safari-web-extension://"].iter().any(|p| o.starts_with(p)) => Ok(true),
        Some(_) => Err("web pages may not connect"),
    }
}

#[derive(Clone)]
struct HubState {
    hub: Arc<Hub>,
    port: u16,
}

/// The hub's HTTP routes: only the WebSocket path.
fn router(hub: Arc<Hub>, port: u16) -> Router {
    Router::new().route(c::WS_PATH, get(upgrade)).with_state(HubState { hub, port })
}

async fn upgrade(State(st): State<HubState>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    match check_headers(&headers, st.port) {
        Ok(from_extension) => ws
            .max_message_size(MAX_FRAME_BYTES)
            .on_upgrade(move |socket| run_link(socket, st.hub, from_extension))
            .into_response(),
        Err(why) => {
            warn!("Companion hub refused a connection: {why}");
            (StatusCode::FORBIDDEN, why).into_response()
        }
    }
}

fn text(msg: &HubMsg) -> Message {
    Message::Text(serde_json::to_string(msg).expect("serializes").into())
}

async fn run_link(mut socket: WebSocket, hub: Arc<Hub>, from_extension: bool) {
    // 1. hello
    let hello = match tokio::time::timeout(HELLO_TIMEOUT, socket.recv()).await {
        Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<CompanionMsg>(&t) {
            Ok(CompanionMsg::Hello(h)) => h,
            _ => {
                let _ = socket.send(text(&HubMsg::Refused { reason: "the first frame must be hello".into() })).await;
                return;
            }
        },
        _ => return,
    };
    if let Err(reason) = hub.admit(&hello, from_extension) {
        info!("Companion {} for '{}' refused: {reason}", hello.app, hello.plugin);
        let _ = socket.send(text(&HubMsg::Refused { reason })).await;
        return;
    }
    let (tx, mut rx) = unbounded_channel::<HubMsg>();
    let (link, conn) = hub.register(&hello, tx);
    info!("Companion {} ({}) linked to '{}' as {link}", hello.app, hello.instance, hello.plugin);
    let ready = HubMsg::Ready { protocol: c::COMPANION_PROTOCOL, link: link.clone(), host_version: hub.host_version.clone() };
    let (mut sink, mut stream) = socket.split();
    if sink.send(text(&ready)).await.is_err() {
        hub.unregister(&link, conn);
        return;
    }

    // 2. relay until either side goes away, or the companion is silent too long.
    let silent = Duration::from_secs(c::SILENT_DROP_SECS);
    loop {
        tokio::select! {
            out = rx.recv() => match out {
                Some(m) => if sink.send(text(&m)).await.is_err() { break },
                None => break, // replaced by a newer socket
            },
            inbound = tokio::time::timeout(silent, stream.next()) => match inbound {
                Err(_) => { info!("Companion link {link} silent for {}s; dropped", silent.as_secs()); break }
                Ok(None) | Ok(Some(Err(_))) | Ok(Some(Ok(Message::Close(_)))) => break,
                Ok(Some(Ok(Message::Text(t)))) => match serde_json::from_str::<CompanionMsg>(&t) {
                    Ok(CompanionMsg::Ping) => if sink.send(text(&HubMsg::Pong)).await.is_err() { break },
                    Ok(CompanionMsg::Response(r)) => hub.on_response(&link, r),
                    Ok(CompanionMsg::Event { event, payload }) => hub.on_event(&link, event, payload),
                    Ok(CompanionMsg::Hello(_)) | Ok(CompanionMsg::Unknown) => {}
                    Err(e) => warn!("Companion link {link}: not a companion frame ({e})"),
                },
                Ok(Some(Ok(_))) => {} // binary, ping/pong control frames
            },
        }
    }
    hub.unregister(&link, conn);
    info!("Companion link {link} closed");
}

/// Bind the first free port of the hub's range on loopback. A test setup takes any port outside it:
/// the range belongs to the installed app, whose companions try every port of it.
fn bind() -> Option<std::net::TcpListener> {
    if nervedeck_core::config::is_test_home() {
        return std::net::TcpListener::bind(("127.0.0.1", 0)).ok();
    }
    (0..c::PORT_RANGE).find_map(|i| std::net::TcpListener::bind(("127.0.0.1", c::DEFAULT_PORT + i)).ok())
}

fn new_token() -> String {
    let mut bytes = [0u8; 24];
    getrandom::getrandom(&mut bytes).expect("OS randomness");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Write the discovery file so only this user can read it.
fn write_discovery(dir: &std::path::Path, d: &c::Discovery) -> std::io::Result<()> {
    let path = dir.join(c::DISCOVERY_FILE);
    let body = serde_json::to_string_pretty(d).expect("serializes");
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(&path);
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
        f.write_all(body.as_bytes())
    }
    // Windows: the data folder is in the user's profile, which other users can't read.
    #[cfg(not(unix))]
    std::fs::write(&path, body)
}

/// Start the hub on its own thread; returns it once bound, or `None` (logged) when no port of the
/// range was free.
pub fn start(side: Arc<dyn PluginSide>, data_dir: &std::path::Path, host_version: &str) -> Option<Arc<Hub>> {
    let Some(listener) = bind() else {
        warn!("Companion hub: ports {}-{} are all taken; companions can't connect", c::DEFAULT_PORT, c::DEFAULT_PORT + c::PORT_RANGE - 1);
        return None;
    };
    let port = listener.local_addr().ok()?.port();
    let hub = Hub::new(new_token(), host_version.to_string(), side);
    let discovery = c::Discovery { protocol: c::COMPANION_PROTOCOL, port, path: c::WS_PATH.into(), token: hub.token.clone() };
    if let Err(e) = write_discovery(data_dir, &discovery) {
        warn!("Companion hub: could not write the discovery file: {e}");
    }
    info!("Companion hub on 127.0.0.1:{port}{}", c::WS_PATH);
    let served = hub.clone();
    std::thread::Builder::new()
        .name("nervedeck-companion-hub".into())
        .spawn(move || {
            let Some(rt) = crate::service_runtime("nervedeck-companion-hub") else { return };
            rt.block_on(async move {
                let listener = match listener.set_nonblocking(true).and_then(|()| tokio::net::TcpListener::from_std(listener)) {
                    Ok(l) => l,
                    Err(e) => return warn!("Companion hub: listener failed: {e}"),
                };
                if let Err(e) = axum::serve(listener, router(served, port)).await {
                    warn!("Companion hub stopped: {e}");
                }
            });
        })
        .ok()?;
    Some(hub)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message as WsMessage};

    #[derive(Default)]
    struct FakeSide {
        accepting: Vec<String>,
        events: Mutex<Vec<(String, String, Value)>>,
    }

    impl PluginSide for FakeSide {
        fn accepts(&self, plugin: &str) -> bool {
            self.accepting.iter().any(|p| p == plugin)
        }
        fn event(&self, plugin: &str, event: &str, payload: Value) {
            self.events.lock().unwrap().push((plugin.into(), event.into(), payload));
        }
    }

    fn hello(plugin: &str, instance: &str, token: Option<&str>) -> CompanionInfo {
        CompanionInfo {
            protocol: c::COMPANION_PROTOCOL,
            plugin: plugin.into(),
            instance: instance.into(),
            app: "Photo Shop".into(),
            app_version: None,
            name: None,
            version: None,
            features: vec![],
            token: token.map(String::from),
        }
    }

    fn hub_with(accepting: &[&str]) -> (Arc<Hub>, Arc<FakeSide>) {
        let side = Arc::new(FakeSide { accepting: accepting.iter().map(|s| s.to_string()).collect(), ..Default::default() });
        (Hub::new("secret".into(), "1.0".into(), side.clone()), side)
    }

    #[test]
    fn hello_is_admitted_only_with_the_token_or_from_an_extension_and_for_a_listening_plugin() {
        let (hub, _) = hub_with(&["photoshop"]);
        assert!(hub.admit(&hello("photoshop", "i", Some("secret")), false).is_ok());
        assert_eq!(hub.admit(&hello("photoshop", "i", Some("nope")), false), Err("wrong token".into()));
        assert!(hub.admit(&hello("photoshop", "i", Some("nope")), true).is_err(), "a wrong token fails even from an extension");
        assert!(hub.admit(&hello("photoshop", "i", None), false).unwrap_err().contains("token is required"));
        assert!(hub.admit(&hello("photoshop", "i", None), true).is_ok());
        assert!(hub.admit(&hello("blender", "i", Some("secret")), false).unwrap_err().contains("not running"));
        let mut old = hello("photoshop", "i", Some("secret"));
        old.protocol = 99;
        assert!(hub.admit(&old, false).unwrap_err().contains("protocol 99"));
    }

    #[test]
    fn headers_refuse_web_pages_and_foreign_hosts() {
        let h = |pairs: &[(&str, &str)]| {
            let mut m = HeaderMap::new();
            for (k, v) in pairs {
                m.insert(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), v.parse().unwrap());
            }
            check_headers(&m, 32150)
        };
        assert_eq!(h(&[("host", "127.0.0.1:32150")]), Ok(false));
        assert_eq!(h(&[("host", "localhost:32150"), ("origin", "chrome-extension://abc")]), Ok(true));
        assert_eq!(h(&[("host", "[::1]:32150"), ("origin", "moz-extension://x")]), Ok(true));
        assert!(h(&[("host", "127.0.0.1:32150"), ("origin", "https://evil.example")]).is_err());
        assert!(h(&[("host", "127.0.0.1:32150"), ("origin", "null")]).is_err());
        assert!(h(&[("host", "evil.example:32150")]).is_err(), "DNS rebinding");
        assert!(h(&[("host", "127.0.0.1:8080")]).is_err());
        assert!(h(&[]).is_err());
    }

    #[test]
    fn links_are_per_plugin_replaced_on_reconnect_and_announced() {
        let (hub, side) = hub_with(&["photoshop", "blender"]);
        let (tx1, _rx1) = unbounded_channel();
        let (l1, c1) = hub.register(&hello("photoshop", "a", None), tx1);
        assert!(l1.starts_with("photo-shop-"), "{l1}");
        let (tx2, _rx2) = unbounded_channel();
        let (l2, c2) = hub.register(&hello("photoshop", "a", None), tx2);
        assert_eq!(l1, l2, "same instance keeps its link id");
        hub.unregister(&l1, c1);
        assert_eq!(hub.links_for("photoshop").len(), 1, "the old socket closing does not drop the new link");
        let (tx3, _rx3) = unbounded_channel();
        hub.register(&hello("blender", "b", None), tx3);
        assert_eq!(hub.links_for("photoshop").len(), 1);
        assert_eq!(hub.links_for("blender").len(), 1);
        hub.unregister(&l2, c2);
        assert!(hub.links_for("photoshop").is_empty());
        let names: Vec<String> = side.events.lock().unwrap().iter().map(|(p, e, _)| format!("{p}:{e}")).collect();
        assert_eq!(
            names,
            [
                "photoshop:companion_connected",
                "photoshop:companion_connected",
                "blender:companion_connected",
                "photoshop:companion_disconnected"
            ]
        );
    }

    #[test]
    fn a_plugin_cannot_reach_another_plugins_link_and_answers_must_come_from_the_link_asked() {
        let (hub, _) = hub_with(&["photoshop", "blender"]);
        let (tx, mut rx) = unbounded_channel();
        let (link, _) = hub.register(&hello("photoshop", "a", None), tx);
        let req = |link: Option<&str>| LinkRequest { link: link.map(String::from), action: "x".into(), params: Value::Null, timeout_ms: Some(200) };
        assert_eq!(hub.request("blender", req(Some(&link))).unwrap_err(), "that companion is not connected");
        assert_eq!(hub.request("blender", req(None)).unwrap_err(), "no companion is connected");

        // Answer from the right link, on another thread, as the socket task would.
        let hub2 = hub.clone();
        let link2 = link.clone();
        let t = std::thread::spawn(move || hub2.request("photoshop", req(Some(&link2))));
        let HubMsg::Request { id, .. } = rx.blocking_recv().unwrap() else { panic!() };
        hub.on_response("someone-else", ActionResult { id: id.clone(), ok: true, ..Default::default() });
        hub.on_response(&link, ActionResult { id: id.clone(), ok: true, result: Some(Value::from(7)), ..Default::default() });
        let answer = t.join().unwrap().unwrap();
        assert_eq!((answer.ok, answer.result), (true, Some(Value::from(7))));

        // No answer: a timeout, and the pending entry is gone.
        assert!(hub.request("photoshop", req(None)).unwrap_err().contains("did not answer"));
        assert!(hub.pending.lock().unwrap().is_empty());
    }

    /// The whole path over a real socket: handshake, refusal, ping, request/response, event, close.
    #[test]
    fn end_to_end_over_a_websocket() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (hub, side) = hub_with(&["photoshop"]);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let app = router(hub.clone(), port);
            tokio::spawn(async move { axum::serve(listener, app).await });
            let url = format!("ws://127.0.0.1:{port}{}", c::WS_PATH);

            // A web page is refused at the upgrade.
            let mut req = url.as_str().into_client_request().unwrap();
            req.headers_mut().insert("origin", "https://evil.example".parse().unwrap());
            assert!(tokio_tungstenite::connect_async(req).await.is_err());

            // A wrong token gets `refused`.
            let (mut ws, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
            let bad = CompanionMsg::Hello(hello("photoshop", "a", Some("nope")));
            ws.send(WsMessage::text(serde_json::to_string(&bad).unwrap())).await.unwrap();
            let reply: HubMsg = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
            assert_eq!(reply, HubMsg::Refused { reason: "wrong token".into() });

            // The right token: ready, pong, a request answered, an event relayed.
            let (mut ws, _) = tokio_tungstenite::connect_async(url.as_str()).await.unwrap();
            let good = CompanionMsg::Hello(hello("photoshop", "a", Some("secret")));
            ws.send(WsMessage::text(serde_json::to_string(&good).unwrap())).await.unwrap();
            let HubMsg::Ready { link, .. } = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap() else {
                panic!("expected ready")
            };
            ws.send(WsMessage::text(r#"{"type":"ping"}"#)).await.unwrap();
            assert_eq!(ws.next().await.unwrap().unwrap().to_text().unwrap(), r#"{"type":"pong"}"#);

            let hub2 = hub.clone();
            let asked = tokio::task::spawn_blocking(move || {
                hub2.request("photoshop", LinkRequest { link: None, action: "set-tool".into(), params: serde_json::json!({"tool": "brush"}), timeout_ms: Some(5000) })
            });
            let HubMsg::Request { id, action, params } = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap() else {
                panic!("expected request")
            };
            assert_eq!((action.as_str(), params), ("set-tool", serde_json::json!({"tool": "brush"})));
            let resp = CompanionMsg::Response(ActionResult { id, ok: true, result: Some(serde_json::json!("done")), ..Default::default() });
            ws.send(WsMessage::text(serde_json::to_string(&resp).unwrap())).await.unwrap();
            assert_eq!(asked.await.unwrap().unwrap().result, Some(serde_json::json!("done")));

            ws.send(WsMessage::text(r#"{"type":"event","event":"tool_changed","payload":{"tool":"eraser"}}"#)).await.unwrap();
            ws.close(None).await.unwrap();
            for _ in 0..50 {
                if hub.links_for("photoshop").is_empty() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(hub.links_for("photoshop").is_empty(), "the link goes when the socket closes");
            let got: Vec<(String, Value)> = side.events.lock().unwrap().iter().map(|(_, e, p)| (e.clone(), p.clone())).collect();
            assert_eq!(got[0].0, "companion_connected");
            assert_eq!(got[1], ("companion_event".into(), serde_json::json!({"link": link, "event": "tool_changed", "payload": {"tool": "eraser"}})));
            assert_eq!(got[2], ("companion_disconnected".into(), serde_json::json!({"link": link})));
        });
    }

    /// The real TypeScript client (`nervedeck-sdk/typescript/companion`) against this hub, when the SDK
    /// repo sits next to this one and Node (22.6+) is installed; skipped otherwise.
    #[test]
    fn the_typescript_client_talks_to_the_hub() {
        let client = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../nervedeck-sdk/typescript/companion/src/index.ts");
        let node_ok = std::process::Command::new("node").arg("--version").output().is_ok_and(|o| o.status.success());
        // The SDK's TypeScript workspace must be built (`cd nervedeck-sdk/typescript && npm ci && npm run build`).
        let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../nervedeck-sdk/typescript/node_modules/@nervedeck/protocol/dist/index.js").is_file();
        if !client.exists() || !node_ok || !built {
            eprintln!("skipped: node, {} or the built SDK TypeScript workspace missing", client.display());
            return;
        }
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (hub, side) = hub_with(&["photoshop"]);
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let app = router(hub.clone(), port);
            tokio::spawn(async move { axum::serve(listener, app).await });

            let dir = std::env::temp_dir().join(format!("nervedeck-ts-client-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let script = dir.join("companion.ts");
            // `file:///C:/…` on Windows (canonicalize adds a `\\?\\` prefix there), `file:///home/…` elsewhere.
            let path = client.canonicalize().unwrap().display().to_string().replace('\\', "/");
            let path = path.trim_start_matches("//?/");
            let url = if path.starts_with('/') { format!("file://{path}") } else { format!("file:///{path}") };
            std::fs::write(
                &script,
                format!(
                    r#"import {{ Companion, Unsupported }} from "{url}";
const c = new Companion({{
  plugin: "photoshop", instance: "ts-1", app: "photoshop", token: "secret", ports: [{port}],
  onStatus: (s) => {{ if (s.state === "connected") c.emit("tool_changed", {{ tool: "eraser" }}); }},
}})
  .action("echo", (p) => p)
  .action("no-api", () => {{ throw new Unsupported(); }})
  .start();
setTimeout(() => {{ c.stop(); process.exit(0); }}, 4000);
"#
                ),
            )
            .unwrap();
            let mut child = tokio::process::Command::new("node")
                .arg("--experimental-strip-types")
                .arg("--no-warnings")
                .arg(&script)
                .kill_on_drop(true)
                .spawn()
                .unwrap();

            // Wait for the link.
            let mut linked = false;
            for _ in 0..150 {
                if !hub.links_for("photoshop").is_empty() {
                    linked = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(linked, "the TypeScript client never linked");
            let h = hub.clone();
            let echo = tokio::task::spawn_blocking(move || {
                let r = |action: &str| LinkRequest { link: None, action: action.into(), params: serde_json::json!({"n": 1}), timeout_ms: Some(3000) };
                (h.request("photoshop", r("echo")), h.request("photoshop", r("no-api")), h.request("photoshop", r("missing")))
            })
            .await
            .unwrap();
            assert_eq!(echo.0.unwrap().result, Some(serde_json::json!({"n": 1})));
            assert!(echo.1.unwrap().unsupported);
            assert!(echo.2.unwrap().unsupported, "unregistered actions answer unsupported");
            for _ in 0..50 {
                if side.events.lock().unwrap().iter().any(|(_, e, _)| e == "companion_event") {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let events = side.events.lock().unwrap().clone();
            assert!(
                events.iter().any(|(_, e, p)| e == "companion_event" && p["payload"] == serde_json::json!({"tool": "eraser"})),
                "{events:?}"
            );
            let _ = child.kill().await;
            std::fs::remove_dir_all(&dir).ok();
        });
    }

    #[test]
    fn the_discovery_file_is_private() {
        let dir = std::env::temp_dir().join(format!("nervedeck-hub-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let d = c::Discovery { protocol: 1, port: 32150, path: c::WS_PATH.into(), token: new_token() };
        write_discovery(&dir, &d).unwrap();
        write_discovery(&dir, &d).unwrap(); // rewritten on every start
        let back: c::Discovery = serde_json::from_str(&std::fs::read_to_string(dir.join(c::DISCOVERY_FILE)).unwrap()).unwrap();
        assert_eq!(back, d);
        assert_eq!(d.token.len(), 48);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join(c::DISCOVERY_FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&dir).ok();
    }
}
