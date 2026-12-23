// Kando-style editor preview: the open ring drawn by the real menu engine in the default
// overlay theme (Daylight or Midnight, as the system appearance), inside a shadow root, so it looks
// exactly like the overlay. It is static:
// the engine never sees pointer input (no hover growth, no wedge or pointer tracking).
// An input layer on top hit-tests the engine's nodes and turns pointer actions into edits:
//   click an item (folders too) → select it ·
//   click the parent / right click → go up · the selection stays until another item is clicked
//   drag → reorder (by angle), drop on a folder → move in, on the parent → move up,
//   on the trash → delete · drag a locked item → change its angle
// The selected item's actions (cut, copy, paste, duplicate, lock angle, open, delete) are in the
// canvas's fixed action bar, with the same keys (Ctrl/⌘ X C V D, Delete); a locked item wears a
// small lock badge.
// Palette cards dropped here insert at the pointer, go into a folder under it, or replace
// another item under it.
// A profile that opens its only action directly (lib/soleAction.js) is drawn as that action, as
// the overlay opens it: the whole dial / dynamic ring is one item to click (its settings) or
// to replace with a palette card, and a dynamic ring shows placeholder items around it.
import { useEffect, useRef, useState } from "react";
import { ClipboardPaste, Copy, CopyPlus, FolderOpen, Lock, LockOpen, Scissors, Trash2 } from "lucide-react";
import { profileMat } from "@/lib/kinds";
import { announce } from "@/lib/announce";
import { Breadcrumb, CanvasActions, canvasList, CanvasFrame, MatNote, optionId, SELECTION_RING, useEditorClipboard, useEditorKeys, useOverlayViews, useUndoToast } from "@/components/editor";
import { applyIconMode, createIconElement, probeInk } from "@/lib/iconImage";
import { api } from "@/lib/tauri";
import { cn } from "@/lib/utils";
import { strings } from "@/lib/i18n";
import engineCss from "../runtime/overlay.css?inline";
import * as math from "../runtime/math";
import { Menu } from "../runtime/menu";
import { ButtonState } from "../runtime/pointer-input";
import { AUTO_THEME, CenterText, MenuTheme, onSchemeChange, resolveTheme, themeUrl } from "../runtime/theme";
import { applyStates, collectIcons, profileToRoot } from "../runtime/tree";
import { createGlyph, glyphText } from "../runtime/glyph";
import { overlayOpenedAction } from "@/lib/soleAction";
import { useOverlayEditor } from "./store";
import { containsId, itemFromPayload, pathFolders, ringItems, setLockedAngle, withFreshIds } from "./items";

const DRAG_THRESHOLD = 6;
const ANGLE_SNAP = 5;
const SELECTED_SCALE = 1.2;
/// Longer than the theme's node transition.
const SETTLE_MS = 360;
/// The ring's reach in theme px (child distance + half a child, from theme.css), and
/// the room kept around it for the action bar, in canvas px.
const RING_EXTENT = 140;
const BUTTON_ROOM = 64;
/// The ring grows with the canvas to fill it, up to this factor.
const MAX_ZOOM = 3;
const MIN_ZOOM = 0.5;

// The ring is magnified with CSS `zoom`, not `transform: scale()`: zoom lays the engine out at
// the magnified size, so text, SVG icons and the theme's animated (composited) nodes are drawn
// at screen resolution. Under scale() WebKit drew those layers at 1× and stretched them, which
// blurred the whole preview on large canvases. getBoundingClientRect still reports screen px.

