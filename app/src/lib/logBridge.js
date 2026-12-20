/// Sends this window's console output and uncaught errors to the app log (`log_ui`), so the one
/// daily log file holds the UI's half too. The original console still works. Debug lines are
/// dropped by the host unless Developer mode is on. Nothing here may throw or log itself.
import { invoke } from "@tauri-apps/api/core";

const MAX = 2000;
const LEVEL = { error: "error", warn: "warn", info: "info", log: "info", debug: "debug" };

function show(v) {
  if (v instanceof Error) return v.stack || `${v.name}: ${v.message}`;
  if (typeof v === "string") return v;
  try { return JSON.stringify(v) ?? String(v); } catch { return String(v); }
}

/// `windowName` tags every line ("config", "overlay") so the file says where it came from.
export function installLogBridge(windowName) {
  if (window.__nervedeckLogBridge) return;
  window.__nervedeckLogBridge = true;
  let last = "";
  let repeats = 0;
  const send = (level, parts) => {
    let text = parts.map(show).join(" ");
    if (text.length > MAX) text = `${text.slice(0, MAX)}…`;
    // A render loop can print the same line thousands of times.
    const key = `${level} ${text}`;
    if (key === last) { if (++repeats > 20) return; } else { last = key; repeats = 0; }
    try { invoke("log_ui", { level, message: `[${windowName}] ${text}` }).catch(() => {}); } catch { /* not in Tauri */ }
  };
  for (const [method, level] of Object.entries(LEVEL)) {
    const original = console[method]?.bind(console);
    if (!original) continue;
    console[method] = (...args) => { original(...args); send(level, args); };
  }
  window.addEventListener("error", (e) => send("error", [`Uncaught: ${e.message}`, e.filename ? `(${e.filename}:${e.lineno})` : "", e.error?.stack ?? ""]));
  window.addEventListener("unhandledrejection", (e) => send("error", ["Unhandled rejection:", e.reason]));
}
