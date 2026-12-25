// Item factories and tree helpers of the profile editor; the rest of what it knows about its items is
// deck/config/model.js.
import { Disc3, FolderOpen, Layers, Link2, MousePointerClick } from "lucide-react";
import { getAction, defaultActionOfType, newDialSlice, keyKind, newKeyChild } from "@/lib/actions";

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

/// True when `id` is `folder` itself or nested anywhere inside it (no moving a folder into itself).
export function containsId(folder, id, key = "items") {
  if (folder.id === id) return true;
  return (folder.kind?.[key] ?? []).some((child) => containsId(child, id, key));
}

export const TYPE_ICONS = {
  key: MousePointerClick, dial: Disc3, multi: Layers, folder: FolderOpen, link: Link2,
};

export { getAction };
