// The key combos an action sends ("ctrl shift s"): recorded from the keyboard, shown as keycaps.
import { IS_MAC } from "./platform";

const NAMES = { " ": "space", escape: "esc", arrowleft: "left", arrowright: "right", arrowup: "up", arrowdown: "down", delete: "del" };
const MODIFIERS = ["Control", "Alt", "Shift", "Meta", "AltGraph"];
const MAC = { ctrl: "⌃", alt: "⌥", shift: "⇧", cmd: "⌘", win: "⌘", meta: "⌘" };

/// The combo a keydown finishes, or null while only modifiers are down.
export function comboOf(e, mac = IS_MAC) {
  if (MODIFIERS.includes(e.key)) return null;
  const parts = [];
  if (e.ctrlKey) parts.push("ctrl");
  if (e.altKey) parts.push("alt");
  if (e.shiftKey) parts.push("shift");
  // macOS records Command as "cmd" (the backend treats cmd/win/meta alike).
  if (e.metaKey) parts.push(mac ? "cmd" : "win");
  const k = e.key.toLowerCase();
  // On macOS Option turns letters into symbols (⌥C → "ç"); use the physical key.
  const physical = mac && /^(Key[A-Z]|Digit\d)$/.test(e.code) ? e.code.slice(-1).toLowerCase() : null;
  return [...parts, physical ?? NAMES[k] ?? k].join(" ");
}

/// Its keycaps: "ctrl shift s" → Ctrl, Shift, S.
export function comboKeys(combo, mac = IS_MAC) {
  return String(combo ?? "").split(" ").filter(Boolean)
    .map((k) => (mac && MAC[k]) || (k.length === 1 ? k.toUpperCase() : k[0].toUpperCase() + k.slice(1)));
}
