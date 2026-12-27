//! One icon renderer for every screen (plans/ICON_PIPELINE_PLAN.md).
//!
//! A consumer is handed a finished small image and a descriptor, never a ref, a source format
//! or a tint rule. The image is a PNG **atlas**: the frames side by side in one row, each
//! `w` × `h`, in rows of [`atlas_cols`] frames (an atlas is at most [`MAX_ATLAS_PX`] wide: a phone's
//! GPU cannot take a wider texture); a still is a one-frame atlas. Animation lives in the descriptor (`delays_ms`),
//! not the codec: only a GIF animates, an SVG is always a still.
//!
//! * [`decode`]: PNG, ICO, WebP, JPEG, GIF; every GIF frame composed (disposal and offsets
//!   applied), capped to [`MAX_FRAMES`] and [`MIN_FRAME_MS`].
//! * [`render_image_svg`]: an image that happens to be a vector (an imported or pushed SVG).
//! * [`render_svg`]: Lucide, a glyph and not an image: rasterised live at the size asked for.
//!
//! Every **image** comes out [`ICON_PX`] × [`ICON_PX`], whatever its source, and that one master is
//! what every screen gets: a Stream Deck key's worth of pixels.

pub mod lucide;

use std::io::Cursor;

use image::{imageops::FilterType, AnimationDecoder, ImageFormat, RgbaImage};
use sha2::{Digest, Sha256};

/// Bumped when the output of the renderer changes: stored masters of an older one are rebuilt.
pub const PIPELINE_VERSION: u32 = 4;
/// An animated icon keeps at most this many frames.
pub const MAX_FRAMES: usize = 20;
/// Frames are at least this far apart (~12 fps): frames are dropped to fit.
pub const MIN_FRAME_MS: u32 = 80;
/// The size of every image, still or animated, on every screen (a Stream Deck key's 72 × 72). Not
/// configurable per device.
pub const ICON_PX: u32 = 72;
/// Sizes a Lucide glyph may be asked for; the host rounds up.
pub const BUCKETS: [u32; 7] = [32, 48, 64, 96, 128, 192, 256];
/// Widest atlas the renderer will make.
pub const MAX_ATLAS_PX: u32 = 4096;
/// A decoded source larger than this on a side is refused (a decompression bomb).
pub const MAX_SOURCE_PX: u32 = 4096;

/// How an image sits in a round container (what `lib/iconBackdrop.js` computed in a canvas).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Transparent border: show it as is.
    #[default]
    Glyph,
    /// An opaque border of one colour: the container takes that colour.
    Fill,
    /// An opaque border of mixed colours: scale to fill and let the container crop.
    Cover,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Glyph => "glyph",
            Mode::Fill => "fill",
            Mode::Cover => "cover",
        }
    }
    pub fn parse(s: &str) -> Mode {
        match s {
            "fill" => Mode::Fill,
            "cover" => Mode::Cover,
            _ => Mode::Glyph,
        }
    }
}

/// A processed icon: its frames in memory.
#[derive(Debug, Clone)]
pub struct Atlas {
    pub frames: Vec<RgbaImage>,
    /// Per frame; empty for a still.
    pub delays_ms: Vec<u32>,
    pub mode: Mode,
    /// `rgb(r, g, b)` for [`Mode::Fill`].
    pub fill: Option<String>,
}

/// What a consumer gets in place of a ref.
#[derive(Debug, Clone, PartialEq)]
pub struct Descriptor {
    pub id: String,
    /// One frame's size.
    pub w: u32,
    pub h: u32,
    pub frames: u32,
    /// Frames per row of the atlas.
    pub cols: u32,
    pub delays_ms: Vec<u32>,
    pub mode: Mode,
    pub fill: Option<String>,
}

#[derive(Debug)]
pub enum Error {
    Decode(String),
    TooBig(String),
    Svg(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Decode(m) | Error::TooBig(m) | Error::Svg(m) => f.write_str(m),
        }
    }
}
impl std::error::Error for Error {}

