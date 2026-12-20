/// Desktop-app behaviour for the config and setup windows: no browser context
/// menu and no dragging of page content (images, links, text). Text fields keep
/// their native edit menu. The app's own right-click handlers (canvas, profile
/// rows) still run, since React handles them before this listener. Only
/// elements that opt in with `draggable="true"` (actions in the palette and on
/// the canvas, workflow steps) can be dragged.

const editable = (el) => !!el?.closest?.("input, textarea, [contenteditable=''], [contenteditable='true']");

export function installDesktopGuards(doc = document) {
  doc.addEventListener("contextmenu", (e) => {
    if (!editable(e.target)) e.preventDefault();
  });
  doc.addEventListener("dragstart", (e) => {
    const el = e.target?.nodeType === 1 ? e.target : e.target?.parentElement;
    if (!el?.closest?.("[draggable='true']")) e.preventDefault();
  });
}
