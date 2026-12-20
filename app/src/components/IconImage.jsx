import { useLayoutEffect, useRef } from "react";
import { createIconElement } from "@/lib/iconImage";

/// A processed icon (lib/iconImage.js): `<img>` for a still, a stepped clip for an animation.
/// Sizes to its box like an image (`style` gives width/height; `fit` is the still's object-fit).
export function IconImage({ icon, style, fit = "contain" }) {
  const host = useRef(null);
  const animated = icon?.frames > 1;
  useLayoutEffect(() => {
    if (!animated) return undefined;
    const el = createIconElement(icon);
    el.style.width = "100%";
    host.current.replaceChildren(el);
    return () => host.current?.replaceChildren();
  }, [icon?.id, animated]); // eslint-disable-line react-hooks/exhaustive-deps
  if (!icon) return null;
  if (animated) {
    return <span ref={host} aria-hidden="true" style={{ display: "flex", alignItems: "center", justifyContent: "center", ...style }} />;
  }
  return <img src={icon.url} alt="" draggable={false} style={{ objectFit: fit, ...style }} />;
}
