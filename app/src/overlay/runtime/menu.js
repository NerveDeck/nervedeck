// Ported from Kando (github.com/kando-menu/kando, src/menu-renderer/menu.ts).
// SPDX-FileCopyrightText: Simon Schneegans <code@simonschneegans.de>
// SPDX-License-Identifier: MIT
//
// Left out: gamepad input, scroll workflows, quick-select keys, achievements, sounds.
//
// The menu is a tree of items `{ type: "root" | "submenu" | "button", name, icon,
// angle?, children? }`. The center item is the open menu; its parents stay visible
// as small nodes joined by connectors, and its children sit around it. Opening a
// submenu moves the whole tree so the submenu becomes the new center at the pointer.
//
// NerveDeck: a submenu's items are built the first time it opens (`expand`), not on every
// open of the overlay, and the slice renderer's WebGL context lives across opens. A dial is a
// submenu without items, drawn as a knob (dialface.js). A key is down while the mouse button is
// on it and up when it is released, as on a phone or a Stream Deck (`onKeyDown` / `onKeyUp`).

import * as math from "./math";
import { DIAL_RADIUS, createDialFace, updateDialFace } from "./dialface";
import { ButtonState, PointerInput, SelectionType } from "./pointer-input";
import { BACKSPACE, normalizeVk } from "./quickkeys";
import { SelectionWedges, WedgeSeparators } from "./theme";
import { SliceRenderer } from "./slices";

const isMenu = (item) => item.type === "submenu" || item.type === "root";
const isKey = (item) => item?.type === "button" && item.source?.kind?.type === "key";

/** Where a menu's back link points, which its children leave free. A root has none, except a
 *  dial opened as the root (a profile that opens its only action): it keeps the gap at the
 *  bottom, so it reads as a knob like a dial opened from a ring. */
const ROOT_DIAL_GAP = 180;
const parentAngleOf = (item) =>
  item.type !== "root" ? (item.renderData.computedAngle + 180) % 360 : item.dial ? ROOT_DIAL_GAP : undefined;

/** Kando's general-settings defaults for everything the menu reads. */
export const DEFAULT_MENU_SETTINGS = {
  centerDeadZone: 50,
  minParentDistance: 150,
  maxSelectionRadius: 0,
  dragThreshold: 15,
  enableMarkingMode: true,
  enableTurboMode: true,
  hoverModeNeedsConfirmation: false,
  warpMouse: true,
  // NerveDeck: right click goes back (Kando defaults to closing).
  rmbSelectsParent: true,
  enableSelectionWedges: false,
  enablePointerReactiveEffects: true,
  enableMenuAnimations: true,
  fadeInDuration: 75,
  fadeOutDuration: 100,
  gestureMinStrokeLength: 150,
  gestureMinStrokeAngle: 20,
  gestureJitterThreshold: 10,
  gesturePauseTimeout: 100,
  fixedStrokeLength: 0,
};

export class Menu {
  root = null;
  options = null;
  hoveredItem = null;
  clickedItem = null;
  draggedItem = null;
  centerItem = null;
  selectionWedges = null;
  wedgeSeparators = null;
  pointerInput = new PointerInput();
  latestInput = null;
  hideTimeout = null;
  /** The key the mouse button is holding down. */
  heldKey = null;
  /** The dial whose button (the middle one) is held down. */
  heldDial = null;

  /** A final (button) item was selected. The page decides whether to close. */
  onSelect = () => {};

  /** The mouse button went down on a key / came up again. Unset (the editor): a key is a click. */
  onKeyDown = null;
  onKeyUp = () => {};
  /** The middle button went down or up on the open dial. */
  onDialButton = () => {};
  /** The menu started hiding (cancel, outside click, right click on the root). */
  onClose = () => {};
  /** Move the pointer by this offset (edge clamp / fixed position warp). */
  onMovePointer = () => {};
  /** A submenu became the center (used to fill dynamic rings lazily). */
  onOpenSubmenu = () => {};

  constructor(container, theme, centerText, settings) {
    this.container = container;
    this.theme = theme;
    this.centerText = centerText;
    this.updateSettings(settings);
    this.initializeInput();
  }

