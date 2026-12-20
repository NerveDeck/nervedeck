import { clsx } from "clsx";
import { twMerge } from "tailwind-merge";
import { newBackSlice } from "./actions";

/// Merge conditional class names with Tailwind conflict resolution.
export function cn(...inputs) {
  return twMerge(clsx(inputs));
}

let _idCtr = 1;

/// A short, collision-resistant id with a human-readable prefix (e.g. "slice",
/// "menu"). Combines a monotonic counter with a coarse timestamp so ids stay
/// unique within and across sessions.
export function genId(prefix) {
  return `${prefix}-${(_idCtr++).toString(16)}-${Math.floor(performance.now()).toString(16)}`;
}

/// Every deck folder (`kind.slices` of a folder cell) carries exactly one
/// "back" tile — a permanent slice that returns to its profile. Called on
/// every freshly-created folder. IN PLACE, idempotent: no-ops once a "back"
/// slice already exists anywhere in `menu.slices`. Prefers the first EMPTY slot (slot 0 if it's free); if the
/// grid is entirely full it leaves the folder alone rather than clobbering a
/// user's tile — this should never happen in practice (64 cells).
export function ensureBackSlice(menu) {
  const slices = menu?.slices;
  if (!Array.isArray(slices)) return;
  if (slices.some(s => s?.kind?.type === "back")) return;
  const emptyIdx = slices.findIndex(s => !s?.kind?.type || s.kind.type === "empty");
  if (emptyIdx < 0) return;
  slices[emptyIdx] = { id: genId("slice"), ...newBackSlice() };
}
