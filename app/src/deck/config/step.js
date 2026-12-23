// Which cell of the open level an arrow key goes to: over the free grid, a layout's fixed grid,
// a device's keys and dials, or the places of an open dial slot.
import { DECK_COLS, DECK_ROWS } from "@/lib/deck";
import { gridOf, neighbourIn, typeIdOf, typeInfo } from "@/lib/profileTypes";
import { pathFolders } from "@/overlay/config/items";
import { stepCell } from "./cells";
import { SLOT_CELLS } from "./dialSlot";

/// From cell `at` (-1: none yet) of the level at `path`, the cell `dir` ("left", "right", "up",
/// "down") of it, or -1. The Back tile is passed over: Esc goes up.
export function cellAhead(profile, path, ring, at, dir) {
  const slot = pathFolders(profile, path, "slices").at(-1);
  const type = typeIdOf(profile);
  const matrix = typeInfo(type)?.matrix;
  let next;
  if (slot?.kind?.type === "dial_slot") {
    const cells = SLOT_CELLS[slot.kind.layout ?? "single"] ?? SLOT_CELLS.single;
    next = (i) => stepCell(i, dir, (c) => cells.includes(c));
  } else if (matrix?.length) {
    next = (i) => (i < 0 ? 0 : neighbourIn(matrix, i, dir));
  } else {
    const [cols, rows] = gridOf(type) ?? [DECK_COLS, DECK_ROWS];
    next = (i) => stepCell(i, dir, (c) => c % DECK_COLS < cols && Math.floor(c / DECK_COLS) < rows);
  }
  let to = next(at);
  while (to >= 0 && ring[to]?.kind?.type === "back") to = next(to);
  return to < ring.length ? to : -1;
}