// The selected item grows and gets a solid ring (with an edge, so it shows on any mat); it's the
// only node that changes size.
// Its size changes at once (this predates the zoom above: under scale(k) the animating
// layer was drawn unmagnified and stretched for the theme's 280 ms transition).
// Other theme transitions (colours, fades) still run.
// `!important`: the theme's stylesheet loads after this one with rules as specific.
const editorCss = `
.menu-node > .nd-icon-layer {
  transition-property: background-color, border-color, box-shadow, color, opacity !important;
}
.menu-node.editor-placeholder {
  opacity: 0.4;
}
.menu-node.editor-selected > .nd-icon-layer {
  transform: scale(${SELECTED_SCALE});
  outline: calc(${SELECTION_RING.width}px / var(--editor-scale, 1)) solid ${SELECTION_RING.color};
  outline-offset: calc(${SELECTION_RING.offset}px / var(--editor-scale, 1));
  box-shadow: 0 0 0 calc(${SELECTION_RING.offset + SELECTION_RING.width + 2}px / var(--editor-scale, 1)) ${SELECTION_RING.edge} !important;
}
/* A locked item's badge, on its upper right edge (--editor-node-r: its icon's radius). */
.menu-node > .editor-lock-badge {
  position: absolute;
  left: calc(var(--editor-node-r, 27px) * 0.72);
  top: calc(var(--editor-node-r, 27px) * -0.72);
  width: calc(18px / var(--editor-scale, 1));
  height: calc(18px / var(--editor-scale, 1));
  transform: translate(-50%, -50%);
  display: flex;
  align-items: center;
  justify-content: center;
  border-radius: 999px;
  background: rgb(17 20 26 / 0.9);
  color: #fff;
  box-shadow: 0 0 0 calc(1.5px / var(--editor-scale, 1)) rgb(255 255 255 / 0.55);
  pointer-events: none;
  z-index: 5;
}
.menu-node.editor-selected > .editor-lock-badge {
  left: calc(var(--editor-node-r, 27px) * ${0.72 * SELECTED_SCALE});
  top: calc(var(--editor-node-r, 27px) * ${-0.72 * SELECTED_SCALE});
}
.menu-node > .editor-lock-badge svg { width: 62%; height: 62%; }
/* Just selected (or just added): it grows into place. */
.menu-node.editor-pop > .nd-icon-layer {
  animation: editor-pop 200ms cubic-bezier(0.22, 1, 0.36, 1) both;
}
@keyframes editor-pop { from { transform: scale(1); } to { transform: scale(${SELECTED_SCALE}); } }
/* A profile or folder just opened: its items fan out of the middle one by one. */
.editor-bloom .menu-node > .nd-icon-layer {
  animation: editor-bloom 320ms cubic-bezier(0.22, 1, 0.36, 1) backwards;
  animation-delay: calc(var(--bloom-i, 0) * 24ms);
}
@keyframes editor-bloom { from { transform: scale(0.6); opacity: 0; } }
@media (prefers-reduced-motion: reduce) {
  .menu-node.editor-pop > .nd-icon-layer, .editor-bloom .menu-node > .nd-icon-layer { animation: none; }
}`;

/// The default theme as the system appearance has it now: Midnight or Daylight.
function useDefaultTheme() {
  const [id, setId] = useState(() => resolveTheme(AUTO_THEME));
  useEffect(() => onSchemeChange(() => setId(resolveTheme(AUTO_THEME))), []);
  return id;
}

const LOCK_SVG = `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.6" stroke-linecap="round" stroke-linejoin="round"><rect width="18" height="11" x="3" y="11" rx="2" ry="2"/><path d="M7 11V7a5 5 0 0 1 10 0v4"/></svg>`;

/// Put a lock badge on a ring item whose angle is locked, and take it off one that isn't.
function markLocked(node) {
  const div = node.renderData?.nodeDiv;
  if (!div) return;
  const locked = node.source?.angle != null;
  let badge = div.querySelector(":scope > .editor-lock-badge");
  if (!locked) { badge?.remove(); return; }
  if (!badge) {
    badge = document.createElement("div");
    badge.className = "editor-lock-badge";
    badge.innerHTML = LOCK_SVG;
    div.appendChild(badge);
  }
  const icon = div.querySelector(":scope > .nd-icon-layer");
  if (icon) div.style.setProperty("--editor-node-r", `${icon.offsetWidth / 2}px`);
}

/// Stand-ins for a dynamic action's items, which only its plugin knows when the overlay opens.
const PLACEHOLDER_ICONS = [
  "app-window", "music", "folder", "globe", "image", "file-text", "terminal", "mail",
  "camera", "star", "monitor", "headphones", "calendar", "message-square", "gamepad-2", "bookmark",
];
const PLACEHOLDER_COUNT = 8;

/// Eight placeholder icons, picked from the item id so they stay put across rebuilds.
function placeholderNodes(seedText) {
  let seed = [...seedText].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);
  const pool = [...PLACEHOLDER_ICONS];
  return Array.from({ length: PLACEHOLDER_COUNT }, () => {
    seed = (seed * 1103515245 + 12345) >>> 0;
    const [icon] = pool.splice(seed % pool.length, 1);
    return { type: "button", name: "", icon, className: "editor-placeholder" };
  });
}

/// Legacy `icon:lucide/<name>` values are plain Lucide names now.
const iconRef = (icon) => (typeof icon === "string" && icon.startsWith("icon:lucide/") ? icon.slice(12) : icon);

