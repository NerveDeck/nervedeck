// The overlay editor: profiles in the sidebar, the
// ring canvas over the selected item's settings, the action list in the right panel.
// Owns its own store and undo history; ConfigApp routes the toolbar's
// undo/redo/save state here through `onHistory` and owns `page`. The layout
// around these parts (shared with the deck) is config/Studio.jsx.
import { useEffect } from "react";
import { Page, PageHeader, SettingsGroup } from "@/components/app-ui";
import { strings } from "@/lib/i18n";
import { OverlaySettings } from "./OverlaySettings";
import { useEditorKeys, useUndoToast } from "@/components/editor";
import { ItemConfig } from "./ItemConfig";
import { ProfileBar } from "./ProfileBar";
import { ProfileList } from "./ProfileList";
import { ProfileTransferGroup, shareProfile } from "./ProfileTransfer";
import { KeybindField } from "./ProfileProperties";
import { RingCanvas } from "./RingCanvas";
import { useOverlayEditor, useOverlayEditorState } from "./store";
import { ringItems } from "./items";

/// The overlay's global keybind (opens the profile for the focused app, else the default):
/// a group of two rows, the binding and Toggle/Hold.
function GlobalKeybindGroup() {
  const { index, saveIndex } = useOverlayEditor();
  const t = strings.overlay;
  return (
    <SettingsGroup>
      <KeybindField settings label={t.global_keybind} hint={t.global_keybind_hint}
        keybind={index?.global_keybind ?? null} onChange={(kb) => saveIndex((i) => { i.global_keybind = kb; })} />
    </SettingsGroup>
  );
}

/// The selected item's settings, under the canvas.
export function ItemDock() {
  const { selected } = useOverlayEditor();
  return (
    <div key={selected.id} className="flex min-h-0 flex-1 animate-fade-in flex-col bg-background">
      <ItemConfig item={selected} />
    </div>
  );
}

/// An empty deck cell picked as a paste target: what it is for, in the dock's place.
export function EmptyCellDock() {
  return (
    <div className="flex flex-1 animate-fade-in flex-col items-center justify-center gap-1 bg-background text-center">
      <p className="text-sm font-medium">{strings.deck.empty_cell}</p>
      <p className="text-xs text-muted-foreground">{strings.deck.empty_cell_hint}</p>
    </div>
  );
}

/// Delete removes the selected item (text fields keep their own Delete). Kept for callers
/// that only need deleting; the editors use `useEditorKeys` for the whole keyboard.
export function useDeleteKey(remove) {
  useEditorKeys({ onDelete: remove });
}

/// Arrow keys around a ring: left/right (and up/down) step to the previous/next item.
export function stepRing(ring, selectedId, dir) {
  if (!ring.length) return null;
  const i = ring.findIndex((x) => x.id === selectedId);
  const by = dir === "left" || dir === "up" ? -1 : 1;
  return ring[i < 0 ? (by > 0 ? 0 : ring.length - 1) : (i + by + ring.length) % ring.length].id;
}

/// The overlay's editor pages: the editor itself, Overlay Settings (Themes is a top-level view now), as parts
/// for the shared `Studio` layout (config/Studio.jsx), which keeps one action list
/// mounted across Overlay and Deck. The store stays alive while the other editor is
/// open; `active` says whether this one is on screen (keys, toolbar history).
export function useOverlayStudio({ active, page, onPage, onHistory, onError, overlaySettings, onOverlaySettingsChange }) {
  const store = useOverlayEditorState({ onError });
  const { stepHistory, canUndo, canRedo, saveStatus, saveError, selected, commit, path, setPath, setSelectedId, model, flush } = store;
  const profileId = store.profile?.id;

  useEffect(() => {
    if (!active) return;
    const share = profileId ? () => shareProfile("overlay", profileId, flush) : null;
    onHistory?.({ step: stepHistory, canUndo, canRedo, saveStatus, saveError, share });
  }, [active, onHistory, stepHistory, canUndo, canRedo, saveStatus, saveError, profileId, flush]);

  const undoToast = useUndoToast(stepHistory);
  useEditorKeys({
    disabled: !active || page !== "editor",
    onDelete: () => {
      if (!selected) return;
      commit((p) => { const items = ringItems(p, path, model.itemsKey); if (items) model.removeItem(items, selected.id); });
      setSelectedId(null);
      undoToast(selected.label);
    },
    onEscape: () => { if (path.length) { setPath(path.slice(0, -1)); setSelectedId(null); } },
    onEnter: () => { if (selected?.kind?.type === "folder") { setPath([...path, selected.id]); setSelectedId(null); } },
    onArrow: (dir) => setSelectedId(stepRing(store.ring ?? [], selected?.id, dir)),
  });

  return {
    store: { ...store, overlaySettings },
    sidebar: <ProfileList page={page} onPage={onPage} />,
    // A page other than the editor replaces the canvas, item dock and action list.
    page: page === "settings" ? (
        <main className="min-w-0 flex-1 overflow-hidden">
          <Page>
            <PageHeader title={strings.overlay.settings_title} description={strings.overlay.settings_description} />
            <GlobalKeybindGroup />
            <OverlaySettings value={overlaySettings} onChange={onOverlaySettingsChange} />
            <ProfileTransferGroup />
          </Page>
        </main>
      ) : null,
    canvas: <RingCanvas overlaySettings={overlaySettings} toolbar={<ProfileBar />} />,
  };
}
