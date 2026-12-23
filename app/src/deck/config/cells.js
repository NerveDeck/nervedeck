// Grid edits for the deck editor. Each works on one 64-cell `slices` array in place (call inside the
// store's `commit`) and returns `{ idx }` on success or `{ error }`, a `strings.configApp` key for the
// toast. Every key is one cell.
import { newEmptySlice } from "@/lib/actions";
import { DECK_COLS, DECK_ROWS, deckPosition } from "@/lib/deck";
import { newId } from "@/overlay/config/items";

export const emptyCell = () => ({ id: newId("slice"), ...newEmptySlice() });

const typeOf = (s) => s?.kind?.type ?? "empty";
export const isEmptyCell = (s) => typeOf(s) === "empty";

/// Clear a cell back to empty. The Back tile stays.
export function clearCell(slices, idx) {
  if (typeOf(slices[idx]) === "back") return { error: "notify_back_locked" };
  slices[idx] = emptyCell();
  return { idx };
}

/// Drop a new item on cell `idx`, replacing what's there. A type card (`isTypeCard`) only fills an
/// empty cell.
export function dropItem(slices, idx, item, { isTypeCard = false } = {}) {
  const target = typeOf(slices[idx]);
  if (target === "back") return { error: "notify_back_locked" };
  if (target !== "empty" && isTypeCard) return { error: "notify_replace_with_action" };
  slices[idx] = item;
  return { idx };
}

/// Put a new item in the first empty cell. `bounds` ({ cols, rows, allowed? }): the cells of the
/// fixed grid a profile type lays out, the free 8 × 8 when absent; `allowed(idx)` says whether a cell
/// may hold this item (a device layout's controls).
export function insertItem(slices, item, bounds = { cols: DECK_COLS, rows: DECK_ROWS }) {
  for (let i = 0; i < slices.length; i++) {
    const [col, row] = deckPosition(i);
    if (col >= bounds.cols || row >= bounds.rows) continue;
    if (!isEmptyCell(slices[i])) continue;
    if (bounds.allowed && !bounds.allowed(i)) continue;
    slices[i] = item;
    return { idx: i };
  }
  return { error: "notify_grid_full" };
}

/// Move cell `from` onto `to`: the two swap.
export function moveCell(slices, from, to) {
  if (from !== to) [slices[from], slices[to]] = [slices[to], slices[from]];
  return { idx: to };
}

/// The cell an arrow key goes to from cell `at` of the 8-wide grid: the next one that way `allowed`
/// says is in use, on the same row for left and right. -1: none. From nowhere (-1), the first cell.
export function stepCell(at, dir, allowed = () => true) {
  const size = DECK_COLS * DECK_ROWS;
  if (at < 0) {
    for (let i = 0; i < size; i++) if (allowed(i)) return i;
    return -1;
  }
  const by = { left: -1, right: 1, up: -DECK_COLS, down: DECK_COLS }[dir];
  const row = Math.floor(at / DECK_COLS);
  for (let i = at + by; i >= 0 && i < size; i += by) {
    if ((dir === "left" || dir === "right") && Math.floor(i / DECK_COLS) !== row) return -1;
    if (allowed(i)) return i;
  }
  return -1;
}
