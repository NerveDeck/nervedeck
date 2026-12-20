// Item keys: while the overlay is open, pressing an item's key runs it (or opens its folder),
// as an alternative to the pointer. An item's own key is `item.key`, a trigger-style id
// "k:<Windows VK>" (the same on every OS). With the `numberKeys` overlay setting (default on),
// items without one get 1–9 then 0, in ring order, skipping digits a sibling already uses.
// Backspace goes back a level. Mirrored in the backend (nervedeck_core::overlay::overlay_keys), which
// hides these keys from other apps.

export const BACKSPACE = 0x08;
export const DIGITS = [0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30];
/// Keys that can't be an item key: modifiers, and the keys the overlay already uses.
const RESERVED = new Set([0x10, 0x11, 0x12, 0x5b, 0x5c, 0x1b, 0x0d, 0x08, 0x25, 0x26, 0x27, 0x28]);

/// "k:49" → 49; anything else (unset, a mouse button, a combo) → null.
export function vkOf(id) {
  const m = typeof id === "string" && /^k:(\d+)$/.exec(id);
  return m ? Number(m[1]) : null;
}

/// Numpad digits count as the row digits (Num 1 runs the item on 1).
export function normalizeVk(vk) {
  return vk >= 0x60 && vk <= 0x69 ? vk - 0x30 : vk;
}

/// Whether `vk` can be an item key.
export function isItemKey(vk) {
  return vk != null && !RESERVED.has(vk);
}

const NAMED = {
  0x20: "Space", 0x09: "Tab", 0x2d: "Ins", 0x2e: "Del", 0x24: "Home", 0x23: "End", 0x21: "PgUp", 0x22: "PgDn",
  0xba: ";", 0xbb: "=", 0xbc: ",", 0xbd: "-", 0xbe: ".", 0xbf: "/", 0xc0: "`", 0xdb: "[", 0xdc: "\\", 0xdd: "]", 0xde: "'",
};

/// Short text for a key badge: "1", "A", "F5", "Space".
export function keyLabel(vk) {
  if (vk == null) return "";
  vk = normalizeVk(vk);
  if ((vk >= 0x30 && vk <= 0x39) || (vk >= 0x41 && vk <= 0x5a)) return String.fromCharCode(vk);
  if (vk >= 0x70 && vk <= 0x87) return `F${vk - 0x6f}`;
  return NAMED[vk] ?? `#${vk}`;
}

/// The key of each item in one ring, in order: its own key, else (with `numberKeys`) the
/// next free digit. Items past the tenth digit, or with numbering off, get null.
export function ringKeys(items, numberKeys = true) {
  const own = items.map((i) => {
    const vk = vkOf(i?.key);
    return isItemKey(vk) ? normalizeVk(vk) : null;
  });
  const taken = new Set(own.filter((k) => k != null));
  const free = numberKeys ? DIGITS.filter((d) => !taken.has(d)) : [];
  return own.map((k) => k ?? free.shift() ?? null);
}
