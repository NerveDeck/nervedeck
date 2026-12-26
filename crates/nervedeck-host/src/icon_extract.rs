//! Extract an application's icon from its `.exe` and encode it as a PNG.
//!
//! Used by the `extract_app_icon` command: when a user points a "Launch App"
//! action at a custom executable, we pull the exe's visual icon (via the Win32
//! shell/GDI APIs), rasterize it to RGBA, and hand back PNG bytes the caller
//! writes into the `custom` icon pack. No image crate — a tiny stored-block
//! zlib + PNG writer keeps this dependency-free (same spirit as the hand-rolled
//! base64 in `lib.rs`).

#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{SIZE, S_OK};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
    SIIGBF_ICONONLY,
};
#[cfg(target_os = "windows")]
use windows::core::{Interface, PCWSTR};

#[cfg(target_os = "windows")]
unsafe extern "system" {
    fn PrivateExtractIconsW(
        szfilename: *const u16,
        niconindex: i32,
        cxicon: i32,
        cyicon: i32,
        phicon: *mut windows_sys::Win32::UI::WindowsAndMessaging::HICON,
        piconid: *mut u32,
        nicons: u32,
        flags: u32,
    ) -> u32;
}

/// Render `exe_path`'s icon to PNG bytes (RGBA). Windows-only; other platforms
/// return an error so the caller can fall back to the plugin's default icon.
#[cfg(target_os = "windows")]
pub fn app_icon_png(exe_path: &str) -> Result<Vec<u8>, String> {
    if exe_path.starts_with("shell:AppsFolder\\") {
        let (rgba, w, h) = shell_item_icon_rgba(exe_path)?;
        return Ok(png_encode_rgba(&rgba, w, h));
    }

    let hicon = extract_hicon(exe_path).ok_or_else(|| format!("no icon in {exe_path}"))?;
    let res = hicon_to_rgba(hicon);
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon(hicon);
    }
    let (rgba, w, h) = res.ok_or_else(|| "failed to rasterize icon".to_string())?;
    Ok(png_encode_rgba(&rgba, w, h))
}

/// macOS: the Finder icon of an `.app` bundle (or any file), Assets.car
/// icons included, via NSWorkspace.
#[cfg(target_os = "macos")]
pub fn app_icon_png(path: &str) -> Result<Vec<u8>, String> {
    if !std::path::Path::new(path).exists() {
        return Err(format!("{path} does not exist"));
    }
    nervedeck_core::macos::file_icon_png(path, 128.0).ok_or_else(|| format!("no icon for {path}"))
}

/// Linux: the icon a desktop entry names (for a plain executable, the entry
/// that runs it), resolved through the icon theme.
#[cfg(target_os = "linux")]
pub fn app_icon_png(path: &str) -> Result<Vec<u8>, String> {
    use nervedeck_core::linux::{desktop_entries, find_icon, DesktopEntry};
    let file_name = |p: &str| std::path::Path::new(p).file_name().map(|n| n.to_string_lossy().into_owned());
    let icon = if path.ends_with(".desktop") {
        DesktopEntry::parse(std::path::Path::new(path)).and_then(|e| e.icon)
    } else {
        let bin = file_name(path);
        desktop_entries()
            .into_iter()
            .find(|e| e.argv(&[]).into_iter().find(|w| !w.contains('=') && w != "env").and_then(|w| file_name(&w)) == bin)
            .and_then(|e| e.icon)
            .or(bin)
    }
    .ok_or_else(|| format!("no icon for {path}"))?;
    let file = find_icon(&icon, 128).ok_or_else(|| format!("icon {icon:?} not found in the icon theme"))?;
    std::fs::read(&file).map_err(|e| e.to_string()).and_then(|bytes| theme_icon_png(&bytes)).map_err(|e| format!("failed to load {}: {e}", file.display()))
}

/// An icon theme's file, a picture or a vector, as a PNG that fits 128 px.
#[cfg(target_os = "linux")]
fn theme_icon_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if let Ok(svg) = std::str::from_utf8(bytes) {
        return Ok(nervedeck_icons::render_svg(svg, None, 128).map_err(|e| e.to_string())?.encode_png());
    }
    let mut picture = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    if picture.width().max(picture.height()) > 128 {
        picture = picture.resize(128, 128, image::imageops::FilterType::Lanczos3);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

// ── Win32 icon extraction ──────────────────────────────────────────────────────

#[cfg(target_os = "windows")]
fn shell_item_icon_rgba(path: &str) -> Result<(Vec<u8>, u32, u32), String> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr == S_OK;

        let result = (|| -> Result<(Vec<u8>, u32, u32), String> {
            let item: IShellItem = SHCreateItemFromParsingName(
                PCWSTR(wide.as_ptr()),
                None,
            )
            .map_err(|e| format!("failed to open shell item {path}: {e}"))?;

            let image_factory: IShellItemImageFactory = item
                .cast()
                .map_err(|e| format!("shell item image factory unavailable for {path}: {e}"))?;

            let hbitmap: HBITMAP = image_factory
                .GetImage(
                    SIZE { cx: 256, cy: 256 },
                    SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
                )
                .map_err(|e| format!("failed to read shell icon for {path}: {e}"))?;

            let rendered = hbitmap_to_rgba(hbitmap);
            let _ = DeleteObject(HGDIOBJ(hbitmap.0));
            rendered.ok_or_else(|| format!("failed to rasterize shell icon for {path}"))
        })();

        if should_uninit {
            CoUninitialize();
        }
        result
    }
}