  /**
   * Show `root`. `options`: { mousePosition, windowSize, useFixedPosition,
   * fixedMenuPosition, anchoredMode, hoverMode } (positions in window px).
   */
  show(root, options) {
    if (this.hideTimeout) {
      clearTimeout(this.hideTimeout);
      this.hideTimeout = null;
    }
    this.clear();
    this.options = options;

    // NerveDeck: turbo mode waits until the keys held while opening are released, so a
    // modifier from the keybind never selects on its own (Kando only defers this for
    // fixed-position menus). Hover mode needs no key, so it starts right away.
    const hoverMode = !!options.hoverMode;
    this.pointerInput.onShowMenu(!hoverMode);
    // Anchored menus don't follow the pointer, which marking/turbo selection and the pointer warp
    // need: off there. The Anchored, Marking mode and pointer switches say so in their hints.
    this.pointerInput.enableMarkingMode = this.settings.enableMarkingMode && !options.anchoredMode;
    this.pointerInput.enableTurboMode = this.settings.enableTurboMode && !options.anchoredMode;
    this.pointerInput.enableHoverMode = hoverMode;
    this.pointerInput.hoverModeNeedsConfirmation = this.settings.hoverModeNeedsConfirmation;

    this.root = root;
    this.createRenderData(this.root, this.container);

    if (this.theme.drawSelectionWedges && this.settings.enableSelectionWedges) {
      this.selectionWedges = new SelectionWedges(this.container);
    }
    if (this.theme.drawWedgeSeparators && this.settings.enableSelectionWedges) {
      this.wedgeSeparators = new WedgeSeparators(this.container);
    }
    // A theme whose items are pieces of one object (slices.js) gets them drawn live. One
    // renderer per theme, kept across opens: a fresh WebGL context, shader compile and
    // texture upload per open cost time and (in WebKitGTK) memory that was never returned.
    if (this.theme.slices !== this.slicesSpec) {
      this.slices?.destroy();
      this.slices = this.theme.slices ? new SliceRenderer(this.theme.slices, this.theme.baseUrl) : null;
      this.slicesSpec = this.theme.slices;
    }

    const menuPosition = this.getInitialMenuPosition();
    const toPointer = math.subtract(options.mousePosition, menuPosition);
    this.latestInput = {
      button: ButtonState.eReleased,
      absolutePosition: options.mousePosition,
      relativePosition: toPointer,
      distance: math.getLength(toPointer),
      angle: math.getAngle(toPointer),
    };

    this.container.classList.add("no-transitions");
    this.openSubmenu(this.root, menuPosition);
    this.container.getBoundingClientRect(); // flush styles before re-enabling transitions
    if (this.settings.enableMenuAnimations) this.container.classList.remove("no-transitions");

    if (this.settings.warpMouse && options.useFixedPosition) {
      this.onMovePointer(math.subtract(menuPosition, options.mousePosition));
    }
    this.container.classList.remove("hidden");
  }

  /** Let go of whatever is held: a button must never stay down after the menu is gone. */
  releaseHeld() {
    const { heldKey, heldDial } = this;
    this.heldKey = this.heldDial = null;
    if (heldKey) this.onKeyUp(heldKey);
    if (heldDial) this.onDialButton(heldDial, false);
  }

  clear() {
    this.releaseHeld();
    this.container.className = "hidden";
    this.container.replaceChildren();
    this.root = null;
    this.options = null;
    this.selectionWedges = null;
    this.wedgeSeparators = null;
    this.slices?.detach();
    this.hoveredItem = null;
    this.clickedItem = null;
    this.draggedItem = null;
    this.centerItem = null;
    clearTimeout(this.hideTimeout);
    this.hideTimeout = null;
  }

  /** Free what outlives `clear` (the slice renderer's WebGL context). */
  destroy() {
    this.clear();
    this.slices?.destroy();
    this.slices = null;
    this.slicesSpec = undefined;
  }

  isShown() {
    return !!this.root && !this.container.classList.contains("hidden");
  }

  updateSettings(settings) {
    this.settings = { ...DEFAULT_MENU_SETTINGS, ...settings };
    const s = this.settings;
    this.container.style.setProperty("--fade-in-duration", `${s.fadeInDuration}ms`);
    this.container.style.setProperty("--fade-out-duration", `${s.fadeOutDuration}ms`);
    const pi = this.pointerInput;
    pi.enableMarkingMode = s.enableMarkingMode;
    pi.enableTurboMode = s.enableTurboMode;
    pi.dragThreshold = s.dragThreshold;
    pi.hoverModeNeedsConfirmation = s.hoverModeNeedsConfirmation;
    const g = pi.gestureDetector;
    g.minStrokeLength = s.gestureMinStrokeLength;
    g.minStrokeAngle = s.gestureMinStrokeAngle;
    g.jitterThreshold = s.gestureJitterThreshold;
    g.pauseTimeout = s.gesturePauseTimeout;
    g.fixedStrokeLength = s.fixedStrokeLength;
    g.centerDeadZone = s.centerDeadZone;
  }

  /** Hide with the fade-out; `onClose` fires once. */
  hide() {
    if (this.hideTimeout) return;
    this.releaseHeld();
    this.container.classList.add("hidden");
    this.hideTimeout = setTimeout(() => this.clear(), this.settings.fadeOutDuration);
    this.onClose();
  }

