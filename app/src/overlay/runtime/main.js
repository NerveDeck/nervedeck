// Overlay window entry. While open the window covers the work area of the monitor under
// the cursor; the Kando menu engine draws inside it with ordinary pointer events. The
// window never has focus, so keys arrive from the input hooks as `overlay-key`.
import { resolveIconRef } from "@/lib/plugins";
import { applyIconMode, createIconElement } from "@/lib/iconImage";
import { api, listen } from "./api";
import { Menu } from "./menu";
import { AUTO_THEME, CenterText, MenuTheme, onSchemeChange, themePreset, themeSettings, themeUrl } from "./theme";
import { applyState, applyStates, collectIcons, profileToRoot } from "./tree";
import { createGlyph, glyphText } from "./glyph";
import { installLogBridge } from "@/lib/logBridge";
import "./overlay.css";

installLogBridge("overlay");

const container = document.getElementById("kando-menu");
const theme = new MenuTheme();
const centerText = new CenterText(container);
let menu = null;
let settings = {};
let lastSettings = null; // the last `applySettings` argument, replayed when Auto flips
let icons = {}; // icon ref → processed image, for the nodes whose icon the profile names (not a view)
let openGen = 0;
let open = null; // { payload, profile } of the menu on screen
let views = {}; // item id → what it shows now ({ icon, label, error, value? }), resolved by the backend

// ── Theme + settings ─────────────────────────────────────────────────────────

async function applySettings(all) {
  lastSettings = all;
  settings = all?.overlay ?? {};
  const ts = themeSettings(all);
  try {
    await theme.load(themeUrl(ts.id), themePreset(ts, ts.id));
  } catch (e) {
    console.error("overlay: theme failed, using the built-in one", e);
    await theme.load(themeUrl("nervedeck-dark"));
  }
  centerText.reset();
  centerText.setDiameter(theme.centerTextWrapWidth);
  container.classList.toggle("no-key-hints", settings.showKeyHints === false);
  icons = {};
  if (menu) menu.updateSettings(settings);
  else menu = createMenu();
}

// Auto follows the system appearance; the next open uses the new theme.
onSchemeChange(() => {
  if (lastSettings && themeSettings(lastSettings).id === AUTO_THEME) applySettings(lastSettings);
});

// ── Icons ────────────────────────────────────────────────────────────────────

/// Legacy `icon:lucide/<name>` values are plain Lucide names now.
const iconRef = (icon) => (typeof icon === "string" && icon.startsWith("icon:lucide/") ? icon.slice(12) : icon);

/// Fetch the processed image for every ref the tree names that a view did not already resolve.
async function loadIcons(root) {
  const refs = [...collectIcons(root)].map(iconRef).filter((r) => typeof r === "string" && r && !(r in icons));
  if (refs.length === 0) return;
  try {
    Object.assign(icons, await api.resolveIcons(refs));
  } catch (e) {
    console.error("overlay: icon resolve failed", e);
  }
}

theme.createIcon = (item) => {
  const box = document.createElement("div");
  box.className = "icon-container";
  // A view's icon is already the image; a ref the profile names is looked up.
  const icon = item.icon && typeof item.icon === "object" ? item.icon : icons[iconRef(item.icon)];
  if (icon) {
    box.appendChild(createIconElement(icon));
    // Square icons with their own background fill the round item (overlay.css).
    applyIconMode(box, icon);
  } else {
    // Emoji / short glyphs show as text, anything else as the name's first letter.
    box.appendChild(createGlyph(glyphText(item, typeof item.icon === "string" ? iconRef(item.icon) : undefined)));
  }
  return box;
};

// ── Menu ─────────────────────────────────────────────────────────────────────

/// Turn the open dial by `ticks`; what it then shows comes back from the host.
function turnDial(dial, ticks) {
  if (!open || !dial?.dial) return;
  dial.turns = (dial.turns ?? 0) + ticks;
  menu.updateDial(dial);
  api.executeItem(open.profile.id, dial.source.id, { ticks, keepOpen: true })
    .catch((e) => console.error("overlay: dial turn failed", e));
}

// The mouse wheel turns an open dial: a notch away from you is one tick right.
container.addEventListener("wheel", (e) => {
  const dial = menu?.centerItem;
  if (!open || !dial?.dial || !e.deltaY) return;
  e.preventDefault();
  turnDial(dial, e.deltaY < 0 ? 1 : -1);
}, { passive: false });

