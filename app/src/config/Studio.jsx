// The Overlay and Deck editors in one layout: profiles in the sidebar, the canvas (its bar holds
// the profile's settings) over the selected item's settings, the action list in the right panel.
// Both editors' stores stay alive while either is open, and switching between them swaps only the
// canvas, the item dock and the sidebar list. The action list stays mounted (it reads the active
// editor through the shared OverlayEditorProvider). Its search and tab live here, so
// they also survive a visit to an editor's other pages.
import { Fragment, useState } from "react";
import { useConfigStore } from "./store";
import { strings } from "@/lib/i18n";
import { CanvasWithDock } from "@/components/editor";
import { WithRightPanel } from "@/components/shell";
import { ActionPalette } from "@/overlay/config/ActionPalette";
import { EmptyCellDock, ItemDock, useOverlayStudio } from "@/overlay/config/OverlayStudio";
import { OverlayEditorProvider } from "@/overlay/config/store";
import { useDeckStudio } from "@/deck/config/DeckStudio";

/// `kind`: "overlay" | "deck", the editor on screen. Each editor owns its own page.
export function Studio({ kind, overlayPage, onOverlayPage, deckPage, onDeckPage, onHistory, onError, overlaySettings, onOverlaySettingsChange }) {
  const { showInspector } = useConfigStore();
  const overlay = useOverlayStudio({ active: kind === "overlay", page: overlayPage, onPage: onOverlayPage, onHistory, onError, overlaySettings, onOverlaySettingsChange });
  const deck = useDeckStudio({ active: kind === "deck", page: deckPage, onPage: onDeckPage, onHistory, onError });
  const s = kind === "overlay" ? overlay : deck;
  const paletteFilters = useState({ search: "", tab: "key" });
  // The dock is only away while the open level has nothing in it.
  const docked = !!s.store.selected;

  return (
    <OverlayEditorProvider value={s.store}>
      {/* Keyed so each editor's list keeps its own state (renaming, menus). */}
      <Fragment key={`list:${kind}`}>{s.sidebar}</Fragment>
      {s.page ? (
        <Fragment key={`page:${kind}`}>{s.page}</Fragment>
      ) : (
        <WithRightPanel show={showInspector} label={strings.actionPalette.panel_label} panel={<ActionPalette onRefused={s.onRefused} filters={paletteFilters} />}>
          <CanvasWithDock dock={!docked ? null : s.store.target ? <EmptyCellDock /> : <ItemDock />}>
            <div key={kind} className="flex min-h-0 flex-1 animate-slide-in flex-col overflow-hidden"
              style={{ "--slide-from": kind === "deck" ? "18px" : "-18px" }}>
              {s.canvas}
            </div>
          </CanvasWithDock>
        </WithRightPanel>
      )}
    </OverlayEditorProvider>
  );
}
