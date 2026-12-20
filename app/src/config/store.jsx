import { createContext, useContext } from "react";

/// Shared config-window state/handlers, provided once by <ConfigApp> and
/// consumed via `useConfigStore()` anywhere below it.
///
/// This replaces deep prop-drilling through <LibrarySidebar> (which used to
/// receive ~20 props just so *other*, unrelated siblings like the canvas and
/// inspector could eventually reach the same data). The Sidebar, main canvas
/// area, and Inspector are true siblings in the DOM/JSX tree now — each one
/// independently pulls whatever it needs straight from this context instead
/// of being threaded through a parent that has nothing to do with it.
///
/// NOTE: this does not change *where* state lives or *how* it's mutated —
/// ConfigApp still owns every useState/useRef/reducer and every mutation
/// function (commit/patch/addProfile/etc.) exactly as before. This context
/// only changes *how that value reaches its consumers*.
const ConfigStoreContext = createContext(null);

export function ConfigStoreProvider({ value, children }) {
  return (
    <ConfigStoreContext.Provider value={value}>
      {children}
    </ConfigStoreContext.Provider>
  );
}

/// The store, or null outside a <ConfigStoreProvider> (components also used elsewhere).
export function useOptionalConfigStore() {
  return useContext(ConfigStoreContext);
}

export function useConfigStore() {
  const ctx = useContext(ConfigStoreContext);
  if (!ctx) throw new Error("useConfigStore() must be used within a <ConfigStoreProvider>");
  return ctx;
}
