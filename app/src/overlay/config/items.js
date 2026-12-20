// Overlay item factories and tree helpers, plus `overlayModel`: what the shared editor
// (store, palette, item panel) needs to know about overlay items. The deck passes
// its own model (deck/config/model.js); tree helpers take the child key.
import { Disc3, FolderOpen, Layers, Link2, MousePointerClick } from "lucide-react";
import { supportsKind } from "@/lib/profileTypes";
import { getAction, defaultActionOfType, newDialSlice, keyKind, newKeyChild } from "@/lib/actions";
import { strings } from "@/lib/i18n";
import { overlaySoleAction } from "@/lib/soleAction";
import { computeItemAngles, fixFixedAngles } from "../runtime/math";

export const newId = (prefix) => `${prefix}-${crypto.randomUUID().slice(0, 8)}`;

/// Item kinds the overlay offers, in palette order: the two things a plugin brings (keys and
/// dials) and the layouts the host owns.
export const ITEM_TYPES = ["key", "dial", "multi", "folder", "link"];

/// The action filter (catalog `type`) an item kind binds to.
export const ACTION_FILTER = { key: "key", dial: "dial" };

/// A multi-action step bound to `def` (a key action).
export function newStep(def = defaultActionOfType("key")) {
  return { ...newKeyChild(), cid: newId("step"), ...(def ? { action_type: def.id, inputs: keyKind(def).inputs } : {}) };
}

/// The `kind` of a fresh item of `type`, bound to `def` when one is given.
export function newKind(type, def = null, profiles = []) {
  switch (type) {
    case "dial":
      return newDialSlice(def ?? defaultActionOfType("dial")).kind;
    case "multi":
      return { type, actions: [newStep(def ?? undefined)] };
    case "folder":
      return { type, items: [] };
    case "link":
      return { type, profile_id: profiles[0]?.id ?? null };
    default:
      return keyKind(def ?? defaultActionOfType("key") ?? { id: null, pluginId: null });
  }
}

const TYPE_FOR_ACTION = { key: "key", dial: "dial" };

/// Lucide icon a fresh item of a kind without an action starts with, so it
/// doesn't fall back to its name's first letter.
export const DEFAULT_ICONS = { multi: "workflow", folder: "folder", link: "link" };

/// A new item from a palette drag payload: `slice-type:<type>` or
/// `action:<plugin>/<action>`. Null for anything the overlay can't hold.
export function itemFromPayload(payload, labels, profiles) {
  if (payload.startsWith("slice-type:")) {
    const type = payload.slice("slice-type:".length);
    if (!ITEM_TYPES.includes(type)) return null;
    return { id: newId("item"), label: labels[type] ?? "", icon: DEFAULT_ICONS[type] ?? null, kind: newKind(type, null, profiles) };
  }
  if (payload.startsWith("action:")) {
    const def = getAction(payload.slice("action:".length));
    const type = TYPE_FOR_ACTION[def?.type];
    if (!type) return null;
    // `title`: the action's starting title for a new item, else its name.
    return { id: newId("item"), label: def.title || def.label, icon: def.itemIcon ?? def.icon ?? null, kind: newKind(type, def) };
  }
  return null;
}

/// Whether a cell holds something to select (a deck's grid also holds empties and a Back tile).
export const isItem = (cell) => !!cell && !["empty", "back"].includes(cell.kind?.type);

/// The items array of the ring at `path` (folder item ids from the root).
export function ringItems(profile, path, key = "items") {
  let items = profile[key];
  for (const id of path) {
    const folder = items?.find((i) => i.id === id);
    // A folder, or (on a deck) a dial slot: both hold their children in `kind[key]`.
    if (folder?.kind?.type !== "folder" && folder?.kind?.type !== "dial_slot") return null;
    items = folder.kind[key];
  }
  return items;
}

/// Folder items along `path`, for the breadcrumb.
export function pathFolders(profile, path, key = "items") {
  const out = [];
  let items = profile[key];
  for (const id of path) {
    const folder = items?.find((i) => i.id === id);
    if (!folder) break;
    out.push(folder);
    items = folder.kind[key];
  }
  return out;
}

