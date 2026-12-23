// The deck's model for the shared editor store (see overlayModel in overlay/config/items.js):
// a fixed 64-cell `slices` grid at every level, folders one level deep.
import { invoke } from "@tauri-apps/api/core";
import { Disc3, Layers, ChevronsLeftRight, RefreshCcw } from "lucide-react";
import { getAction, keyKind, withDefaults } from "@/lib/actions";
import { DECK_SIZE } from "@/lib/deck";
import { strings } from "@/lib/i18n";
import { ensureBackSlice } from "@/lib/utils";
import { gridOf, supportsKind, supportsKindAt, typeIdOf } from "@/lib/profileTypes";
import { DEFAULT_ICONS, TYPE_ICONS as OVERLAY_ICONS, newId, newKind as overlayKind, pathFolders } from "@/overlay/config/items";
import { clearCell, emptyCell, insertItem, isEmptyCell } from "./cells";
import { itemTypesOf, newSlotKind, SLOT_CELLS, SLOT_GRID, wrapDialAction } from "./dialSlot";

export const deckApi = {
  getIndex: () => invoke("get_deck_index"),
  getProfile: (id) => invoke("get_deck_profile", { id }),
  saveProfile: (profile) => invoke("save_deck_profile", { profile }),
  saveIndex: (index) => invoke("save_deck_index", { index }),
  deleteProfile: (id) => invoke("delete_deck_profile", { id }),
};

const ITEM_TYPES = ["key", "multi", "folder", "link", "dial", "dial_slot", "dial_stack", "dial_wheel", "dial_trigger"];
/// Palette cards that make a dial slot of a given layout (they are not a saved type: the cell is a `dial_slot`).
const SLOT_LAYOUTS = { dial_stack: "stack", dial_wheel: "wheel", dial_trigger: "trigger" };
const ACTION_FILTER = { key: "key", dial: "dial" };
const TYPE_FOR_ACTION = { key: "key", dial: "dial" };
/// Kinds that only live on a profile, never inside a folder.
const PROFILE_ONLY = new Set(["folder"]);

export const emptyGrid = () => Array.from({ length: DECK_SIZE }, emptyCell);

function newFolderKind() {
  const folder = { slices: emptyGrid() };
  ensureBackSlice(folder);
  return { type: "folder", slices: folder.slices };
}

/// The `kind` of a fresh cell of `type`, bound to `def` when one is given.
function newKind(type, def = null, profiles = []) {
  switch (type) {
    // A hardware dial: left, right and press all go to its action.
    case "dial":
      // `min`/`max`/`unit`: the range its state runs over, which a hardware display draws as a bar and a number.
      return { type, plugin: def?.pluginId ?? null, action_type: def?.id ?? null, inputs: def ? withDefaults(def, {}) : {}, ...(def?.max > def?.min ? { min: def.min, max: def.max, unit: def.unit ?? null } : {}) };
    // One hardware dial's place: a layout and its items (edited in the inspector).
    case "dial_slot":
      return newSlotKind("single");
    case "dial_stack":
    case "dial_wheel":
    case "dial_trigger":
      return newSlotKind(SLOT_LAYOUTS[type]);
    case "folder":
      return newFolderKind();
    case "key":
      return def ? keyKind(def) : { type, plugin: null, action_type: null, inputs: {} };
    default: // multi, link
      return overlayKind(type, def, profiles);
  }
}

/// A new cell from a palette payload: `slice-type:<type>` or `action:<plugin>/<action>`.
function itemFromPayload(payload, labels, profiles) {
  if (payload.startsWith("slice-type:")) {
    const type = payload.slice("slice-type:".length);
    if (!ITEM_TYPES.includes(type)) return null;
    return { id: newId("slice"), label: labels[type] ?? "", icon: DEFAULT_ICONS[type] ?? null, kind: newKind(type, null, profiles) };
  }
  if (payload.startsWith("action:")) {
    const def = getAction(payload.slice("action:".length));
    const type = TYPE_FOR_ACTION[def?.type];
    if (!type) return null;
    // `title`: the action's starting title for a new tile, else its name.
    return { id: newId("slice"), label: def.title || def.label, icon: def.itemIcon ?? def.icon ?? null, kind: newKind(type, def) };
  }
  return null;
}

