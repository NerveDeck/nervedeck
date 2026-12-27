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

#[test]
fn a_plain_white_glyph_is_redrawn_where_the_ink_is_dark() {
    let white = MIC.replace("currentColor", "#fff");
    let drawn = |svg: &str, ink: &str| {
        let mut a = render_image_svg(svg, Some(ink)).unwrap();
        let redrawn = keep_visible(&mut a, ink);
        (redrawn, a.frames[0].pixels().filter(|p| p[3] > 200).map(|p| [p[0], p[1], p[2]]).next().unwrap())
    };
    assert_eq!(drawn(&white, "#111111"), (true, [17, 17, 17]));
    assert_eq!(drawn(&white, "#f5f5f5"), (false, [255, 255, 255]), "it reads there: untouched");
    assert_eq!(drawn(&MIC.replace("currentColor", "#000"), "#f5f5f5"), (true, [245, 245, 245]));
    // Colour is meaning, and a filled image is a picture.
    assert!(!drawn(&MIC.replace("currentColor", "#1db954"), "#111111").0);
    let mut tile = decode(&png(72, 72, [255, 255, 255, 255])).unwrap();
    assert!(!keep_visible(&mut tile, "#111111"));
    let mut empty = decode(&png(72, 72, [255, 255, 255, 0])).unwrap();
    assert!(!keep_visible(&mut empty, "#111111"));
}

#[test]
fn key_art_with_room_for_a_title_comes_out_like_a_built_in_icon() {
    const CLOCK: &str = r##"<circle cx="12" cy="12" r="10"/><path d="M12 6v6l4 2"/>"##;
    let svg = |size: u32, place: &str| {
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}"><g transform="{place}" fill="none" stroke="#fff" stroke-width="2">{CLOCK}</g></svg>"##)
    };
    let bounds = |a: &Atlas| {
        let on: Vec<(u32, u32)> = a.frames[0].enumerate_pixels().filter(|(_, _, p)| p.0[3] >= 64).map(|(x, y, _)| (x, y)).collect();
        let (xs, ys) = (on.iter().map(|p| p.0), on.iter().map(|p| p.1));
        [xs.clone().min().unwrap(), ys.clone().min().unwrap(), xs.max().unwrap() + 1, ys.max().unwrap() + 1]
    };
    let near = |a: [u32; 4], b: [u32; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
    let built_in = bounds(&render_svg(&svg(24, ""), None, ICON_PX).unwrap());
    let art = svg(72, "translate(18 6) scale(1.5)");
    let fitted = key_art_glyph(art.as_bytes(), true, None).unwrap();
    assert_eq!(fitted.size(), (ICON_PX, ICON_PX));
    assert!(near(bounds(&fitted), built_in), "{:?} is not {built_in:?}", bounds(&fitted));
    // The same art as a @2x PNG, and a small glyph somewhere else in its frame.
    let big = render_svg(&art, None, 144).unwrap().encode_png();
    assert!(near(bounds(&key_art_glyph(&big, false, None).unwrap()), built_in));
    let centred = svg(72, "translate(18 18) scale(1.5)");
    let b = bounds(&key_art_glyph(centred.as_bytes(), true, None).unwrap());
    assert!(b[0].abs_diff(72 - b[2]) <= 1 && b[1].abs_diff(72 - b[3]) <= 1 && b[2] - b[0] >= 54, "{b:?}");
}

#[test]
fn an_image_that_fills_its_frame_keeps_its_size() {
    let full = MIC.replace("currentColor", "#fff").replace("M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3Z", "M2 2h20v20h-20z");
    assert!(key_art_glyph(full.as_bytes(), true, None).is_none());
    assert!(key_art_glyph(&png(72, 72, [200, 30, 30, 255]), false, None).is_none(), "a tile");
    assert!(key_art_glyph(&png(72, 72, [0, 0, 0, 0]), false, None).is_none(), "nothing drawn");
    assert!(key_art_glyph(b"junk", false, None).is_none());
}

#[test]
fn a_photo_inside_a_vector_is_drawn_but_no_other_file() {
    const RED: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";
    let draw = |href: &str| {
        let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><image href="{href}" width="8" height="8"/></svg>"#);
        *render_svg(&svg, None, 8).unwrap().frames[0].get_pixel(4, 4)
    };
    assert_eq!(draw(&format!("data:image/png;base64,{RED}")).0, [255, 0, 0, 255]);

    let file = std::env::temp_dir().join(format!("nervedeck-icon-{}.png", std::process::id()));
    image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255])).save(&file).unwrap();
    let drawn = draw(file.to_str().unwrap());
    std::fs::remove_file(&file).unwrap();
    assert_eq!(drawn.0[3], 0, "it read a file of this PC");
}

#[test]
fn a_still_is_what_the_screens_draw_and_the_first_frame_of_what_moves() {
    use gif::DisposalMethod::Keep;
    let moving = gif(&[(0, 0, 8, 8, [255, 0, 0], 10, Keep), (0, 0, 8, 8, [0, 0, 255], 10, Keep)], 8, 8);
    let still = super::still(&moving, false, "#111111").unwrap();
    assert_eq!((still.frames.len(), still.size(), still.frames[0].get_pixel(36, 36).0), (1, (ICON_PX, ICON_PX), [255, 0, 0, 255]));
    let picture = png(40, 40, [10, 200, 30, 255]);
    assert_eq!(super::still(&picture, false, "#111111").unwrap().frames, decode(&picture).unwrap().frames);
    let glyph = super::still(MIC.as_bytes(), true, "#ff0000").unwrap();
    assert!(glyph.frames[0].pixels().filter(|p| p[3] > 200).all(|p| p[0] > 200 && p[1] < 60), "in the ink");
    assert!(super::still(b"hello", false, "#111111").is_err() && super::still(b"hello", true, "#111111").is_err());
}