  /** Replace a submenu's children (a dynamic ring that finished loading). */
  setChildren(item, children) {
    if (!this.root || !item.renderData) return;
    for (const child of item.children ?? []) child.renderData?.nodeDiv.remove();
    item.children = children;
    // Not opened yet: its first open builds the new children.
    if (!item.renderData.expanded) return;
    const parentAngle = parentAngleOf(item);
    const angles = math.computeItemAngles(item.children, parentAngle);
    const wedges = math.computeItemWedges(angles, parentAngle);
    if (item.type !== "root") item.renderData.parentWedge = wedges.parentWedge;
    this.createChildren(item, angles, wedges, item.renderData.level);
    if (this.centerItem === item) {
      this.centerItem = null;
      this.hoveredItem = null;
      this.openSubmenu(item, this.getItemPosition(item));
    }
  }

  // ---------------------------------------------------------------------- input

  initializeInput() {
    const onCloseMenu = () => (this.settings.rmbSelectsParent ? this.selectParent() : this.hide());

    const onUpdateState = (state) => {
      this.latestInput = state;
      if (this.centerItem) this.redraw();
    };

    const onSelection = (coords, type) => {
      // A held key keeps the menu where it is: no gesture selects anything else.
      if (this.container.classList.contains("hidden") || this.heldKey) return;
      if (type === SelectionType.eParent) {
        this.selectParent();
        return;
      }

      // Marking/turbo gestures only open submenus, so the user can check a final
      // action before it runs. The center zone never selects the parent this way.
      const item = this.hoveredItem || this.clickedItem || this.draggedItem;
      if (
        type === SelectionType.eSubmenuOnly &&
        item &&
        isMenu(item) &&
        this.latestInput.distance > this.settings.centerDeadZone
      ) {
        this.openSubmenu(item, coords);
        return;
      }

      if (type === SelectionType.eActiveItem && item) {
        if (item === this.centerItem) return;
        if (item.type === "button") this.onSelect(item);
        else if (item === this.centerItem.renderData.parent) this.selectParent();
        else if (this.latestInput.button === ButtonState.eDragged) this.openSubmenu(item, coords);
        else this.openSubmenu(item);
        return;
      }

      // Nothing hovered: the click was outside the menu.
      if (type === SelectionType.eActiveItem && item === null) this.hide();
    };

    this.pointerInput.onCloseMenu(onCloseMenu);
    this.pointerInput.onUpdateState(onUpdateState);
    this.pointerInput.onSelection(onSelection);

    this.container.addEventListener("pointerdown", (e) => this.onPointerDown(e));
    this.container.addEventListener("pointermove", (e) => this.pointerInput.onMotionEvent(e));
    this.container.addEventListener("pointerup", (e) => this.onPointerUp(e));
    this.container.addEventListener("pointercancel", () => this.releaseHeld());
  }

  onPointerDown(e) {
    // The middle button is the open dial's own button; it selects nothing.
    if (e.button === 1) {
      e.preventDefault();
      if (this.isShown() && this.centerItem?.dial && !this.heldDial) {
        this.heldDial = this.centerItem;
        this.onDialButton(this.heldDial, true);
      }
      return;
    }
    this.pointerInput.onPointerDownEvent(e);
    if (e.button === 0 && this.onKeyDown && this.isShown() && !this.heldKey && isKey(this.hoveredItem)) {
      this.heldKey = this.hoveredItem;
      this.clickItem(this.heldKey);
      this.onKeyDown(this.heldKey);
    }
  }

  onPointerUp(e) {
    if (e.button === 1) {
      e.preventDefault();
      const dial = this.heldDial;
      this.heldDial = null;
      if (dial) this.onDialButton(dial, false);
      return;
    }
    if (e.button === 0 && this.heldKey) {
      e.preventDefault();
      this.pointerInput.cancelPress();
      this.hide(); // releases the key
      return;
    }
    this.pointerInput.onPointerUpEvent(e);
  }

  /**
   * A key from the input hooks (the window has no focus). `key` is a KeyboardEvent.key
   * name for the keys the menu understands; `anyModifierHeld` is the modifier state
   * after this event.
   */
  handleKey(key, down, anyModifierHeld, newModifierHeld = anyModifierHeld) {
    if (!this.isShown() || !this.centerItem || this.heldKey) return;
    // NerveDeck: modifiers held since before the overlay opened (a hold-mode trigger's) don't
    // block the overlay's own keys; only ones pressed while it is open do (`newModifierHeld`).
    if (!newModifierHeld) {
      if (down && key.startsWith("vk") && this.selectByKey(Number(key.slice(2)))) return;
      if (down && ["ArrowLeft", "ArrowUp", "ArrowRight", "ArrowDown"].includes(key)) {
        this.changeHoveredItem(key);
        return;
      }
      if (key === "Enter") {
        if (down) {
          this.latestInput.button = ButtonState.eClicked;
          this.redraw();
        } else if (this.hoveredItem) {
          if (this.hoveredItem === this.centerItem.renderData.parent) this.selectParent();
          else if (this.hoveredItem === this.centerItem) {
            // Nothing to activate on a center.
          } else if (isMenu(this.hoveredItem)) this.openInPlace(this.hoveredItem);
          else this.onSelect(this.hoveredItem);
          this.latestInput.button = ButtonState.eReleased;
          if (this.centerItem) this.redraw();
        }
        return;
      }
    }
    if (down) this.pointerInput.onKeyDownEvent();
    else this.pointerInput.onKeyUpEvent(anyModifierHeld);
  }

