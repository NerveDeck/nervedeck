// The config window's colour language (UI_PERSONALITY_PLAN.md §3.3–3.4).
//
// Every item kind has one mark colour (styles.css `--kind-*`), used for small things only:
// filter-chip dots, the inspector's type chip and icon halo, the palette tile ring, the deck's
// corner badges. Profiles get a colour too, only in this window (sidebar card, canvas glow,
// inspector halo) so they're easy to tell apart: picked from the profile id, so it never changes
// between launches and needs nothing saved.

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

