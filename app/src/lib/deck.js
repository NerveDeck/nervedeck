/**
 * The deck grid's geometry (cell layout, block placement). The editors draw it
 * in the DOM (DeckSurface); icons are the host's processed images (lib/iconImage.js).
 *
 * An 8×8 grid of 64 equal-sized cells, laid out left-to-right, top-to-bottom.
 * Index 0 = top-left, index 63 = bottom-right.
 *
 *  Layout (indices):
 *   [ 0][ 1][ 2][ 3][ 4][ 5][ 6][ 7]
 *   [ 8][ 9][10][11][12][13][14][15]
 *   [16][17][18][19][20][21][22][23]
 *   [24][25][26][27][28][29][30][31]
 *   [32][33][34][35][36][37][38][39]
 *   [40][41][42][43][44][45][46][47]
 *   [48][49][50][51][52][53][54][55]
 *   [56][57][58][59][60][61][62][63]
 *
 * No hub cell — all 64 positions are action slots.
 * Hit-testing for the config window uses direct cell-position lookup.
 * Hit-testing for the overlay uses direct pixel lookup too (mouse is free).
 */

export const DECK_COLS = 8;
export const DECK_ROWS = 8;
export const DECK_SIZE = DECK_COLS * DECK_ROWS; // 64

// Fixed cell size and gap — not affected by overlay dials.
const CELL_SIZE = 46;
const CELL_GAP  = 10;
const STEP      = CELL_SIZE + CELL_GAP;

/**
 * Cropped layout for a live deck. When `hideEmpty` is on, fully-empty edge rows
 * and columns are dropped so the grid only reserves space for the bounding box
 * of occupied cells (e.g. 2 filled rows → a 2-row-tall deck, not 8). When off,
 * or in the editor, returns the full gridCols×gridRows layout.
 *
 * `gridCols`/`gridRows` come from the overlay's `grid_cols`/`grid_rows` fields
 * (defaults: DECK_COLS/DECK_ROWS = 8). Profiles always store 8-wide data;
 * these params control only how many cells are *rendered*.
 *
 * Returns { col0, row0, cols, rows, gridW, gridH, cellSize, cellGap, step },
 * where col0/row0 are the top-left origin in ORIGINAL 8-column coordinates so
 * that a visible position maps back to its stored 0..63 slice index.
 */
export function deckLayout(slices, hideEmpty, gridCols = DECK_COLS, gridRows = DECK_ROWS) {
  const full = {
    col0: 0, row0: 0, cols: gridCols, rows: gridRows,
    gridW: gridCols * CELL_SIZE + (gridCols - 1) * CELL_GAP,
    gridH: gridRows * CELL_SIZE + (gridRows - 1) * CELL_GAP,
    cellSize: CELL_SIZE, cellGap: CELL_GAP, step: STEP,
  };
  if (!hideEmpty || !slices) return full;

  // Scan only the cells that fall within the visible gridCols×gridRows window.
  // Profiles are always stored with DECK_COLS (8) as the row stride.
  let minC = gridCols, minR = gridRows, maxC = -1, maxR = -1;
  for (let r = 0; r < gridRows; r++) {
    for (let c = 0; c < gridCols; c++) {
      const idx = r * DECK_COLS + c;
      const s = idx < slices.length ? slices[idx] : null;
      if (!s || s.kind?.type === "empty") continue;
      if (c < minC) minC = c; if (c > maxC) maxC = c;
      if (r < minR) minR = r; if (r > maxR) maxR = r;
    }
  }
  if (maxC < 0) return full; // nothing occupied — keep full grid

  const cols = maxC - minC + 1;
  const rows = maxR - minR + 1;
  return {
    col0: minC, row0: minR, cols, rows,
    gridW: cols * CELL_SIZE + (cols - 1) * CELL_GAP,
    gridH: rows * CELL_SIZE + (rows - 1) * CELL_GAP,
    cellSize: CELL_SIZE, cellGap: CELL_GAP, step: STEP,
  };
}

/**
 * Returns the [col, row] grid position for a given slice index.
 */
export function deckPosition(idx) {
  return [idx % DECK_COLS, Math.floor(idx / DECK_COLS)];
}

/// The ink of the editor canvas's icons: its filled tiles are black in either appearance.
export const TILE_INK = "#f8fafc";
