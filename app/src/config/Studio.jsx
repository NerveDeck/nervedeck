// The profile editor's layout: profiles in the sidebar, the canvas (its bar holds the profile's
// settings) over the selected item's settings, the action list in the right panel. The action list's
// search and tab live here, so they survive a visit to the editor's other pages.
import { useState } from "react";
import { useConfigStore } from "./store";
import { strings } from "@/lib/i18n";
import { CanvasWithDock } from "@/components/editor";
import { WithRightPanel } from "@/components/shell";
import { ActionPalette } from "@/overlay/config/ActionPalette";
import { ItemConfig } from "@/overlay/config/ItemConfig";
import { OverlayEditorProvider, useOverlayEditor } from "@/overlay/config/store";
import { useDeckStudio } from "@/deck/config/DeckStudio";

/// The selected item's settings, under the canvas.
function ItemDock() {
  const { selected } = useOverlayEditor();
  return (
    <div key={selected.id} className="flex min-h-0 flex-1 animate-fade-in flex-col">
      <ItemConfig item={selected} />
    </div>
  );
}

/// An empty cell picked as a paste target: what it is for, in the dock's place.
function EmptyCellDock() {
  return (
    <div className="flex flex-1 animate-fade-in flex-col items-center justify-center gap-1 text-center">
      <p className="text-[15px] font-semibold">{strings.deck.empty_cell}</p>
      <p className="text-sm text-muted-foreground">{strings.deck.empty_cell_hint}</p>
    </div>
  );
}

export function Studio({ page, onPage, onHistory, onError }) {
  const { showInspector } = useConfigStore();
  const s = useDeckStudio({ active: true, page, onPage, onHistory, onError });
  const paletteFilters = useState({ search: "", tab: "key" });
  // The dock is only away while the open level has nothing in it.
  const docked = !!s.store.selected;

  return (
    <OverlayEditorProvider value={s.store}>
      {s.sidebar}
      {s.page ?? (
        <WithRightPanel show={showInspector} label={strings.actionPalette.panel_label} panel={<ActionPalette onRefused={s.onRefused} filters={paletteFilters} />}>
          <CanvasWithDock dock={!docked ? null : s.store.target ? <EmptyCellDock /> : <ItemDock />}>
            <div className="flex min-h-0 flex-1 animate-slide-in flex-col overflow-hidden">
              {s.canvas}
            </div>
          </CanvasWithDock>
        </WithRightPanel>
      )}
    </OverlayEditorProvider>
  );
}
