use image::DynamicImage;
use super::*;

const MIC: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z"/></svg>"#;

fn gif(frames: &[(u16, u16, u16, u16, [u8; 3], u16, gif::DisposalMethod)], w: u16, h: u16) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut enc = gif::Encoder::new(&mut out, w, h, &[]).unwrap();
        enc.set_repeat(gif::Repeat::Infinite).unwrap();
        for (l, t, fw, fh, rgb, delay, dispose) in frames {
            let mut f = gif::Frame::from_rgb(*fw, *fh, &rgb.repeat((*fw as usize) * (*fh as usize)));
            f.left = *l;
            f.top = *t;
            f.delay = *delay; // 1/100 s
            f.dispose = *dispose;
            enc.write_frame(&f).unwrap();
        }
    }
    out
}

fn png(w: u32, h: u32, px: [u8; 4]) -> Vec<u8> {
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(RgbaImage::from_pixel(w, h, image::Rgba(px))).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
    out
}

#[test]
fn svg_takes_the_tint_and_is_a_still() {
    let a = render_svg(MIC, Some("#ff0000"), 48).unwrap();
    assert_eq!(a.size(), (48, 48));
    assert!(!a.is_animated());
    let red = a.frames[0].pixels().filter(|p| p[3] > 200).all(|p| p[0] > 200 && p[1] < 60);
    assert!(red && a.frames[0].pixels().any(|p| p[3] > 200));
    // A different tint is different pixels; an invalid tint is not spliced in.
    let b = render_svg(MIC, Some("#0000ff"), 48).unwrap();
    assert_ne!(a.frames[0], b.frames[0]);
    assert!(render_svg(MIC, Some("red\"/><script>"), 48).is_ok());
}

/// Strokes along the border don't make a line icon solid: drawn as one, it is a blank disc.
#[test]
fn a_line_icon_is_a_glyph_whatever_its_shape() {
    const COPY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;
    for px in [64, 128, 256] {
        let icon = render_svg(COPY, Some("#ffffff"), px).unwrap();
        assert_eq!((icon.mode, icon.fill), (Mode::Glyph, None), "{px}px");
    }
}

#[test]
fn every_image_comes_out_one_size_whatever_its_source() {
    // Large, small, wide: all 72 square, the wide one centred on transparency.
    for (w, h) in [(1000, 1000), (40, 40), (1000, 500), (72, 72)] {
        assert_eq!(decode(&png(w, h, [10, 20, 30, 255])).unwrap().size(), (ICON_PX, ICON_PX), "{w}x{h}");
    }
    let wide = decode(&png(1000, 500, [10, 20, 30, 255])).unwrap();
    assert_eq!(wide.frames[0].get_pixel(36, 0)[3], 0, "padding above");
    assert_eq!(wide.frames[0].get_pixel(36, 36)[3], 255);
    assert_eq!(wide.mode, Mode::Fill, "classified from the art, not the padding");
    assert_eq!(render_image_svg(MIC, Some("#ff0000")).unwrap().size(), (ICON_PX, ICON_PX));
}

#[test]
fn oversize_and_garbage_are_refused() {
    assert!(matches!(decode(&png(5000, 10, [0, 0, 0, 255])), Err(Error::TooBig(_))));
    assert!(decode(b"hello").is_err());
}

#[test]
fn gif_frames_are_composed_with_disposal() {
    use gif::DisposalMethod::*;
    // Frame 0 paints the whole canvas red; frame 1 is a 2×2 blue patch kept in place; frame 2 a
    // 2×2 green patch elsewhere. Composed, frame 2 still shows red and the blue patch.
    let bytes = gif(
        &[
            (0, 0, 8, 8, [255, 0, 0], 10, Keep),
            (0, 0, 2, 2, [0, 0, 255], 10, Keep),
            (4, 4, 2, 2, [0, 255, 0], 10, Keep),
        ],
        8,
        8,
    );
    let a = decode(&bytes).unwrap();
    assert_eq!(a.frames.len(), 3);
    assert_eq!(a.size(), (ICON_PX, ICON_PX));
    // The 8 px canvas is scaled up 9 times: sample the middle of each patch.
    let last = &a.frames[2];
    assert_eq!(last.get_pixel(67, 5).0[..3], [255, 0, 0]);
    assert_eq!(last.get_pixel(5, 5).0[..3], [0, 0, 255]);
    assert_eq!(last.get_pixel(45, 45).0[..3], [0, 255, 0]);
    // Delays of 100 ms are above the floor and kept.
    assert_eq!(a.delays_ms, vec![100, 100, 100]);
}

