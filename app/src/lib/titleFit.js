// A title is one line the host has already cut (`fit_title`); a screen only shrinks its font until
// the line fits the width it has.
let ctx;

/// `font`: a canvas font with `{size}` where the size goes.
export function titleFontSize(text, base, width, font) {
  ctx ??= typeof document === "undefined" ? null : document.createElement("canvas").getContext("2d");
  if (!ctx || !text) return base;
  ctx.font = font.replace("{size}", `${base}px`);
  const wide = ctx.measureText(text).width;
  return wide > width ? (base * width) / wide : base;
}
