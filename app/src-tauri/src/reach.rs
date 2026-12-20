//! Where a phone can reach the phone remote gateway, on any network: the LAN, a VPN or an overlay
//! (Tailscale, ZeroTier, Hamachi, WireGuard, …). The gateway already listens on every interface
//! (`0.0.0.0`); this only tells the phone about the addresses, in the pairing QR and, once it is
//! approved, in `host-info` (`LinkBackend::reach_urls`). The phone tells this PC apart by its id
//! (`gateway_id`), so one PC reached on two networks stays one PC. Nothing here opens the gateway
//! to the internet: an overlay's address only routes inside that overlay.

use std::net::Ipv4Addr;

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};

/// The QR stays easy to scan, and a phone tries every address at once.
const MAX: usize = 6;

/// Interfaces only this PC's own containers and VMs can reach: never useful to a phone.
fn local_only(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["docker", "br-", "veth", "virbr", "vmnet", "vboxnet", "cni", "flannel", "podman", "lxc", "lxd"]
        .iter()
        .any(|p| n.starts_with(p))
        || n.starts_with("vethernet (wsl")
        || n.starts_with("vethernet (default switch")
}

/// Every IPv4 address a phone may reach this PC at, with no ranking yet.
fn interface_ipv4() -> Vec<Ipv4Addr> {
    let Ok(list) = NetworkInterface::show() else { return Vec::new() };
    let mut out = Vec::new();
    for nic in list.iter().filter(|n| !n.internal && !local_only(&n.name)) {
        for a in &nic.addr {
            if let Addr::V4(v4) = a {
                if usable(v4.ip) && !out.contains(&v4.ip) {
                    out.push(v4.ip);
                }
            }
        }
    }
    out
}

fn usable(ip: Ipv4Addr) -> bool {
    !(ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_multicast() || ip.is_broadcast())
}

/// `lan` (the default route's address) first, then the others in interface order, at most [`MAX`].
fn ordered(lan: Option<String>, others: impl IntoIterator<Item = Ipv4Addr>) -> Vec<String> {
    let mut out: Vec<String> = lan.into_iter().collect();
    for ip in others {
        let ip = ip.to_string();
        if out.len() >= MAX {
            break;
        }
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

/// Every host (IP) the gateway can be reached at: the default route's first, then any other
/// network this PC is on (a second LAN, a VPN, an overlay).
pub fn hosts() -> Vec<String> {
    ordered(crate::cmd_system::lan_ipv4(), interface_ipv4())
}

/// `hosts()` as `http://host:port` (the config UI and the QR) or `ws://host:port/ws` (the phone).
pub fn http_urls(port: u16) -> Vec<String> {
    hosts().iter().map(|h| format!("http://{h}:{port}")).collect()
}

pub fn ws_urls(port: u16) -> Vec<String> {
    hosts().iter().map(|h| format!("ws://{h}:{port}/ws")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lan_address_comes_first_and_each_address_once() {
        let ips = ["100.90.1.2", "192.168.1.5", "25.1.2.3", "100.90.1.2"].map(|s| s.parse().unwrap());
        assert_eq!(ordered(Some("192.168.1.5".into()), ips), ["192.168.1.5", "100.90.1.2", "25.1.2.3"]);
        assert_eq!(ordered(None, ips), ["100.90.1.2", "192.168.1.5", "25.1.2.3"]);
    }

    #[test]
    fn at_most_six_addresses() {
        let ips = (1..=9).map(|n| Ipv4Addr::new(10, 0, 0, n));
        assert_eq!(ordered(Some("192.168.1.5".into()), ips).len(), MAX);
    }

    #[test]
    fn container_bridges_and_odd_addresses_are_skipped() {
        for n in ["docker0", "br-1a2b", "veth12", "virbr0", "vEthernet (WSL)", "vEthernet (Default Switch)"] {
            assert!(local_only(n), "{n}");
        }
        for n in ["eth0", "wlan0", "en0", "tailscale0", "Tailscale", "ham0", "Hamachi", "ztabcdef", "wg0", "utun4", "Ethernet"] {
            assert!(!local_only(n), "{n}");
        }
        for ip in ["127.0.0.1", "169.254.1.1", "0.0.0.0", "224.0.0.251", "255.255.255.255"] {
            assert!(!usable(ip.parse().unwrap()), "{ip}");
        }
        assert!(usable("25.1.2.3".parse().unwrap()));
    }
}
