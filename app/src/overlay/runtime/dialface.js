// An open dial: one knob on a plate, the same on every theme (it takes the theme's colours). The
// scale runs round it; the middle reads like a hardware dial's display: icon, title, number, bar.
// Nothing on it is picked with the pointer: a dial only turns (mouse wheel) and presses (middle
// button). The number and bar are the host's; a dial that reports none just turns its pointer.

import { DIAL_SWEEP, computeDialAngles } from "./math";

/// Radius of the plate (overlay.css `.nd-dial`): the pointer inside it is on the dial.
export const DIAL_RADIUS = 108;
/// Most ticks of a ranged scale, and the ticks of a scale without a range.
const MAX_TICKS = 51;
const PLAIN_TICKS = 31;
/// Most numbered marks.
const SCALE_LABELS = 11;
/// How far one notch turns the pointer of a dial that reports no value.
const NOTCH_DEG = 12;

/// 1, 2, 5, 10, 20, 50, …: the smallest one `fits` accepts.
function niceMultiple(fits) {
  for (let decade = 1; ; decade *= 10) {
    for (const k of [1, 2, 5]) if (fits(k * decade)) return k * decade;
  }
}

/// The ticks of a ranged scale, `[{ value, major }]`: every `step` from `min` to `max`, or every
/// 2nd / 5th / 10th… step when that would be more than `maxTicks`. `max` is always the last one.
/// `major` ticks carry a number: at most SCALE_LABELS of them, evenly spaced, plus the two ends.
export function dialScale(kind, maxTicks = MAX_TICKS) {
  const min = Number(kind.min ?? 0);
  const max = Number(kind.max ?? 100);
  const step = Math.abs(Number(kind.inputs?.step) || Number(kind.step) || 1);
  if (!(max > min)) return [{ value: min, major: true }];
  const range = max - min;
  const decimals = Math.min(6, Math.max(...[min, step].map((n) => (String(n).split(".")[1] ?? "").length)));
  const tidy = (v) => Number(v.toFixed(decimals));

  const every = niceMultiple((k) => range / (step * k) <= maxTicks - 1);
  const stride = step * every;
  const values = [];
  for (let i = 0; min + i * stride < max - stride * 1e-6; i++) values.push(tidy(min + i * stride));
  values.push(max);

  const labelEvery = niceMultiple((k) => range / (stride * k) <= SCALE_LABELS - 1);
  const last = values.length - 1;
  return values.map((value, i) => ({
    value,
    // A numbered mark closer than half an interval to the end would run into the end's number.
    major: i === last || (i % labelEvery === 0 && (i === 0 || max - value >= (stride * labelEvery) / 2)),
  }));
}

const ranged = (kind) => kind?.min != null && kind?.max != null && Number(kind.max) > Number(kind.min);

function div(className, parent) {
  const el = document.createElement("div");
  el.className = className;
  parent.appendChild(el);
  return el;
}

/// The face of dial node `item`; `parentAngle` is where its scale leaves the gap.
export function createDialFace(item, parentAngle = 180) {
  const kind = item.source?.kind ?? {};
  const root = document.createElement("div");
  root.className = "nd-dial";
  const stops = ranged(kind) ? dialScale(kind) : Array.from({ length: PLAIN_TICKS }, () => ({ value: null, major: false }));
  const angles = computeDialAngles(stops.length, parentAngle);
  const ticks = stops.map(({ value, major }, i) => {
    const el = div(major ? "nd-dial-tick nd-major" : "nd-dial-tick", root);
    el.style.setProperty("--angle", `${angles[i]}deg`);
    if (major) {
      const label = div("nd-dial-mark", el);
      const rad = (angles[i] * Math.PI) / 180;
      label.style.setProperty("--dir-x", Math.sin(rad).toFixed(4));
      label.style.setProperty("--dir-y", (-Math.cos(rad)).toFixed(4));
      label.textContent = String(value);
    }
    return { el, value };
  });
  const pointer = div("nd-dial-pointer", root);
  const body = div("nd-dial-body", root);
  const icon = div("nd-dial-icon", body);
  const title = div("nd-dial-title", body);
  const number = div("nd-dial-value", body);
  const bar = div("nd-dial-bar", body);
  const fill = div("nd-dial-fill", bar);
  root.kd = { start: angles[0], ticks, pointer, icon, title, number, bar, fill };
  return root;
}

/// Show what `item` is now: `bar` / `valueText` as the host sent them, `turns` the notches
/// turned while open.
export function updateDialFace(face, item, createIcon) {
  const { start, ticks, pointer, icon, title, number, bar, fill } = face.kd;
  const b = item.bar;
  const fraction = b && b.max > b.min ? Math.min(1, Math.max(0, (b.value - b.min) / (b.max - b.min))) : null;
  for (const t of ticks) t.el.classList.toggle("nd-lit", !!b && t.value != null && t.value <= b.value);
  const turned = ranged(item.source?.kind)
    ? (fraction ?? 0) * DIAL_SWEEP
    : DIAL_SWEEP / 2 + (item.turns ?? 0) * NOTCH_DEG;
  pointer.style.setProperty("--angle", `${start + turned}deg`);
  icon.replaceChildren(createIcon(item));
  title.textContent = item.name ?? "";
  number.textContent = item.valueText ?? "";
  bar.style.visibility = fraction == null ? "hidden" : "visible";
  fill.style.width = `${(fraction ?? 0) * 100}%`;
}
