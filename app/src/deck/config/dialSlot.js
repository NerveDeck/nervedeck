// A dial slot (kind `dial_slot`): one hardware dial's place in a device layout, and a CONTAINER like a
// folder: its actions are cells of its own 8-wide grid (`kind.slices`, 64 cells), opened in the canvas
// the way a folder is. Each cell is a tile with its own icon, label and config. The layout says which
// cells count and what the dial does with them (the host resolves it: nervedeck_core::deck_view):
//   single   one dial action (cell 0): left, right and press all go to it
//   stack    up to four dial actions, one per dial: left/right and a strip tap (its press) go to
//            the current one, the dial's press switches
//   wheel    up to eight keys (a 4 x 2 grid): turning selects, press runs the selected
//   trigger  left, press and right (three keys in a row)
// "press" is the dial pressed or its strip section tapped (only a stack tells them apart).
import { DECK_SIZE } from "@/lib/deck";
import { newId } from "@/overlay/config/items";
import { emptyCell } from "./cells";

export const DIAL_LAYOUTS = ["single", "stack", "wheel", "trigger"];

/// The item type a layout holds: dial actions, or keys.
export const itemTypesOf = (layout) => (layout === "single" || layout === "stack" ? ["dial"] : ["key"]);

/// The cells of the slot's grid that hold actions, in role order (the host reads the same cells).
export const SLOT_CELLS = { single: [0], stack: [0, 1, 2, 3], wheel: [0, 1, 2, 3, 8, 9, 10, 11], trigger: [0, 1, 2] };

/// The grid the slot's cells are laid out in: columns, rows (what the editor lets a new action fill;
/// the host's page of the slot says the same).
export const SLOT_GRID = { single: [1, 1], stack: [4, 1], wheel: [4, 2], trigger: [3, 1] };

const isFilled = (cell) => !!cell && !["empty", "back", ""].includes(cell.kind?.type ?? "empty");

/// A new, empty slot of `layout`.
export const newSlotKind = (layout = "single") => ({ type: "dial_slot", layout, slices: Array.from({ length: DECK_SIZE }, emptyCell) });

/// A cell of a slot's grid may hold this kind of item (a dial action, or a button / toggle).
export const slotAccepts = (layout, type) => itemTypesOf(layout).includes(type);

/// DEPRECATED: a slot from before slots were containers kept its actions in `kind.items`. Turn them
/// into cells (in role order) so the slot opens like a folder; the old list is dropped.
export function ensureSlotCells(kind) {
  if (kind.slices) return kind;
  const old = Array.isArray(kind.items) ? kind.items : [];
  const slices = Array.from({ length: DECK_SIZE }, emptyCell);
  const places = SLOT_CELLS[kind.layout] ?? SLOT_CELLS.single;
  old.slice(0, places.length).forEach((it, i) => {
    const { cid, label, icon, ...rest } = it;
    slices[places[i]] = { id: cid ?? newId("slice"), label: label ?? "", icon: icon ?? null, kind: rest };
  });
  kind.slices = slices;
  delete kind.items;
  return kind;
}

/// The slot's actions, in role order (a trigger's empty places are null).
export function slotItems(kind) {
  if (!kind.slices && kind.items) kind = ensureSlotCells(structuredClone(kind));
  const cells = (SLOT_CELLS[kind.layout] ?? SLOT_CELLS.single).map((i) => kind.slices?.[i]);
  return kind.layout === "trigger" ? cells.map((c) => (isFilled(c) ? c : null)) : cells.filter(isFilled);
}

/// A single slot is only a holder for its one action: it has no screen of its own to open, the
/// action is edited in place. The action (cell 0) of a single slot that has one, else null.
export function singleAction(item) {
  if (item?.kind?.type !== "dial_slot" || (item.kind.layout ?? "single") !== "single") return null;
  const cell = ensureSlotCells(item.kind).slices?.[SLOT_CELLS.single[0]];
  return isFilled(cell) ? cell : null;
}

/// Whether the editor opens `item` to show its cells: a folder, or a dial slot with more than one
/// place (a single's action is edited where the slot is).
export const opensInside = (item) => {
  const type = item?.kind?.type;
  return type === "folder" || (type === "dial_slot" && (item.kind.layout ?? "single") !== "single");
};

/// Change the layout, keeping the actions that still fit: they are moved to the new layout's cells
/// in order (a single keeps its first, a trigger its first three).
export function setLayout(kind, layout) {
  const types = itemTypesOf(layout);
  const keep = slotItems(kind).filter((c) => c && types.includes(c.kind.type));
  const places = SLOT_CELLS[layout];
  kind.layout = layout;
  kind.slices = Array.from({ length: DECK_SIZE }, emptyCell);
  keep.slice(0, places.length).forEach((c, i) => { kind.slices[places[i]] = c; });
}

/// A dial action dropped on a dial position becomes a single slot holding it; anything else is as it was.
export function wrapDialAction(item) {
  if (item?.kind?.type !== "dial") return item;
  const kind = newSlotKind("single");
  kind.slices[0] = item;
  return { id: newId("slice"), label: item.label, icon: item.icon, kind };
}
