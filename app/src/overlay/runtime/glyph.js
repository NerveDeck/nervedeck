// The text an item shows when it has no image icon (an emoji, a slider value, or
// its name's first letter), as SVG text in a 100×100 box. The box is sized like
// a Lucide icon (overlay.css `.icon-container svg`), so the text always scales with
// the item and stays inside its circle. (Sizing an <i> in `cqi` didn't: where
// WebKit doesn't take the icon box as the query container, `cqi` falls back to
// the viewport and the letter spills far past the item.)
const SVG = "http://www.w3.org/2000/svg";

/// Font size in the 100-unit box: a single glyph fills ~60%, longer text shrinks to fit.
export function glyphFontSize(text) {
  const n = [...text].length;
  return n <= 1 ? 72 : n === 2 ? 56 : Math.max(24, Math.round(150 / n));
}

/// An `<svg class="glyph">` drawing `text` centered in `currentColor`.
export function createGlyph(text) {
  const svg = document.createElementNS(SVG, "svg");
  svg.setAttribute("viewBox", "0 0 100 100");
  svg.setAttribute("class", "glyph");
  const t = document.createElementNS(SVG, "text");
  t.setAttribute("x", "50");
  t.setAttribute("y", "50");
  t.setAttribute("text-anchor", "middle");
  t.setAttribute("dominant-baseline", "central");
  t.setAttribute("font-size", String(glyphFontSize(text)));
  t.setAttribute("fill", "currentColor");
  t.textContent = text;
  svg.appendChild(t);
  return svg;
}

/// The fallback text for `item` whose icon `ref` resolved to no image.
export function glyphText(item, ref) {
  return item.iconText ?? (ref && [...ref].length <= 2 ? ref : (item.name || "?").trim().slice(0, 1).toUpperCase() || "?");
}