  /**
   * NerveDeck: run the child of the open ring whose key is `vk` (a folder opens), or go back on
   * Backspace. True when the key did something.
   */
  selectByKey(vk) {
    if (vk === BACKSPACE) {
      if (this.centerItem === this.root) return false;
      this.selectParent();
      return true;
    }
    if (!isMenu(this.centerItem)) return false;
    vk = normalizeVk(vk);
    const item = this.centerItem.children.find((c) => c.quickKey === vk);
    if (!item) return false;
    this.hoverItem(item);
    if (isMenu(item)) this.openInPlace(item);
    else this.onSelect(item);
    return true;
  }

  /** A hold-mode keybind was released: select the hovered item, else close. */
  releaseHold() {
    if (!this.isShown()) return;
    const item = this.hoveredItem;
    if (this.heldKey || !item || item === this.centerItem) this.hide();
    else if (item === this.centerItem.renderData.parent) this.selectParent();
    else if (item.type === "button") this.onSelect(item);
    else this.openSubmenu(item);
  }

  // ----------------------------------------------------------------- navigation

  /** Open a child submenu where it is drawn (Enter, hold release: the pointer may be elsewhere). */
  openInPlace(item) {
    const rect = item.renderData.nodeDiv.getBoundingClientRect();
    this.openSubmenu(item, { x: rect.x, y: rect.y });
  }

  /**
   * Make `item` the center at `coords` (default: the pointer). NerveDeck: a child opens
   * there, or minParentDistance out along its angle if that is closer, and the rest of
   * the menu stays put (Kando moves the parent instead). A parent keeps its offset and
   * comes to the pointer.
   */
  openSubmenu(item, coords) {
    if (this.centerItem === item) return;
    // First open: build its items in their closed state and let the styles settle, so the
    // theme's transition from closed to open plays as if they had always been there.
    if (this.expand(item)) item.renderData.nodeDiv.getBoundingClientRect();
    this.clickItem(null);
    this.dragItem(null);

    const selectedParent = item == this.centerItem?.renderData.parent;
    this.centerItem = item;

    if (item.type === "root") {
      this.centerItem.renderData.position = this.options.anchoredMode
        ? this.getInitialMenuPosition()
        : coords || this.latestInput.absolutePosition;
    } else if (this.options.anchoredMode || selectedParent) {
      // Anchored menus keep a fixed parent distance and position; a parent keeps its offset.
      const distance = this.options.anchoredMode ? this.settings.minParentDistance : math.getLength(item.renderData.position);
      item.renderData.position = math.getDirection(item.renderData.computedAngle, distance);
      const target = this.options.anchoredMode ? this.getInitialMenuPosition() : coords || this.latestInput.absolutePosition;
      const offset = math.subtract(target, this.getCenterItemPosition());
      this.root.renderData.position = math.add(this.root.renderData.position, offset);
    } else {
      const target = coords || this.latestInput.absolutePosition;
      const rel = math.subtract(target, this.getItemPosition(item.renderData.parent));
      item.renderData.position =
        math.getLength(rel) >= this.settings.minParentDistance
          ? rel
          : math.getDirection(item.renderData.computedAngle, this.settings.minParentDistance);
    }

    if (isMenu(item)) {
      // Keep the new center inside the window; warp the pointer along.
      const position = this.getCenterItemPosition();
      const clamped = math.clampToMonitor(position, this.theme.maxMenuRadius, {
        x: this.options.windowSize.x,
        y: this.options.windowSize.y,
      });
      const offset = { x: Math.trunc(clamped.x - position.x), y: Math.trunc(clamped.y - position.y) };
      if (offset.x !== 0 || offset.y !== 0) {
        if (!this.options.anchoredMode && this.settings.warpMouse) this.onMovePointer(offset);
        this.root.renderData.position = math.add(this.root.renderData.position, offset);
      }

      this.latestInput.absolutePosition = clamped;
      this.latestInput.relativePosition = { x: 0, y: 0 };
      this.latestInput.distance = 0;
      this.latestInput.angle = 0;
      this.pointerInput.setCurrentCenter(clamped, this.settings.centerDeadZone);

      const separators = item.children.map((child) => child.renderData.wedge.start);
      if (item.type !== "root" && item.renderData.parentWedge) separators.push(item.renderData.parentWedge.start);
      this.selectionWedges?.setCenter(clamped);
      this.selectionWedges?.unhover();
      this.wedgeSeparators?.setSeparators(separators, clamped);
    }

    this.updateCSSClasses();
    this.updateCenterLayout();
    this.updateConnectors();
    this.redraw();
    if (isMenu(item)) this.slices?.attach(item);
    // A dynamic ring opened as the root fills the same way.
    if (item.type === "submenu" || item.dynamic) this.onOpenSubmenu(item);
  }