/// Frames per row of an atlas of `frames` frames, each `w` wide: as many as fit in [`MAX_ATLAS_PX`].
pub fn atlas_cols(w: u32, frames: u32) -> u32 {
    (MAX_ATLAS_PX / w.max(1)).clamp(1, frames.max(1))
}

/// The smallest bucket that holds `px` (the largest if none does).
pub fn bucket(px: u32) -> u32 {
    BUCKETS.iter().copied().find(|b| *b >= px).unwrap_or(BUCKETS[BUCKETS.len() - 1])
}

/// A stable id: hex of the first 8 bytes of SHA-256 over the parts (length-prefixed) and the
/// pipeline version.
pub fn hash_id(parts: &[&[u8]]) -> String {
    let mut h = Sha256::new();
    h.update(PIPELINE_VERSION.to_be_bytes());
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p);
    }
    hex(&h.finalize()[..8])
}

/// Hex SHA-256 of some bytes (a file's content hash).
pub fn content_hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes)[..16])
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Atlas {
    pub fn still(img: RgbaImage) -> Atlas {
        let (mode, fill) = classify(&img);
        Atlas { frames: vec![img], delays_ms: Vec::new(), mode, fill }
    }

    pub fn is_animated(&self) -> bool {
        self.frames.len() > 1
    }

    pub fn size(&self) -> (u32, u32) {
        self.frames.first().map_or((0, 0), |f| f.dimensions())
    }

    pub fn descriptor(&self, id: String) -> Descriptor {
        let (w, h) = self.size();
        Descriptor {
            id,
            w,
            h,
            frames: self.frames.len() as u32,
            cols: atlas_cols(w, self.frames.len() as u32),
            delays_ms: self.delays_ms.clone(),
            mode: self.mode,
            fill: self.fill.clone(),
        }
    }

    /// The atlas as one PNG: frames in rows of [`atlas_cols`].
    pub fn encode_png(&self) -> Vec<u8> {
        let (w, h) = self.size();
        let n = self.frames.len() as u32;
        let cols = atlas_cols(w, n);
        let rows = n.max(1).div_ceil(cols);
        let mut sheet = RgbaImage::new(w * cols, h.max(1) * rows);
        for (i, f) in self.frames.iter().enumerate() {
            let i = i as u32;
            image::imageops::replace(&mut sheet, f, ((i % cols) * w) as i64, ((i / cols) * h) as i64);
        }
        let mut out = Vec::new();
        // Encoded once and kept, so the slow, small setting; writing to a Vec cannot fail.
        let enc = image::codecs::png::PngEncoder::new_with_quality(&mut out, image::codecs::png::CompressionType::Best, image::codecs::png::FilterType::Adaptive);
        let _ = sheet.write_with_encoder(enc);
        out
    }

    /// Rebuild an atlas from its PNG and descriptor fields (a stored master).
    pub fn from_png(png: &[u8], frames: u32, cols: u32, delays_ms: Vec<u32>, mode: Mode, fill: Option<String>) -> Result<Atlas, Error> {
        let sheet = image::load_from_memory_with_format(png, ImageFormat::Png).map_err(|e| Error::Decode(e.to_string()))?.to_rgba8();
        let n = frames.max(1);
        let cols = cols.clamp(1, n);
        let rows = n.div_ceil(cols);
        let (w, h) = (sheet.width() / cols, sheet.height() / rows);
        let out = (0..n).map(|i| image::imageops::crop_imm(&sheet, (i % cols) * w, (i / cols) * h, w, h).to_image()).collect();
        Ok(Atlas { frames: out, delays_ms, mode, fill })
    }

}

