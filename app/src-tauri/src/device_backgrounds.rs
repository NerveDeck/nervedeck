//! Backgrounds for a hardware deck (Devices > the device): one for its whole display and one for its
//! display strip alone. The plugin owns the layout and the drawing, so the host only keeps the images,
//! cuts them to the sizes the plugin's layout declares (`screen`, `strip`) and hands them over as a
//! `background` device event; the plugin draws every key and strip section on top of them.
//!
//!   full   the user's image for the device, else the theme's background image (as the phones show it)
//!   strip  the user's image for the strip only, else none (the strip shows the full background)
//!
//! An image bigger than the display in either direction is scaled down to cover it exactly and cut.
//! A smaller one is kept as it is (the plugin scales it to cover when it draws).

use std::io::Cursor;
use std::sync::Arc;

use base64::Engine as _;
use image::{imageops, DynamicImage, ImageFormat};
use nervedeck_core::profile_types;
use serde_json::json;
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager};

use crate::plugin_devices::{self, DeviceRecord, PluginDevices};

/// Largest image taken from the user.
const MAX_UPLOAD: usize = 16 << 20;

/// Which background of a device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Full,
    Strip,
}

impl Which {
    pub fn parse(s: &str) -> Option<Which> {
        match s {
            "full" => Some(Which::Full),
            "strip" => Some(Which::Strip),
            _ => None,
        }
    }
}

fn dir() -> Result<std::path::PathBuf, String> {
    let d = nervedeck_core::config::config_dir().map_err(|e| e.to_string())?.join("device_backgrounds");
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn valid_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// A stored background by its hash.
pub fn read(hash: &str) -> Option<Vec<u8>> {
    if !valid_hash(hash) {
        return None;
    }
    std::fs::read(dir().ok()?.join(format!("{hash}.jpg"))).ok()
}

/// `img` as a JPEG, scaled down to cover `w x h` exactly (and cut) when it is bigger than that in
/// either direction; left at its own size otherwise.
pub fn fit_down(img: DynamicImage, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let img = if img.width() > w || img.height() > h {
        let scale = (w as f32 / img.width() as f32).max(h as f32 / img.height() as f32);
        let (tw, th) = (((img.width() as f32 * scale).round() as u32).max(w), ((img.height() as f32 * scale).round() as u32).max(h));
        let big = img.resize_exact(tw, th, imageops::FilterType::Triangle);
        big.crop_imm((tw - w) / 2, (th - h) / 2, w, h)
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    img.to_rgb8().write_to(&mut out, ImageFormat::Jpeg).map_err(|e| e.to_string())?;
    Ok(out.into_inner())
}

/// The sizes a device's layout declares: `(screen, strip)`.
fn sizes(profile_type: &str) -> (Option<(u32, u32)>, Option<(u32, u32)>) {
    let t = profile_types::get(profile_type);
    (
        t.as_ref().and_then(|t| t.screen).map(|s| (s.w, s.h)),
        t.as_ref().and_then(|t| t.strip).map(|s| (s.w, s.h)),
    )
}

fn field(r: &DeviceRecord, which: Which) -> Option<&String> {
    match which {
        Which::Full => r.background.as_ref(),
        Which::Strip => r.strip_background.as_ref(),
    }
}

/// Set (or clear, with None) a device's own background from an image the user picked (base64, any
/// format the host reads). Stored cut down to the device's size; the plugin gets it at once.
pub fn set(app: &AppHandle, id: &str, which: Which, data: Option<String>) -> Result<(), String> {
    let record = plugin_devices::record(id).ok_or_else(|| format!("no such device '{id}'"))?;
    let hash = match data {
        Some(b64) => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| format!("not an image: {e}"))?;
            if bytes.len() > MAX_UPLOAD {
                return Err("the image is over 16 MB".into());
            }
            let (screen, strip) = sizes(&record.profile_type);
            let (w, h) = match which {
                Which::Full => screen,
                Which::Strip => strip,
            }
            .ok_or("this device has no such display")?;
            let img = image::load_from_memory(&bytes).map_err(|e| format!("not an image this app reads: {e}"))?;
            let jpeg = fit_down(img, w, h)?;
            let hash = sha(&jpeg);
            std::fs::write(dir()?.join(format!("{hash}.jpg")), &jpeg).map_err(|e| e.to_string())?;
            Some(hash)
        }
        None => None,
    };
    let old = field(&record, which).cloned();
    plugin_devices::set_background_hash(id, which, hash);
    // Drop the old image when no device uses it any more.
    if let Some(old) = old.filter(|h| valid_hash(h)) {
        let used = plugin_devices::load().iter().any(|r| r.background.as_deref() == Some(old.as_str()) || r.strip_background.as_deref() == Some(old.as_str()));
        if !used {
            if let Ok(d) = dir() {
                let _ = std::fs::remove_file(d.join(format!("{old}.jpg")));
            }
        }
    }
    push(app, id);
    Ok(())
}

