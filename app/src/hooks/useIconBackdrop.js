import { useEffect, useState } from "react";
import { iconBackdrop } from "@/lib/iconBackdrop";

/// `{ mode, fill }` for an icon's data URI (see lib/iconBackdrop.js); "glyph" until known.
export function useIconBackdrop(uri) {
  const [result, setResult] = useState({ mode: "glyph", fill: null });
  useEffect(() => {
    let live = true;
    setResult({ mode: "glyph", fill: null });
    if (uri) iconBackdrop(uri).then((r) => { if (live) setResult(r); });
    return () => { live = false; };
  }, [uri]);
  return result;
}
