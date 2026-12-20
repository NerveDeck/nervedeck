/// How an image icon should sit in a round container. CSS can't read an
/// image's colours, so this draws the icon small on a canvas once and looks at
/// its border pixels:
///
///   "glyph"  transparent border (Lucide, most PNG/SVG logos): show it as is.
///   "fill"   an opaque border of one colour (a square app icon, a favicon on a
///            solid tile): paint the container that colour, so the icon's own
///            background runs to the circle's edge and the square disappears.
///   "cover"  an opaque border of mixed colours (photo, gradient): scale the
///            image to fill the circle and let the circle crop it.
///
/// Results are cached per URI. Images the canvas can't read (a cross-origin
/// URL without CORS) count as "glyph".

const SIZE = 32;
const cache = new Map(); // uri → Promise<{ mode, fill }>
const GLYPH = { mode: "glyph", fill: null };

/// Border sample points (2 px in): 4 corners, 4 edge midpoints, 8 quarter points.
const POINTS = (() => {
  const a = 2, b = SIZE - 3, m = SIZE >> 1, q1 = SIZE >> 2, q3 = SIZE - 1 - (SIZE >> 2);
  return [
    [a, a], [b, a], [a, b], [b, b],
    [m, a], [m, b], [a, m], [b, m],
    [q1, a], [q3, a], [q1, b], [q3, b], [a, q1], [a, q3], [b, q1], [b, q3],
  ];
})();

/// Classify a decoded image (synchronous; throws on a tainted canvas).
export function classifyIconImage(img) {
  const canvas = document.createElement("canvas");
  canvas.width = SIZE;
  canvas.height = SIZE;
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(img, 0, 0, SIZE, SIZE);
  const { data } = ctx.getImageData(0, 0, SIZE, SIZE);
  const opaque = [];
  for (const [x, y] of POINTS) {
    const i = (y * SIZE + x) * 4;
    if (data[i + 3] >= 200) opaque.push([data[i], data[i + 1], data[i + 2]]);
  }
  // Mostly see-through border: a glyph (this includes padded icons such as
  // macOS app icons, whose shape already reads well on any background).
  if (opaque.length < POINTS.length / 2) return GLYPH;
  const avg = [0, 1, 2].map((c) => Math.round(opaque.reduce((s, p) => s + p[c], 0) / opaque.length));
  const uniform = opaque.every((p) => Math.max(...p.map((v, c) => Math.abs(v - avg[c]))) <= 28);
  return uniform ? { mode: "fill", fill: `rgb(${avg[0]}, ${avg[1]}, ${avg[2]})` } : { mode: "cover", fill: null };
}

/// `{ mode, fill }` for an image URI (data: or http). Never rejects.
export function iconBackdrop(uri) {
  if (!uri || uri.startsWith("<svg")) return Promise.resolve(GLYPH);
  if (!cache.has(uri)) {
    cache.set(uri, new Promise((resolve) => {
      const img = new Image();
      if (!uri.startsWith("data:")) img.crossOrigin = "anonymous";
      img.onload = () => {
        try { resolve(classifyIconImage(img)); } catch { resolve(GLYPH); }
      };
      img.onerror = () => resolve(GLYPH);
      img.src = uri;
    }));
  }
  return cache.get(uri);
}

/// Apply a classification to an overlay-style `.icon-container` box (overlay
/// overlay and editor ring): `data-icon-mode` plus `--icon-fill` for the CSS.
export function applyIconBackdrop(box, uri) {
  iconBackdrop(uri).then(({ mode, fill }) => {
    if (mode === "glyph") return;
    box.dataset.iconMode = mode;
    if (fill) box.style.setProperty("--icon-fill", fill);
  });
}
