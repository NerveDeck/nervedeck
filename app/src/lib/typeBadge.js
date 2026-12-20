// The corner glyph that tells a deck tile's type apart where it would otherwise look
// like a plain button (editor preview and the remote app's `components/DeckCell.jsx`,
// which carries the same shapes). The overlay draws no type glyphs: an overlay item is a
// plain item in its theme's shape, and only dials get their own silhouette (the
// built-in themes' gear edge).
//
// Keys (whatever states or press behaviour they have) and multi-actions carry none: a key is a key. A deck dial is a bar, so it skips its glyph.
// The shapes are the Lucide icons the editor's palette shows for each type.

const BODY = {
  folder: '<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.69-.9L9.6 3.9A2 2 0 0 0 7.93 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z"/>',
  link: '<path d="M9 17H7A5 5 0 0 1 7 7h2"/><path d="M15 7h2a5 5 0 1 1 0 10h-2"/><line x1="8" x2="16" y1="12" y2="12"/>',
};

const BADGE_FOR_KIND = { folder: "folder", link: "link" };

/// The badge a `kind.type` carries: "folder" | "link", or null.
export function typeBadge(kindType) {
  return BADGE_FOR_KIND[kindType] ?? null;
}

/// The glyph's shapes, for inside a `viewBox="0 0 24 24"` svg stroked like a Lucide icon.
export function typeBadgeBody(badge) {
  return BODY[badge] ?? "";
}
