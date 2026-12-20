// A theme's phone pictures, pre-rendered from its phone.json by nervedeck-theme-tools
// (`phone/deck-preview.mjs`): the deck (a 4×4 grid: three rows of tiles, then a dial) and the
// background alone. One per colour preset. The built-ins ship theirs in their folder; every other
// theme's are in the themes repo's previews/, linked by raw GitHub URL like the overlay GIFs, so an
// imported theme that isn't in the repo has none (callers fall back).
import { BUILTIN_THEMES, DEFAULT_THEME, resolveTheme } from "@/overlay/runtime/theme";

const PREVIEWS = "https://raw.githubusercontent.com/NerveDeck/nervedeck-themes/master/previews";

const slug = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

/// [preset's, theme's] URLs for `kind` ("deck" | "phone"): try them in order.
function sources(kind, themeId, preset) {
  const id = resolveTheme(themeId || DEFAULT_THEME);
  if (BUILTIN_THEMES.includes(id)) return [`/overlay-themes/${id}/${kind}.webp`];
  const base = `${PREVIEWS}/${encodeURIComponent(id)}.${kind}`;
  return [preset && `${base}.${slug(preset)}.webp`, `${base}.webp`].filter(Boolean);
}

export const deckPreviewSources = (themeId, preset) => sources("deck", themeId, preset);
export const phoneBackgroundSources = (themeId, preset) => sources("phone", themeId, preset);

/// `settings.theme` ({ id, presets }) → the preset in use for its theme, or null.
export function presetOf(themeSettings, themeId) {
  return themeSettings?.presets?.[resolveTheme(themeId || DEFAULT_THEME)] ?? null;
}
