/// Native context menus (NSMenu on macOS, GTK on Linux, Win32 on Windows)
/// through Tauri's menu API, so right-click menus are the system's own.
///
/// `items`: `{ text, action, enabled = true, accelerator }` or `"-"` for a separator.
/// Returns false when no native menu could be shown (outside Tauri), so callers
/// can fall back.
export async function showContextMenu(items, event) {
  event?.preventDefault?.();
  try {
    const { Menu, MenuItem, PredefinedMenuItem } = await import("@tauri-apps/api/menu");
    const built = await Promise.all(items.filter(Boolean).map((it) => (it === "-"
      ? PredefinedMenuItem.new({ item: "Separator" })
      : MenuItem.new({ text: it.text, enabled: it.enabled !== false, accelerator: it.accelerator, action: () => it.action?.() }))));
    const menu = await Menu.new({ items: built });
    await menu.popup();
    return true;
  } catch (e) {
    console.warn("native menu unavailable:", e);
    return false;
  }
}