/// An image as a key shows it: scaled (up or down) to fit [`ICON_PX`] square, keeping its aspect,
/// centred on transparency.
fn square(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    if (w, h) == (ICON_PX, ICON_PX) {
        return img.clone();
    }
    let scale = ICON_PX as f32 / w.max(h).max(1) as f32;
    let nw = ((w as f32 * scale).round() as u32).clamp(1, ICON_PX);
    let nh = ((h as f32 * scale).round() as u32).clamp(1, ICON_PX);
    let small = image::imageops::resize(img, nw, nh, FilterType::Lanczos3);
    let mut out = RgbaImage::new(ICON_PX, ICON_PX);
    image::imageops::replace(&mut out, &small, i64::from((ICON_PX - nw) / 2), i64::from((ICON_PX - nh) / 2));
    out
}

/// A still image: classified as it is, then squared (the padding must not read as its border).
fn still_image(img: &RgbaImage) -> Atlas {
    let (mode, fill) = classify(img);
    Atlas { frames: vec![square(img)], delays_ms: Vec::new(), mode, fill }
}

/// A vector used as an image (an imported or pushed SVG): one [`ICON_PX`] still.
pub fn render_image_svg(svg: &str, tint: Option<&str>) -> Result<Atlas, Error> {
    let drawn = render_svg(svg, tint, ICON_PX)?;
    Ok(still_image(&drawn.frames[0]))
}

/// `#rgb` / `#rrggbb` only: spliced into SVG markup.
pub fn is_hex_color(c: &str) -> bool {
    c.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 6) && h.chars().all(|ch| ch.is_ascii_hexdigit()))
}

/// Rasterise a vector at `px`, drawing `currentColor` in `tint` (when it is a hex colour).
/// Always a still.
pub fn render_svg(svg: &str, tint: Option<&str>, px: u32) -> Result<Atlas, Error> {
    let tinted;
    let svg = match tint.filter(|t| is_hex_color(t)) {
        Some(t) => {
            tinted = svg.replace("currentColor", t);
            tinted.as_str()
        }
        None => svg,
    };
    let mut options = resvg::usvg::Options::default();
    // A photo inside the file is drawn. A path to another file is not: icons come from plugins and phones.
    options.image_href_resolver.resolve_string = Box::new(|_, _| None);
    let tree = resvg::usvg::Tree::from_str(svg, &options).map_err(|e| Error::Svg(e.to_string()))?;
    let size = tree.size();
    let (sw, sh) = (size.width().max(1.0), size.height().max(1.0));
    let scale = px as f32 / sw.max(sh);
    let w = ((sw * scale).round() as u32).max(1);
    let h = ((sh * scale).round() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h).ok_or_else(|| Error::Svg("empty image".into()))?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(w as f32 / sw, h as f32 / sh), &mut pixmap.as_mut());
    let mut img = RgbaImage::new(w, h);
    for (dst, src) in img.pixels_mut().zip(pixmap.pixels()) {
        let c = src.demultiply();
        *dst = image::Rgba([c.red(), c.green(), c.blue(), c.alpha()]);
    }
    // A glyph whatever its shape. Classifying is for pictures: a line icon with strokes along its
    // border (Lucide's `copy`, `layers`) would read as solid and get a disc in its own colour.
    Ok(Atlas { frames: vec![img], delays_ms: Vec::new(), mode: Mode::Glyph, fill: None })
}

/// Read a source's pixel size from its header without decoding it, to refuse a bomb early.
fn check_dims(w: u32, h: u32) -> Result<(), Error> {
    if w > MAX_SOURCE_PX || h > MAX_SOURCE_PX {
        return Err(Error::TooBig(format!("image is {w}×{h}; the limit is {MAX_SOURCE_PX}×{MAX_SOURCE_PX}")));
    }
    Ok(())
}

// ── Key art ─────────────────────────────────────────────────────────────────

/// Where plugins that follow Stream Deck's layout draw a key's glyph: half its size, high up, over
/// the room left for the title (`x, y, side` as parts of the image's side).
const KEY_ART: (f32, f32, f32) = (0.25, 6.0 / 72.0, 0.5);
/// A glyph this big in its image (or bigger) has the size its author gave it.
const PADDED: f32 = 0.62;
/// Less than this is a mark placed on purpose, not a glyph.
const SPECK: f32 = 0.2;
/// The part of its square a glyph takes (Lucide: 20 of 24).
const GLYPH: f32 = 20.0 / 24.0;

