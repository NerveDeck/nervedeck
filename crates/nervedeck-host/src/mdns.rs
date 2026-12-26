//! The phone remote's mDNS / DNS-SD advert: `_nervedeck._tcp` on every network interface, so a
//! phone finds this PC with a standard browse on any network that carries multicast (home Wi-Fi or
//! Ethernet, any subnet size; overlays that pass multicast, such as ZeroTier or Hamachi). Overlays
//! that don't (Tailscale, plain WireGuard) are covered by the addresses this PC sends the phone
//! (`reach.rs`) and by typing an address on the phone. TXT `id` is the gateway id the phone keys
//! this PC by; the phone still asks `/discover` at the address it found, as with any other.
//! It runs exactly while the gateway does, and advertises nothing that `/discover` doesn't answer.

use std::sync::Mutex;

use log::{info, warn};
use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};

pub const SERVICE: &str = "_nervedeck._tcp.local.";

static DAEMON: Mutex<Option<ServiceDaemon>> = Mutex::new(None);

/// Advertise the gateway on `port` (replacing any earlier advert).
pub fn start(port: u16) {
    stop();
    let id = crate::control_gateway::gateway_id();
    match advertise(port, id) {
        Ok(daemon) => {
            info!("mDNS: advertising {SERVICE} on port {port}");
            *DAEMON.lock().unwrap() = Some(daemon);
        }
        Err(e) => warn!("mDNS: could not advertise the phone remote ({e}); phones can still find this PC by address"),
    }
}

fn advertise(port: u16, id: &str) -> Result<ServiceDaemon, mdns_sd::Error> {
    let daemon = ServiceDaemon::new()?;
    // A phone is never on this PC's loopback.
    daemon.disable_interface(vec![IfKind::LoopbackV4, IfKind::LoopbackV6])?;
    let instance = format!("nervedeck-{id}");
    let host = format!("nervedeck-{id}.local.");
    let props = [("id", id), ("ws_path", "/ws"), ("secure", "1")];
    // No fixed address: each interface answers with its own (enable_addr_auto).
    let info = ServiceInfo::new(SERVICE, &instance, &host, "", port, &props[..])?.enable_addr_auto();
    daemon.register(info)?;
    Ok(daemon)
}

/// Stop advertising (the gateway stopped).
pub fn stop() {
    if let Some(daemon) = DAEMON.lock().unwrap().take() {
        let _ = daemon.shutdown();
    }
}
