//! HID triggers via hidapi (cross-platform): every vendor HID collection
//! (macro keys, overlays, G-keys) is read and report bits are diffed into
//! press/release events for the matcher. Keyboards and mice belong to the OS
//! input path.

use crate::matcher::Verdict;
use crate::shared::Shared;
use log::{debug, error, warn};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// HID usage pages read for spawn triggers. Generic desktop (keyboards, mice,
/// gamepads) and consumer controls (media keys, which the OS turns into key
/// events for the keyboard hook) come through OS input; digitizer/sensor/
/// battery pages are noise. Everything else, vendor pages included, is where
/// macro keys, DPI buttons and similar extras report.
fn watch_hid_page(page: u16) -> bool {
    !matches!(page, 0x01 | 0x0C | 0x0D | 0x20 | 0x84 | 0x85)
}

/// Linux: Logitech's HID++ collections (receivers, G-series mice and
/// keyboards). The kernel's hid-logitech-dj/hidpp drivers hold a request/
/// response conversation on them (battery, status), and hidraw shows every
/// message, so their bits change without any button being pressed.
#[cfg(target_os = "linux")]
fn is_message_channel(vid: u16, page: u16) -> bool {
    vid == 0x046D && matches!(page, 0xFF00 | 0xFF43 | 0xFFBC)
}
#[cfg(not(target_os = "linux"))]
fn is_message_channel(_vid: u16, _page: u16) -> bool {
    false
}

/// A report that flips more bits than this at once is a message (vendor
/// protocol traffic), not a button press; it only becomes the new baseline.
/// Linux only, where hidraw also shows driver traffic.
#[cfg(target_os = "linux")]
const MAX_CHANGED_BITS: usize = 8;
#[cfg(not(target_os = "linux"))]
const MAX_CHANGED_BITS: usize = usize::MAX;

/// How many HID collections are open right now. On macOS an open device proves
/// Input Monitoring is granted, whatever the preflight API reports.
static OPEN_DEVICES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[cfg(target_os = "macos")]
pub(crate) fn open_device_count() -> usize {
    OPEN_DEVICES.load(Ordering::Relaxed)
}

/// Opens every watched collection and re-checks for new ones every 2s; each
/// open device gets its own reader thread.
pub(crate) fn run_hid(shared: Arc<Shared>, stop: Arc<AtomicBool>) {
    let mut api = match hidapi::HidApi::new() {
        Ok(api) => api,
        Err(e) => {
            error!("hidapi init failed, HID triggers disabled: {e}");
            return;
        }
    };
    let mut readers: HashMap<CString, JoinHandle<()>> = HashMap::new();
    // Collections that refused to open (owned exclusively); not retried.
    let mut refused: Vec<CString> = Vec::new();
    let mut round = 0u32;
    while !stop.load(Ordering::Relaxed) {
        readers.retain(|_, h| !h.is_finished());
        OPEN_DEVICES.store(readers.len(), Ordering::Relaxed);
        // macOS refuses opens until Input Monitoring is granted, and the grant can
        // arrive later: forget refusals now and then so those devices get retried.
        round += 1;
        if cfg!(target_os = "macos") && round % 10 == 0 {
            refused.clear();
        }
        for info in api.device_list() {
            let path = info.path().to_owned();
            if !watch_hid_page(info.usage_page())
                || is_message_channel(info.vendor_id(), info.usage_page())
                || readers.contains_key(&path)
                || refused.contains(&path)
            {
                continue;
            }
            match info.open_device(&api) {
                Ok(dev) => {
                    let ids = (info.vendor_id(), info.product_id(), info.usage_page(), info.usage());
                    let (shared, stop) = (Arc::clone(&shared), Arc::clone(&stop));
                    match thread::Builder::new()
                        .name("nervedeck-hid-reader".into())
                        .spawn(move || read_hid(dev, ids, &shared, &stop))
                    {
                        Ok(h) => {
                            readers.insert(path, h);
                        }
                        Err(e) => warn!("failed to spawn HID reader: {e}"),
                    }
                }
                Err(e) => {
                    debug!("HID collection {path:?} not readable: {e}");
                    refused.push(path);
                }
            }
        }
        for _ in 0..20 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if let Err(e) = api.refresh_devices() {
            warn!("HID device refresh failed: {e}");
        }
    }
    for (_, h) in readers {
        let _ = h.join();
    }
}