  /** Go back one level. Like Kando, the parent re-centers on the pointer. */
  selectParent() {
    if (this.centerItem === this.root) {
      this.hide();
      return;
    }
    this.openSubmenu(this.centerItem.renderData.parent);
  }

  hoverItem(item) {
    if (this.hoveredItem === item) return;
    if (this.selectionWedges) {
      // A dial has no wedges: all round its plate is the way back.
      if (item && item === this.centerItem.renderData.parent && !this.centerItem.dial) {
        if (this.centerItem.renderData.parentWedge) this.selectionWedges.hover(this.centerItem.renderData.parentWedge);
        else this.selectionWedges.unhover();
      } else if (item?.renderData.wedge && item !== this.centerItem) {
        this.selectionWedges.hover(item.renderData.wedge);
      } else {
        this.selectionWedges.unhover();
      }
    }
    this.hoveredItem?.renderData.nodeDiv.classList.remove("hovered");
    this.hoveredItem = item ?? null;
    this.hoveredItem?.renderData.nodeDiv.classList.add("hovered");
    this.slices?.hover(this.hoveredItem);
  }

  // ------------------------------------------------- dynamic rings and dials

  /** Per-center extras: a bigger center (and center text) for dynamic rings a theme opts
   *  into, and the face of an open dial. */
  updateCenterLayout() {
    const center = this.centerItem;
    if (!center?.renderData) return;
    const div = center.renderData.nodeDiv;
    let textWidth = this.theme.centerTextWrapWidth;

    // Dynamic ring: the ring widens once its items no longer fit at
    // `childDistance` (the theme spaces them `itemSpacing` px apart). The center
    // starts at the folder size and grows `growth` px per px the ring widened,
    // never closer than `gap` to the items and never past `maxSize`; the hovered
    // item's text wraps into the bigger circle. Few items: same as a folder.
    const dyn = this.theme.dynamicCenter;
    if (dyn && center.dynamic) {
      const n = center.children?.length ?? 0;
      const base = dyn.childDistance ?? 112;
      const ring = Math.max(base, (dyn.itemSpacing ?? 10.5) * n);
      const minSize = dyn.minSize ?? 92;
      const fit = 2 * ring - (dyn.childSize ?? 52) - 2 * (dyn.gap ?? 14);
      const grown = minSize + (dyn.growth ?? 2.4) * (ring - base);
      const size = Math.round(Math.max(minSize, Math.min(grown, fit, dyn.maxSize ?? 260)));
      div.style.setProperty("--dynamic-center-size", `${size}px`);
      textWidth = Math.round(size * (dyn.textRatio ?? 0.82));
    }
    if (textWidth && this.centerText.diameter !== textWidth) this.centerText.setDiameter(textWidth);

    if (center.dial) this.updateDial(center);
  }

  /** Draw (the first time) or refresh dial `item`'s face. */
  updateDial(item) {
    const data = item.renderData;
    if (!data) return;
    if (!data.face) {
      data.face = createDialFace(item, parentAngleOf(item));
      data.nodeDiv.appendChild(data.face);
    }
    updateDialFace(data.face, item, this.theme.createIcon);
  }

  /** Hover the given direction by simulating the pointer there. */
  hoverAngle(angle) {
    const distance = this.settings.minParentDistance;
    const relativePosition = math.getDirection(angle, distance);
    this.latestInput = {
      button: this.latestInput.button,
      absolutePosition: math.add(this.getCenterItemPosition(), relativePosition),
      relativePosition,
      distance,
      angle,
    };
    this.redraw();
  }