/// A button goes down now; the returned function releases it, after the press has landed.
function pressItem(item, options) {
  const profileId = open?.profile.id;
  const id = item.source?.id;
  if (!profileId || !id) return () => {};
  const failed = (e) => console.error("overlay: execute failed", e);
  const down = api.executeItem(profileId, id, { ...options, trigger: "down" }).catch(failed);
  return () => down.then(() => api.executeItem(profileId, id, { trigger: "up", keepOpen: true })).catch(failed);
}

function createMenu() {
  const m = new Menu(container, theme, centerText, settings);
  m.pointerInput.modifierHeld = () => heldModifiers.size > 0;

  m.onClose = () => {
    open = null;
    // Let the fade-out play before the window hides.
    setTimeout(() => api.close(), m.settings.fadeOutDuration);
  };
  m.onMovePointer = (offset) => api.warpPointer(offset.x, offset.y).catch(() => {});

  let releaseKey = null;
  let releaseDial = null;
  // A key hands focus back as it goes down, so it acts on the app underneath.
  m.onKeyDown = (item) => { releaseKey = pressItem(item); };
  m.onKeyUp = () => { releaseKey?.(); releaseKey = null; };
  m.onDialButton = (dial, down) => {
    if (down) releaseDial = pressItem(dial, { keepOpen: true });
    else releaseDial?.(), (releaseDial = null);
  };

  // Everything else is pressed whole: a link, a multi-action, and a key picked without its own
  // click (an item key, Enter, a hold-mode release, a gesture).
  m.onSelect = async (item) => {
    const source = item.source;
    if (source?.kind?.type === "link") {
      await followLink(source.kind.profile_id);
      return;
    }
    if (!open || !source?.id) return m.hide();
    const profileId = open.profile.id;
    m.hide();
    try {
      await api.executeItem(profileId, source.id);
    } catch (e) {
      console.error("overlay: execute failed", e);
    }
  };

  return m;
}

const treeOptions = () => ({ numberKeys: settings.numberKeys !== false });

/// Kando's open-menu: replace the open menu with another profile at the same spot.
async function followLink(profileId) {
  if (!open || !profileId) return;
  const gen = openGen;
  try {
    const profile = await api.getProfile(profileId);
    if (gen !== openGen || !open) return;
    // The overlay now points at the linked profile: what its items show comes from the host.
    try {
      views = await api.openViews(profileId);
    } catch (e) {
      console.error("overlay: link target views failed", e);
    }
    if (gen !== openGen || !open) return;
    const root = applyStates(profileToRoot(profile, treeOptions()), views);
    await loadIcons(root);
    const center = menu.getCenterItemPosition();
    open = { ...open, profile };
    menu.show(root, menuOptions(profile, center));
  } catch (e) {
    console.error("overlay: link target failed", e);
  }
}

function menuOptions(profile, mousePosition) {
  const fixed = profile.placement?.mode === "fixed";
  return {
    mousePosition,
    windowSize: { x: window.innerWidth, y: window.innerHeight },
    useFixedPosition: fixed,
    fixedMenuPosition: { x: profile.placement?.x ?? 0.5, y: profile.placement?.y ?? 0.5 },
    anchoredMode: !!profile.anchored,
    hoverMode: !!profile.hover_mode,
  };
}

// ── Keys from the input hooks ───────────────────────────────────────────────

const MODIFIER_VKS = new Set([16, 17, 18, 91]);
const KEY_NAMES = { 13: "Enter", 37: "ArrowLeft", 38: "ArrowUp", 39: "ArrowRight", 40: "ArrowDown" };
const heldModifiers = new Set();
// Modifiers pressed while the overlay is open. Those held since before (a hold-mode trigger's)
// never arrive as a press, so they don't stop the overlay's keys (item keys, arrows, Enter).
const newModifiers = new Set();

// Modifiers held since before the overlay opened reached the OS (only keys pressed while
// open are swallowed), so pointer events report them; their release arrives as overlay-key.
const syncModifiers = (e) => {
  if (e.shiftKey) heldModifiers.add(16);
  if (e.ctrlKey) heldModifiers.add(17);
  if (e.altKey) heldModifiers.add(18);
  if (e.metaKey) heldModifiers.add(91);
};
container.addEventListener("pointermove", syncModifiers, { capture: true });
container.addEventListener("pointerdown", syncModifiers, { capture: true });