/// Read one collection until it's unplugged (read error) or the backend stops.
fn read_hid(dev: hidapi::HidDevice, (vid, pid, page, usage): (u16, u16, u16, u16), s: &Shared, stop: &AtomicBool) {
    let mut desc = [0u8; 4096];
    let numbered = dev
        .get_report_descriptor(&mut desc)
        .map(|n| uses_report_ids(&desc[..n]))
        .unwrap_or(false);
    let mut last: HashMap<u8, Vec<u8>> = HashMap::new();
    let mut buf = [0u8; 1024];
    while !stop.load(Ordering::Relaxed) {
        let n = match dev.read_timeout(&mut buf, 200) {
            Ok(0) => continue,
            Ok(n) => n,
            Err(e) => {
                debug!("HID {vid:04X}:{pid:04X} closed: {e}");
                return;
            }
        };
        // hidapi strips the report id byte when the device doesn't use ids.
        let (rid, data) = if numbered { (buf[0], &buf[1..n]) } else { (0, &buf[..n]) };
        let Some(prev) = last.get_mut(&rid) else {
            // First report is the baseline: bits already set (status flags) aren't presses.
            last.insert(rid, data.to_vec());
            continue;
        };
        let changed = changed_bits(prev, data);
        if changed.len() > MAX_CHANGED_BITS {
            debug!("HID {vid:04X}:{pid:04X} report {rid}: {} bits changed, treated as a message", changed.len());
            prev.clear();
            prev.extend_from_slice(data);
            continue;
        }
        for (bit, pressed) in changed {
            // +8: bit indexes count the report id byte, as in existing saved ids.
            let index = bit + 8;
            let id = format!("h:{vid:04X}:{pid:04X}:{page:04X}:{usage:04X}:{rid}:{index}");
            let mut m = s.matcher.lock().unwrap();
            let verdict = if pressed {
                m.press(&id, || format!("HID {vid:04X}:{pid:04X} #{rid}.{index}"), &s.sender)
            } else {
                m.release(&id, &s.sender)
            };
            if verdict == Verdict::Fired {
                crate::platform::after_fire(&m);
            }
        }
        prev.clear();
        prev.extend_from_slice(data);
    }
}

/// Every bit that differs between two reports: (bit index, now set).
fn changed_bits(old: &[u8], new: &[u8]) -> Vec<(usize, bool)> {
    let mut out = Vec::new();
    for (byte, (&o, &n)) in old.iter().zip(new).enumerate() {
        for bit in (0..8).filter(|b| (o ^ n) & (1 << b) != 0) {
            out.push((byte * 8 + bit, n & (1 << bit) != 0));
        }
    }
    out
}

/// Whether a report descriptor declares a Report ID item (so every input
/// report starts with its id byte).
fn uses_report_ids(desc: &[u8]) -> bool {
    let mut i = 0;
    while i < desc.len() {
        let prefix = desc[i];
        if prefix == 0xFE {
            // Long item: size byte, tag byte, data.
            i += 3 + *desc.get(i + 1).unwrap_or(&0) as usize;
            continue;
        }
        if prefix & 0xFC == 0x84 {
            return true;
        }
        i += 1 + [0, 1, 2, 4][(prefix & 3) as usize];
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_bits_reports_presses_and_releases() {
        assert_eq!(changed_bits(&[0b0000_0001, 0], &[0b0000_0100, 0b1000_0000]), [(0, false), (2, true), (15, true)]);
        assert!(changed_bits(&[7, 7], &[7, 7]).is_empty());
    }

    #[test]
    fn report_id_item_is_detected() {
        // Usage Page (vendor), Usage, Collection, Report ID 3, ..., End Collection
        assert!(uses_report_ids(&[0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x03, 0xC0]));
        // Same without the Report ID item; the 0x85 inside Usage Page data must not count.
        assert!(!uses_report_ids(&[0x06, 0x85, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0xC0]));
    }
}