#[test]
fn gif_is_capped_in_frames_and_rate_over_the_same_duration() {
    // 60 frames at 20 ms = 1.2 s: at most 15 frames (80 ms apart) over the same 1.2 s.
    let frames: Vec<_> = (0..60u8).map(|i| (0, 0, 4, 4, [i * 4, 0, 0], 2, gif::DisposalMethod::Keep)).collect();
    let a = decode(&gif(&frames, 4, 4)).unwrap();
    assert!(a.frames.len() <= MAX_FRAMES);
    assert!(a.delays_ms.iter().all(|d| *d >= MIN_FRAME_MS));
    let total: u32 = a.delays_ms.iter().sum();
    assert!((1100..=1300).contains(&total), "{total}");
    assert_eq!(a.frames.len(), a.delays_ms.len());
    // Long GIF: 120 frames of 100 ms → 20 frames of 600 ms.
    let frames: Vec<_> = (0..120u8).map(|i| (0, 0, 4, 4, [i, 0, 0], 10, gif::DisposalMethod::Keep)).collect();
    let a = decode(&gif(&frames, 4, 4)).unwrap();
    assert_eq!(a.frames.len(), MAX_FRAMES);
    assert!(a.delays_ms.iter().all(|d| *d == 600));
}

#[test]
fn a_one_frame_gif_is_a_still() {
    let a = decode(&gif(&[(0, 0, 4, 4, [9, 9, 9], 5, gif::DisposalMethod::Keep)], 4, 4)).unwrap();
    assert!(!a.is_animated() && a.delays_ms.is_empty());
}

#[test]
fn png_round_trips_through_an_atlas() {
    let frames: Vec<_> = (0..3u8).map(|i| (0, 0, 6, 4, [i * 80, 0, 0], 10, gif::DisposalMethod::Keep)).collect();
    let a = decode(&gif(&frames, 6, 4)).unwrap();
    let back = Atlas::from_png(&a.encode_png(), a.frames.len() as u32, atlas_cols(a.size().0, a.frames.len() as u32), a.delays_ms.clone(), a.mode, a.fill.clone()).unwrap();
    assert_eq!(back.frames, a.frames);
    let d = a.descriptor("x".into());
    assert_eq!((d.w, d.h, d.frames), (ICON_PX, ICON_PX, 3));
}

#[test]
fn backdrop_classification_matches_the_old_canvas_rule() {
    let solid = RgbaImage::from_pixel(64, 64, image::Rgba([200, 30, 30, 255]));
    assert_eq!(classify(&solid), (Mode::Fill, Some("rgb(200, 30, 30)".into())));
    assert_eq!(classify(&RgbaImage::new(64, 64)).0, Mode::Glyph);
    let mut mixed = RgbaImage::new(64, 64);
    for (x, _, p) in mixed.enumerate_pixels_mut() {
        *p = image::Rgba([(x * 4) as u8, 255 - (x * 4) as u8, 0, 255]);
    }
    assert_eq!(classify(&mixed).0, Mode::Cover);
}

#[test]
fn ids_are_stable_and_distinguish_inputs() {
    assert_eq!(hash_id(&[b"a", b"b"]), hash_id(&[b"a", b"b"]));
    assert_ne!(hash_id(&[b"ab"]), hash_id(&[b"a", b"b"]));
    assert_eq!(bucket(30), 32);
    assert_eq!(bucket(100), 128);
    assert_eq!(bucket(9999), 256);
}

#[test]
fn a_long_animation_of_a_large_gif_is_20_frames_of_72_px() {
    let frames: Vec<_> = (0..40u8).map(|i| (0, 0, 480, 384, [i * 6, 9, 9], 10, gif::DisposalMethod::Keep)).collect();
    let a = decode(&gif(&frames, 480, 384)).unwrap();
    assert_eq!((a.size(), a.frames.len()), ((ICON_PX, ICON_PX), MAX_FRAMES));
    let sheet = image::load_from_memory(&a.encode_png()).unwrap();
    assert_eq!((sheet.width(), sheet.height()), (ICON_PX * 20, ICON_PX));
    assert_eq!(atlas_cols(5000, 20), 1);
}