// ── Events ───────────────────────────────────────────────────────────────────

await listen("overlay-open", async ({ payload }) => {
  const gen = ++openGen;
  heldModifiers.clear();
  newModifiers.clear();
  // The keybind's modifiers are still down. Known from the start, turbo mode stays off
  // until they are released, even if the pointer jumps as a game lets go of the mouse.
  for (const vk of payload.held_modifiers ?? []) heldModifiers.add(vk);
  try {
    // The backend sends the profile and what its items show with the open (one round trip
    // fewer); fetch them only if it couldn't.
    let profile = payload.profile;
    let shown = payload.views ?? {};
    if (!profile) {
      profile = await api.getProfile(payload.profile_id);
      shown = await api.openViews(payload.profile_id).catch(() => ({}));
    }
    if (gen !== openGen) return;
    views = shown;
    const root = applyStates(profileToRoot(profile, treeOptions()), views);
    await loadIcons(root);
    if (gen !== openGen) return;
    open = { payload, profile };
    menu.show(root, menuOptions(profile, { x: payload.cursor_x, y: payload.cursor_y }));
  } catch (e) {
    console.error("overlay: failed to open profile", e);
    api.close();
  } finally {
    api.ready();
  }
});

await listen("overlay-close", () => {
  openGen++;
  menu?.clear(); // first: it releases a held button
  open = null;
});

/// The item `id` in the drawn tree, if any.
function sourceOf(node, id) {
  if (!node) return null;
  if (node.source?.id === id) return node.source;
  for (const child of node.children ?? []) {
    const found = sourceOf(child, id);
    if (found) return found;
  }
  return null;
}

// The host sends what the open profile's items show again whenever any of it changes: the ones
// that differ are redrawn.
await listen("overlay-views", async ({ payload }) => {
  if (payload.client !== "overlay" || !open) return;
  const next = payload.views ?? {};
  const changed = Object.keys(next).filter((id) => JSON.stringify(next[id]) !== JSON.stringify(views[id]));
  if (!changed.length) return;
  const gen = openGen;
  views = next;
  for (const id of changed) {
    if (gen !== openGen) return;
    await refreshIcons(menu?.root, id);
  }
});

/// Redraw the icon and name of every drawn node bound to `instanceId`.
async function refreshIcons(node, instanceId) {
  if (!node) return;
  const nodeDiv = node.renderData?.nodeDiv;
  if (node.source?.id === instanceId && nodeDiv) {
    applyState(node, views);
    await loadIcons({ icon: node.icon });
    for (const box of nodeDiv.querySelectorAll(":scope > * > .icon-container")) {
      box.replaceWith(theme.createIcon(node));
    }
    nodeDiv.dataset.name = node.name;
    for (const layer of nodeDiv.querySelectorAll(":scope > [data-content='name']")) layer.innerText = node.name;
    if (node.dial && menu.centerItem === node) menu.updateDial(node);
    else if (menu.hoveredItem === node) centerText.show(node.name, menu.getCenterItemPosition());
  }
  for (const child of node.children ?? []) refreshIcons(child, instanceId);
}

// macOS: the overlay window is never key, so WebKit sends it no pointermove; the
// backend polls the cursor and pushes window-relative positions instead.
const noop = () => {};
await listen("overlay-pointer", ({ payload: { x, y } }) => {
  if (!open || !menu) return;
  menu.pointerInput.onMotionEvent({ clientX: x, clientY: y, preventDefault: noop, stopPropagation: noop });
});

await listen("overlay-trigger-up", () => menu?.releaseHold());

await listen("overlay-key", ({ payload: { key, down } }) => {
  if (MODIFIER_VKS.has(key)) {
    if (down) heldModifiers.add(key), newModifiers.add(key);
    else heldModifiers.delete(key), newModifiers.delete(key);
  }
  menu?.handleKey(KEY_NAMES[key] ?? `vk${key}`, down, heldModifiers.size > 0, newModifiers.size > 0);
});

await listen("settings-changed", ({ payload }) => applySettings(payload));

window.addEventListener("contextmenu", (e) => e.preventDefault());

try {
  await applySettings(JSON.parse(await api.getSettings()));
} catch (e) {
  console.error("overlay: settings failed", e);
  await applySettings({});
}
api.ready();