  changeHoveredItem(key) {
    const direction = {
      ArrowLeft: { x: -1, y: 0 },
      ArrowUp: { x: 0, y: -1 },
      ArrowRight: { x: 1, y: 0 },
      ArrowDown: { x: 0, y: 1 },
    }[key];

    const candidates = [];
    if (isMenu(this.centerItem)) {
      for (const child of this.centerItem.children) {
        const angle = child.renderData.computedAngle;
        candidates.push({ item: child, angle, dotToTarget: math.dot(direction, math.getDirection(angle, 1)) });
      }
    }
    if (this.centerItem.renderData.parent) {
      const angle = (this.centerItem.renderData.computedAngle + 180) % 360;
      candidates.push({
        item: this.centerItem.renderData.parent,
        angle,
        dotToTarget: math.dot(direction, math.getDirection(angle, 1)),
      });
    }
    if (candidates.length === 0) return;

    // The item furthest in the pressed direction.
    let extremeItem = null;
    for (const candidate of candidates) {
      if (candidate.dotToTarget > Math.cos(math.toRadians(45))) {
        if (!extremeItem || candidate.dotToTarget > extremeItem.dotToTarget) extremeItem = candidate;
      }
    }
    if (this.hoveredItem === extremeItem?.item) return;
    if (!this.hoveredItem || this.hoveredItem === this.centerItem) {
      if (extremeItem) this.hoverAngle(extremeItem.angle);
      return;
    }

    const hoveredAngle =
      this.hoveredItem === this.centerItem.renderData.parent
        ? (this.centerItem.renderData.computedAngle + 180) % 360
        : this.hoveredItem.renderData.computedAngle;
    const hoveredDir = math.getDirection(hoveredAngle, 1);

    // Hovering the opposite side jumps straight to the extreme item.
    if (extremeItem && math.dot({ x: -direction.x, y: -direction.y }, hoveredDir) > Math.cos(math.toRadians(20))) {
      this.hoverAngle(extremeItem.angle);
      return;
    }

    // Otherwise step to the neighbour that turns towards the pressed direction.
    if (candidates.length > 1) {
      const clockwise = math.isClockwise(hoveredDir, direction);
      let best = null;
      let bestDistance = 360;
      for (const candidate of candidates) {
        if (candidate.item === this.hoveredItem) continue;
        const candidateDir = math.getDirection(candidate.angle, 1);
        const angleDiff = math.getAngularDifference(hoveredAngle, candidate.angle);
        if (
          (math.isClockwise(hoveredDir, candidateDir) === clockwise ||
            math.dot(hoveredDir, candidateDir) < Math.cos(math.toRadians(160))) &&
          angleDiff < bestDistance
        ) {
          best = candidate;
          bestDistance = angleDiff;
        }
      }
      if (best) this.hoverAngle(best.angle);
    }
  }

  clickItem(item) {
    if (this.clickedItem === item) return;
    this.clickedItem?.renderData.nodeDiv.classList.remove("clicked");
    this.clickedItem = item ?? null;
    if (item) this.slices?.press(item);
    this.clickedItem?.renderData.nodeDiv.classList.add("clicked");
  }

  dragItem(item) {
    this.clickItem(null);
    if (this.draggedItem === item) return;
    this.draggedItem?.renderData.nodeDiv.classList.remove("dragged");
    this.draggedItem = item ?? null;
    this.draggedItem?.renderData.nodeDiv.classList.add("dragged");
  }

  // ------------------------------------------------------------------ rendering

  redraw() {
    const newHoveredItem = this.computeHoveredItem();

    if (!newHoveredItem || this.centerItem.renderData.parent === newHoveredItem || this.centerItem === newHoveredItem) {
      this.centerText.hide();
    } else if (newHoveredItem.type !== "root" && newHoveredItem !== this.hoveredItem && this.theme.drawCenterText) {
      this.centerText.show(newHoveredItem.name, this.getCenterItemPosition());
    }

    if (newHoveredItem !== this.hoveredItem) this.hoverItem(newHoveredItem);
    if (this.draggedItem && this.draggedItem !== this.hoveredItem) this.dragItem(this.hoveredItem);

    const button = this.latestInput.button;
    if (button === ButtonState.eClicked && !this.clickedItem) {
      this.clickItem(this.hoveredItem);
      this.updateConnectors();
    }
    if (
      button === ButtonState.eDragged &&
      !this.draggedItem &&
      this.latestInput.distance > this.settings.centerDeadZone &&
      this.hoveredItem
    ) {
      this.dragItem(this.hoveredItem);
    }
    // Dragging back over the center, or releasing, drops the dragged item.
    if (button === ButtonState.eDragged && this.draggedItem && this.latestInput.distance < this.settings.centerDeadZone) {
      this.dragItem(null);
    }
    if (button === ButtonState.eReleased && this.draggedItem) this.dragItem(null);
    if (button === ButtonState.eReleased && this.clickedItem) this.clickItem(null);

    this.updateTransform();
    this.updateConnectors();
  }

  /** A child of the center, the parent, the center itself, or null (outside). */
  computeHoveredItem() {
    // All of a dial's plate is its center.
    const dead = this.centerItem.dial ? Math.max(DIAL_RADIUS, this.settings.centerDeadZone) : this.settings.centerDeadZone;
    if (this.latestInput.distance < dead) return this.centerItem;

    if (this.latestInput.button !== ButtonState.eDragged && this.settings.maxSelectionRadius > 0) {
      let minDistance = this.latestInput.distance;
      if (this.centerItem.renderData.parent) {
        const connectorEnd = this.getCenterItemPosition();
        const connectorStart = math.subtract(connectorEnd, this.centerItem.renderData.parent.renderData.position);
        minDistance = Math.min(
          minDistance,
          math.getDistanceToLineSegment(this.latestInput.absolutePosition, connectorStart, connectorEnd),
        );
      }
      if (minDistance > this.settings.maxSelectionRadius) return null;
    }

    if (isMenu(this.centerItem)) {
      for (const child of this.centerItem.children) {
        if (math.isAngleBetween(this.latestInput.angle, child.renderData.wedge.start, child.renderData.wedge.end)) {
          return child;
        }
      }
    }
    return this.centerItem.renderData.parent ?? null;
  }

