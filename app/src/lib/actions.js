import { isDarkAppearance } from "@/lib/appearance";
/**
 * Action façade — re-exports the plugin registry surface and adds the
 * overlay/editor helpers that operate on slice objects.
 *
 * The catalog itself lives in ./plugins/ and is populated at runtime from the
 * backend (call `initPlugins` before use — see ./plugins/index.js).
 *
 * Two layers, kept distinct:
 *   - SLICE TYPE  — the shape of a cell, stored in `slice.kind.type`: key | dial (an action of a
 *     plugin or the host) or a layout the host owns: folder | link | multi | dial_slot.
 *   - ACTION TYPE — what a plugin action can be, stored on the action def: key | dial (the Stream
 *     Deck `Keypad` and `Encoder` controllers). A slice only accepts actions of the matching type
 *     (multi ⇒ key children).
 *
 * A slice's kind stores `action_type` as an action id (e.g. "keybind"); the
 * registry resolves it to its owning plugin by first-match, so existing
 * profiles.json keeps working across the plugin split.
 *
 * NOTE: Action EXECUTION is entirely backend-owned. The overlay calls
 * `api.executeSlice(menuId, sliceId, trigger)` and the backend
 * resolves + executes the action from the profile store. This module is
 * used only for RENDERING (icons, labels, colors, state views).
 */

export {
  DEFAULT_ACTION_TYPE,
  DEFAULT_ACTION_KEY,
  ACTION_MAP,
  ACTION_TYPE_LIST,
  initPlugins,
  inputVisible,
  withDefaults,
  getPlugins,
  getPluginInfo,
  getActionList,
  getActionsByPlugin,
  getActionsByType,
  defaultActionOfType,
  getAction,
  resolveIconRef,
} from "./plugins/index.js";

import {
  getAction, withDefaults, DEFAULT_ACTION_TYPE, defaultActionOfType, resolveIconRef,
} from "./plugins/index.js";

// ── Slice factories ───────────────────────────────────────────────────────────

/// A fresh EMPTY slot — an explicit unfilled position on a fixed-count wheel.
/// Renders with the `empty` palette color, is a valid drop target (a drop
/// REPLACES it), and never dispatches or produces a plugin instance. The caller
/// assigns a stable `id` (e.g. `{ id: genId("slice"), ...newEmptySlice() }`).
export function newEmptySlice() {
  return { label: "", icon: null, show_title: false, kind: { type: "empty" } };
}

/// A fresh "Back" slice — a permanent, non-deletable tile that only ever
/// exists on deck FOLDERS (level-2 deck_menus). Pressing it always returns to
/// the profile/folder the current folder was opened from. It can be moved to
/// any cell within its own folder but can never be removed or converted to
/// another type (see ConfigApp's `resetSlice`/`onDropSlice`/`moveSlice` guards)
/// and is auto-injected into every deck folder that doesn't already have one
/// (see `ensureBackSlice` in `./utils.js`).
export function newBackSlice() {
  return { label: "Back", icon: "↩", show_title: true, kind: { type: "back" } };
}