/// The square (`x, y, side`) of a see-through image that its glyph should be drawn from, when the
/// glyph is small in it: the layout's own box if it lies there (so it comes out just as the built-in
/// icon it often is), else the glyph with a built-in icon's margin around it.
fn glyph_square(img: &RgbaImage) -> Option<(f32, f32, f32)> {
    let side = img.width().max(img.height()) as f32;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (x, y, _) in img.enumerate_pixels().filter(|(_, _, p)| p.0[3] >= 24) {
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
    }
    let long = x1.saturating_sub(x0).max(y1.saturating_sub(y0)) as f32;
    if x0 == u32::MAX || long < side * SPECK || long > side * PADDED || classify(img).0 != Mode::Glyph {
        return None;
    }
    let (ax, ay, a) = (KEY_ART.0 * side, KEY_ART.1 * side, KEY_ART.2 * side);
    let slack = side / 72.0;
    let inside = |lo: u32, hi: u32, at: f32| lo as f32 >= at - slack && hi as f32 <= at + a + slack;
    if img.width() == img.height() && inside(x0, x1, ax) && inside(y0, y1, ay) {
        return Some((ax, ay, a));
    }
    let s = long / GLYPH;
    Some(((x0 + x1) as f32 / 2.0 - s / 2.0, (y0 + y1) as f32 / 2.0 - s / 2.0, s))
}

/// `square` of `img` at [`ICON_PX`] (it may reach outside the image: that part is see-through).
fn cut(img: &RgbaImage, (x, y, side): (f32, f32, f32)) -> Atlas {
    let n = (side.round() as u32).max(1);
    let mut part = RgbaImage::new(n, n);
    image::imageops::replace(&mut part, img, -(x.round() as i64), -(y.round() as i64));
    Atlas { frames: vec![square(&part)], delays_ms: Vec::new(), mode: Mode::Glyph, fill: None }
}

/// A key's artwork as the plain glyph in it: a file whose glyph is drawn small, with room for a title
/// under it. Every screen adds that room itself, so it would be left twice and the glyph come out
/// tiny. None for anything else (an image that fills its frame, an animation).
pub fn key_art_glyph(bytes: &[u8], svg: bool, tint: Option<&str>) -> Option<Atlas> {
    if svg {
        let text = std::str::from_utf8(bytes).ok()?;
        let (_, _, side) = glyph_square(render_svg(text, tint, ICON_PX).ok()?.frames.first()?)?;
        // Drawn again as large as it takes for the cut to be sharp.
        let drawn = render_svg(text, tint, (ICON_PX as f32 * ICON_PX as f32 / side).ceil() as u32).ok()?;
        let img = drawn.frames.first()?;
        return Some(cut(img, glyph_square(img)?));
    }
    let format = image::guess_format(bytes).ok().filter(|f| *f != ImageFormat::Gif)?;
    let img = load(bytes, format).ok()?;
    Some(cut(&img, glyph_square(&img)?))
}

/// An image to choose from a list of many: as the screens draw it in `ink`, but a GIF is at rest, and only its
/// first frame is read.
pub fn still(bytes: &[u8], svg: bool, ink: &str) -> Result<Atlas, Error> {
    let mut atlas = if svg {
        match key_art_glyph(bytes, true, Some(ink)) {
            Some(glyph) => glyph,
            None => render_image_svg(std::str::from_utf8(bytes).map_err(|e| Error::Svg(e.to_string()))?, Some(ink))?,
        }
    } else {
        let format = format_of(bytes)?;
        let img = load(bytes, format)?;
        match glyph_square(&img).filter(|_| format != ImageFormat::Gif) {
            Some(square) => cut(&img, square),
            None => still_image(&img),
        }
    };
    keep_visible(&mut atlas, ink);
    Ok(atlas)
}

/// Perceived lightness of a colour, 0 to 255.
fn lightness(p: [u8; 3]) -> u32 {
    (u32::from(p[0]) * 299 + u32::from(p[1]) * 587 + u32::from(p[2]) * 114) / 1000
}

