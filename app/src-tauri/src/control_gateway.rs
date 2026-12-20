//! LAN-accessible control gateway: the app's side of the device link.
//!
//! The link itself (Noise handshake, pairing, permissions, ping/idle timers, command and event
//! routing, `/ws` and `/discover`) lives in the private `nervedeck-link-*` crates; the wire is
//! specified in `plans/DEVICE_LINK_SPEC_V1.md` and pinned by that repo's fixtures. This file is
//! what the link asks of the app ([`AppBackend`]): the paired devices (`web_clients`), the pairing
//! prompt and running a command (`crate::dispatch_command`). A phone is a deck and nothing else.
//!
//! Only the commands in `nervedeck_link_protocol::Command` and the events in its table are
//! reachable from the LAN; the host crate checks each device's permissions before calling in here.
//!
//! Theme: the PC decides the phone's theme (`get_theme`, `cmd_overlay::phone_theme`, and a `theme`
//! event per phone). Liveness: ping every 20 s, a silent phone is dropped after 60 s.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nervedeck_link_host::{Caller, Device, InputSink, LinkBackend, PairDecision, PairRequest, SessionHandle, SessionOpen};
use nervedeck_link_noise::StaticKey;
use nervedeck_link_protocol::{Command, Features};
use log::info;
use serde::Serialize;
use tauri::Emitter;
use tokio::sync::{mpsc, oneshot};

use crate::plugin_host::ControlBus;
use crate::web_clients::{self, WebClients};

/// The gateway's port unless `NERVEDECK_CONTROL_PORT` says otherwise.
const DEFAULT_PORT: u16 = 7878;

/// `lanGateway.enabled` in settings.json; on unless turned off.
pub fn enabled_in(settings: &serde_json::Value) -> bool {
    settings["lanGateway"]["enabled"] != false
}

/// Settings were saved: start or stop the gateway to match (once the services run).
pub fn apply_settings(app: &tauri::AppHandle, settings: &serde_json::Value) {
    if crate::services_started() {
        set_running(app, enabled_in(settings));
    }
}

/// Start the gateway on 0.0.0.0, or stop it (closing every connection). Idempotent.
pub fn set_running(app: &tauri::AppHandle, on: bool) {
    use tauri::Manager;
    let state = app.state::<crate::GatewayState>();
    let mut run = state.run.lock().unwrap();
    if on == run.stop.is_some() {
        return;
    }
    if !on {
        if let Some(stop) = run.stop.take() {
            let _ = stop.send(());
        }
        crate::mdns::stop();
        info!("Control gateway stopped (Settings: phone remote off)");
        return;
    }
    let port: u16 = std::env::var("NERVEDECK_CONTROL_PORT").ok().and_then(|s| s.parse().ok()).unwrap_or(DEFAULT_PORT);
    // Right after a stop, the old listener may still be closing: try for a moment.
    let mut bound = std::net::TcpListener::bind(("0.0.0.0", port));
    for _ in 0..10 {
        if bound.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        bound = std::net::TcpListener::bind(("0.0.0.0", port));
    }
    let listener = match bound {
        Ok(l) => l,
        Err(e) => {
            log::error!("Failed to bind control gateway on port {port}: {e}");
            return;
        }
    };
    let actual = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    info!("Control gateway bound on 0.0.0.0:{actual}");
    if let Ok(dir) = nervedeck_core::config::config_dir() {
        let _ = std::fs::write(dir.join("control-port.txt"), actual.to_string());
    }
    let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
    let app_handle = app.clone();
    let bus = Arc::clone(&*app.state::<ControlBus>());
    let clients = Arc::clone(&*app.state::<Arc<WebClients>>());
    let spawned = std::thread::Builder::new().name("nervedeck-control-gw".into()).spawn(move || {
        // Dropping the runtime when serve returns ends every open connection too.
        if let Some(rt) = crate::service_runtime("nervedeck-control-gw") {
            let backend: Arc<dyn LinkBackend> = Arc::new(AppBackend { app: app_handle, bus, clients });
            rt.block_on(nervedeck_link_ws::serve(listener, backend, stop_rx));
        }
    });
    match spawned {
        Ok(_) => {
            run.port = actual;
            run.stop = Some(stop_tx);
            crate::mdns::start(actual);
        }
        Err(e) => log::error!("Control gateway: could not start its thread: {e}"),
    }
}
/// Stable per machine (salted hash of the OS machine id, truncated): enough for a phone to recognise this PC on a new address.
pub(crate) fn gateway_id() -> &'static str {
    static ID: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    ID.get_or_init(|| {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(format!("{}nervedeck-gateway-v1", machine_id()));
        digest.iter().take(8).map(|b| format!("{b:02x}")).collect()
    })
}

fn machine_id() -> String {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Registry::{
            RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RRF_SUBKEY_WOW6464KEY,
        };
        let sub: Vec<u16> = "SOFTWARE\\Microsoft\\Cryptography\0".encode_utf16().collect();
        let val: Vec<u16> = "MachineGuid\0".encode_utf16().collect();
        let mut buf = [0u16; 128];
        let mut size = (buf.len() * 2) as u32;
        let rc = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                sub.as_ptr(),
                val.as_ptr(),
                RRF_RT_REG_SZ | RRF_SUBKEY_WOW6464KEY,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as _,
                &mut size,
            )
        };
        if rc == 0 {
            let n = (size as usize / 2).saturating_sub(1);
            return String::from_utf16_lossy(&buf[..n]);
        }
    }
    #[cfg(target_os = "macos")]
    if let Ok(o) = std::process::Command::new("/usr/sbin/ioreg")
        .args(["-rd1", "-c", "IOPlatformExpertDevice"])
        .output()
    {
        let text = String::from_utf8_lossy(&o.stdout);
        if let Some(line) = text.lines().find(|l| l.contains("IOPlatformUUID")) {
            return line.rsplit('"').nth(1).unwrap_or_default().to_string();
        }
    }
    // systemd's machine id (dbus' copy on systems without systemd).
    #[cfg(target_os = "linux")]
    for f in ["/etc/machine-id", "/var/lib/dbus/machine-id"] {
        if let Ok(id) = std::fs::read_to_string(f) {
            let id = id.trim();
            if !id.is_empty() {
                return id.to_string();
            }
        }
    }
    String::new()
}