  updateTransform() {
    let item = this.centerItem;
    let parentWedge = item.renderData.parentWedge;

    while (item) {
      item.renderData.nodeDiv.style.transform = `translate(${item.renderData.position.x}px, ${item.renderData.position.y}px)`;

      if (item === this.centerItem) {
        let hoveredAngle;
        if (this.hoveredItem && this.hoveredItem.type !== "root") {
          hoveredAngle =
            this.hoveredItem === this.centerItem.renderData.parent
              ? (item.renderData.computedAngle + 180) % 360
              : this.hoveredItem.renderData.computedAngle;
        }
        this.theme.setCenterProperties(
          item,
          this.latestInput.angle,
          hoveredAngle,
          this.hoveredItem === this.centerItem.renderData.parent,
        );

        if (isMenu(item)) {
          for (const child of item.children) {
            // Only submenus trail the pointer; leaf actions stay in their ring (the editor drags any node to reorder).
            if (child === this.draggedItem && (isMenu(child) || this.options?.dragLeaves)) {
              child.renderData.position = this.latestInput.relativePosition;
              child.renderData.nodeDiv.style.transform = `translate(${child.renderData.position.x}px, ${child.renderData.position.y}px)`;
            } else {
              this.theme.setChildProperties(
                child,
                this.settings.enablePointerReactiveEffects
                  ? this.latestInput.angle
                  : (child.renderData.computedAngle + 180) % 360,
              );
              child.renderData.nodeDiv.style.transform = "";
              delete child.renderData.position;
            }
          }
        }
      } else {
        this.theme.setParentProperties(item, parentWedge);
      }

      parentWedge = item.renderData.parentWedge;
      item = item.renderData.parent;
    }
  }

  updateConnectors() {
    let connectorStartItem = this.centerItem;
    let connectorEndItem = null;
    let drawConnector = true;

    // The center's own connector only shows while a child is dragged or clicked;
    // otherwise it is kept at length 0 but rotated towards the hovered child.
    if (!isMenu(this.centerItem)) {
      connectorEndItem = this.centerItem;
      connectorStartItem = this.centerItem.renderData.parent;
    } else if (this.draggedItem && this.draggedItem.renderData.parent === this.centerItem) {
      connectorEndItem = this.draggedItem;
    } else if (
      this.clickedItem &&
      this.clickedItem != this.centerItem &&
      this.clickedItem != this.centerItem.renderData.parent
    ) {
      connectorEndItem = this.clickedItem;
    } else if (this.hoveredItem && this.hoveredItem != this.centerItem) {
      connectorEndItem = this.hoveredItem;
      drawConnector = false;
    }
    // Leaf actions have no ring of their own, so never stretch a connector to them.
    if (connectorEndItem && !isMenu(connectorEndItem)) drawConnector = false;

    while (connectorStartItem) {
      if (connectorEndItem) {
        let length = 0;
        let angle = connectorEndItem.renderData.computedAngle;
        if (connectorEndItem.renderData.position) {
          length = drawConnector ? math.getLength(connectorEndItem.renderData.position) : 0;
          angle = math.getAngle(connectorEndItem.renderData.position);
        }
        angle = math.getClosestEquivalentAngle(angle, connectorStartItem.renderData.lastConnectorAngle);
        connectorStartItem.renderData.lastConnectorAngle = angle;
        connectorStartItem.renderData.connectorDiv.style.width = `${length}px`;
        connectorStartItem.renderData.connectorDiv.style.transform = `rotate(${angle - 90}deg)`;
      } else {
        connectorStartItem.renderData.connectorDiv.style.width = "0px";
      }
      connectorEndItem = connectorStartItem;
      connectorStartItem = connectorStartItem.renderData.parent;
      drawConnector = true;
    }
  }

  /** `active` center, `parent` chain, `child`ren, and `grandchild`ren. */
  updateCSSClasses() {
    const setClass = (item, cls) => {
      item.renderData.nodeDiv.classList.remove("active", "parent", "child", "grandchild");
      item.renderData.nodeDiv.classList.add(cls);
    };

    setClass(this.centerItem, "active");
    if (isMenu(this.centerItem)) {
      for (const child of this.centerItem.children) {
        setClass(child, "child");
        if (child.type === "submenu" && child.renderData.expanded) {
          for (const grandchild of child.children) setClass(grandchild, "grandchild");
        }
      }
    }

    let child = this.centerItem;
    let parent = this.centerItem.renderData.parent;
    while (parent) {
      setClass(parent, "parent");
      for (const item of parent.children) if (item !== child) setClass(item, "grandchild");
      child = parent;
      parent = parent.renderData.parent;
    }
  }