fn hex_rgb(c: &str) -> Option<[u8; 3]> {
    let h = c.strip_prefix('#').filter(|_| is_hex_color(c))?;
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(if h.len() == 3 { [(n >> 8) as u8 * 17, (n >> 4 & 15) as u8 * 17, (n & 15) as u8 * 17] } else { [(n >> 16) as u8, (n >> 8) as u8, n as u8] })
}

/// Whether all that is drawn is plain white, or plain black: a glyph with no colour of its own, that
/// a screen may draw in its ink.
pub fn is_plain(atlas: &Atlas) -> bool {
    atlas.frames.iter().all(|f| plain(f, true) || plain(f, false))
}

/// Whether every visible pixel is (nearly) white, or black if not `white`; something must be drawn.
fn plain(img: &RgbaImage, white: bool) -> bool {
    let mut drawn = img.pixels().map(|p| p.0).filter(|p| p[3] >= 32).peekable();
    drawn.peek().is_some() && drawn.all(|p| {
        let (lo, hi) = (p[0].min(p[1]).min(p[2]), p[0].max(p[1]).max(p[2]));
        hi - lo <= 16 && if white { lo >= 216 } else { hi <= 40 }
    })
}

/// The colour to redraw `img` in, when it would vanish where icons are drawn in `ink`: a
/// see-through glyph in plain white (what Stream Deck plugins ship) where the ink is dark, or one
/// in plain black where it is light. Anything with a colour, a grey or a background is a picture
/// and stays as it is.
fn lost_glyph(img: &RgbaImage, ink: &str) -> Option<[u8; 3]> {
    let ink = hex_rgb(ink)?;
    let dark_ink = lightness(ink) < 128;
    (plain(img, dark_ink) && classify(img).0 == Mode::Glyph).then_some(ink)
}

/// Redraw a still in `ink` if it would be lost there (white on light, black on dark). True if
/// it was redrawn.
pub fn keep_visible(atlas: &mut Atlas, ink: &str) -> bool {
    let [frame] = atlas.frames.as_mut_slice() else { return false };
    let Some([r, g, b]) = lost_glyph(frame, ink) else { return false };
    for p in frame.pixels_mut() {
        p.0 = [r, g, b, p.0[3]];
    }
    true
}

/// Decode a PNG, ICO, WebP, JPEG or GIF to [`ICON_PX`] frames. A GIF keeps every frame composed (up
/// to [`MAX_FRAMES`], spaced at least [`MIN_FRAME_MS`] apart); anything else is one frame.
pub fn decode(bytes: &[u8]) -> Result<Atlas, Error> {
    let format = format_of(bytes)?;
    if format == ImageFormat::Gif {
        let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(|e| Error::Decode(e.to_string()))?;
        let (w, h) = image::ImageDecoder::dimensions(&decoder);
        check_dims(w, h)?;
        // Keep only the small frame; a 480×384 GIF of 120 frames is 88 MB decoded.
        let mut frames = Vec::new();
        let mut delays = Vec::new();
        for frame in decoder.into_frames() {
            let frame = frame.map_err(|e| Error::Decode(e.to_string()))?;
            let (n, d) = frame.delay().numer_denom_ms();
            delays.push(if d == 0 { 100 } else { n / d });
            frames.push(square(frame.buffer()));
            if frames.len() > 4000 {
                return Err(Error::TooBig("too many frames".into()));
            }
        }
        if frames.is_empty() {
            return Err(Error::Decode("image has no frames".into()));
        }
        return Ok(retime(frames, delays));
    }
    Ok(still_image(&load(bytes, format)?))
}

fn format_of(bytes: &[u8]) -> Result<ImageFormat, Error> {
    image::guess_format(bytes).map_err(|_| Error::Decode("not a supported image".into()))
}

