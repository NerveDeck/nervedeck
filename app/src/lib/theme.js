/// The config and setup windows follow the system appearance (light/dark); styles.css switches on `prefers-color-scheme`. `data-theme`
/// on <html> pins one ("light"/"dark") and is left unset to follow the system.
/// The canvas and overlay previews only read `data-theme === "dark"`, so they
/// keep their own look either way.
import { getCurrentWindow } from "@tauri-apps/api/window";

export function applyTheme(theme = null) {
  const root = document.documentElement;
  if (theme === "light" || theme === "dark") root.setAttribute("data-theme", theme);
  else root.removeAttribute("data-theme");
  root.classList.remove("dark");
  root.style.colorScheme = "";
  try {
    const win = getCurrentWindow();
    if (win.label !== "main") return;
    // Keep the native window frame in step (null = follow the system).
    void win.setTheme(theme === "light" || theme === "dark" ? theme : null).catch(() => {});
  } catch { /* not in a Tauri window */ }
}