/// Deep copy with fresh item ids and step cids (instance ids are global).
export function withFreshIds(items, key = "items") {
  return items.map((item) => {
    const copy = { ...structuredClone(item), id: newId("item") };
    if (copy.kind?.type === "folder" || copy.kind?.type === "dial_slot") copy.kind[key] = withFreshIds(copy.kind[key] ?? [], key);
    if (Array.isArray(copy.kind?.actions)) copy.kind.actions = copy.kind.actions.map((s) => ({ ...s, cid: newId("step") }));
    return copy;
  });
}

export function newProfile(name) {
  return {
    id: newId("p"), name, icon: "circle-dot", keybind: null, auto_open: null,
    placement: { mode: "cursor" }, anchored: false, hover_mode: false, items: [],
  };
}

/// True when `id` is `folder` itself or nested anywhere inside it (no moving a folder into itself).
export function containsId(folder, id, key = "items") {
  if (folder.id === id) return true;
  return (folder.kind?.[key] ?? []).some((child) => containsId(child, id, key));
}

/// Display angles for `items` (locked angles normalized as the overlay does).
export function displayAngles(items, parentAngle) {
  const view = items.map((i) => (i.angle != null ? { angle: i.angle } : {}));
  fixFixedAngles(view);
  return computeItemAngles(view, parentAngle);
}

/// The back direction of the ring at `path`: opposite the folder's own angle in its parent ring.
export function ringParentAngle(profile, path) {
  let parentAngle;
  let items = profile.items;
  for (const id of path) {
    const i = items.findIndex((x) => x.id === id);
    if (i < 0) return undefined;
    parentAngle = (displayAngles(items, parentAngle)[i] + 180) % 360;
    items = items[i].kind.items ?? [];
  }
  return parentAngle;
}

/// Lock `item` at `angle` without reordering. It stays strictly between the previous and
/// next locked items (Kando drops out-of-order locks); alone it can go anywhere (rotates the ring).
export function setLockedAngle(items, item, angle) {
  const i = items.indexOf(item);
  const others = [];
  for (let k = 1; k < items.length; k++) {
    const o = items[(i + k) % items.length];
    if (o.angle != null) others.push(o);
  }
  const mod = (n) => ((n % 360) + 360) % 360;
  if (!others.length) { item.angle = mod(angle); return; }
  const p = others[others.length - 1].angle;
  const g = mod(others[0].angle - p) || 360;
  let d = mod(angle - p);
  if (d < 1) d = 1;
  else if (d > g - 1) d = d < (g + 360) / 2 ? g - 1 : 1;
  item.angle = mod(p + d);
}

export const TYPE_ICONS = {
  key: MousePointerClick, dial: Disc3, multi: Layers, folder: FolderOpen, link: Link2,
};

export const overlayModel = {
  itemsKey: "items",
  /// The item the profile can open straight into (Open the action directly), else null.
  soleAction: overlaySoleAction,
  ITEM_TYPES,
  ACTION_FILTER,
  /// Catalog action types the palette lists.
  ACTION_TYPES: ["key", "dial"],
  TYPE_ICONS,
  /// Ring items are circles; the palette's tiles (and drag previews) match.
  roundItems: true,
  get typeNames() { return strings.overlay.type_names; },
  newKind,
  itemFromPayload,
  newProfile,
  withFreshIds: (items) => withFreshIds(items),
  /// Palette types offered at `path`; the overlay offers all of them everywhere.
  allowType: () => true,
  /// The overlay is one profile type (`overlay`).
  supports: (_profile, kind) => supportsKind("overlay", kind),
  /// Put a new item into a ring; false when it can't go there.
  insertItem: (items, item) => { items.push(item); return true; },
  removeItem: (items, id) => {
    const i = items.findIndex((x) => x.id === id);
    if (i >= 0) items.splice(i, 1);
  },
  stateCaption: (states, idx) => states[idx]?.label ?? "",
};

export { getAction };
