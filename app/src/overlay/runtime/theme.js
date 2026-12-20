// Ported from Kando (github.com/kando-menu/kando, src/menu-renderer/menu-theme.ts,
// center-text.ts, selection-wedges.ts, wedge-separators.ts). Theme engine v1.
// SPDX-FileCopyrightText: Simon Schneegans <code@simonschneegans.de>
// SPDX-License-Identifier: MIT
//
// A theme is a folder with `theme.json` (Kando's theme.json5 fields, as plain JSON) and
// `theme.css`. The two built-ins live in /overlay-themes/<id>/; the rest are downloaded from the theme registry.

import { getClosestEquivalentAngle } from "./math";

// Set every frame; registered as non-inherited so updates stay cheap.
for (const [name, syntax, initialValue, inherits] of [
  ["--angle-diff", "<number>", "0"],
  ["--pointer-angle", "<angle>", "0deg"],
  ["--hover-angle", "<angle>", "0deg"],
  ["--hovered-child-angle", "<angle>", "0deg"],
  // An open dial's fill (from its first stop), set on the dial's node and
  // inherited so a layer's ::before can draw it; animatable as an angle.
  ["--dial-fill", "<angle>", "0deg", true],
]) {
  try {
    CSS.registerProperty({ name, syntax, inherits: inherits ?? false, initialValue });
  } catch {
    // Already registered (hot reload).
  }
}

/// `nervedeck-auto` has no folder: it is Midnight (`nervedeck-dark`) or Daylight (`nervedeck-light`),
/// whichever matches the system appearance.
/// The theme engine this app runs: 1 = Kando's layers and CSS, 2 = adds `slices` (slices.js).
/// Themes that need a newer engine aren't offered for download.
export const ENGINE_VERSION = 2;

export const AUTO_THEME = "nervedeck-auto";
export const DEFAULT_THEME = AUTO_THEME;
export const BUILTIN_THEMES = [AUTO_THEME, "nervedeck-dark", "nervedeck-light"];

const darkScheme = typeof window !== "undefined" ? window.matchMedia?.("(prefers-color-scheme: dark)") : null;

/// The theme `id` stands for right now (resolves Auto).
export function resolveTheme(id) {
  if ((id || DEFAULT_THEME) !== AUTO_THEME) return id;
  return darkScheme?.matches === false ? "nervedeck-light" : "nervedeck-dark";
}

/// Calls `fn` when the system switches between light and dark.
export function onSchemeChange(fn) {
  darkScheme?.addEventListener("change", fn);
  return () => darkScheme?.removeEventListener("change", fn);
}

/// Base URL of a theme folder: built-ins ship in /overlay-themes, user themes are served
/// from `overlay/themes` through the nervedeck-overlay-theme scheme.
export function themeUrl(id) {
  id = resolveTheme(id);
  if (BUILTIN_THEMES.includes(id)) return `/overlay-themes/${id}`;
  const base = /windows/i.test(navigator.userAgent) ? "http://nervedeck-overlay-theme.localhost" : "nervedeck-overlay-theme://localhost";
  return `${base}/${encodeURIComponent(id)}`;
}

/// The app's theme setting from the whole settings.json: `theme` = { id, presets }. Before themes
/// became app-wide (overlay + phones) they were `overlay.theme` / `overlay.themePresets`.
export function themeSettings(all) {
  if (all?.theme && typeof all.theme === "object") return { id: all.theme.id || DEFAULT_THEME, presets: all.theme.presets ?? {} };
  return { id: all?.overlay?.theme || DEFAULT_THEME, presets: all?.overlay?.themePresets ?? {} };
}

/// The colour preset chosen for theme `id` (`themeSettings(...)`; Auto uses the resolved theme's).
export function themePreset(ts, id) {
  return ts?.presets?.[resolveTheme(id || DEFAULT_THEME)] ?? null;
}

export class MenuTheme {
  description = null;
  appliedColors = [];

