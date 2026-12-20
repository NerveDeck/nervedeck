/**
 * Plugin registry (frontend).
 *
 * NerveDeck Actions are built into the app and always available — they do not
 * come from the backend plugin catalog. External plugins come from
 * `api.getPlugins()` and are initialized via `initPlugins(catalog)`.
 *
 * An action definition carries:
 *   { id, label, icon, inputs, type ("key" | "dial"), native?,
 *     states?,                    // a key's states
 *     min?, max?, step?, unit?,   // a dial's bounds
 *     platforms?, supported,      // OS filter (see lib/platform.js)
 *     pluginId, pluginName, pluginIcon }
 *
 * NerveDeck Actions compile natively in the backend; every other action belongs
 * to a plugin process.
 *
 * Platforms: a built-in action, a plugin action or a whole plugin manifest
 * may declare `platforms: ["windows", "macos"]`. Actions not supported on
 * this OS stay resolvable (`getAction`) so existing slices still render, but
 * are left out of every picker list.
 */

import { refreshProfileTypes } from "@/lib/profileTypes";
import { NERVEDECK_ACTIONS_PLUGIN, NERVEDECK_ACTIONS_LIST } from "@/lib/nervedeck-actions.js";
import { forPlatform, supportsPlatform } from "@/lib/platform.js";

export const DEFAULT_ACTION_TYPE = "keybind";
export const DEFAULT_ACTION_KEY = DEFAULT_ACTION_TYPE;

// Module singletons — nervedeck-actions entries are always present.
let PLUGINS = [];                       // [{ pluginId, pluginName, pluginIcon, setupRequired, setupInputs, companions, items:[def] }]
let ACTION_INDEX = new Map();           // short action id → def (first-match wins)
let ACTION_QUALIFIED_INDEX = new Map(); // "pluginId/actionId" → def

/// Resolve an icon a plugin declares to an icon value: a Lucide name stays
/// as is, an image the plugin ships becomes the import `imports/<plugin>/<file>`
/// (copied into the icons folder at install). `icon:lucide/<name>` from older
/// plugins maps to `<name>`; other `icon:` packs no longer exist.
export function resolveIconRef(pluginId, icon) {
  if (!icon) return null;
  if (icon.startsWith("icon:lucide/")) return icon.slice("icon:lucide/".length);
  if (icon.startsWith("icon:")) return null;
  if (/\.(png|svg|jpe?g|gif|webp|ico)$/i.test(icon) && !icon.includes("/")) return `imports/${pluginId}/${icon}`;
  return icon;
}

function resolveEntryIcon(pluginId, entry) {
  if (!entry || typeof entry !== "object" || entry.icon == null) return entry ?? null;
  return { ...entry, icon: resolveIconRef(pluginId, entry.icon) };
}

/// Build a flat action def from a raw action descriptor. `pluginPlatforms`
/// is the manifest-level list; the action's own list narrows it further.
function buildDef(raw, pluginId, pluginName, pluginIcon, pluginPlatforms, pluginDisabled = null) {
  const a = forPlatform(raw);
  return {
    id: a.id,
    label: a.label ?? a.id,
    // A new tile's starting title when it isn't the action's name.
    title: typeof a.title === "string" ? a.title : null,
    icon: resolveIconRef(pluginId, a.icon),
    // A new tile's icon when it isn't the list's (Stream Deck: the first state's image).
    itemIcon: resolveIconRef(pluginId, a.itemIcon),
    inputs: a.inputs ?? [],
    type: a.type ?? "key",
    native: a.native ?? null,
    // A key's states (the look of each, by the state number the plugin reports).
    states: Array.isArray(a.states) ? a.states.map(s => resolveEntryIcon(pluginId, s)) : null,
    // A dial's bounds (the feedback bar's range) — declared once by the plugin, read-only in the UI.
    min:  a.min  ?? null,
    max:  a.max  ?? null,
    step: a.step ?? null,
    unit: a.unit ?? null,
    platforms: Array.isArray(a.platforms) ? a.platforms : null,
    // The OS context the action reads (`selection`, `clipboard`…), declared with the SDK's `.needs()`.
    needs: Array.isArray(a.needs) ? a.needs : [],
    // NerveDeck's distribution policy switched this action (or its plugin) off: the reason, else null.
    disabled: pluginDisabled ?? a.disabled ?? null,
    supported: supportsPlatform(pluginPlatforms) && supportsPlatform(a.platforms),
    pluginId,
    pluginName,
    pluginIcon,
  };
}

/// Seed nervedeck-actions into the registries (always first).
function seedNerveDeckActions() {
  const { pluginId, pluginName, pluginIcon } = NERVEDECK_ACTIONS_PLUGIN;
  const items = NERVEDECK_ACTIONS_LIST.map(a => buildDef(a, pluginId, pluginName, pluginIcon));
  PLUGINS.push({ ...NERVEDECK_ACTIONS_PLUGIN, items, supported: true });
  for (const def of items) {
    if (!ACTION_INDEX.has(def.id)) ACTION_INDEX.set(def.id, def);
    ACTION_QUALIFIED_INDEX.set(`${pluginId}/${def.id}`, def);
  }
}