// The processed image for each ref the tree names (a view's icon already is one), drawn in the
// theme's ink. Same as the overlay.
const ICONS = new Map(); // `${ink}|${ref}` → icon
async function loadIcons(refs, ink) {
  const needed = refs.filter((r) => typeof r === "string" && r && !ICONS.has(`${ink}|${r}`));
  if (!needed.length) return;
  try {
    for (const [ref, icon] of Object.entries(await api.resolveIcons(needed, ink))) ICONS.set(`${ink}|${ref}`, icon);
  } catch (e) {
    console.error("overlay editor: icon resolve failed", e);
  }
}

/// The theme (once per engine), and the colour it gives an item's icon.
function ensureTheme(engine) {
  engine.themeReady ??= (async () => {
    await engine.theme.load(themeUrl(engine.themeId));
    engine.centerText.setDiameter(engine.theme.centerTextWrapWidth);
    engine.ink = probeInk(engine.container);
    engine.themeLoaded = true;
  })();
  return engine.themeReady;
}

function createIcon(item, ink) {
  const box = document.createElement("div");
  box.className = "icon-container";
  const icon = item.icon && typeof item.icon === "object" ? item.icon : ICONS.get(`${ink}|${iconRef(item.icon)}`);
  if (icon) {
    box.appendChild(createIconElement(icon));
    applyIconMode(box, icon);
  } else {
    box.appendChild(createGlyph(glyphText(item, typeof item.icon === "string" ? iconRef(item.icon) : undefined)));
  }
  return box;
}

/// The engine in theme `themeId` and its container, in a shadow root on `hostRef`; a new one when
/// the theme changes, so nothing of the last theme (its ink, sizes, measured text) stays behind.
function useEngine(hostRef, themeId) {
  const [engine, setEngine] = useState(null);
  useEffect(() => {
    const host = hostRef.current;
    const root = host.shadowRoot ?? host.attachShadow({ mode: "open" });
    root.replaceChildren();
    const style = document.createElement("style");
    style.textContent = engineCss + editorCss;
    const container = document.createElement("div");
    container.id = "kando-menu";
    container.className = "hidden";
    root.append(style, container);
    const theme = new MenuTheme(root);
    theme.createIcon = (item) => createIcon(item, engine.ink);
    const centerText = new CenterText(container);
    const engine = { theme, themeId, centerText, container, menu: null, themeLoaded: false, themeReady: null, ink: null };
    setEngine(engine);
    return () => {
      engine.menu?.destroy();
      for (const name of theme.appliedColors) host.style.removeProperty(`--${name}`);
      setEngine(null);
    };
  }, [hostRef, themeId]);
  return engine;
}

/// How far the drawn ring reaches from the center item, in theme px: the farthest node's
/// center plus half its icon. Centers are measured on screen (transitions are off, so the
/// nodes are at rest) and divided by the zoom the host currently has; icon sizes come from
/// CSS, so the selected item's scale doesn't change the fit.
function drawnReach(engine) {
  const center = engine.menu?.centerItem;
  const host = engine.container.getRootNode().host;
  if (!center?.renderData?.nodeDiv || !host) return 0;
  const zoom = parseFloat(host.style.zoom) || 1;
  const c = center.renderData.nodeDiv.getBoundingClientRect();
  let reach = 0;
  for (const node of [center, ...(center.children ?? []), center.renderData.parent]) {
    const div = node?.renderData?.nodeDiv;
    if (!div) continue;
    const r = div.getBoundingClientRect();
    const icon = div.querySelector(":scope > .nd-icon-layer");
    const css = icon ? getComputedStyle(icon) : null;
    const half = css ? Math.max(parseFloat(css.width) || 0, parseFloat(css.height) || 0) / 2 : 0;
    reach = Math.max(reach, Math.hypot(r.left - c.left, r.top - c.top) / zoom + half);
  }
  return reach;
}