#[cfg(target_os = "windows")]
fn hbitmap_to_rgba(hbitmap: HBITMAP) -> Option<(Vec<u8>, u32, u32)> {
    unsafe {
        let mut bmp: BITMAP = std::mem::zeroed();
        if GetObjectW(
            HGDIOBJ(hbitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bmp as *mut _ as *mut core::ffi::c_void),
        ) == 0
        {
            return None;
        }
        let w = bmp.bmWidth.unsigned_abs();
        let h = bmp.bmHeight.unsigned_abs();
        if w == 0 || h == 0 || w > 1024 || h > 1024 {
            return None;
        }

        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }

        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize =
            std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB.0;

        let mut bgra = vec![0u8; (w * h * 4) as usize];
        let got = GetDIBits(
            hdc,
            hbitmap,
            0,
            h,
            Some(bgra.as_mut_ptr() as *mut core::ffi::c_void),
            &mut bi,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(hdc);
        if got == 0 {
            return None;
        }

        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }

        Some((bgra, w, h))
    }
}

#[cfg(target_os = "windows")]
fn extract_hicon(path: &str) -> Option<windows_sys::Win32::UI::WindowsAndMessaging::HICON> {
    use windows_sys::Win32::UI::Shell::ExtractIconExW;
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        // Ask the shell for a high-resolution icon first. ExtractIconExW only
        // gives the system "large/small" sizes (typically 32x32/16x16), which
        // look blurry once NerveDeck scales them up in the Installed Apps picker.
        // PrivateExtractIconsW lets us request a 256px rendition when the exe
        // carries one and falls back internally to the best available size.
        for size in [256, 128, 64, 48] {
            let mut icon = std::ptr::null_mut();
            let mut icon_id = 0u32;
            let n =
                PrivateExtractIconsW(wide.as_ptr(), 0, size, size, &mut icon, &mut icon_id, 1, 0);
            if n != 0 && !icon.is_null() {
                return Some(icon);
            }
            if !icon.is_null() {
                DestroyIcon(icon);
            }
        }

        // Pull the exe's own embedded icon resource (index 0 = the default icon).
        let mut large = std::ptr::null_mut();
        let mut small = std::ptr::null_mut();
        let n = ExtractIconExW(wide.as_ptr(), 0, &mut large, &mut small, 1);
        if n != 0 && n != u32::MAX {
            if !large.is_null() {
                if !small.is_null() {
                    DestroyIcon(small);
                }
                return Some(large);
            }
            if !small.is_null() {
                return Some(small);
            }
        }
        None
    }
}

/// Rasterize an `HICON` to top-down RGBA pixels. Returns `(rgba, width, height)`.
#[cfg(target_os = "windows")]
fn hicon_to_rgba(
    hicon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<(Vec<u8>, u32, u32)> {
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
        BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    unsafe {
        let mut ii: ICONINFO = std::mem::zeroed();
        if GetIconInfo(hicon, &mut ii) == 0 {
            return None;
        }
        // GetIconInfo hands us copies we own; free them on every exit path.
        let cleanup = |ii: &ICONINFO| {
            if !ii.hbmColor.is_null() {
                DeleteObject(ii.hbmColor);
            }
            if !ii.hbmMask.is_null() {
                DeleteObject(ii.hbmMask);
            }
        };
        if ii.hbmColor.is_null() {
            cleanup(&ii); // monochrome icon — unsupported (app exe icons are color)
            return None;
        }

        // Dimensions from the color bitmap.
        let mut bmp: BITMAP = std::mem::zeroed();
        if GetObjectW(
            ii.hbmColor,
            std::mem::size_of::<BITMAP>() as i32,
            &mut bmp as *mut _ as *mut core::ffi::c_void,
        ) == 0
        {
            cleanup(&ii);
            return None;
        }
        let w = bmp.bmWidth.unsigned_abs();
        let h = bmp.bmHeight.unsigned_abs();
        if w == 0 || h == 0 || w > 1024 || h > 1024 {
            cleanup(&ii);
            return None;
        }

        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        if hdc.is_null() {
            cleanup(&ii);
            return None;
        }

        // Ask GDI for 32-bit top-down (negative height) DIB pixels — BGRA order.
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize =
            std::mem::size_of::<windows_sys::Win32::Graphics::Gdi::BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB as u32;

        let mut read_dib = |hbm| -> Option<Vec<u8>> {
            let mut buf = vec![0u8; (w * h * 4) as usize];
            let got = GetDIBits(
                hdc,
                hbm,
                0,
                h,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                &mut bi,
                DIB_RGB_COLORS,
            );
            if got == 0 {
                None
            } else {
                Some(buf)
            }
        };

        let color = read_dib(ii.hbmColor);
        let Some(mut bgra) = color else {
            DeleteDC(hdc);
            cleanup(&ii);
            return None;
        };

        // Convert BGRA → RGBA and detect whether the color bitmap carries alpha.
        let mut has_alpha = false;
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2); // B<->R
            if px[3] != 0 {
                has_alpha = true;
            }
        }

        // Many older icons store no per-pixel alpha; derive it from the AND mask
        // (mask pixel set = transparent).
        if !has_alpha {
            if let Some(mask) = read_dib(ii.hbmMask) {
                for (px, m) in bgra.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                    px[3] = if m[0] == 0 { 255 } else { 0 };
                }
            } else {
                for px in bgra.chunks_exact_mut(4) {
                    px[3] = 255;
                }
            }
        }

        DeleteDC(hdc);
        cleanup(&ii);
        Some((bgra, w, h))
    }
}

