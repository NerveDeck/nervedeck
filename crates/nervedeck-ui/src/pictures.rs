//! The pictures on the canvas. Plugins send new ones all the time (album art), so only those on the screen are kept.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use gpui_kit::RenderImage;
use image::{imageops, Frame, ImageFormat, RgbaImage};
use nervedeck_api::IconImage;
use nervedeck_core::canvas_view::{CanvasView, Picture};

/// Where a picture is: the tile, and which of the actions on a dial's display.
type Place = (String, usize);

#[derive(Default)]
pub struct Pictures {
    /// By the engine's id. `None`: on its way, or it can't be shown.
    here: HashMap<String, Option<Arc<RenderImage>>>,
    /// What a place showed before: it stays until the new one is here, so nothing flickers.
    before: HashMap<Place, Arc<RenderImage>>,
}

fn places(view: &CanvasView) -> impl Iterator<Item = (Place, &Picture)> {
    view.tiles.iter().flat_map(|tile| {
        let faces = tile.dial.iter().flat_map(|dial| &dial.items).map(|face| face.as_ref().and_then(|face| face.icon.as_ref()));
        std::iter::once(tile.icon.as_ref()).chain(faces).enumerate().filter_map(|(n, icon)| Some(((tile.id.clone(), n), icon?)))
    })
}

impl Pictures {
    /// `n`: 0 for the tile's own, 1 and up for the actions on a dial's display.
    pub fn get(&self, tile: &str, n: usize, picture: &Picture) -> Option<Arc<RenderImage>> {
        let here = self.here.get(&picture.id).cloned().flatten();
        here.or_else(|| self.before.get(&(tile.to_owned(), n)).cloned())
    }

    /// The canvas goes from `old` to `new`. Returns what has to be fetched, and what is on no tile any more.
    pub fn turn(&mut self, old: &CanvasView, new: &CanvasView) -> (Vec<Picture>, Vec<Arc<RenderImage>>) {
        let shown: HashMap<Place, _> = places(old).filter_map(|(at, picture)| Some((at.clone(), self.get(&at.0, at.1, picture)?))).collect();
        let mut had: Vec<_> = self.before.drain().map(|(_, image)| image).collect();
        let mut fetch = Vec::new();
        let mut here = HashMap::new();
        for (at, picture) in places(new) {
            let known = self.here.get(&picture.id).cloned();
            if known.is_none() && !here.contains_key(&picture.id) {
                fetch.push(picture.clone());
            }
            let known = known.flatten();
            if let (None, Some(image)) = (&known, shown.get(&at)) {
                self.before.insert(at, image.clone());
            }
            here.insert(picture.id.clone(), known);
        }
        had.extend(std::mem::replace(&mut self.here, here).into_values().flatten());
        let kept: Vec<_> = self.here.values().flatten().chain(self.before.values()).map(|image| image.id).collect();
        had.retain(|image| !kept.contains(&image.id));
        had.sort_by_key(|image| image.id.0);
        had.dedup_by_key(|image| image.id);
        (fetch, had)
    }

    /// One that was fetched. Returns what isn't needed any more: it, or the ones it takes the place of.
    pub fn arrived(&mut self, id: &str, image: RenderImage, view: &CanvasView) -> Vec<Arc<RenderImage>> {
        let image = Arc::new(image);
        let Some(here) = self.here.get_mut(id) else { return vec![image] };
        let mut gone: Vec<_> = here.replace(image).into_iter().collect();
        gone.extend(places(view).filter(|(_, picture)| picture.id == id).filter_map(|(at, _)| self.before.remove(&at)));
        gone.retain(|image| !self.here.values().flatten().chain(self.before.values()).any(|kept| kept.id == image.id));
        gone.sort_by_key(|image| image.id.0);
        gone.dedup_by_key(|image| image.id);
        gone
    }
}

/// The pixels of a PNG in base64, as GPUI wants them (blue first).
fn pixels(png: &str) -> Result<RgbaImage, String> {
    let png = base64::engine::general_purpose::STANDARD.decode(png).map_err(|e| e.to_string())?;
    let mut all = image::load_from_memory_with_format(&png, ImageFormat::Png).map_err(|e| e.to_string())?.into_rgba8();
    all.chunks_exact_mut(4).for_each(|pixel| pixel.swap(0, 2));
    Ok(all)
}

/// A PNG in base64 that is one picture.
pub fn still(png: &str) -> Result<RenderImage, String> {
    Ok(RenderImage::new(vec![Frame::new(pixels(png)?)]))
}

