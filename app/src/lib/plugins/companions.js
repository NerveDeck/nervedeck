// Live companion state of running plugins (backend: companion_state.rs). One subscription shared
// by every component; nothing is polled — the backend only knows while a plugin runs.
import { useEffect, useState } from "react";
import { api, listen } from "@/lib/tauri";

let state = {};
const subscribers = new Set();
let started = false;

function set(next) {
  state = next ?? {};
  for (const f of subscribers) f(state);
}

function start() {
  if (started) return;
  started = true;
  api.getPluginCompanions?.().then(set).catch(() => {});
  listen("plugin-companions", (ev) => set(ev.payload)).catch(() => {});
}

/// `{ pluginId: [{ id, status, detail? }] }`, re-rendering on changes.
export function usePluginCompanions() {
  const [value, setValue] = useState(state);
  useEffect(() => {
    start();
    subscribers.add(setValue);
    setValue(state);
    return () => { subscribers.delete(setValue); };
  }, []);
  return value;
}

/// What is known about companion `id` of `pluginId`: `{ status, detail }`; `status` is null while
/// the plugin isn't running.
export function companionStatus(live, pluginId, id) {
  return (live?.[pluginId] ?? []).find((c) => c.id === id) ?? { status: null };
}

/// The companions of `pluginId` that are known to be missing, with their static info
/// (`companions` from the catalog: `[{ id, name, url, runsIn, summary, stores }]`).
export function missingCompanions(live, pluginId, companions) {
  const missing = new Set((live?.[pluginId] ?? []).filter((c) => c.status === "missing").map((c) => c.id));
  return (companions ?? []).filter((c) => missing.has(c.id));
}
