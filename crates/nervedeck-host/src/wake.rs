//! Wake-on-LAN is the phone's feature: on every connect it asks for this PC's adapters
//! (`power_info`) and keeps them, so it can send a magic packet when the PC is off. This PC
//! only says where to send it; whether the PC wakes is up to its own setup (BIOS, OS, cable).

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
use serde::Serialize;

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Adapter {
    pub iface: String,
    pub mac: String,
    pub ipv4: String,
    pub prefix: u8,
    pub broadcast: String,
    /// `Some(false)` Wi-Fi (can't wake from sleep or off on almost any PC), `None` unknown.
    pub wired: Option<bool>,
}

/// Physical adapters with an IPv4 address, wired first.
pub fn adapters() -> Vec<Adapter> {
    let Ok(list) = NetworkInterface::show() else { return Vec::new() };
    #[cfg(target_os = "macos")]
    let wifi = nervedeck_core::macos::wifi_devices();
    let mut out: Vec<Adapter> = Vec::new();
    for nic in list {
        if nic.internal || virtual_name(&nic.name) {
            continue;
        }
        let Some(mac) = nic.mac_addr.as_deref().and_then(normalize_mac) else { continue };
        let Some((ip, mask, broadcast)) = nic.addr.iter().find_map(|a| match a {
            Addr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_link_local() => Some((v4.ip, v4.netmask, v4.broadcast)),
            _ => None,
        }) else {
            continue;
        };
        let prefix = mask.map_or(24, |m| u32::from(m).count_ones() as u8);
        let broadcast = broadcast.unwrap_or_else(|| broadcast_of(ip, prefix));
        #[cfg(target_os = "linux")]
        let wired = {
            let wired = nervedeck_core::linux::adapter_is_wired(&nic.name);
            if wired.is_none() {
                continue; // a bridge / tunnel / container interface
            }
            wired
        };
        #[cfg(target_os = "macos")]
        let wired = Some(!wifi.contains(&nic.name));
        #[cfg(target_os = "windows")]
        let wired = windows_wired(&nic.name);
        if out.iter().any(|a| a.mac == mac) {
            continue; // one adapter with several addresses
        }
        out.push(Adapter { iface: nic.name, mac, ipv4: ip.to_string(), prefix, broadcast: broadcast.to_string(), wired });
    }
    out.sort_by_key(|a| a.wired != Some(true));
    out
}

/// `aa:bb:cc:dd:ee:ff` (lower case) for a real hardware address; None for all-zero ones.
fn normalize_mac(mac: &str) -> Option<String> {
    let bytes: Vec<u8> = mac.split([':', '-']).map(|b| u8::from_str_radix(b, 16)).collect::<Result<_, _>>().ok()?;
    if bytes.len() != 6 || bytes.iter().all(|b| *b == 0) {
        return None;
    }
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"))
}

fn broadcast_of(ip: std::net::Ipv4Addr, prefix: u8) -> std::net::Ipv4Addr {
    let host_bits = if prefix >= 32 { 0 } else { u32::MAX >> prefix };
    std::net::Ipv4Addr::from(u32::from(ip) | host_bits)
}

/// Virtual adapters by name (Hyper-V, VPNs, VMs, containers) — never the one to wake.
fn virtual_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["vethernet", "virtualbox", "vmware", "vmnet", "docker", "veth", "virbr", "br-", "tailscale", "zerotier", "wg", "tun", "tap", "utun", "bluetooth", "loopback", "awdl", "llw", "bridge", "anpi", "ap1"]
        .iter()
        .any(|v| n.starts_with(v) || n.contains(&format!(" {v}")) || n.contains(&format!("({v}")))
}

#[cfg(target_os = "windows")]
fn windows_wired(name: &str) -> Option<bool> {
    let n = name.to_ascii_lowercase();
    if n.contains("wi-fi") || n.contains("wifi") || n.contains("wireless") || n.contains("wlan") {
        Some(false)
    } else if n.contains("ethernet") {
        Some(true)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs_and_broadcasts() {
        assert_eq!(normalize_mac("AA-BB-CC-00-11-22").as_deref(), Some("aa:bb:cc:00:11:22"));
        assert_eq!(normalize_mac("00:00:00:00:00:00"), None);
        assert_eq!(normalize_mac("nope"), None);
        assert_eq!(broadcast_of("192.168.0.11".parse().unwrap(), 24).to_string(), "192.168.0.255");
        assert_eq!(broadcast_of("10.1.2.3".parse().unwrap(), 8).to_string(), "10.255.255.255");
    }

    #[test]
    fn virtual_adapters_are_skipped() {
        for n in ["vEthernet (WSL)", "docker0", "virbr0", "br-1234", "tailscale0", "wg0", "utun3", "VirtualBox Host-Only Network"] {
            assert!(virtual_name(n), "{n}");
        }
        for n in ["eno1", "eth0", "enp3s0", "wlan0", "en0", "Ethernet", "Wi-Fi"] {
            assert!(!virtual_name(n), "{n}");
        }
    }

    #[test]
    #[ignore = "reads this machine's adapters"]
    fn print_adapters() {
        println!("{:#?}", adapters());
    }
}
