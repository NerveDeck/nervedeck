import { useEffect, useState } from "react";
import { isIconValue, loadIconsForRefs, onIconsReset, resolveIconUri } from "@/lib/icons";

const resolveNow = (value) => (isIconValue(value) ? resolveIconUri(value) : null);

/// Resolve an icon value to a data URI (tinted for the current appearance).
/// Returns null while loading or for a non-icon value.
export function useIconUri(value) {
  // The URI is kept with the value it belongs to: right after `value` changes
  // (e.g. cleared to null) the stored one is the old icon's, and must not be returned.
  const [resolved, setResolved] = useState(() => ({ value, uri: resolveNow(value) }));
  // Bumped when the appearance changes and icons are re-tinted.
  const [generation, setGeneration] = useState(0);
  useEffect(() => onIconsReset(() => setGeneration((g) => g + 1)), []);

  useEffect(() => {
    const cached = resolveNow(value);
    setResolved({ value, uri: cached });
    if (cached || !isIconValue(value)) return undefined;
    let live = true;
    loadIconsForRefs([value]).then(() => {
      if (live) setResolved({ value, uri: resolveIconUri(value) });
    });
    return () => { live = false; };
  }, [value, generation]);

  return resolved.value === value ? resolved.uri : resolveNow(value);
}