/// Cut into its frames.
pub fn decode(picture: &Picture, answer: &IconImage) -> Result<RenderImage, String> {
    if picture.frames < 2 {
        return still(&answer.base64);
    }
    let all = pixels(&answer.base64)?;
    let (w, h, cols) = (picture.w, picture.h, picture.cols.max(1));
    let rows = picture.frames.div_ceil(cols);
    if w == 0 || h == 0 || all.width() as usize != w as usize * cols.min(picture.frames) || (all.height() as usize) < h as usize * rows {
        return Err(format!("{} frames of {w} × {h} are not in {} × {}", picture.frames, all.width(), all.height()));
    }
    let frame = |n: usize| {
        let still = imageops::crop_imm(&all, (n % cols) as u32 * w, (n / cols) as u32 * h, w, h).to_image();
        let delay = picture.delays_ms.get(n).copied().unwrap_or(100);
        Frame::from_parts(still, 0, 0, image::Delay::from_saturating_duration(Duration::from_millis(delay.into())))
    };
    Ok(RenderImage::new((0..picture.frames).map(frame).collect::<Vec<_>>()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nervedeck_core::canvas_view::CanvasTile;

    fn view(tiles: &[(&str, &str)]) -> CanvasView {
        let tile = |(id, picture): &(&str, &str)| CanvasTile { id: (*id).into(), icon: Some(Picture { id: (*picture).into(), ..Default::default() }), ..Default::default() };
        CanvasView { tiles: tiles.iter().map(tile).collect(), ..Default::default() }
    }

    fn png(w: u32, h: u32, of: impl Fn(u32, u32) -> [u8; 4]) -> IconImage {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_fn(w, h, |x, y| image::Rgba(of(x, y))).write_to(&mut bytes, ImageFormat::Png).unwrap();
        IconImage { mime: "image/png".into(), base64: base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()), forever: true }
    }

    fn dot() -> RenderImage {
        decode(&Picture::default(), &png(1, 1, |_, _| [1, 2, 3, 255])).unwrap()
    }

    fn ids(pictures: &[Picture]) -> Vec<&str> {
        pictures.iter().map(|picture| &*picture.id).collect()
    }

    #[test]
    fn a_tile_keeps_its_picture_until_the_next_is_here() {
        let mut pictures = Pictures::default();
        let shown = |pictures: &Pictures, picture: &str| pictures.get("tile", 0, &Picture { id: picture.into(), ..Default::default() }).map(|image| image.id);
        let (none, one, two, three) = (CanvasView::default(), view(&[("tile", "1"), ("other", "1")]), view(&[("tile", "2"), ("other", "1")]), view(&[("tile", "3")]));

        let (fetch, gone) = pictures.turn(&none, &one);
        assert_eq!((ids(&fetch), gone.len(), shown(&pictures, "1")), (vec!["1"], 0, None), "fetched once for both");
        assert!(pictures.arrived("1", dot(), &one).is_empty());
        let first = shown(&pictures, "1").unwrap();

        let (fetch, gone) = pictures.turn(&one, &two);
        assert_eq!((ids(&fetch), gone.len(), shown(&pictures, "2")), (vec!["2"], 0, Some(first)));
        // The next one is here before this one.
        let (fetch, gone) = pictures.turn(&two, &three);
        assert_eq!((ids(&fetch), gone.len(), shown(&pictures, "3")), (vec!["3"], 0, Some(first)));
        assert_eq!(pictures.arrived("2", dot(), &three).len(), 1, "too late");
        let gone = pictures.arrived("3", dot(), &three);
        assert_eq!(gone.iter().map(|image| image.id).collect::<Vec<_>>(), [first]);
        assert!(shown(&pictures, "3").is_some_and(|now| now != first));

        let (fetch, gone) = pictures.turn(&three, &none);
        assert_eq!((fetch.len(), gone.len()), (0, 1), "nothing is kept");
        assert!(pictures.here.is_empty() && pictures.before.is_empty());
    }

    #[test]
    fn an_animation_is_cut_into_its_frames() {
        // Three frames of 2 × 1, two in a row; each has its number as its red.
        let atlas = png(4, 2, |x, y| [(x / 2 + y * 2) as u8, 7, 9, 255]);
        let picture = Picture { w: 2, h: 1, frames: 3, cols: 2, delays_ms: vec![40, 50], ..Default::default() };
        let image = decode(&picture, &atlas).unwrap();
        assert_eq!(image.frame_count(), 3);
        for n in 0..3 {
            assert_eq!(image.as_bytes(n).unwrap(), [9, 7, n as u8, 255, 9, 7, n as u8, 255]);
        }
        assert_eq!([0, 1, 2].map(|n| Duration::from(image.delay(n)).as_millis()), [40, 50, 100]);
        assert!(decode(&Picture { frames: 9, ..picture }, &atlas).is_err(), "more than there are");
    }
}