/**
 * Initialize the registry from the backend catalog (external plugins only).
 * NerveDeck-actions are always re-seeded first regardless of the catalog.
 *
 * @param catalog  parsed `api.getPlugins()` → `{ plugins: [{ manifest, actions, dir }] }`
 */
export function initPlugins(catalog) {
  // Plugins bring profile types: the catalog changed, so they may have.
  refreshProfileTypes();
  PLUGINS = [];
  ACTION_INDEX = new Map();
  ACTION_QUALIFIED_INDEX = new Map();

  // NerveDeck-actions are always first.
  seedNerveDeckActions();

  const plugins = catalog?.plugins ?? [];
  for (const p of plugins) {
    const m = p.manifest ?? {};
    const pluginId = m.id;
    // Skip nervedeck-actions if it somehow comes through the catalog (legacy registry entry).
    if (pluginId === "nervedeck-actions") continue;

    const pluginIcon = resolveIconRef(pluginId, m.icon);
    const setupRequired = !!m.setup_required;
    const setupInputs = Array.isArray(m.setup_inputs) ? m.setup_inputs : [];

    const rawList = Array.isArray(p.actions?.actions) ? p.actions.actions : [];

    const items = rawList.map(a => buildDef(a, pluginId, m.name ?? pluginId, pluginIcon, m.platforms, p.policy?.disabled));
    const supported = supportsPlatform(m.platforms);

    // `[{ id, name, url, runsIn, summary, stores }]`, merged by the backend from the manifest and the registry.
    const companions = Array.isArray(p.companions) ? p.companions : [];
    PLUGINS.push({ pluginId, pluginName: m.name ?? pluginId, pluginIcon, setupRequired, setupInputs, companions, items, supported });
    for (const def of items) {
      if (!ACTION_INDEX.has(def.id)) ACTION_INDEX.set(def.id, def);
      ACTION_QUALIFIED_INDEX.set(`${pluginId}/${def.id}`, def);
    }
  }
}

// ── Registry surface ──────────────────────────────────────────────────────────

/// All plugins with their items (palette + grouped dropdowns).
/// `filterType` ("key" | "dial") limits to matching action types.
/// Anything not supported on this OS is left out. Plugins that need setup are kept with
/// `setupRequired: true`, so pickers can show their actions as unavailable with a way to set
/// them up (instead of the user wondering where they went).
export function getActionsByPlugin(filterType) {
  return PLUGINS
    .filter(p => p.supported)
    .map(p => ({
      pluginId: p.pluginId,
      pluginName: p.pluginName,
      pluginIcon: p.pluginIcon,
      setupRequired: p.setupRequired,
      items: p.items
        .filter(a => a.supported && !a.disabled)
        .filter(a => !filterType || [filterType].flat().includes(a.type))
        .map(a => ({ id: a.id, icon: a.icon, label: a.label, type: a.type })),
    }))
    .filter(p => p.items.length);
}

/// Pickable actions of one type (supported on this OS).
export function getActionsByType(type) {
  return getActionList().filter(a => a.type === type && a.supported);
}

export function defaultActionOfType(type) {
  if (type === "key") return getAction(DEFAULT_ACTION_TYPE) ?? getActionsByType("key")[0] ?? null;
  return getActionsByType(type)[0] ?? null;
}

export function getPlugins() {
  return PLUGINS.map(p => ({
    pluginId: p.pluginId, pluginName: p.pluginName,
    pluginIcon: p.pluginIcon,
    setupRequired: p.setupRequired, setupInputs: p.setupInputs,
    companions: p.companions,
    supported: p.supported,
  }));
}

/// One plugin's entry (`getPlugins()` shape), or null.
export function getPluginInfo(pluginId) {
  return getPlugins().find(p => p.pluginId === pluginId) ?? null;
}

export function getActionList() {
  return [...ACTION_INDEX.values()];
}

export function getAction(idOrKey) {
  return ACTION_QUALIFIED_INDEX.get(idOrKey) ?? ACTION_INDEX.get(idOrKey) ?? null;
}

export const ACTION_MAP = { get: (id) => getAction(id) };
export function ACTION_TYPE_LIST() { return getActionList(); }

// ── Field helpers ─────────────────────────────────────────────────────────────

export function inputVisible(field, inputs) {
  const c = field.showIf;
  if (!c) return true;
  const raw = inputs?.[c.key];
  const v = raw && typeof raw === "object" && raw !== null && "value" in raw
    ? raw.value
    : raw;
  if ("equals" in c) return v === c.equals;
  if ("in" in c)     return Array.isArray(c.in) && c.in.includes(v);
  if ("truthy" in c) return !!v === c.truthy;
  return true;
}

export function withDefaults(def, inputs) {
  const out = { ...(inputs ?? {}) };
  for (const f of (def?.inputs ?? [])) {
    if (out[f.key] === undefined && f.default !== undefined) out[f.key] = f.default;
  }
  return out;
}
