/**
 * Processed icons (plans/ICON_PIPELINE_PLAN.md): the host hands every screen a finished image and
 * a descriptor, never a ref, a format or a tint rule.
 *
 *   { id, w, h, frames, delays_ms?, mode?, fill?, image?, url }
 *
 * `url` is a PNG atlas: `frames` frames of `w` × `h` in rows of `cols` (a still is one frame). A still
 * is an `<img>`; an animated one is stepped over its delays (all copies share one rule:
 * `frame = f(now mod total, delays)`) and pauses while the window is hidden. `mode` says how
 * the image sits in a round container: absent = a glyph as is, "fill" = the container takes
 * `fill`, "cover" = scale to fill the circle. `image`: a picture of its own, not a Lucide glyph.
 *
 * The ink is the colour vectors are drawn in: the system appearance's.
 */

/// The image size asked of the host (it rounds up to a bucket and never upscales).
export const ICON_PX = 128;

const DARK_QUERY = typeof window !== "undefined" ? window.matchMedia?.("(prefers-color-scheme: dark)") : null;

/// The ink for the app's own surfaces: a pinned `data-theme` on <html>, else the system appearance.
export function appearanceInk() {
  const pinned = typeof document !== "undefined" ? document.documentElement.getAttribute("data-theme") : null;
  const dark = pinned === "dark" || (pinned !== "light" && DARK_QUERY?.matches);
  return dark ? "#f5f5f5" : "#111111";
}

// ── Playback ────────────────────────────────────────────────────────────────

const playing = new Set();
if (typeof document !== "undefined") {
  document.addEventListener("visibilitychange", () => {
    for (const a of playing) {
      // An element that left the page stops being tracked.
      if (a.effect?.target && !a.effect.target.isConnected) { a.cancel(); playing.delete(a); continue; }
      try { document.hidden ? a.pause() : a.play(); } catch { /* gone */ }
    }
  });
}

/// An animated icon: a clip showing one frame of the strip, stepped over `delays_ms`.
function createSprite(icon) {
  const { frames, w, h, delays_ms: delays = [] } = icon;
  const cols = Math.max(1, Math.min(icon.cols ?? frames, frames));
  const rows = Math.ceil(frames / cols);
  const clip = document.createElement("span");
  clip.className = "icon-sprite";
  clip.style.cssText = `display:block;position:relative;overflow:hidden;aspect-ratio:${w} / ${h};`;
  const strip = document.createElement("img");
  strip.src = icon.url;
  strip.alt = "";
  strip.draggable = false;
  strip.style.cssText = `position:absolute;left:0;top:0;width:${cols * 100}%;height:${rows * 100}%;max-width:none;object-fit:fill;`;
  clip.append(strip);
  // Percent translations are of the strip itself: one frame is 1/cols of its width, 1/rows of its height.
  const at = (k) => `translate(${(-(k % cols) * 100) / cols}%, ${(-Math.floor(k / cols) * 100) / rows}%)`;
  const total = delays.reduce((a, d) => a + d, 0) || frames * 100;
  let t = 0;
  const keys = delays.map((d, i) => {
    const key = { offset: t / total, transform: at(i), easing: "step-end" };
    t += d;
    return key;
  });
  keys.push({ offset: 1, transform: at(frames - 1) });
  // Frame k shows until k+1 starts: a step per keyframe.
  const anim = strip.animate(keys, { duration: total, iterations: Infinity });
  if (document.hidden) anim.pause();
  playing.add(anim);
  return clip;
}

/// The element that shows `icon`: an `<img>` for a still, a stepped clip for an animation.
export function createIconElement(icon) {
  if (icon.frames > 1) return createSprite(icon);
  const img = document.createElement("img");
  img.src = icon.url;
  img.alt = "";
  img.draggable = false;
  // A Lucide glyph (drawn by the host in the ink asked for) is sized like one; a picture of its own is not.
  if (!icon.image) img.classList.add("icon-glyph");
  return img;
}
