// Auto-open rules as the profile editors see them. The matcher is
// `nervedeck_core::auto_open` (Rust).
//
// Stored: { combine: "all" | "any", conditions: [
//   { kind: "app" | "title", value, not? },
//   { kind: "signal", signal, value, op?, not? },            // any signal, a plugin's too
//   { kind: "screen", x0, y0, x1, y1, not? } ] }   // fractions of the pointer's display
// The older { match, match_mode } is read as one condition and rewritten on the
// next edit.

export const KINDS = ["app", "title", "screen", "signal"];
/// Conditions only the overlay can use (it has a pointer).
export const OVERLAY_KINDS = ["screen"];

/// The rule as { combine, conditions }, whichever format it was saved in.
export function normalizeRule(rule) {
  if (!rule || typeof rule !== "object") return { combine: "all", conditions: [] };
  if (typeof rule.match === "string") {
    const value = rule.match.trim();
    return {
      combine: "all",
      conditions: value ? [{ kind: rule.match_mode === "title" ? "title" : "app", value }] : [],
    };
  }
  return {
    combine: rule.combine === "any" ? "any" : "all",
    conditions: Array.isArray(rule.conditions) ? rule.conditions.filter((c) => KINDS.includes(c?.kind)) : [],
  };
}

/// What to store: null once the last condition is removed. Conditions still being
/// typed (empty value) are kept; the matcher skips them.
export function storeRule(rule) {
  return rule.conditions.length ? { combine: rule.combine, conditions: rule.conditions } : null;
}

export function newCondition(kind, signal) {
  if (kind === "screen") return { kind, ...SCREEN_PRESETS.left };
  if (kind === "signal") return { kind, signal, value: "" };
  return { kind, value: "" };
}

/// The picker choice for a condition: `app`, `signal:files.extension`, `app!` when negated.
export function choiceOf(c) {
  return `${c.kind === "signal" ? `signal:${c.signal}` : c.kind}${c.not ? "!" : ""}`;
}

/// A condition's value as short text (a set joins with commas).
export const valueText = (v) => (Array.isArray(v) ? v.join(", ") : String(v ?? "").trim());

/// Pointer areas offered by name; anything else shows as "custom".
export const SCREEN_PRESETS = {
  left:         { x0: 0, y0: 0, x1: 0.5, y1: 1 },
  right:        { x0: 0.5, y0: 0, x1: 1, y1: 1 },
  top:          { x0: 0, y0: 0, x1: 1, y1: 0.5 },
  bottom:       { x0: 0, y0: 0.5, x1: 1, y1: 1 },
  top_left:     { x0: 0, y0: 0, x1: 0.5, y1: 0.5 },
  top_right:    { x0: 0.5, y0: 0, x1: 1, y1: 0.5 },
  bottom_left:  { x0: 0, y0: 0.5, x1: 0.5, y1: 1 },
  bottom_right: { x0: 0.5, y0: 0.5, x1: 1, y1: 1 },
  center:       { x0: 0.25, y0: 0.25, x1: 0.75, y1: 0.75 },
};

const near = (a, b) => Math.abs((a ?? 0) - b) < 0.005;

/// The preset name of a screen condition's area, or "custom".
export function screenPreset(c) {
  for (const [name, a] of Object.entries(SCREEN_PRESETS)) {
    if (near(c.x0, a.x0) && near(c.y0, a.y0) && near(c.x1, a.x1) && near(c.y1, a.y1)) return name;
  }
  return "custom";
}

/// `/pattern/flags` (flags imsxU, as Kando and the matcher accept).
export function isRegex(value) {
  return /^\/.+\/[imsxU]*$/.test(String(value ?? "").trim());
}

/// Short text for the profile list: the first app or title value, "+N" for the rest.
export function ruleSummary(rule, screenLabel) {
  const { conditions } = normalizeRule(rule);
  const used = conditions.filter((c) => c.kind === "screen" || valueText(c.value));
  if (!used.length) return null;
  const first = used.find((c) => c.kind !== "screen") ?? used[0];
  const text = first.kind === "screen" ? screenLabel : `${first.not ? "≠ " : ""}${valueText(first.value)}`;
  return used.length > 1 ? `${text} +${used.length - 1}` : text;
}