/// Draw `profile`'s ring at `path` into `engine` (default theme, centered, idle) and return the
/// zoom and shift `{ k, x, y }` that fit it to `size`. Shared by the editor and the read-only
/// preview. The editor shrinks a ring down to `minZoom` (a crowded ring or a small window)
/// rather than clip it; a small preview goes lower.
async function drawRing(engine, { profile, path = [], settings = {}, size, liveViews = {}, minZoom = MIN_ZOOM, room = BUTTON_ROOM, isCancelled = () => false }) {
  // The editor always draws the default theme; the Themes page shows the others.
  await ensureTheme(engine);
  const root = applyStates(profileToRoot(profile, {
    numberKeys: settings.numberKeys !== false,
  }), liveViews);
  if (root.dynamic && overlayOpenedAction(profile)) root.children = placeholderNodes(root.source.id);
  await loadIcons([...collectIcons(root)].map(iconRef).filter(Boolean), engine.ink);
  if (isCancelled()) return null;
  const menuSettings = {
    ...settings, enableMarkingMode: false, enableTurboMode: false, warpMouse: false, enablePointerReactiveEffects: false,
  };
  engine.container.classList.toggle("no-key-hints", settings.showKeyHints === false);
  if (!engine.menu) engine.menu = new Menu(engine.container, engine.theme, engine.centerText, menuSettings);
  else engine.menu.updateSettings(menuSettings);
  const menu = engine.menu;
  const center = { x: size.x / 2, y: size.y / 2 };
  menu.show(root, { mousePosition: center, windowSize: size, anchoredMode: !!profile.anchored, dragLeaves: true });
  engine.container.classList.add("no-transitions");
  // Open each folder `minParentDistance` out along its own angle from its parent, as a click
  // on it does in the overlay. (Opening each at the canvas center put a second-level folder
  // exactly on the root: the center is minParentDistance from the first folder.)
  let node = root;
  for (const id of path) {
    const next = node.children?.find((c) => c.source?.id === id);
    if (!next) break;
    const at = math.add(menu.getItemPosition(node), math.getDirection(next.renderData.computedAngle, menu.settings.minParentDistance));
    menu.openSubmenu(next, at);
    node = next;
  }
  menu.centerText.hide();
  menu.hoverItem(null);
  // Inside a folder the parent sits `minParentDistance` behind the center, so fit that too.
  // The theme also spreads a crowded ring out (--ring-distance grows with the item count),
  // so fit what was actually drawn when it reaches further than the defaults.
  const reach = Math.max(path.length ? Math.max(RING_EXTENT, menu.settings.minParentDistance + 30) : RING_EXTENT, drawnReach(engine));
  const k = Math.min(MAX_ZOOM, Math.max(minZoom, (Math.min(size.x, size.y) / 2 - room) / reach));
  const c = menu.getCenterItemPosition();
  engine.container.getBoundingClientRect();
  engine.container.classList.remove("no-transitions");
  // Zoomed layout puts engine point p at p·k from the host's corner; shift so the center lands mid-canvas.
  return { k, x: center.x - c.x * k, y: center.y - c.y * k };
}

/// Mounts the canvas once a profile is loaded, so its refs exist when the engine starts.
export function RingCanvas(props) {
  const { profile } = useOverlayEditor();
  if (!profile) return <div className="flex flex-1 items-center justify-center text-sm text-muted-foreground">{strings.common.loading}</div>;
  return <Canvas {...props} />;
}

