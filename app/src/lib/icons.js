/**
 * Icons: one source, a few kinds of value.
 *
 *   "mic", "volume-2"              a Lucide icon name
 *   "imports/logo.png",
 *   "imports/discord/mute.svg"      a custom image in the icons folder (user imports, app
 *                                   icons, favicons, images plugins ship)
 *   "packs/<pack>/icons/a.png"      an icon of an installed icon pack
 *   "data:…"                        a runtime image a plugin pushed (never stored)
 *
 * The backend resolves names to `data:` URIs and files to `nervedeck-icon:` URLs,
 * tinted for the window's appearance (`get_icons_for_refs`): Lucide and
 * single-colour SVGs draw in dark ink in light mode and light ink in dark mode.
 * This module caches those URIs and reloads them when the system appearance changes
 * (`onIconsReset`). It is the config window's CHROME path (icon picker, `Icon`, `IconWell`);
 * what a tile or overlay item shows is the host's processed image (`lib/iconImage.js`).
 */

import { api } from "@/lib/tauri";

const LUCIDE_NAME = /^[a-z0-9]+(-[a-z0-9]+)*$/;
const IMAGE_FILE = /\.(svg|png|jpe?g|gif|webp|ico)$/i;

const URI = new Map();     // value → data URI
let iconList = null;
const resetListeners = new Set();

const DARK_QUERY = typeof window !== "undefined" ? window.matchMedia?.("(prefers-color-scheme: dark)") : null;
/// The appearance icons are tinted for: a pinned `data-theme` on <html>, else the system.
function surface() {
  const pinned = typeof document !== "undefined" ? document.documentElement.getAttribute("data-theme") : null;
  if (pinned === "dark" || pinned === "light") return pinned;
  return DARK_QUERY?.matches ? "dark" : "light";
}
let tint = surface();

/// Subscribe to icon cache resets (appearance changes); returns an unsubscribe.
export function onIconsReset(fn) {
  resetListeners.add(fn);
  return () => resetListeners.delete(fn);
}

DARK_QUERY?.addEventListener?.("change", () => {
  const next = surface();
  if (next === tint) return;
  tint = next;
  resetIconCaches();
  for (const fn of resetListeners) fn();
});

export function isIconValue(s) {
  return typeof s === "string" && (s.startsWith("data:") || LUCIDE_NAME.test(s) || IMAGE_FILE.test(s));
}

export function isCustomIcon(s) {
  return typeof s === "string" && IMAGE_FILE.test(s);
}

export function resetIconCaches() {
  URI.clear();
  iconList = null;
}

/// Fetch any of `values` not cached yet. Additive and cheap to call repeatedly.
export async function loadIconsForRefs(values) {
  const needed = [...(values ?? [])].filter(v => isIconValue(v) && !v.startsWith("data:") && !URI.has(v));
  if (!needed.length) return;
  try {
    const raw = JSON.parse(await api.getIconsForRefs(needed, tint, true));
    for (const [value, data] of Object.entries(raw)) {
      URI.set(value, data);
    }
  } catch (e) {
    console.error("loadIconsForRefs:", e);
  }
}

/// The data URI for an icon value, if cached. A `data:` value is its own URI.
export function resolveIconUri(value) {
  if (typeof value === "string" && value.startsWith("data:")) return value;
  return URI.get(value) ?? null;
}

/// Every pickable icon `{ lucide: [name], custom: [path] }`, fetched once.
/// Pass `fresh` after importing a new custom icon.
export function listIcons(fresh = false) {
  if (fresh || !iconList) {
    iconList = api.listIcons().then(JSON.parse).catch((e) => {
      iconList = null;
      console.error("listIcons:", e);
      return { lucide: [], custom: [] };
    });
  }
  return iconList;
}
