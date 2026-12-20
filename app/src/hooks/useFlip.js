import { useLayoutEffect, useRef } from "react";

/// FLIP animation for a reorderable list: register each item's element with
/// `ref(id)`, and whenever `order` (an array of ids) changes, items glide
/// from their old position to the new one instead of jumping.
export function useFlip(order) {
  const elements = useRef(new Map());
  const rects = useRef(new Map());
  const key = order.join("|");

  useLayoutEffect(() => {
    const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    for (const [id, el] of elements.current) {
      // offsetTop, not the viewport rect, so scrolling between reorders
      // doesn't read as movement.
      const prev = rects.current.get(id);
      const next = el.offsetTop;
      rects.current.set(id, next);
      const dy = prev != null ? prev - next : 0;
      if (!reduce && Math.abs(dy) > 1) {
        el.animate(
          [{ transform: `translateY(${dy}px)` }, { transform: "translateY(0)" }],
          { duration: 220, easing: "cubic-bezier(0.2, 0.8, 0.2, 1)" },
        );
      }
    }
  }, [key]);

  // Callback refs re-run on every render (null, then the element), so the
  // last known position is kept across that.
  return (id) => (el) => {
    if (el) elements.current.set(id, el);
    else elements.current.delete(id);
  };
}