  /** `root` is the document, or a ShadowRoot (the settings preview) that scopes the theme. */
  constructor(root = document) {
    this.styleParent = root === document ? document.head : root;
    this.colorTarget = root === document ? document.documentElement : root.host;
  }

  /** (item) => HTMLElement for an `icon` layer; set by the page (icon refs are resolved async). */
  createIcon = () => document.createElement("div");

  get maxMenuRadius() { return this.description.maxMenuRadius; }
  get centerTextWrapWidth() { return this.description.centerTextWrapWidth; }
  get drawChildrenBelow() { return this.description.drawChildrenBelow; }
  get drawCenterText() { return this.description.drawCenterText !== false; }
  get drawSelectionWedges() { return this.description.drawSelectionWedges; }
  /** Items drawn as pieces of the object (slices.js), or null. */
  get slices() { return this.description.slices ?? null; }
  get drawWedgeSeparators() { return this.description.drawWedgeSeparators; }
  /// Optional sizing for a dynamic ring's center, `{ childDistance, itemSpacing,
  /// childSize, gap, minSize, maxSize, textRatio }` (px, mirroring the theme CSS).
  /// Absent: dynamic rings look like folders.
  get dynamicCenter() { return this.description.dynamicCenter ?? null; }

  /**
   * Load `<baseUrl>/theme.json` + `theme.css`, replacing any previous theme. `preset` names a
   * `presets/<name>.json` whose `colors` override the theme's; a missing preset is ignored.
   */
  async load(baseUrl, preset = null) {
    // An updated theme keeps its URL: never reuse a cached theme.json, and key the CSS by version.
    const res = await fetch(`${baseUrl}/theme.json`, { cache: "no-store" });
    if (!res.ok) throw new Error(`theme ${baseUrl}: ${res.status}`);
    this.description = await res.json();
    this.baseUrl = baseUrl;
    let presetColors = {};
    if (preset && (this.description.presets ?? []).includes(preset)) {
      try {
        const p = await (await fetch(`${baseUrl}/presets/${encodeURIComponent(preset)}.json`, { cache: "no-store" })).json();
        presetColors = p.colors ?? {};
      } catch (e) {
        console.warn(`theme ${baseUrl}: preset ${preset} failed`, e);
      }
    }

    this.styleParent.querySelector("#overlay-menu-theme")?.remove();
    const link = document.createElement("link");
    link.rel = "stylesheet";
    const version = this.description.version;
    link.href = `${baseUrl}/theme.css${version ? `?v=${encodeURIComponent(version)}` : ""}`;
    link.id = "overlay-menu-theme";
    const loaded = new Promise((resolve) => { link.onload = link.onerror = resolve; });
    this.styleParent.appendChild(link);
    await loaded;

    // Drop the previous theme's or preset's colours so none leak into this one.
    for (const name of this.appliedColors) this.colorTarget.style.removeProperty(`--${name}`);
    const colors = { ...(this.description.colors ?? {}), ...presetColors };
    this.appliedColors = Object.keys(colors);
    this.setColors(colors);
  }

  setColors(colors) {
    for (const [name, color] of Object.entries(colors)) {
      this.colorTarget.style.setProperty(`--${name}`, color);
    }
  }

  /** A `.menu-node` div with one div per theme layer (back to front). */
  createItem(item) {
    const nodeDiv = document.createElement("div");
    nodeDiv.classList.add("menu-node");
    nodeDiv.dataset.name = item.name;
    // The layer divs, kept so the per-frame center update needn't query for them.
    nodeDiv.ndLayers = [];
    const layers = this.description.layers;
    for (let i = layers.length - 1; i >= 0; i--) {
      const layer = layers[i];
      const layerDiv = document.createElement("div");
      layerDiv.classList.add(layer.class);
      if (layer.content === "name") {
        layerDiv.dataset.content = "name"; // the page rewrites it when a toggle's state changes
        layerDiv.innerText = item.name;
      } else if (layer.content === "icon") {
        // A stable hook whatever the theme names this layer (the editor ring
        // outlines and measures it; theme 2.0 calls it "disc", 1.x "icon-layer").
        layerDiv.classList.add("nd-icon-layer");
        layerDiv.appendChild(this.createIcon(item));
      } else if (layer.content === "quick-select-key") {
        continue; // Quick-select keys are not part of NerveDeck's overlay.
      }
      nodeDiv.appendChild(layerDiv);
      nodeDiv.ndLayers.push(layerDiv);
    }
    return nodeDiv;
  }

