// Overlay editor state: the index, the one profile being edited (mutated in place,
// saved debounced), the ring path and selection, and a per-profile undo history.
// The deck runs the same store over its own `api` and `model`.
import { createContext, useCallback, useContext, useEffect, useReducer, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { createAutosave } from "@/lib/autosave";
import { createHistory } from "@/lib/history";
import { isItem, overlayModel, ringItems } from "./items";
import { userError } from "@/lib/userError";

export const overlayApi = {
  getIndex: () => invoke("get_overlay_index"),
  getProfile: (id) => invoke("get_overlay_profile", { id }),
  saveProfile: (profile) => invoke("save_overlay_profile", { profile }),
  saveIndex: (index) => invoke("save_overlay_index", { index }),
  deleteProfile: (id) => invoke("delete_overlay_profile", { id }),
};

// Short: the canvases show the host's view of the saved profile, so an edit shows once it is saved.
const SAVE_DELAY_MS = 120;
const OverlayEditorContext = createContext(null);

export const useOverlayEditor = () => useContext(OverlayEditorContext);
export const OverlayEditorProvider = ({ value, children }) => (
  <OverlayEditorContext.Provider value={value}>{children}</OverlayEditorContext.Provider>
);

const lastKeyOf = (itemsKey) => `nervedeck.lastProfile.${itemsKey}`;
/// itemsKey → the mounted editor's `openProfile`.
const editors = new Map();
/// Show a profile in its editor ("items": overlay, "slices": deck). One that isn't up starts there.
export function openProfileIn(itemsKey, id) {
  const open = editors.get(itemsKey);
  if (open) { open(id); return; }
  try { localStorage.setItem(lastKeyOf(itemsKey), id); } catch { /* it opens where it was */ }
}

export function useOverlayEditorState({ onError, api = overlayApi, model = overlayModel }) {
  const key = model.itemsKey;
  const lastKey = lastKeyOf(key);
  const [index, setIndex] = useState(null);
  const [profile, setProfile] = useState(null);
  const [path, setPath] = useState([]);
  const [selectedId, setSelectedIdRaw] = useState(null);
  // An empty deck cell picked as the place to paste into (it is no item: the selection stays).
  const [targetId, setTargetId] = useState(null);
  const setSelectedId = useCallback((id) => { setTargetId(null); setSelectedIdRaw(id); }, []);
  const [saveStatus, setSaveStatus] = useState("saved");
  // Why the last save failed (it is tried again on the next edit, undo or change of profile).
  const [saveError, setSaveError] = useState(null);
  const [, bump] = useReducer((x) => x + 1, 0);
  const profileRef = useRef(null);
  const histories = useRef(new Map());
  profileRef.current = profile;

  const history = (id) => {
    if (!histories.current.has(id)) histories.current.set(id, createHistory());
    return histories.current.get(id);
  };

  // A ref, so a new onError each parent render doesn't churn every callback below.
  const onErrorRef = useRef(onError);
  onErrorRef.current = onError;
  const fail = useCallback((e) => { onErrorRef.current?.(userError(e)); }, []);

  const autosave = useRef(null);
  autosave.current ??= createAutosave({
    delay: SAVE_DELAY_MS,
    save: (p) => api.saveProfile(p),
    onSaved: async (p, snapshot) => {
      history(p.id).record(snapshot);
      setIndex(await api.getIndex());
    },
    onStatus: (status, error) => {
      setSaveStatus(status);
      if (status === "saving") return;
      if (error) fail(error);
      if (error || status === "saved") setSaveError(error ? userError(error) : null);
    },
  });
  /// Save what is unsaved. False: it couldn't be saved, and is still held here.
  const flush = useCallback(() => autosave.current.flush(), []);

  /// Mutate the open profile, then save it after a short pause.
  const commit = useCallback((mutate) => {
    const p = profileRef.current;
    if (!p) return;
    mutate(p);
    bump();
    autosave.current.touch();
  }, []);

  const openProfile = useCallback(async (id) => {
    // Edits that couldn't be saved stay on screen rather than vanish with a change of profile.
    if (!(await flush())) return;
    try {
      const p = await api.getProfile(id);
      history(p.id).record(JSON.stringify(p));
      try { localStorage.setItem(lastKey, p.id); } catch { /* not remembered */ }
      autosave.current.open(p);
      setProfile(p);
      setPath([]);
      setSelectedId(null);
    } catch (e) {
      fail(e);
    }
  }, [flush, fail]);

  useEffect(() => {
    editors.set(key, openProfile);
    return () => { if (editors.get(key) === openProfile) editors.delete(key); };
  }, [key, openProfile]);

  useEffect(() => {
    api.getIndex().then((idx) => {
      setIndex(idx);
      // Reopen where the user left off, else the default profile.
      let last = null;
      try { last = localStorage.getItem(lastKey); } catch { /* none */ }
      const first = (last && idx.profiles?.some((p) => p.id === last) ? last : null) ?? idx.default_profile ?? idx.profiles?.[0]?.id;
      if (first) openProfile(first);
    }).catch(fail);
    // Save whatever is pending when the editor goes away.
    return () => { flush(); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const stepHistory = useCallback(async (dir) => {
    if (!(await flush())) return;
    const p = profileRef.current;
    if (!p) return;
    const snap = history(p.id)[dir]();
    if (!snap) return;
    const next = JSON.parse(snap);
    autosave.current.open(next);
    setProfile(next);
    setPath((cur) => (ringItems(next, cur, key) ? cur : []));
    autosave.current.touch();
    await flush();
  }, [flush]);

  const saveIndex = useCallback(async (mutate) => {
    const next = structuredClone(index);
    mutate(next);
    setIndex(next);
    try { await api.saveIndex(next); } catch (e) { fail(e); }
  }, [index, fail]);

  const createProfile = useCallback(async (base) => {
    if (!(await flush())) return;
    try {
      await api.saveProfile(base);
      setIndex(await api.getIndex());
      await openProfile(base.id);
    } catch (e) {
      fail(e);
    }
  }, [flush, openProfile, fail]);

  /// Create and open a profile; resolves to its id (so the list can start renaming it).
  const addProfile = async (name, extra) => {
    const p = { ...model.newProfile(name), ...extra };
    await createProfile(p);
    return p.id;
  };

  const duplicateProfile = async (id, suffix) => {
    try {
      const src = await api.getProfile(id);
      const copy = model.newProfile(`${src.name} ${suffix}`);
      await createProfile({ ...structuredClone(src), id: copy.id, name: copy.name, keybind: null, [key]: model.withFreshIds(src[key] ?? []) });
      return copy.id;
    } catch (e) {
      fail(e);
      return null;
    }
  };

  const deleteProfile = async (id) => {
    if ((index?.profiles?.length ?? 0) <= 1) return;
    try {
      // Nothing of it is worth saving any more.
      if (profileRef.current?.id === id) autosave.current.open(null);
      await api.deleteProfile(id);
      const next = await api.getIndex();
      setIndex(next);
      histories.current.delete(id);
      if (profileRef.current?.id === id) {
        setProfile(null);
        const fallback = next.default_profile ?? next.profiles?.[0]?.id;
        if (fallback) openProfile(fallback);
      }
    } catch (e) {
      fail(e);
    }
  };

  /// Profiles were added behind the editor's back (an import): show them.
  const reloadIndex = useCallback(async () => {
    try {
      await flush();
      setIndex(await api.getIndex());
    } catch (e) {
      fail(e);
    }
  }, [flush, fail]); // eslint-disable-line react-hooks/exhaustive-deps

  const ring = profile ? ringItems(profile, path, key) ?? profile[key] : [];
  // An item is always selected while the open level has one (its settings are docked under the
  // canvas): the picked one, else the first. `setSelectedId(null)` therefore means "the first".
  // Empty cells and a folder's Back tile are no items.
  const selected = ring.find((i) => i.id === selectedId && isItem(i)) ?? ring.find(isItem) ?? null;
  const current = selected?.id ?? null;
  // Kept, so reordering doesn't move the selection to whatever is now first.
  useEffect(() => { if (current !== selectedId) setSelectedIdRaw(current); }, [current, selectedId]);
  const target = (targetId && ring.find((c) => c.id === targetId && c.kind?.type === "empty")) || null;

  return {
    model, index, profile, path, setPath, ring, selected, selectedId: current, setSelectedId,
    target, setTargetId,
    saveStatus, saveError, commit, openProfile, saveIndex, stepHistory,
    canUndo: !!profile && (saveStatus === "dirty" || history(profile.id).canUndo()),
    canRedo: !!profile && history(profile.id).canRedo(),
    addProfile, duplicateProfile, deleteProfile, reloadIndex, flush,
  };
}