function Canvas({ overlaySettings, toolbar }) {
  const { profile, path, setPath, ring, selectedId, setSelectedId, commit, index } = useOverlayEditor();
  const wrapRef = useRef(null);
  const hostRef = useRef(null);
  const trashRef = useRef(null);
  const engine = useEngine(hostRef, useDefaultTheme());
  // What the items show, with their icons drawn in the theme's ink: asked once that is known.
  const [ink, setInk] = useState(null);
  useEffect(() => {
    if (!engine) return;
    let live = true;
    ensureTheme(engine).then(() => { if (live) setInk(engine.ink); });
    return () => { live = false; };
  }, [engine]);
  const liveViews = useOverlayViews(profile?.id, ink);
  const [size, setSize] = useState(null);
  const [ready, setReady] = useState(0); // bumps after each rebuild
  // The engine layer is scaled up by `k` to fill the canvas, and shifted so the open ring is centered.
  const [view, setView] = useState({ k: 1, x: 0, y: 0 });
  const viewRef = useRef(view);
  viewRef.current = view;
  const [sel, setSel] = useState(null); // selected node's center, diameter and angle
  const [dragging, setDragging] = useState(false);
  const [overTrash, setOverTrash] = useState(false);
  const gesture = useRef(null);
  // The action the profile opens directly (drawn as the root), else null.
  const sole = path.length ? null : overlayOpenedAction(profile);
  const undoToast = useUndoToast();
  // Bloom when another profile or folder opens (not on every edit).
  const bloomKey = `${profile?.id}|${path.join("/")}`;
  const bloomedKey = useRef(null);
  const lastSelected = useRef(selectedId);

  useEffect(() => {
    const ro = new ResizeObserver(([e]) => setSize({ x: e.contentRect.width, y: e.contentRect.height }));
    ro.observe(wrapRef.current);
    return () => ro.disconnect();
  }, []);

  const settings = overlaySettings ?? {};
  const settingsSig = JSON.stringify(settings);
  const profileSig = JSON.stringify(profile);

  // Theme (first time), then rebuild the menu for the current path, centered and idle.
  const builtSig = useRef(null);
  useEffect(() => {
    if (!engine || !size?.x) return;
    // A live push (gauges tick every second) mid-drag would rebuild the ring under the pointer; the drop rebuilds anyway.
    const sig = `${profileSig}|${path.join("/")}|${settingsSig}|${size.x}x${size.y}`;
    if (gesture.current?.moved && builtSig.current === sig) return;
    builtSig.current = sig;
    let cancelled = false;
    (async () => {
      const v = await drawRing(engine, { profile, path, settings, size, liveViews, isCancelled: () => cancelled });
      if (!v || cancelled) return;
      setView(v);
      setReady((n) => n + 1);
      if (bloomedKey.current !== bloomKey && engine.menu?.centerItem) {
        bloomedKey.current = bloomKey;
        const nodes = [engine.menu.centerItem, ...(engine.menu.centerItem.children ?? [])];
        nodes.forEach((n, i) => n.renderData?.nodeDiv?.style.setProperty("--bloom-i", String(i)));
        engine.container.classList.remove("editor-bloom");
        void engine.container.offsetWidth;
        engine.container.classList.add("editor-bloom");
        setTimeout(() => engine.container.classList.remove("editor-bloom"), 320 + nodes.length * 24);
      }
    })();
    return () => { cancelled = true; };
  }, [engine, profileSig, path.join("/"), settingsSig, size?.x, size?.y, liveViews]); // eslint-disable-line react-hooks/exhaustive-deps

  // ── Geometry ──────────────────────────────────────────────────────────────
  const local = (e) => {
    const w = wrapRef.current.getBoundingClientRect();
    return { x: e.clientX - w.left, y: e.clientY - w.top };
  };
  // A node div is a point at the node's center; its icon layer has the drawn size.
  const nodeCenter = (node) => {
    const r = node.renderData.nodeDiv.getBoundingClientRect();
    const w = wrapRef.current.getBoundingClientRect();
    return { x: r.left - w.left, y: r.top - w.top };
  };
  const nodeRadius = (node) => ((node.renderData.nodeDiv.querySelector(":scope > .nd-icon-layer")?.offsetWidth ?? 54) / 2) * viewRef.current.k;
  const centerPos = () => nodeCenter(engine.menu.centerItem);
  /// The engine node under `pos`: a child, the parent, the center, or null.
  const hitNode = (pos) => {
    const center = engine.menu.centerItem;
    const candidates = [...(center.children ?? []), center.renderData.parent, center].filter(Boolean);
    return candidates.find((n) => math.getDistance(pos, nodeCenter(n)) <= nodeRadius(n) + 4) ?? null;
  };

  /// A profile drawn as its action: is `pos` on that action (its center or its ring)?
  const onSoleAction = (pos) => math.getDistance(pos, centerPos()) <= RING_EXTENT * viewRef.current.k;

  // Selection: a class on the engine node, plus its angle (to lock it where it is drawn).
  useEffect(() => {
    const menu = engine?.menu;
    if (!menu?.centerItem) return;
    // The action drawn as the root: it is the selection, and has no angle to lock.
    menu.centerItem.renderData.nodeDiv.classList.toggle("editor-selected", !!sole && sole.id === selectedId);
    if (sole) { setSel(null); return; }
    for (const child of menu.centerItem.children ?? []) {
      child.renderData.nodeDiv.classList.toggle("editor-selected", child.source?.id === selectedId);
      markLocked(child);
    }
    const node = menu.centerItem.children?.find((c) => c.source?.id === selectedId);
    if (selectedId && lastSelected.current !== selectedId) {
      const div = (node ?? (sole ? menu.centerItem : null))?.renderData?.nodeDiv;
      div?.classList.add("editor-pop");
      setTimeout(() => div?.classList.remove("editor-pop"), 220);
    }
    lastSelected.current = selectedId;
    const measure = () => setSel(node ? { pos: nodeCenter(node), d: nodeRadius(node) * 2 * SELECTED_SCALE, angle: node.renderData.computedAngle } : null);
    measure();
    // The ring glides to its place when the canvas changes size (the item dock opening under it
    // does): measure again once it has arrived.
    const settled = setTimeout(measure, SETTLE_MS);
    return () => clearTimeout(settled);
  }, [engine, ready, selectedId]); // eslint-disable-line react-hooks/exhaustive-deps

  const folders = pathFolders(profile, path);
  const profiles = index?.profiles ?? [];
  const selected = ring.find((i) => i.id === selectedId) ?? null;

  // ── The selected item's actions (the canvas's action bar and keys) ──────────
  const clip = useEditorClipboard("items");
  const toggleLock = () => {
    if (!sel) return;
    commit((p) => {
      const items = ringItems(p, path);
      const item = items.find((i) => i.id === selectedId);
      if (!item) return;
      if (item.angle != null) { delete item.angle; return; }
      item.angle = Math.round(sel.angle) % 360; // keep its slot: moving it would shove the others between the locks
    });
  };
  /// A fresh copy of `item` right after the selected item (at the end with none).
  const place = (item) => {
    const [copy] = withFreshIds([structuredClone(item)]);
    delete copy.angle; // two items can't share a locked angle
    commit((p) => {
      const items = ringItems(p, path);
      const at = items.findIndex((i) => i.id === selectedId);
      items.splice(at < 0 ? items.length : at + 1, 0, copy);
    });
    setSelectedId(copy.id);
  };
  const duplicate = () => { if (selected) place(selected); };
  const copy = () => { if (selected) clip.set(selected); };
  const paste = () => { if (clip.item) place(clip.item); };
  const remove = () => {
    if (!selected) return;
    const label = selected.label;
    commit((p) => {
      const items = ringItems(p, path);
      const i = items.findIndex((x) => x.id === selectedId);
      if (i >= 0) items.splice(i, 1);
    });
    setSelectedId(null);
    undoToast(label);
  };
  const cut = () => { if (!selected) return; clip.set(selected); remove(); };
  const openFolder = () => { setPath([...path, selectedId]); setSelectedId(null); };
  const t = strings.overlay;
  /// Ctrl/⌘ arrows: the item itself goes one place round the ring; a locked one turns instead.
  const move = (dir) => {
    if (!selected || sole) return;
    const by = dir === "left" || dir === "up" ? -1 : 1;
    const at = ring.indexOf(selected);
    const name = selected.label || strings.common.unnamed;
    if (selected.angle != null) {
      const angle = (selected.angle + by * ANGLE_SNAP + 360) % 360;
      commit((p) => { const items = ringItems(p, path); setLockedAngle(items, items[at], angle); });
      announce(t.turned_to.replace("{name}", name).replace("{angle}", angle));
      return;
    }
    const to = (at + by + ring.length) % ring.length;
    if (to === at) return;
    commit((p) => { const items = ringItems(p, path); items.splice(to, 0, ...items.splice(at, 1)); });
    announce(t.moved_to.replace("{name}", name).replace("{place}", t.place_of.replace("{n}", to + 1).replace("{total}", ring.length)));
  };
  useEditorKeys({ onCopy: copy, onCut: cut, onPaste: paste, onDuplicate: duplicate, onMove: move });

  const locked = selected?.angle != null;
  const actions = (
    <CanvasActions label={t.item_actions} groups={[
      [
        { key: "cut", label: t.cut, icon: Scissors, onClick: cut, disabled: !selected },
        { key: "copy", label: t.copy, icon: Copy, onClick: copy, disabled: !selected },
        { key: "paste", label: t.paste, icon: ClipboardPaste, onClick: paste, disabled: !clip.item },
      ],
      [{ key: "duplicate", label: t.duplicate, icon: CopyPlus, onClick: duplicate, disabled: !selected }],
      [
        // An action the profile opens directly is drawn as the root: it has no angle to lock.
        !sole && { key: "lock", label: locked ? t.unlock_angle : t.lock_angle, icon: locked ? Lock : LockOpen, onClick: toggleLock, disabled: !sel || !selected, pressed: locked },
        selected?.kind?.type === "folder" && { key: "open", label: t.open_folder, icon: FolderOpen, onClick: openFolder },
      ],
      [{ key: "delete", label: strings.sliceConfig.delete, icon: Trash2, onClick: remove, disabled: !selected, danger: true }],
    ]} />
  );

  /// What a drop at `pos` means: into a folder, up to the parent, or an insert index.
  const dropTarget = (pos, draggedId) => {
    const center = engine.menu.centerItem;
    for (const child of center.children ?? []) {
      if (child.source?.id === draggedId || child.source?.kind?.type !== "folder") continue;
      if (math.getDistance(pos, nodeCenter(child)) <= nodeRadius(child) + 8) return { folder: child };
    }
    const rel = math.subtract(pos, centerPos());
    const parent = center.renderData.parent;
    if (parent && math.getLength(rel) > nodeRadius(center)) {
      const back = (center.renderData.computedAngle + 180) % 360;
      if (math.getAngularDifference(math.getAngle(rel), back) < 25) return { parent };
    }
    // Insert index among the other items by angle, in ring order.
    const others = (center.children ?? []).filter((c) => c.source?.id !== draggedId);
    if (!others.length) return { index: 0 };
    const base = others[0].renderData.computedAngle;
    const relAngle = (a) => (a - base + 360) % 360;
    const pointer = relAngle(math.getAngle(rel));
    return { index: others.filter((c) => relAngle(c.renderData.computedAngle) < pointer).length };
  };
  const inTrash = (e) => {
    const r = trashRef.current?.getBoundingClientRect();
    return !!r && e.clientX >= r.left && e.clientX <= r.right && e.clientY >= r.top && e.clientY <= r.bottom;
  };
  /// Move the dragged node to `pos` (the only time the engine gets a pointer position).
  const dragTo = (pos) => {
    const menu = engine.menu;
    // Canvas px → the engine's unscaled px.
    const rel = math.multiply(math.subtract(pos, centerPos()), 1 / viewRef.current.k);
    menu.latestInput = {
      button: ButtonState.eDragged, absolutePosition: math.add(menu.getCenterItemPosition(), rel),
      relativePosition: rel, distance: math.getLength(rel), angle: math.getAngle(rel),
    };
    menu.updateTransform();
    menu.updateConnectors();
  };

  // ── Pointer: click / drag ─────────────────────────────────────────────────
  const onPointerDown = (e) => {
    if (e.button !== 0 || !engine?.menu?.centerItem) return;
    const pos = local(e);
    // A profile drawn as its action has nothing to drag: its stops / items aren't items.
    gesture.current = sole ? { start: pos, node: null, moved: false, sole: onSoleAction(pos) } : { start: pos, node: hitNode(pos), moved: false };
    e.currentTarget.setPointerCapture(e.pointerId);
  };

  const onPointerMove = (e) => {
    const menu = engine?.menu;
    const g = gesture.current;
    if (!g || !menu?.centerItem) return;
    const pos = local(e);
    const isChild = g.node && g.node.renderData.parent === menu.centerItem;
    if (!g.moved && isChild && math.getDistance(pos, g.start) > DRAG_THRESHOLD) {
      g.moved = true;
      g.id = g.node.source.id;
      g.locked = g.node.source?.angle != null;
      if (!g.locked) {
        g.node.renderData.nodeDiv.classList.remove("editor-selected");
        menu.dragItem(g.node);
        setDragging(true);
      }
    }
    if (!g.moved) return;
    if (g.locked) {
      // Locked items move around the ring: set the angle live.
      const angle = (Math.round(math.getAngle(math.subtract(pos, centerPos())) / ANGLE_SNAP) * ANGLE_SNAP) % 360;
      if (g.angle !== angle) {
        g.angle = angle;
        commit((p) => {
          const items = ringItems(p, path);
          const item = items.find((i) => i.id === g.id);
          if (!item) return;
          setLockedAngle(items, item, angle);
        });
      }
      return;
    }
    setOverTrash(inTrash(e));
    const t = dropTarget(pos, g.id);
    menu.hoverItem(t.folder ?? t.parent ?? null); // highlights the drop target only
    dragTo(pos);
  };

  const endDrag = () => {
    gesture.current = null;
    const menu = engine?.menu;
    if (menu?.draggedItem) {
      menu.dragItem(null);
      menu.hoverItem(null);
      menu.latestInput = { ...menu.latestInput, button: ButtonState.eReleased };
      menu.updateTransform();
      menu.updateConnectors();
    }
    setDragging(false);
    setOverTrash(false);
  };

  const onPointerUp = (e) => {
    const menu = engine?.menu;
    const g = gesture.current;
    if (!menu?.centerItem || !g) return;
    if (g.moved && !g.locked) {
      const id = g.id;
      const t = inTrash(e) ? { trash: true } : dropTarget(local(e), id);
      endDrag();
      commit((p) => {
        const items = ringItems(p, path);
        const from = items.findIndex((i) => i.id === id);
        if (from < 0) return;
        const [item] = items.splice(from, 1);
        if (t.trash) return;
        if (t.folder) {
          const folder = items.find((i) => i.id === t.folder.source.id);
          if (folder && !containsId(item, folder.id)) { delete item.angle; (folder.kind.items ??= []).push(item); return; }
        } else if (t.parent) {
          const up = ringItems(p, path.slice(0, -1));
          delete item.angle;
          up.splice(up.findIndex((i) => i.id === path.at(-1)) + 1, 0, item);
          return;
        }
        items.splice(t.index ?? from, 0, item);
      });
      if (t.trash) undoToast(ring.find((i) => i.id === id)?.label);
      if (t.trash || t.folder || t.parent) { if (selectedId === id) setSelectedId(null); }
      else setReady((n) => n + 1); // same tree after a no-op drop: re-apply the selection class
      return;
    }
    gesture.current = null;
    if (g.moved) return; // a locked item's angle drag
    if (sole) { setSelectedId(g.sole ? sole.id : null); return; }
    const node = g.node;
    if (node && node === menu.centerItem.renderData.parent) { setPath(path.slice(0, -1)); setSelectedId(null); }
    else if (node && node !== menu.centerItem && node.source?.id) setSelectedId(node.source.id);
  };

  const onContextMenu = (e) => {
    e.preventDefault();
    if (path.length) { setPath(path.slice(0, -1)); setSelectedId(null); }
  };

  // ── Palette drops ─────────────────────────────────────────────────────────
  /// Like `dropTarget`, but a non-folder item under the pointer is replaced.
  const paletteTarget = (pos) => {
    // On the action it replaces it; anywhere else it joins it (the profile then opens as a ring).
    if (sole) return onSoleAction(pos) ? { replace: engine.menu.centerItem } : { index: 1 };
    const t = dropTarget(pos, null);
    if (t.folder || t.parent) return t;
    const hit = engine.menu.centerItem.children?.find((c) => math.getDistance(pos, nodeCenter(c)) <= nodeRadius(c) + 4);
    return hit ? { replace: hit } : t;
  };
  const onDragOver = (e) => {
    if (!e.dataTransfer.types.includes("slice-kind") || !engine?.menu?.centerItem) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    const t = paletteTarget(local(e));
    engine.menu.hoverItem(t.folder ?? t.replace ?? null);
  };
  const onDrop = (e) => {
    if (!e.dataTransfer.types.includes("slice-kind") || !engine?.menu?.centerItem) return;
    e.preventDefault();
    engine.menu.hoverItem(null);
    const item = itemFromPayload(e.dataTransfer.getData("slice-kind"), strings.overlay.type_names, profiles.filter((p) => p.id !== profile.id));
    if (!item) return;
    const t = paletteTarget(local(e));
    commit((p) => {
      const items = ringItems(p, path);
      const folder = t.folder && items.find((i) => i.id === t.folder.source.id);
      const old = t.replace && items.findIndex((i) => i.id === t.replace.source.id);
      if (folder) (folder.kind.items ??= []).push(item);
      else if (old >= 0) {
        if (items[old].angle != null) item.angle = items[old].angle; // keep a locked slot where it was
        items[old] = item;
      } else items.splice(t.index ?? items.length, 0, item);
    });
    if (!t.folder) setSelectedId(item.id);
  };

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Breadcrumb profile={profile} folders={folders} onNavigate={(i) => { setPath(path.slice(0, i)); setSelectedId(null); }} hint={strings.overlay.canvas_hint} actions={toolbar} />

      <CanvasFrame frameRef={wrapRef} mat={profileMat(profile)}>
        <div className="absolute inset-0" style={{ transform: `translate(${view.x}px, ${view.y}px)` }}>
          <div
            ref={hostRef}
            aria-hidden
            className="absolute inset-0"
            style={{ fontFamily: "system-ui, 'Segoe UI', sans-serif", "--editor-scale": view.k, zoom: view.k }}
          />
        </div>
        <div
          {...canvasList(t.canvas_label, ring.indexOf(selected))}
          className="canvas-list absolute inset-0 touch-none rounded-3xl"
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={onPointerUp}
          onPointerCancel={endDrag}
          onLostPointerCapture={() => { if (gesture.current?.moved) endDrag(); }}
          onContextMenu={onContextMenu}
          onDragOver={onDragOver}
          onDragLeave={() => engine?.menu?.centerItem && engine.menu.hoverItem(null)}
          onDrop={onDrop}
        >
          {ring.map((item, i) => (
            <div key={item.id} id={optionId(i)} role="option" aria-selected={item.id === selectedId} className="sr-only">
              {[item.label || strings.common.unnamed, t.type_names[item.kind?.type], t.place_of.replace("{n}", i + 1).replace("{total}", ring.length), item.angle != null && t.locked_badge].filter(Boolean).join(", ")}
            </div>
          ))}
        </div>
        {ring.length === 0 && (
          <MatNote className="bottom-20 animate-rise-in">{t.empty_ring}</MatNote>
        )}
        {!dragging && actions}
        <div
          ref={trashRef}
          className={cn("pointer-events-none absolute bottom-4 right-4 flex size-14 items-center justify-center rounded-full shadow-lift transition-[opacity,background-color,color] duration-150",
            dragging ? "opacity-100" : "opacity-0",
            overTrash ? "bg-destructive text-destructive-foreground" : "bg-card text-destructive")}
          title={strings.overlay.trash}
        >
          <Trash2 className="size-5" />
        </div>
      </CanvasFrame>
    </div>
  );
}
