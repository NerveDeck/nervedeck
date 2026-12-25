// The profile types the host provides and the item kinds each supports (the host's
// `nervedeck_core::profile_types`, one answer for the editors, the resolver and the intents).
// Fetched once; the editors only offer a type's kinds in a profile of that type, and an item of a
// kind the type doesn't support stays in the file and shows as an empty, disabled cell.
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";

let types = [];
let loading = null;
const listeners = new Set();

/// Load the types once (a second call returns the same promise).
export function loadProfileTypes() {
  loading ??= invoke("get_profile_types").then((list) => { types = Array.isArray(list) ? list : []; return types; }).catch(() => { loading = null; return types; });
  return loading;
}

/// Load them again (a plugin that brings types was installed, updated or removed); editors showing
/// them re-render when they differ.
export function refreshProfileTypes() {
  loading = null;
  const before = JSON.stringify(types);
  return loadProfileTypes().then((list) => {
    if (JSON.stringify(list) !== before) listeners.forEach((fn) => fn(list));
    return list;
  });
}

/// The loaded types ([] until `loadProfileTypes` resolved).
export const profileTypes = () => types;

/// A hook that loads the types and re-renders when they arrive.
export function useProfileTypes() {
  const [list, setList] = useState(types);
  useEffect(() => {
    let live = true;
    loadProfileTypes().then((l) => live && setList(l));
    const on = (l) => live && setList(l);
    listeners.add(on);
    return () => { live = false; listeners.delete(on); };
  }, []);
  return list;
}

/// A profile's type id: its `type`, `grid` when it has none.
export const typeIdOf = (profile) => profile?.type || "grid";

export const typeInfo = (id) => types.find((t) => t.id === id) ?? null;

const FILLER = new Set(["", "empty", "back"]);

/// Whether a profile of type `typeId` can hold an item of `kind`. True before the types load (the
/// host still refuses what it doesn't support), and for cells that aren't items.
export function supportsKind(typeId, kind) {
  if (FILLER.has(kind ?? "")) return true;
  if (!types.length) return true;
  const info = typeInfo(typeId) ?? typeInfo("grid");
  return !!info && info.kinds.includes(kind);
}

/// The fixed grid `[cols, rows]` a host type shows, or null for the free 8 × 8 (and for a device
/// layout, which is no grid: it has a `matrix` of controls).
export const gridOf = (typeId) => typeInfo(typeId)?.grid ?? null;

// A device layout (the rule of the host's `ProfileType`): its plugin's matrix of "key", "dial",
// "strip" and "" places. A profile of it holds one item per control: the keys in reading order,
// then the dials.

/// The `[column, row]` of every `control` of `matrix`, in reading order.
export const placesOf = (matrix, control) => (matrix ?? []).flatMap((r, row) => r.flatMap((c, col) => (c === control ? [[col, row]] : [])));

/// The control the profile's item `idx` is on ("key" or "dial"), or null.
export function controlAt(matrix, idx) {
  const keys = placesOf(matrix, "key").length;
  if (idx < 0) return null;
  if (idx < keys) return "key";
  return idx < keys + placesOf(matrix, "dial").length ? "dial" : null;
}

/// The item an arrow key goes to from item `idx` of a layout: left and right along the list, up and
/// down to the control nearest above or below in the matrix. -1: none that way.
export function neighbourIn(matrix, idx, dir) {
  const items = [...placesOf(matrix, "key"), ...placesOf(matrix, "dial")];
  if (dir === "left") return idx - 1;
  if (dir === "right") return idx + 1 < items.length ? idx + 1 : -1;
  const width = Math.max(...matrix.map((r) => r.length));
  const x = ([col, row]) => col + (width - matrix[row].length) / 2; // rows are centred
  const from = items[idx];
  if (!from) return -1;
  const sign = dir === "up" ? -1 : 1;
  let best = -1;
  let score = Infinity;
  items.forEach((p, i) => {
    const down = (p[1] - from[1]) * sign;
    const at = down * 100 + Math.abs(x(p) - x(from));
    if (down > 0 && at < score) [best, score] = [i, at];
  });
  return best;
}

const KINDS_OF = { key: ["key", "multi", "folder", "link"], dial: ["dial_slot"] };
/// A ring's key also takes a dial (the mouse wheel turns it).
const RING_KEY = [...KINDS_OF.key, "dial"];

/// Whether item `idx` can be of `kind`: what its control takes for a device layout, else the type's.
export function supportsKindAt(typeId, idx, kind) {
  if (FILLER.has(kind ?? "")) return true;
  if (!types.length) return true;
  const info = typeInfo(typeId);
  if (!info?.matrix?.length) return supportsKind(typeId, kind);
  const control = controlAt(info.matrix, idx);
  return !!(control === "key" && info.shape === "ring" ? RING_KEY : KINDS_OF[control])?.includes(kind);
}
