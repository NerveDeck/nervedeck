//! Backgrounds for a hardware deck (Devices > the device): one for its whole display and one for its
//! display strip alone. The plugin owns the layout and the drawing, so the host only keeps the images,
//! cuts them to the sizes the plugin's layout declares (`screen`, `strip`) and hands them over as a
//! `background` device event; the plugin draws every key and strip section on top of them.
//!
//!   full   the user's image for the device, else none (plain black)
//!   strip  the user's image for the strip only, else none (the strip shows the full background)
//!
//! An image bigger than the display in either direction is scaled down to cover it exactly and cut.
//! A smaller one is kept as it is (the plugin scales it to cover when it draws).

use std::io::Cursor;

use base64::Engine as _;
use image::{imageops, DynamicImage, ImageDecoder as _, ImageFormat};
use nervedeck_core::profile_types;
use serde_json::json;
use sha2::{Digest, Sha256};
use crate::host::Host;

use crate::plugin_devices::{self, DeviceRecord};

/// Largest image taken from the user.
const MAX_UPLOAD: usize = 16 << 20;
/// The same for a file: photos can be big.
const MAX_FILE: u64 = 100 << 20;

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

/// The picture in a file, as it is meant to be seen: a camera only notes how it was held.
pub fn read_upright(path: &std::path::Path) -> Result<DynamicImage, String> {
    let wrong = |e: String| format!("NerveDeck can't read this picture: {e}");
    if std::fs::metadata(path).map_err(|e| wrong(e.to_string()))?.len() > MAX_FILE {
        return Err("The picture is over 100 MB.".into());
    }
    let reader = image::ImageReader::open(path).and_then(|reader| reader.with_guessed_format()).map_err(|e| wrong(e.to_string()))?;
    let mut decoder = reader.into_decoder().map_err(|e| wrong(e.to_string()))?;
    let turned = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|e| wrong(e.to_string()))?;
    picture.apply_orientation(turned);
    Ok(picture)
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
pub fn set(app: &Host, id: &str, which: Which, data: Option<String>) -> Result<(), String> {
    let picture = match data {
        Some(b64) => {
            let bytes = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| format!("not an image: {e}"))?;
            if bytes.len() > MAX_UPLOAD {
                return Err("the image is over 16 MB".into());
            }
            Some(image::load_from_memory(&bytes).map_err(|e| format!("not an image this app reads: {e}"))?)
        }
        None => None,
    };
    set_picture(app, id, which, picture)
}

pub fn set_picture(app: &Host, id: &str, which: Which, picture: Option<DynamicImage>) -> Result<(), String> {
    let record = plugin_devices::record(id).ok_or_else(|| format!("no such device '{id}'"))?;
    let hash = match picture {
        Some(img) => {
            let (screen, strip) = sizes(&record.profile_type);
            let (w, h) = match which {
                Which::Full => screen,
                Which::Strip => strip,
            }
            .ok_or("this device has no such display")?;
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
    app.devices_changed();
    Ok(())
}

/// A device's own background as a `data:` URL (for the Devices page), if it has one.
pub fn get(id: &str, which: Which) -> Option<String> {
    let r = plugin_devices::record(id)?;
    let bytes = read(field(&r, which)?)?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Send device `id`'s plugin its backgrounds (the `background` event). Nothing for a device that is
/// not plugged in or has no screen.
pub fn push(app: &Host, id: &str) {
    let (app, id) = (app.clone(), id.to_owned());
    crate::runtime::spawn_blocking(move || {
        let Some(r) = plugin_devices::record(&id) else { return };
        if plugin_devices::owner(&app, &id).is_none() {
            return;
        }
        let (screen, strip) = sizes(&r.profile_type);
        let mut assets: Vec<(String, Vec<u8>)> = Vec::new();
        let mut payload = json!({ "full": null, "strip": null });
        for (name, there, hash) in [("full", screen.is_some(), &r.background), ("strip", strip.is_some(), &r.strip_background)] {
            let Some(hash) = hash.as_ref().filter(|_| there) else { continue };
            if let Some(bytes) = read(hash) {
                payload[name] = json!({ "id": hash });
                assets.push((hash.clone(), bytes));
            }
        }
        plugin_devices::send_event(&app, &id, "background", payload, assets);
    });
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
    fn a_photo_is_turned_as_its_camera_says() {
        // Blue at the left and red at the right, held a quarter turn to the left: the camera says "turn it right".
        let photo = image::RgbImage::from_fn(64, 32, |x, _| if x < 32 { image::Rgb([0, 0, 250]) } else { image::Rgb([250, 0, 0]) });
        let mut jpeg = Vec::new();
        let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95);
        // One entry: orientation (0x0112), a short, 6.
        let exif = [&b"II*\0\x08\0\0\0\x01\0"[..], b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0", b"\0\0\0\0"].concat();
        image::ImageEncoder::set_exif_metadata(&mut encoder, exif).unwrap();
        photo.write_with_encoder(encoder).unwrap();
        let file = std::env::temp_dir().join(format!("nd-photo-{}", std::process::id()));
        std::fs::write(&file, &jpeg).unwrap();
        let read = read_upright(&file).unwrap().to_rgb8();
        assert_eq!(read.dimensions(), (32, 64));
        assert!(read.get_pixel(16, 8)[2] > 200 && read.get_pixel(16, 56)[0] > 200, "the left side is on top");
        std::fs::write(&file, "text").unwrap();
        assert!(read_upright(&file).is_err());
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_hash_is_64_lowercase_hex() {
        assert!(valid_hash(&sha(b"x")));
        assert!(!valid_hash("../../etc/passwd") && !valid_hash(&sha(b"x").to_uppercase()));
    }
}