/// The image, or the first frame of one that moves.
fn load(bytes: &[u8], format: ImageFormat) -> Result<RgbaImage, Error> {
    let (w, h) = peek_dims(bytes, format);
    check_dims(w, h)?;
    Ok(image::load_from_memory_with_format(bytes, format).map_err(|e| Error::Decode(e.to_string()))?.to_rgba8())
}

fn peek_dims(bytes: &[u8], format: ImageFormat) -> (u32, u32) {
    image::ImageReader::with_format(Cursor::new(bytes), format).into_dimensions().unwrap_or((0, 0))
}

/// Browsers show a GIF delay of 0 or 1 (10 ms) as 100 ms; so does this.
fn gif_delay(ms: u32) -> u32 {
    if ms <= 10 {
        100
    } else {
        ms
    }
}

/// Fit a frame list to the caps: at most [`MAX_FRAMES`], at least [`MIN_FRAME_MS`] apart, over
/// the same total duration. One frame stays a still.
fn retime(frames: Vec<RgbaImage>, delays: Vec<u32>) -> Atlas {
    let delays: Vec<u32> = delays.into_iter().map(gif_delay).collect();
    let n = frames.len();
    if n == 1 {
        return Atlas::still(frames.into_iter().next().unwrap());
    }
    let total: u32 = delays.iter().sum();
    let (frames, delays) = if n <= MAX_FRAMES && delays.iter().all(|d| *d >= MIN_FRAME_MS) {
        (frames, delays)
    } else {
        let k = n.min(MAX_FRAMES).min((total / MIN_FRAME_MS).max(1) as usize);
        let step = total as f64 / k as f64;
        // Source frame i covers [start_i, start_i + delay_i); output frame j shows the one at its start.
        let mut starts = Vec::with_capacity(n);
        let mut t = 0u32;
        for d in &delays {
            starts.push(t);
            t += d;
        }
        let mut out_frames = Vec::with_capacity(k);
        for j in 0..k {
            let at = (j as f64 * step) as u32;
            let i = starts.partition_point(|s| *s <= at).saturating_sub(1).min(n - 1);
            out_frames.push(frames[i].clone());
        }
        let each = (step.round() as u32).max(MIN_FRAME_MS);
        (out_frames, vec![each; k])
    };
    if frames.len() == 1 {
        return Atlas::still(frames.into_iter().next().unwrap());
    }
    let (mode, fill) = classify(&frames[0]);
    Atlas { frames, delays_ms: delays, mode, fill }
}

/// The border classification of `lib/iconBackdrop.js`, on the first frame at 32 px.
pub fn classify(img: &RgbaImage) -> (Mode, Option<String>) {
    const SIZE: u32 = 32;
    let small = image::imageops::resize(img, SIZE, SIZE, FilterType::Triangle);
    let (a, b, m, q1, q3) = (2, SIZE - 3, SIZE >> 1, SIZE >> 2, SIZE - 1 - (SIZE >> 2));
    let points = [
        (a, a), (b, a), (a, b), (b, b), (m, a), (m, b), (a, m), (b, m),
        (q1, a), (q3, a), (q1, b), (q3, b), (a, q1), (a, q3), (b, q1), (b, q3),
    ];
    let opaque: Vec<[u8; 3]> = points
        .iter()
        .filter_map(|&(x, y)| {
            let p = small.get_pixel(x, y).0;
            (p[3] >= 200).then_some([p[0], p[1], p[2]])
        })
        .collect();
    if opaque.len() < points.len() / 2 {
        return (Mode::Glyph, None);
    }
    let avg: Vec<i32> = (0..3).map(|c| (opaque.iter().map(|p| p[c] as i32).sum::<i32>() as f32 / opaque.len() as f32).round() as i32).collect();
    let uniform = opaque.iter().all(|p| (0..3).all(|c| (p[c] as i32 - avg[c]).abs() <= 28));
    if uniform {
        (Mode::Fill, Some(format!("rgb({}, {}, {})", avg[0], avg[1], avg[2])))
    } else {
        (Mode::Cover, None)
    }
}

#[cfg(test)]
mod tests;
