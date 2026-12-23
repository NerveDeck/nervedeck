// The deck editor, built from the overlay editor's
// parts: profiles in the sidebar, the grid canvas over the selected item's settings,
// the action list in the right panel. (Phones have their own top-level Devices page.)
import { useEffect } from "react";
import { Settings2 } from "lucide-react";
import { Page, PageHeader } from "@/components/app-ui";
import { ProfileTransferGroup, shareProfile } from "@/overlay/config/ProfileTransfer";
import { strings } from "@/lib/i18n";
import { useEditorKeys, useUndoToast } from "@/components/editor";
import { ProfileBar } from "@/overlay/config/ProfileBar";
import { ringItems } from "@/overlay/config/items";
import { AutoOpenMeta, ProfileList } from "@/overlay/config/ProfileList";
import { useOverlayEditorState } from "@/overlay/config/store";
import { clearCell } from "./cells";
import { opensInside } from "./dialSlot";
import { GridCanvas } from "./GridCanvas";
import { cellAhead } from "./step";
import { deckApi, deckModel } from "./model";

const FOOTER = [
  ["settings", Settings2, () => strings.sidebar.deck_settings],
];
const PROFILE_FIELDS = { showLabels: true, tags: true };
const rowMeta = (p) => <AutoOpenMeta profile={p} />;

/// The deck editor's parts for the shared `Studio` layout (config/Studio.jsx); see
/// `useOverlayStudio`. `active`: the deck is the editor on screen.
export function useDeckStudio({ active, page, onPage, onHistory, onError }) {
  const store = useOverlayEditorState({ onError, api: deckApi, model: deckModel });
  const { stepHistory, canUndo, canRedo, saveStatus, saveError, selected, commit, path, setSelectedId, flush } = store;
  const profileId = store.profile?.id;
  const refuse = (key) => onError?.(strings.configApp[key] ?? key);

  useEffect(() => {
    if (!active) return;
    const share = profileId ? () => shareProfile("deck", profileId, flush) : null;
    onHistory?.({ step: stepHistory, canUndo, canRedo, saveStatus, saveError, share });
  }, [active, onHistory, stepHistory, canUndo, canRedo, saveStatus, saveError, profileId, flush]);

  const undoToast = useUndoToast(stepHistory);
  // Arrows go from cell to cell; an empty one becomes the place to add or paste into.
  const stepGrid = (dir) => {
    const ring = store.ring ?? [];
    const at = ring.findIndex((c) => c.id === (store.target ?? selected)?.id);
    const cell = ring[cellAhead(store.profile, path, ring, at, dir)];
    if (cell?.kind?.type === "empty") store.setTargetId(cell.id);
    else if (cell) setSelectedId(cell.id);
  };
  useEditorKeys({
    disabled: !active || page !== "editor",
    onDelete: () => {
      const type = selected?.kind?.type;
      if (!selected || store.target || type === "empty" || type === "back") return;
      commit((p) => {
        const slices = ringItems(p, path, "slices");
        clearCell(slices, slices.findIndex((c) => c.id === selected.id));
      });
      setSelectedId(null);
      undoToast(selected.label);
    },
    onEscape: () => { if (store.target) store.setTargetId(null); else if (path.length) { store.setPath(path.slice(0, -1)); setSelectedId(null); } },
    onEnter: () => { if (!store.target && opensInside(selected)) { store.setPath([...path, selected.id]); setSelectedId(null); } },
    onArrow: stepGrid,
  });

  return {
    store,
    sidebar: <ProfileList page={page} onPage={onPage} footer={FOOTER} rowMeta={rowMeta} sectionTitle={strings.sidebar.section_deck} deck />,
    page: page === "settings" ? (
        <main className="min-w-0 flex-1 overflow-hidden">
          <Page>
            <PageHeader title={strings.deck.settings_title} description={strings.deck.settings_description} />
            <ProfileTransferGroup />
          </Page>
        </main>
      ) : null,
    canvas: store.profile
      ? <GridCanvas onRefused={refuse} toolbar={<ProfileBar fields={PROFILE_FIELDS} />} />
      : <div className="flex flex-1 items-center justify-center text-sm text-muted-foreground">{strings.common.loading}</div>,
    onRefused: refuse,
  };
}
