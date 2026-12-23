// The config window's colour language: everything is a coloured keycap (styles.css `.cap`).
//
// An item kind, an action, a settings page and a profile each have one of the `--kind-*` colours, so
// a glance finds them. A profile's is picked from its id, so it never changes between launches and
// needs nothing saved; the open one colours the desk mat its deck or ring lies on (`--mat-*`).

/// Item kind (`kind.type`) or catalog action type → the `--kind-*` token it wears.
const KIND_TOKEN = {
  key: "key",
  dial: "dial",
  dial_slot: "dial",
  dial_stack: "dial",
  dial_wheel: "dial",
  dial_trigger: "dial",
  folder: "folder",
  multi: "workflow",
  link: "link",
};

/// `var(--kind-…)` for a kind or action type; buttons' aqua for anything unknown.
export function kindColor(type) {
  return `var(--kind-${KIND_TOKEN[type] ?? "key"})`;
}

/// Built-in actions by what they are for: opening things, media, the keyboard, the computer itself.
const ACTION_TOKEN = {
  launch: "orange", "launch-shortcut": "orange", "open-path": "orange", "open-explorer": "orange",
  "open-url": "link", "windows-settings": "indigo", "open-terminal": "green", run: "green",
  keybind: "key", delay: "indigo", screenshot: "green",
  "play-pause": "pink", "next-track": "pink", "prev-track": "pink", "seek-forward": "pink", "seek-backward": "pink",
  "vol-up": "link", "vol-down": "link", mute: "link", "volume-dial": "link",
  lock: "folder", sleep: "folder", signout: "workflow", restart: "workflow", shutdown: "workflow", "empty-recycle": "workflow",
};

/// `var(--kind-…)` for an action: its own when it is built in, else one for its whole plugin.
export function actionColor(def) {
  if (!def) return kindColor("key");
  if (def.pluginId && def.pluginId !== "nervedeck-actions") return profileColor({ id: def.pluginId });
  return `var(--kind-${ACTION_TOKEN[def.id] ?? "key"})`;
}

/// The profile palette, in picker order.
export const PROFILE_COLORS = ["key", "pink", "orange", "green", "folder", "workflow", "link", "indigo"];

/// FNV-1a with a murmur finaliser, so short ids that differ in one place still spread out.
function hash(s) {
  let h = 2166136261;
  for (const c of String(s ?? "")) h = Math.imul(h ^ c.charCodeAt(0), 16777619);
  h ^= h >>> 16; h = Math.imul(h, 0x85ebca6b);
  h ^= h >>> 13; h = Math.imul(h, 0xc2b2ae35);
  h ^= h >>> 16;
  return h >>> 0;
}

/// The profile's colour key, a stable pick from its id.
export function profileColorKey(profile) {
  return PROFILE_COLORS[hash(profile?.id ?? profile?.name) % PROFILE_COLORS.length];
}

/// `var(--kind-…)` for a profile.
export function profileColor(profile) {
  return `var(--kind-${profileColorKey(profile)})`;
}

/// The desk mat under the open profile, in its colour.
export function profileMat(profile) {
  return `var(--mat-${profileColorKey(profile)})`;
}