// ── Minimal PNG encoder (RGBA, no compression) ──────────────────────────────────

/// Encode top-down RGBA pixels as a PNG (8-bit, color type 6). Uses stored
/// (uncompressed) zlib blocks so no compression dependency is needed.
#[cfg(any(target_os = "windows", test))]
fn png_encode_rgba(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    // Raw scanlines: each row prefixed with filter byte 0 (None).
    let mut raw = Vec::with_capacity((h as usize) * (1 + (w * 4) as usize));
    let stride = (w * 4) as usize;
    for y in 0..h as usize {
        raw.push(0);
        let start = y * stride;
        raw.extend_from_slice(&rgba[start..start + stride]);
    }

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // depth, RGBA, deflate, no filter, no interlace

    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]); // PNG signature
    png_chunk(&mut out, b"IHDR", &ihdr);
    png_chunk(&mut out, b"IDAT", &zlib_store(&raw));
    png_chunk(&mut out, b"IEND", &[]);
    out
}

/// Append one PNG chunk: length + type + data + CRC-32.
#[cfg(any(target_os = "windows", test))]
fn png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_in = Vec::with_capacity(4 + data.len());
    crc_in.extend_from_slice(kind);
    crc_in.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_in).to_be_bytes());
}

/// Wrap `data` in a zlib stream using stored (BTYPE=00) deflate blocks.
#[cfg(any(target_os = "windows", test))]
fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01]; // zlib header (no preset dict, %31 == 0)
    let mut i = 0;
    loop {
        let end = (i + 0xFFFF).min(data.len());
        let chunk = &data[i..end];
        let last = end >= data.len();
        out.push(if last { 1 } else { 0 }); // BFINAL bit + BTYPE 00
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
        i = end;
        if last {
            break;
        }
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// CRC-32 (PNG polynomial), computed on the fly (no lookup table).
#[cfg(any(target_os = "windows", test))]
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in bytes {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Adler-32 checksum for the zlib trailer.
#[cfg(any(target_os = "windows", test))]
fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b): (u32, u32) = (1, 0);
    for &byte in bytes {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_has_signature_and_chunks() {
        // 2x1 RGBA image → a valid PNG with IHDR/IDAT/IEND.
        let rgba = [255u8, 0, 0, 255, 0, 255, 0, 255];
        let png = png_encode_rgba(&rgba, 2, 1);
        assert_eq!(&png[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
        assert!(png.windows(4).any(|w| w == b"IHDR"));
        assert!(png.windows(4).any(|w| w == b"IDAT"));
        assert!(png.windows(4).any(|w| w == b"IEND"));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_theme_icon_is_a_picture_or_a_vector() {
        let size = |png: Vec<u8>| { let i = image::load_from_memory(&png).unwrap(); (i.width(), i.height()) };
        assert_eq!(size(theme_icon_png(br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8"/></svg>"#).unwrap()), (128, 64));
        assert_eq!(size(theme_icon_png(&png_encode_rgba(&vec![9; 256 * 512 * 4], 256, 512)).unwrap()), (64, 128));
        assert_eq!(size(theme_icon_png(&png_encode_rgba(&[9; 4 * 4 * 4], 4, 4)).unwrap()), (4, 4), "a small one isn't blown up");
        assert!(theme_icon_png(&[0xff, 0]).is_err());
    }

    #[test]
    fn adler_of_empty_is_one() {
        assert_eq!(adler32(&[]), 1);
    }
}