  setChildProperties(item, pointerAngle) {
    let angleDiff = Math.abs(item.renderData.computedAngle - pointerAngle) % 360;
    angleDiff = Math.min(angleDiff, 360 - angleDiff);
    item.renderData.nodeDiv.style.setProperty("--angle-diff", angleDiff.toString());
  }

  setCenterProperties(item, pointerAngle, hoverAngle, parentHovered) {
    hoverAngle = getClosestEquivalentAngle(hoverAngle, item.renderData.lastHoveredChildAngle);
    pointerAngle = getClosestEquivalentAngle(pointerAngle, item.renderData.lastPointerAngle);
    if (pointerAngle != null && hoverAngle != null) {
      hoverAngle = getClosestEquivalentAngle(hoverAngle, pointerAngle);
    }
    for (const div of item.renderData.nodeDiv.ndLayers ?? []) {
      if (pointerAngle != null) div.style.setProperty("--pointer-angle", pointerAngle + "deg");
      if (hoverAngle != null) {
        div.style.setProperty("--hover-angle", hoverAngle + "deg");
        if (!parentHovered) div.style.setProperty("--hovered-child-angle", hoverAngle + "deg");
      }
    }
    item.renderData.nodeDiv.style.removeProperty("--parent-start-angle");
    item.renderData.nodeDiv.style.removeProperty("--parent-end-angle");
    if (pointerAngle != null) item.renderData.lastPointerAngle = pointerAngle;
    if (hoverAngle != null) item.renderData.lastHoveredChildAngle = hoverAngle;
  }

  setParentProperties(item, parentWedge) {
    item.renderData.nodeDiv.style.setProperty("--parent-start-angle", parentWedge.start + "deg");
    item.renderData.nodeDiv.style.setProperty("--parent-end-angle", parentWedge.end + "deg");
  }
}

function appendWithClass(container, className) {
  const element = document.createElement("div");
  element.classList.add(className);
  container.appendChild(element);
  return element;
}

/** The hovered item's name, wrapped into a circle and shrunk to fit. */
export class CenterText {
  enabled = true;
  div = null;
  callCount = 0;
  maxFontSize = -1;
  diameter = 100;
  /** diameter → (text → laid-out div). A dynamic ring and a folder have different diameters,
   *  so moving between them keeps both sets. */
  caches = new Map();
  cache = this.cacheFor(100);

  constructor(container) {
    this.container = container;
  }

  cacheFor(diameter) {
    if (!this.caches.has(diameter)) this.caches.set(diameter, new Map());
    return this.caches.get(diameter);
  }

  setDiameter(diameter) {
    this.diameter = diameter;
    this.cache = this.cacheFor(diameter);
  }

  /** The theme changed: every laid-out text is stale. */
  reset() {
    this.caches.clear();
    this.maxFontSize = -1;
    this.cache = this.cacheFor(this.diameter);
  }

  hide() {
    ++this.callCount;
    this.div?.remove();
  }

