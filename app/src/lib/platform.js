// The OS NerveDeck is running on: "windows" | "macos" | "linux".
//
// Read synchronously from the webview's user agent (WebView2 on Windows,
// WKWebView on macOS, WebKitGTK on Linux), so module-level catalogs can
// depend on it. The backend `get_platform` command reports the same value.

const UA = globalThis.navigator?.userAgent ?? "";

// WebKitGTK reports "X11; Linux x86_64" (also under Wayland).
export const PLATFORM = /Linux|X11/i.test(UA) && !/Android/i.test(UA)
  ? "linux"
  : /Mac|iPhone|iPad/i.test(UA)
    ? "macos"
    : "windows";

export const IS_MAC = PLATFORM === "macos";
export const IS_LINUX = PLATFORM === "linux";
export const IS_WINDOWS = PLATFORM === "windows";

/// Display name of this OS.
export const PLATFORM_NAME = IS_MAC ? "macOS" : IS_LINUX ? "Linux" : "Windows";

/// Whether a `platforms` list (from a built-in action, a plugin action or a
/// plugin manifest) includes this OS. A missing/empty list means "everywhere".
export function supportsPlatform(platforms, platform = PLATFORM) {
  return !Array.isArray(platforms) || platforms.length === 0 || platforms.includes(platform);
}

/// Apply an entry's per-OS overrides: `{ ...entry, ...entry.overrides[PLATFORM] }`.
export function forPlatform(entry, platform = PLATFORM) {
  const o = entry?.overrides?.[platform];
  if (!o) return entry;
  const { overrides: _unused, ...rest } = entry;
  return { ...rest, ...o };
}

/// Human label for a modifier key (Windows VK code) on this OS.
export function modifierName(vk, platform = PLATFORM) {
  const mac = platform === "macos";
  const linux = platform === "linux";
  switch (vk) {
    case 16: return mac ? "⇧ Shift" : "Shift";
    case 17: return mac ? "⌃ Control" : "Ctrl";
    case 18: return mac ? "⌥ Option" : "Alt";
    case 91:
    case 92: return mac ? "⌘ Command" : linux ? "Super" : "Win";
    default: return null;
  }
}

/// Human label for a sendkeys token ("ctrl", "win", "cmd", "mod", …).
export function keyTokenLabel(token, platform = PLATFORM) {
  const mac = platform === "macos";
  const linux = platform === "linux";
  switch (token.toLowerCase()) {
    case "ctrl": case "control": return mac ? "⌃" : "Ctrl";
    case "alt": case "opt": case "option": return mac ? "⌥" : "Alt";
    case "shift": return mac ? "⇧" : "Shift";
    case "win": case "meta": case "cmd": case "command": case "super": return mac ? "⌘" : linux ? "Super" : "Win";
    case "mod": return mac ? "⌘" : "Ctrl";
    default: return token.length === 1 ? token.toUpperCase() : token[0].toUpperCase() + token.slice(1);
  }
}
