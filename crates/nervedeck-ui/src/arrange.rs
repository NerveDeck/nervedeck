//! Where everything on the canvas is: one rule for every layout. The rows of its controls from the top, each in
//! the middle; a display strip from edge to edge, each of its parts above its dial; a ring in a circle.

use std::f32::consts::TAU;

use nervedeck_core::canvas_view::CanvasView;
use nervedeck_core::deck_view::DECK_COLS;
use nervedeck_core::profile_types::{Control, Shape, Size};

/// A key's side, and the room between two of them.
const KEY: f32 = 46.;
const GAP: f32 = 7.;
/// A key is never drawn bigger than this many times its size.
const MOST: f32 = 3.;
/// A ring's side. Its circle is three quarters of it, so its keys need some room of their own.
const RING: f32 = 270.;
const RING_MOST: f32 = 2.3;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn middle(&self) -> (f32, f32) {
        (self.x + self.w / 2., self.y + self.h / 2.)
    }
}

/// A control and the cell of the profile that is on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub cell: usize,
    pub at: Rect,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Arrangement {
    pub w: f32,
    pub h: f32,
    pub most: f32,
    pub keys: Vec<Spot>,
    pub dials: Vec<Spot>,
    /// The display strips, and the part of them above each dial.
    pub strips: Vec<Rect>,
    pub sections: Vec<Spot>,
    /// The keys are round, on a circle.
    pub ring: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

/// `shape` and `strip`: what the profile's layout says of itself.
pub fn arrange(view: &CanvasView, shape: Option<Shape>, strip: Option<Size>) -> Arrangement {
    if view.matrix.is_empty() {
        let mut grid = rows(&vec![vec![Control::Key; view.cols.max(1)]; view.rows.max(1)], None);
        for (n, key) in grid.keys.iter_mut().enumerate() {
            key.cell = n / view.cols.max(1) * DECK_COLS + n % view.cols.max(1);
        }
        return grid;
    }
    // A slot that is open has a picture of its own, whatever it is in.
    match shape.filter(|_| view.slot.is_none()) {
        Some(Shape::Ring) => ring(view.matrix.iter().flatten().filter(|c| **c == Control::Key).count()),
        None => rows(&view.matrix, strip),
    }
}

fn rows(matrix: &[Vec<Control>], strip: Option<Size>) -> Arrangement {
    let along = |n: usize| n as f32 * (KEY + GAP);
    let parts = |row: &[Control]| row.iter().filter(|c| **c == Control::Strip).count();
    let widest = matrix.iter().filter(|row| parts(row) == 0).map(Vec::len).max().unwrap_or(0).max(1);
    let mut out = Arrangement { w: along(widest) - GAP, most: MOST, ..Default::default() };
    let mut y = 0.;
    for row in matrix {
        let n = parts(row);
        if n > 0 {
            let w = out.w / n as f32;
            let h = strip.filter(|s| s.w > 0 && s.h > 0).map_or(w / 2., |s| out.w * s.h as f32 / s.w as f32);
            out.strips.push(Rect { x: 0., y, w: out.w, h });
            out.sections.extend((0..n).map(|i| Spot { cell: 0, at: Rect { x: i as f32 * w, y, w, h } }));
            y += h + GAP;
            continue;
        }
        let left = (out.w - (along(row.len()) - GAP)) / 2.;
        for (i, control) in row.iter().enumerate() {
            let at = Rect { x: left + along(i), y, w: KEY, h: KEY };
            match control {
                Control::Key => out.keys.push(Spot { cell: out.keys.len(), at }),
                Control::Dial => {
                    // Under its part of the strip.
                    let at = out.sections.get(out.dials.len()).map_or(at, |over| {
                        let d = KEY.min(over.at.w);
                        Rect { x: over.at.x + (over.at.w - d) / 2., y, w: d, h: d }
                    });
                    out.dials.push(Spot { cell: 0, at });
                }
                Control::Strip | Control::Gap => {}
            }
        }
        y += KEY + GAP;
    }
    out.h = (y - GAP).max(0.);
    // A profile holds its keys first, then its dials.
    let keys = out.keys.len();
    for list in [&mut out.dials, &mut out.sections] {
        list.iter_mut().enumerate().for_each(|(n, spot)| spot.cell = keys + n);
    }
    out
}

fn ring(keys: usize) -> Arrangement {
    let radius = RING * 0.375;
    let apart = 2. * radius * (TAU / 2. / keys.max(2) as f32).sin();
    let d = KEY.min(apart * 0.86);
    let at = |n: usize| {
        let (sin, cos) = (TAU * n as f32 / keys as f32 - TAU / 4.).sin_cos();
        Rect { x: RING / 2. + radius * cos - d / 2., y: RING / 2. + radius * sin - d / 2., w: d, h: d }
    };
    Arrangement { w: RING, h: RING, most: RING_MOST, keys: (0..keys).map(|cell| Spot { cell, at: at(cell) }).collect(), ring: true, ..Default::default() }
}

impl Arrangement {
    /// How much to enlarge it so that it fills `w` × `h`.
    pub fn scale(&self, w: f32, h: f32) -> f32 {
        (w / self.w).min(h / self.h).clamp(0.1, self.most)
    }

    /// The controls, in the order the profile holds them.
    pub fn spots(&self) -> impl Iterator<Item = &Spot> {
        self.keys.iter().chain(&self.dials)
    }

    /// The nearest control that way of the one with `cell`. Rows stay rows: left and right never leave one.
    pub fn next(&self, cell: usize, dir: Dir) -> Option<usize> {
        let (x, y) = self.spots().find(|spot| spot.cell == cell)?.at.middle();
        let far = |spot: &Spot| {
            let (to_x, to_y) = spot.at.middle();
            let (dx, dy) = (to_x - x, to_y - y);
            let (ahead, aside, level) = match dir {
                Dir::Left => (-dx, dy.abs(), true),
                Dir::Right => (dx, dy.abs(), true),
                Dir::Up => (-dy, dx.abs(), false),
                Dir::Down => (dy, dx.abs(), false),
            };
            let there = ahead > 1. && (self.ring || !level || aside < 1.);
            // The next row counts before what is straighter ahead in a row behind it.
            let far = if self.ring { ahead + 2. * aside } else { ahead * 100. + aside };
            there.then_some((far * 10.).round() as i64)
        };
        // Of two that are as near, the first.
        self.spots().filter_map(|spot| Some((far(spot)?, spot.cell))).min().map(|(_, cell)| cell)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Control::{Dial, Gap, Key, Strip};

    fn view(cols: usize, rows: usize, matrix: Vec<Vec<Control>>) -> CanvasView {
        CanvasView { cols, rows, matrix, ..Default::default() }
    }

    fn walk(a: &Arrangement, from: usize, dir: Dir) -> Vec<usize> {
        std::iter::successors(Some(from), |at| a.next(*at, dir)).take(20).collect()
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.01
    }

    #[test]
    fn a_grid_is_a_corner_of_the_eight_by_eight_cells() {
        let whole = arrange(&view(8, 8, Vec::new()), None, None);
        assert_eq!((whole.keys.len(), whole.keys[63].cell), (64, 63));
        assert_eq!(walk(&whole, 5, Dir::Right), [5, 6, 7], "it stays in its row");
        assert_eq!(walk(&whole, 5, Dir::Down), [5, 13, 21, 29, 37, 45, 53, 61]);
        assert_eq!(walk(&whole, 9, Dir::Left), [9, 8]);
        // The eight actions of a wheel.
        let wheel = arrange(&view(4, 2, Vec::new()), Some(Shape::Ring), None);
        assert_eq!(wheel.keys.iter().map(|k| k.cell).collect::<Vec<_>>(), [0, 1, 2, 3, 8, 9, 10, 11]);
        assert_eq!((wheel.next(3, Dir::Down), wheel.ring), (Some(11), false));
    }

    #[test]
    fn a_dial_is_under_its_part_of_the_strip() {
        let plus = arrange(&view(8, 8, vec![vec![Key; 4], vec![Key; 4], vec![Strip; 4], vec![Dial; 4]]), None, Some(Size { w: 800, h: 100 }));
        assert_eq!((plus.keys.len(), plus.sections.len(), plus.dials.len(), plus.strips.len()), (8, 4, 4, 1));
        assert!(close(plus.w, 4. * KEY + 3. * GAP) && close(plus.strips[0].w, plus.w) && close(plus.strips[0].h, plus.w / 8.));
        for (n, (part, dial)) in plus.sections.iter().zip(&plus.dials).enumerate() {
            assert_eq!((part.cell, dial.cell), (8 + n, 8 + n));
            assert!(close(part.at.middle().0, dial.at.middle().0) && dial.at.y > part.at.y);
        }
        assert!(close(plus.h, plus.dials[0].at.y + KEY));
        assert_eq!(walk(&plus, 1, Dir::Down), [1, 5, 9]);
        assert_eq!(walk(&plus, 11, Dir::Up), [11, 7, 3]);
        assert_eq!(walk(&plus, 8, Dir::Right), [8, 9, 10, 11]);
        // Without a declared size the parts are twice as wide as high.
        let bare = arrange(&view(8, 8, vec![vec![Key; 4], vec![Strip; 4], vec![Dial; 4]]), None, None);
        assert!(close(bare.strips[0].h, bare.w / 8.));
    }

    #[test]
    fn rows_of_any_length_are_in_the_middle() {
        // Dials without a strip, a gap, and a short row.
        let odd = arrange(&view(8, 8, vec![vec![Dial; 6], vec![Key, Key, Gap, Gap, Key, Key], vec![Key; 3]]), None, None);
        assert_eq!((odd.keys.len(), odd.dials.len(), odd.sections.len()), (7, 6, 0));
        assert_eq!(odd.dials[0].cell, 7, "the keys come first");
        assert!(close(odd.keys[5].at.middle().0, odd.w / 2.));
        assert_eq!(walk(&odd, 1, Dir::Right), [1, 2, 3], "over the gap");
        assert_eq!(walk(&odd, 6, Dir::Right), [6], "not into a longer row");
        assert_eq!(walk(&odd, 5, Dir::Up)[..2], [5, 1]);
        assert_eq!(odd.next(0, Dir::Up), Some(7));
    }

    #[test]
    fn a_ring_starts_at_the_top_and_every_key_can_be_reached() {
        let radial = arrange(&view(8, 8, vec![vec![Key; 8]]), Some(Shape::Ring), None);
        assert!(radial.ring && radial.keys.len() == 8);
        let at = |n: usize| radial.keys[n].at.middle();
        assert!(close(at(0).0, RING / 2.) && at(0).1 < at(1).1 && at(2).0 > at(1).0, "then clockwise");
        for key in &radial.keys {
            assert!(key.at.x >= 0. && key.at.y >= 0. && key.at.x + key.at.w <= RING && key.at.y + key.at.h <= RING);
        }
        assert_eq!(walk(&radial, 0, Dir::Down), [0, 1, 2, 3, 4]);
        assert_eq!(walk(&radial, 4, Dir::Left), [4, 5, 6]);
        assert_eq!(walk(&radial, 6, Dir::Up), [6, 7, 0]);
        // An open slot is no ring.
        let slot = CanvasView { slot: Some("stack".into()), ..view(4, 1, vec![vec![Strip; 4], vec![Dial; 4]]) };
        let stack = arrange(&slot, Some(Shape::Ring), None);
        assert_eq!((stack.ring, stack.dials.len(), stack.dials[0].cell), (false, 4, 0));
    }

    #[test]
    fn it_fills_the_room_it_has() {
        let grid = arrange(&view(8, 8, Vec::new()), None, None);
        assert!(close(grid.scale(grid.w * 2., grid.h * 5.), 2.));
        assert!(close(grid.scale(9999., 9999.), MOST));
    }
}