/// The link's backend: what the host crate asks of this app.
struct AppBackend {
    app: tauri::AppHandle,
    bus: ControlBus,
    clients: Arc<WebClients>,
}

#[derive(Serialize, Clone)]
struct WebClientPending {
    client_id: String,
    label: String,
    addr: String,
    /// The 6-digit pairing code the phone shows too (XX pairing; none for a QR pairing).
    #[serde(skip_serializing_if = "Option::is_none")]
    code: Option<String>,
}

#[async_trait]
impl LinkBackend for AppBackend {
    fn host_name(&self) -> String {
        crate::hostname()
    }

    fn pc_id(&self) -> String {
        gateway_id().to_owned()
    }

    fn static_key(&self) -> &StaticKey {
        crate::noise_link::static_key()
    }

    /// The default route's address first, then any VPN or overlay one: a phone paired at home can
    /// still connect over Tailscale, ZeroTier, Hamachi, … later.
    fn reach_urls(&self) -> Vec<String> {
        use tauri::Manager;
        let (port, running) = self.app.try_state::<crate::GatewayState>().map_or((0, false), |gw| gw.status());
        if running { crate::reach::ws_urls(port) } else { Vec::new() }
    }

    fn device_by_key(&self, key_b64: &str) -> Option<Device> {
        web_clients::approved_by_key(key_b64).map(|c| Device { features: c.permissions(), id: c.id, label: c.label })
    }

    fn note_phone_id(&self, device_id: &str, phone_id: &str) {
        web_clients::note_phone_id(device_id, phone_id);
    }

    fn begin_pairing(&self, req: &PairRequest) -> Result<oneshot::Receiver<PairDecision>, String> {
        let rx = self.clients.register_pending(&req.client_id, &req.label, req.peer, req.code.as_deref()).map_err(str::to_owned)?;
        let _ = self.app.emit_to(
            tauri::EventTarget::labeled("main"),
            "web-client-pending",
            WebClientPending {
                client_id: req.client_id.clone(),
                label: req.label.clone(),
                addr: req.peer.to_string(),
                code: req.code.clone(),
            },
        );
        Ok(rx)
    }

    fn cancel_pairing(&self, client_id: &str) {
        self.clients.drop_pending(client_id);
    }

    fn complete_pairing(&self, client_id: &str, label: &str, phone_id: Option<&str>, key_b64: &str) -> Features {
        web_clients::add_approved(client_id, label, phone_id, key_b64)
    }

    fn session_opened(&self, open: SessionOpen) -> SessionHandle {
        let id = self.clients.next_conn_id();
        let cancel = self.clients.register_live(id, &open.device_id, open.peer, open.perms, open.out.clone(), open.out_bytes.clone());
        crate::volume_watch::update(&self.app);
        let events = self.bus.subscribe();
        crate::deck_views::set_atlas(&self.app, &open.device_id, open.icon_atlas);
        if open.push {
            crate::phone_push::session_opened(&self.app, &open.device_id, open.have.clone());
        }
        SessionHandle { id, cancel, events }
    }

    fn session_closed(&self, id: u64) {
        if let Some(device) = self.clients.unregister_live(id) {
            crate::deck_views::close(&self.app, &device);
            crate::phone_push::session_closed(&device);
        }
        crate::volume_watch::update(&self.app);
    }

    async fn command(&self, caller: &Caller, cmd: Command, params: serde_json::Value) -> Result<serde_json::Value, String> {
        log::debug!("link command {} from {}", cmd.name(), caller.device_id);
        crate::dispatch_command(cmd, params, &caller.device_id, self.app.clone()).await
    }

    async fn command_bytes(&self, caller: &Caller, cmd: Command, params: serde_json::Value) -> Result<(serde_json::Value, Vec<Vec<u8>>), String> {
        log::debug!("link command {} from {}", cmd.name(), caller.device_id);
        // The deck view: its images that the device lacks go out as frames before the answer.
        match cmd {
            Command::DeckViewOpen => {
                let dim = |k: &str| nervedeck_core::deck_view::clamp_dim(params[k].as_u64().unwrap_or(4));
                let tint = (params["tint"].as_str(), params["card_tint"].as_str());
                return crate::deck_views::open(&self.app, &caller.device_id, dim("cols"), dim("rows"), tint);
            }
            Command::DeckViewIntent => return crate::deck_views::intent(&self.app, &caller.device_id, &params).await,
            _ => {}
        }
        self.command(caller, cmd, params).await.map(|v| (v, Vec::new()))
    }

    /// A phone is a deck: it sends no mouse, keyboard or gamepad input.
    fn open_input(&self, _caller: &Caller, _out: mpsc::UnboundedSender<String>) -> Option<Box<dyn InputSink>> {
        None
    }
}