/// A fresh KEY slice of the given action id, with defaults + default icon. A multi-state action
/// brings its states (`kind.states[n]` is how the key looks in state n).
export function newKeySlice(actionKey, label = "") {
  const def = getAction(actionKey) ?? defaultActionOfType("key");
  if (!def) {
    // Registry not initialized / empty — produce a harmless placeholder.
    // Strip any qualified "pluginId/actionId" key down to just the action id.
    const shortKey = (actionKey ?? DEFAULT_ACTION_TYPE).replace(/^[^/]+\//, "");
    return { label: label || "Key", icon: null,
      kind: { type: "key", plugin: null, action_type: shortKey, inputs: {} } };
  }
  return {
    label:      label || def.label,
    icon:       def.itemIcon ?? def.icon,
    kind:       keyKind(def),
  };
}

/// The kind body of a key bound to `def`.
export function keyKind(def) {
  return {
    type: "key",
    plugin: def.pluginId ?? null,
    action_type: def.id,
    inputs: withDefaults(def, {}),
    ...(def.states?.length > 1 ? { states: seedStates(def) } : {}),
  };
}

/// The look of each state of a multi-state key, seeded from the action's declared states.
export function seedStates(def) {
  return (def?.states ?? []).map((s, i) => ({ label: s.label ?? `State ${i + 1}`, icon: s.icon ?? null }));
}

/// A fresh DIAL slice bound to `def` (or the first dial action). A dial turned by the mouse wheel in
/// the overlay, by hardware on a deck; its feedback fills a bar between `min` and `max`.
export function newDialSlice(def = defaultActionOfType("dial"), label = "") {
  return {
    label: label || def?.label || "Dial",
    icon: def?.itemIcon ?? def?.icon ?? null,
    kind: {
      type:        "dial",
      plugin:      def?.pluginId ?? null,
      action_type: def?.id ?? null,
      inputs:      def ? withDefaults(def, {}) : {},
      min:         def?.min  ?? 0,
      max:         def?.max  ?? 100,
      unit:        def?.unit ?? null,
    },
  };
}

/// A multi-action: several keys pressed in order.
export function newMultiSlice(label = "Multi action") {
  return {
    label,
    icon:       "⧉",
    kind:       { type: "multi", actions: [newKeyChild()] },
  };
}

/// A child key body for adding to a multi-action.
export function newKeyChild() {
  const def = defaultActionOfType("key");
  return def
    ? { action_type: def.id, inputs: withDefaults(def, {}) }
    : { action_type: DEFAULT_ACTION_TYPE, inputs: {} };
}

/// The default per-wheel background for a new profile/folder.
export function defaultWheelBackground() {
  return { mode: "none" };
}

// ── Wheel-level styling ───────────────────────────────────────────────────────

/**
 * @typedef {Object} WheelBackground
 * @property {"solid"} mode
 * @property {string} [color]    solid fill (CSS string)
 * @property {number} [opacity]  0..1 (defaults to 1)
 */

const LIGHT_OPACITY = 0.18;
const DARK_OPACITY = 0.22;
const WHEEL_DARK_OPACITY = 0.28;

function overlayTheme() {
  return isDarkAppearance() ? "dark" : "light";
}

/// The wheel/deck background follows the app theme: dark or light.
export function resolveWheelBackground(menu, overlay) {
  void menu;
  if (overlayTheme() === "dark") {
    return {
      mode: "native",
      variant: "dark",
      color: null,
      opacity: (overlay?.type ?? "wheel") === "wheel" ? WHEEL_DARK_OPACITY : DARK_OPACITY,
    };
  }
  return { mode: "native", variant: "light", color: null, opacity: LIGHT_OPACITY };
}

export function resolveRingBackground(menu) {
  void menu;
  return null;
}

/// Resolve the full effective color palette for a profile or folder given its
/// overlay defaults. Returns a colors object ready for the renderer.
///
/// Inheritance chain: overlay defaults → profile/folder color_overrides.
export function resolveThemeColors(overlay, profileOrFolder) {
  return {
    border: null,
    selection_border: null,
    label: null,
    tile_color: null,
    error: null,
    hub: null,
    hub_stroke: null,
    folder_edge: null,
    grid_tile: null,
  };
}

// ── Runtime view resolution ─────────────────────────────────────────────────
//
// What a slice shows right now (a key's state, plugin pushes, a dial's value) is resolved
// once, by the backend (`nervedeck_core::deck_view`; the canvases are clients of it, see `deck_views.rs`); the
// canvases, the overlay and the phone all draw that output.

/// Color customization is disabled globally. Slice content can still change via
/// icon/label/state updates, but fill/border/title colors always come from the
/// built-in light/dark theme plus the system accent.
export function resolveSliceColor(slice, runtime, def, defaultTileColor = null) {
  void slice;
  void runtime;
  void def;
  void defaultTileColor;
  return null;
}