/// Deep copy with fresh ids.
export function withFreshIds(slices) {
  return slices.map((cell) => {
    const copy = { ...structuredClone(cell), id: newId("slice") };
    if (copy.kind?.type === "folder" || copy.kind?.type === "dial_slot") copy.kind.slices = withFreshIds(copy.kind.slices ?? []);
    if (Array.isArray(copy.kind?.actions)) copy.kind.actions = copy.kind.actions.map((s) => ({ ...s, cid: newId("step") }));
    return copy;
  });
}

/// A dial action in a profile type that only takes dial slots becomes a single-layout slot.
export const wrapForType = (item, typeId) => (item?.kind?.type === "dial" && !supportsKind(typeId, "dial") && supportsKind(typeId, "dial_slot") ? wrapDialAction(item) : item);

export const deckModel = {
  itemsKey: "slices",
  ITEM_TYPES,
  /// Types that exist but are not cards in the palette's Layout section: a dial slot is made by dropping a
  /// dial action on a dial (its layout, Single / Stack / Wheel / Trigger, is picked in the inspector).
  paletteHidden: ["dial_slot"],
  SLOT_LAYOUTS,
  ACTION_FILTER,
  ACTION_TYPES: ["key", "dial"],
  TYPE_ICONS: { ...OVERLAY_ICONS, dial: Disc3, dial_slot: Disc3, dial_stack: Layers, dial_wheel: RefreshCcw, dial_trigger: ChevronsLeftRight },
  /// Whether this profile's type (`lib/profileTypes.js`) can hold items of `kind`.
  /// A dial action is offered wherever a dial slot is (it becomes a single-layout slot there).
  supports: (profile, kind) => supportsKind(typeIdOf(profile), SLOT_LAYOUTS[kind] ? "dial_slot" : kind) || (kind === "dial" && supportsKind(typeIdOf(profile), "dial_slot")),
  get typeNames() { return strings.deck.type_names; },
  /// Tiles get a Show title switch; the overlay always shows titles.
  titleToggle: true,
  newKind,
  itemFromPayload,
  newProfile: (name) => ({ id: newId("deck"), name, icon: "layout-grid", show_labels: false, auto_open: null, slices: emptyGrid() }),
  withFreshIds,
  /// One folder level: inside a folder there are no folders.
  /// What a level can hold: inside a folder no folder; inside a dial slot only the
  /// kind of action its layout takes (`profile` tells which slot the path ends in).
  allowType: (type, path, profile) => {
    if (!path.length) return true;
    const slot = profile ? pathFolders(profile, path, "slices").at(-1) : null;
    if (slot?.kind?.type === "dial_slot") return itemTypesOf(slot.kind.layout).includes(type);
    return !PROFILE_ONLY.has(type);
  },
  /// Into cell `at` when it is empty and takes the item, else the first free cell that does.
  insertItem: (slices, item, profile, path = [], at = -1) => {
    const put = (it, bounds) => {
      if (at >= 0 && isEmptyCell(slices[at]) && bounds.allowed(at)) { slices[at] = it; return true; }
      return !insertItem(slices, it, bounds).error;
    };
    // Inside a dial slot the item goes to the first free cell of the slot's own grid.
    const slot = path.length ? pathFolders(profile, path, "slices").at(-1) : null;
    if (slot?.kind?.type === "dial_slot") {
      const layout = slot.kind.layout ?? "single";
      if (!itemTypesOf(layout).includes(item.kind.type)) return false;
      const [cols, rows] = SLOT_GRID[layout];
      return put(item, { cols, rows, allowed: (i) => SLOT_CELLS[layout].includes(i) });
    }
    const type = typeIdOf(profile);
    const grid = gridOf(type);
    const wrapped = wrapForType(item, type);
    const allowed = (i) => supportsKindAt(type, i, wrapped.kind.type);
    return put(wrapped, { cols: grid?.[0] ?? 8, rows: grid?.[1] ?? 8, allowed });
  },
  removeItem: (slices, id) => {
    const i = slices.findIndex((s) => s.id === id);
    if (i >= 0) clearCell(slices, i);
  },
  stateCaption: (states, idx) => states[idx]?.label ?? "",
};
