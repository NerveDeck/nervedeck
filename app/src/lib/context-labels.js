// Names for the OS context a plugin reads through the SDK: its manifest's `uses` and each
// action's `needs` (`window`, `apps`, `focus`, `selection`, `files`, `clipboard`, `document`, `browser`, `pointer`).
import { strings } from "@/lib/i18n";

/// "Active window · Selected text"; unknown names are shown as they are.
export function contextLabels(names) {
  return (names ?? []).map((n) => strings.plugins.uses[n] ?? n).join(" · ");
}

/// "Reads Selected text · Clipboard" for an action's `needs`, or null when it reads nothing.
export function actionReads(needs) {
  return needs?.length ? strings.plugins.action_reads.replace("{list}", contextLabels(needs)) : null;
}
