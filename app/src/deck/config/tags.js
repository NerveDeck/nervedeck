// Deck profile tags: free keywords on a profile (`profile.tags`), the filter over the deck's
// profile list. A tag exists while a profile has it; there is no list of tags of its own.
import { useState } from "react";

export const MAX_TAG_LENGTH = 32;
/// A profile without a type is a grid profile (the host's one type; plugins bring more).
export const profileType = (p) => p?.type || "grid";

const same = (a, b) => a.toLowerCase() === b.toLowerCase();
export const hasTag = (p, tag) => (p?.tags ?? []).some((t) => same(t, tag));

/// A typed tag as it is kept: words joined by single spaces, cut to length.
export const cleanTag = (text) => text.trim().split(/\s+/).join(" ").slice(0, MAX_TAG_LENGTH);

/// Every tag in use over `profiles`, one spelling each (the first seen), sorted.
export function allTags(profiles) {
  const out = [];
  for (const p of profiles ?? []) for (const t of p.tags ?? []) if (!out.some((o) => same(o, t))) out.push(t);
  return out.sort((a, b) => a.localeCompare(b));
}

// The tag the profile list is filtered by: kept while the app runs, so changing screens doesn't
// reset it, and gone on restart (null = every profile).
let filter = null;
export function useTagFilter() {
  const [tag, set] = useState(filter);
  return [tag, (next) => { filter = next; set(next); }];
}
