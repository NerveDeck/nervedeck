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
import { DECK_COLS } from "@/lib/deck";
import { ButtonGroup, Row, Stepper } from "@/overlay/config/form";
import { neighbourIn, typeIdOf, typeInfo } from "@/lib/profileTypes";
import { isItem, pathFolders, ringItems } from "@/overlay/config/items";
import { AutoOpenMeta, ProfileList } from "@/overlay/config/ProfileList";
import { useOverlayEditor, useOverlayEditorState } from "@/overlay/config/store";
import { clearCell } from "./cells";
import { opensInside } from "./dialSlot";
import { GridCanvas } from "./GridCanvas";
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
  const { stepHistory, canUndo, canRedo, saveStatus, selected, commit, path, setSelectedId, flush } = store;
  const profileId = store.profile?.id;
  const refuse = (key) => onError?.(strings.configApp[key] ?? key);

  useEffect(() => {
    if (!active) return;
    const share = profileId ? () => shareProfile("deck", profileId, flush) : null;
    onHistory?.({ step: stepHistory, canUndo, canRedo, saveStatus, share });
  }, [active, onHistory, stepHistory, canUndo, canRedo, saveStatus, profileId, flush]);

  const undoToast = useUndoToast(stepHistory);
  // Arrows move over the 8-wide grid, or over a device layout's controls.
  const stepGrid = (dir) => {
    const ring = store.ring ?? [];
    const at = ring.findIndex((c) => c.id === selected?.id);
    const by = { left: -1, right: 1, up: -DECK_COLS, down: DECK_COLS }[dir];
    const inSlot = pathFolders(store.profile, path, "slices").at(-1)?.kind?.type === "dial_slot";
    const matrix = !inSlot && typeInfo(typeIdOf(store.profile))?.matrix;
    // On to the next item that way, over any empty cells.
    const next = (i) => (matrix ? neighbourIn(matrix, i, dir) : i + by);
    let i = next(at);
    while (i >= 0 && i < ring.length && !isItem(ring[i])) i = next(i);
    if (i >= 0 && i < ring.length) setSelectedId(ring[i].id);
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
