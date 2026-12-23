/// Say something to a screen reader that only shows on screen (an item moved, an action added).
let region = null;

export function announce(text) {
  if (typeof document === "undefined" || !text) return;
  if (!region) {
    region = document.createElement("div");
    region.setAttribute("role", "status");
    region.setAttribute("aria-live", "polite");
    region.className = "sr-only";
    document.body.append(region);
  }
  // Emptied first, so the same words twice are read twice.
  region.textContent = "";
  setTimeout(() => { region.textContent = text; }, 40);
}