  /** The root's node; its items come with its first open (`openSubmenu` in `show`). */
  createRenderData(rootItem, rootContainer) {
    rootItem.renderData = this.newRenderData(rootItem, null, 0, 0, { start: 0, end: 0 }, 0);
    rootContainer.appendChild(rootItem.renderData.nodeDiv);
    rootItem.renderData.nodeDiv.classList.add("level-0", `type-${rootItem.type}`);
    this.decorate(rootItem);
  }

  /** Build a menu's connector and items the first time it opens. True when it did. */
  expand(item) {
    if (!isMenu(item) || item.renderData.expanded) return false;
    item.renderData.expanded = true;
    this.addConnectorAndChildren(item);
    for (const child of item.children) child.renderData.nodeDiv.classList.add("grandchild");
    return true;
  }

  newRenderData(item, parent, index, angle, wedge, level) {
    return {
      path: parent ? [...parent.renderData.path, index] : [],
      parent,
      level,
      position: { x: 0, y: 0 },
      computedAngle: angle,
      nodeDiv: this.theme.createItem(item),
      connectorDiv: null,
      lastConnectorAngle: 0,
      lastPointerAngle: 0,
      lastHoveredChildAngle: 0,
      wedge,
      parentWedge: { start: 0, end: 0 },
      /** Its items are built (`expand`). */
      expanded: false,
    };
  }

  addConnectorAndChildren(item) {
    if (!isMenu(item)) return;
    item.renderData.connectorDiv = document.createElement("div");
    item.renderData.connectorDiv.classList.add("connector");
    item.renderData.nodeDiv.appendChild(item.renderData.connectorDiv);

    item.children ??= [];
    const parentAngle = parentAngleOf(item);
    const angles = math.computeItemAngles(item.children, parentAngle);
    const wedges = math.computeItemWedges(angles, parentAngle);
    if (item.type !== "root") item.renderData.parentWedge = wedges.parentWedge;
    this.createChildren(item, angles, wedges, item.renderData.level);
  }

  createChildren(parent, angles, wedges, parentLevel) {
    const level = parentLevel + 1;
    parent.children.forEach((item, i) => {
      item.renderData = this.newRenderData(item, parent, i, angles[i], wedges.itemWedges[i], level);
      const div = item.renderData.nodeDiv;
      const container = parent.renderData.nodeDiv;
      if (this.theme.drawChildrenBelow) container.insertBefore(div, container.firstChild);
      else container.appendChild(div);

      const dir = math.getDirection(angles[i], 1.0);
      div.style.setProperty("--dir-x", dir.x.toString());
      div.style.setProperty("--dir-y", dir.y.toString());
      div.style.setProperty("--angle", `${angles[i]}deg`);
      div.style.setProperty("--sibling-count", parent.children.length.toString());
      div.style.setProperty("--start-angle", `${wedges.itemWedges[i].start}deg`);
      div.style.setProperty("--end-angle", `${wedges.itemWedges[i].end}deg`);
      if (level > 1) div.style.setProperty("--parent-angle", `${parent.renderData.computedAngle}deg`);
      if (dir.x < -0.2) div.classList.add("left");
      else if (dir.x > 0.2) div.classList.add("right");
      else if (dir.y < 0) div.classList.add("top");
      else div.classList.add("bottom");
      div.classList.add(`level-${level}`, `type-${item.type}`);
      this.decorate(item);
      if (item.keyLabel) {
        // NerveDeck: the item's key (quickkeys.js), drawn by the engine so every theme gets it.
        const badge = document.createElement("div");
        badge.className = "nd-key";
        badge.textContent = item.keyLabel;
        div.appendChild(badge);
      }
    });
  }

  /** The item's own classes (`dial-menu`, `dynamic-menu`, …). */
  decorate(item) {
    if (item.className) item.renderData.nodeDiv.classList.add(item.className);
  }

  getItemPosition(target) {
    const position = { x: 0, y: 0 };
    for (let item = target; item; item = item.renderData.parent) {
      position.x += item.renderData.position?.x ?? 0;
      position.y += item.renderData.position?.y ?? 0;
    }
    return position;
  }

  getCenterItemPosition() {
    return this.getItemPosition(this.centerItem || this.root);
  }

  getInitialMenuPosition() {
    if (this.options.useFixedPosition) {
      return {
        x: this.options.windowSize.x * this.options.fixedMenuPosition.x,
        y: this.options.windowSize.y * this.options.fixedMenuPosition.y,
      };
    }
    return this.options.mousePosition;
  }
}
