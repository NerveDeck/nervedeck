//! The view of an editor's canvas as the window reads it: a [`crate::deck_view::DeckView`] whose icons are
//! named pictures. Only what the window draws is here.

use serde::Deserialize;

use crate::deck_view::DialBar;
use crate::profile_types::Control;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CanvasView {
    /// Counts up with every view of this canvas.
    pub rev: u64,
    pub profile: Option<String>,
    /// The folder or dial slot that is open in it.
    pub folder: Option<String>,
    pub cols: usize,
    pub rows: usize,
    /// The controls the tiles are on; empty for a grid.
    pub matrix: Vec<Vec<Control>>,
    /// The layout of the dial slot that is open.
    pub slot: Option<String>,
    pub tiles: Vec<CanvasTile>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CanvasTile {
    pub id: String,
    /// Its place in the list of cells it was read from.
    pub cell: usize,
    pub kind: String,
    /// Empty when it isn't shown.
    pub title: String,
    pub icon: Option<Picture>,
    /// A Lucide icon for its corner.
    pub badge: Option<String>,
    pub error: Option<String>,
    pub bar: Option<DialBar>,
    pub value_text: Option<String>,
    pub dial: Option<Dial>,
}

/// What a dial's display shows. A wheel or a trigger shows several actions at once (`items`), the one in
/// `focus` runs on a press.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Dial {
    pub layout: String,
    pub index: usize,
    pub count: usize,
    pub items: Vec<Option<DialFace>>,
    pub focus: Vec<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct DialFace {
    pub title: String,
    pub icon: Option<Picture>,
}

/// A processed icon. The PNG behind it is `~/<id>`: `frames` pictures of `w` × `h`, `cols` in a row.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Picture {
    pub id: String,
    pub w: u32,
    pub h: u32,
    pub frames: usize,
    pub cols: usize,
    pub delays_ms: Vec<u32>,
    pub mode: Mode,
    /// The colour around it, for [`Mode::Fill`]: `rgb(r, g, b)`.
    pub fill: Option<String>,
    /// A picture of its own, not a drawing in the ink: with no title it takes the whole tile.
    pub image: bool,
}

impl Picture {
    pub fn colour_around(&self) -> Option<[u8; 3]> {
        let mut parts = self.fill.as_deref()?.strip_prefix("rgb(")?.strip_suffix(')')?.split(',').map(|part| part.trim().parse().ok());
        Some([parts.next()??, parts.next()??, parts.next()??])
    }
}

/// How a picture sits in a round tile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Glyph,
    /// The tile takes the picture's colour.
    Fill,
    /// The picture covers the tile, which crops it.
    Cover,
}
