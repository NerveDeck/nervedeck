/// The window's appearance: a pinned `data-theme` on <html>, else the system
/// light/dark setting. The config canvas uses it so deck tiles and icons match
/// the rest of the window.
export function isDarkAppearance() {
  if (typeof document === "undefined") return false;
  const pinned = document.documentElement.getAttribute("data-theme");
  if (pinned === "dark" || pinned === "light") return pinned === "dark";
  return !!globalThis.matchMedia?.("(prefers-color-scheme: dark)").matches;
}