/// A device's own background as a `data:` URL (for the Devices page), if it has one.
pub fn get(id: &str, which: Which) -> Option<String> {
    let r = plugin_devices::record(id)?;
    let bytes = read(field(&r, which)?)?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// The theme's background image for a screen of `w x h`: the phone theme's image (its preset's
/// when the preset has its own), cut down like the user's. None when the theme has none (the plain
/// themes). The theme's colour layers are not drawn.
async fn theme_background(w: u32, h: u32) -> Option<Vec<u8>> {
    let settings = nervedeck_core::config::settings_json();
    let (id, presets) = if settings["theme"].is_object() {
        (settings["theme"]["id"].clone(), settings["theme"]["presets"].clone())
    } else {
        (settings["overlay"]["theme"].clone(), settings["overlay"]["themePresets"].clone())
    };
    let id = id.as_str().filter(|s| !s.is_empty())?.to_owned();
    let answer = crate::cmd_overlay::phone_theme_spec(id.clone()).await.ok()?;
    let spec = &answer["spec"];
    let preset = presets[&id].as_str().unwrap_or_default();
    let bg = if spec["presets"][preset]["background"]["image"].is_string() { &spec["presets"][preset]["background"] } else { &spec["background"] };
    let url = bg["image"].as_str()?.to_owned();
    let (_, bytes) = crate::cmd_overlay::phone_theme_image_bytes(id, url).await.ok()?;
    let img = image::load_from_memory(&bytes).ok()?;
    fit_down(img, w, h).ok()
}

/// Send device `id`'s plugin its backgrounds (the `background` event). Nothing for a device that is
/// not plugged in or has no screen.
pub fn push(app: &AppHandle, id: &str) {
    let (app, id) = (app.clone(), id.to_owned());
    tauri::async_runtime::spawn(async move {
        let Some(r) = plugin_devices::record(&id) else { return };
        if plugin_devices::owner(&app, &id).is_none() {
            return;
        }
        let (screen, strip) = sizes(&r.profile_type);
        let mut assets: Vec<(String, Vec<u8>)> = Vec::new();
        let mut payload = json!({ "full": null, "strip": null });
        if let Some((w, h)) = screen {
            let user = r.background.as_deref().and_then(|hash| read(hash).map(|b| (hash.to_owned(), b)));
            let full = match user {
                Some(x) => Some(x),
                None => theme_background(w, h).await.map(|b| (format!("theme-{}", sha(&b)), b)),
            };
            if let Some((hash, bytes)) = full {
                payload["full"] = json!({ "id": hash });
                assets.push((hash, bytes));
            }
        }
        if strip.is_some() {
            if let Some(hash) = r.strip_background.as_deref() {
                if let Some(bytes) = read(hash) {
                    payload["strip"] = json!({ "id": hash });
                    assets.push((hash.to_owned(), bytes));
                }
            }
        }
        plugin_devices::send_event(&app, &id, "background", payload, assets);
    });
}

/// Every plugged-in device gets its backgrounds again (the theme changed).
pub fn push_all(app: &AppHandle) {
    let Some(d) = app.try_state::<Arc<PluginDevices>>() else { return };
    for id in d.live_ids() {
        push(app, &id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(image::ImageBuffer::from_pixel(w, h, image::Rgb([30, 90, 200])))
    }

    fn size_of(bytes: &[u8]) -> (u32, u32) {
        let i = image::load_from_memory(bytes).unwrap();
        (i.width(), i.height())
    }

    #[test]
    fn a_bigger_image_is_cut_down_to_the_display_and_a_smaller_one_is_kept() {
        assert_eq!(size_of(&fit_down(jpeg(3200, 1800), 800, 480).unwrap()), (800, 480));
        assert_eq!(size_of(&fit_down(jpeg(1000, 400), 800, 480).unwrap()), (800, 480), "bigger in one direction: cut to cover");
        assert_eq!(size_of(&fit_down(jpeg(1080, 2340), 800, 100).unwrap()), (800, 100));
        assert_eq!(size_of(&fit_down(jpeg(400, 300), 800, 480).unwrap()), (400, 300), "smaller: kept, the plugin covers the display with it");
    }

    #[test]
    fn a_hash_is_64_lowercase_hex() {
        assert!(valid_hash(&sha(b"x")));
        assert!(!valid_hash("../../etc/passwd") && !valid_hash(&sha(b"x").to_uppercase()));
    }
}