  async show(text, position) {
    if (!this.enabled || !text) return;
    const currentCallCount = ++this.callCount;

    const cached = this.cache.get(text);
    if (cached) {
      this.div?.remove();
      this.div = cached;
      this.div.style.transform = `translate(${position.x}px, ${position.y}px)`;
      this.div.style.visibility = "initial";
      this.container.appendChild(this.div);
      return;
    }

    // Measured synchronously (Kando waited a frame per step, so a long name took up to ~20
    // frames to appear). A theme's web font has to be in first, or the cache keeps a bad fit.
    if (document.fonts && document.fonts.status !== "loaded") {
      await document.fonts.ready;
      if (currentCallCount !== this.callCount) return;
    }

    const stagingDiv = appendWithClass(this.container, "center-text");
    stagingDiv.style.visibility = "hidden";
    stagingDiv.style.width = stagingDiv.style.height = `${this.diameter}px`;
    stagingDiv.style.left = stagingDiv.style.top = `-${this.diameter / 2}px`;
    appendWithClass(stagingDiv, "half-circle-wrap-left");
    appendWithClass(stagingDiv, "half-circle-wrap-right");
    const textDiv = appendWithClass(stagingDiv, "text");
    const p = document.createElement("p");
    // Allow wrapping after path separators and dots.
    p.innerText = text.replace(/([/\\.])/g, "$1\u200b");
    textDiv.appendChild(p);
    const height = () => p.getBoundingClientRect().height;

    if (this.maxFontSize === -1) this.maxFontSize = parseInt(window.getComputedStyle(p).fontSize, 10);
    const minFontSize = 0.7 * this.maxFontSize;
    let fontSize = this.maxFontSize;

    p.style.marginTop = `${fontSize * 0.5}px`;
    let textHeight = height();
    while (textHeight > this.diameter && fontSize > minFontSize) {
      fontSize -= 1;
      p.style.fontSize = `${fontSize}px`;
      textHeight = height();
    }
    if (textHeight > this.diameter) {
      p.style.wordBreak = "break-all";
      textHeight = height();
    }
    if (textHeight < this.diameter) {
      let oldHeight = textHeight;
      for (let i = 0; i < 10; i++) {
        p.style.marginTop = `${(this.diameter - textHeight) / 2}px`;
        textHeight = height();
        if (textHeight > oldHeight) {
          while (fontSize > minFontSize && textHeight > oldHeight) {
            fontSize -= 1;
            p.style.fontSize = `${fontSize}px`;
            textHeight = height();
          }
          break;
        }
        if (textHeight === oldHeight) break;
        oldHeight = textHeight;
      }
    }

    // Bounded: a long session over many profiles shouldn't keep every name ever shown.
    if (this.cache.size >= 200) this.cache.delete(this.cache.keys().next().value);
    this.cache.set(text, stagingDiv);
    if (currentCallCount === this.callCount) {
      this.div?.remove();
      this.div = stagingDiv;
      this.div.style.transform = `translate(${position.x}px, ${position.y}px)`;
      this.div.style.visibility = "initial";
    } else {
      stagingDiv.remove();
    }
  }
}

export class SelectionWedges {
  constructor(container) {
    this.div = appendWithClass(container, "selection-wedges");
  }
  setCenter(center) {
    this.div.style.setProperty("--center-x", `${center.x}px`);
    this.div.style.setProperty("--center-y", `${center.y}px`);
  }
  hover(wedge) {
    this.div.classList.add("hovered");
    this.div.style.setProperty("--start-angle", `${wedge.start}deg`);
    this.div.style.setProperty("--end-angle", `${wedge.end}deg`);
  }
  unhover() {
    this.div.classList.remove("hovered");
  }
}

export class WedgeSeparators {
  constructor(container) {
    this.div = appendWithClass(container, "wedge-separators");
  }
  setSeparators(angles, position) {
    const fragment = document.createDocumentFragment();
    if (angles.length > 1) {
      for (const angle of angles) {
        const div = document.createElement("div");
        div.className = "separator";
        div.style.transform = `translate(${position.x}px, ${position.y}px) rotate(${angle - 90}deg)`;
        div.style.setProperty("--angle", `${angle}deg`);
        fragment.appendChild(div);
      }
    }
    this.div.replaceChildren(fragment);
  }
}
