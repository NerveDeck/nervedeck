// The deck editor canvas: the open profile or folder on the 8×8 grid, drawn by
// the shared deck surface inside the overlay editor's canvas frame.
//   click a cell → select it · the Back tile or right click → go up ·
//   drag a cell → move/swap ·
//   drop a palette card on a cell → replace it
//   click an empty cell → pick it as the place to paste into
// The selected item's actions (cut, copy, paste, duplicate, open, delete) are in the canvas's
// fixed action bar; the keyboard has the same (Ctrl/⌘ X C V D, Delete).
import { useRef } from "react";
import { ClipboardPaste, Copy, CopyPlus, FolderOpen, Scissors, Trash2 } from "lucide-react";
import { profileMat } from "@/lib/kinds";
import { announce } from "@/lib/announce";
import { Breadcrumb, CanvasActions, canvasList, CanvasFrame, optionId, useDeckPreview, useEditorClipboard, useEditorKeys, useUndoToast } from "@/components/editor";
import { DeckSurface } from "@/components/DeckSurface";
import { deckPosition, TILE_INK } from "@/lib/deck";
import { strings } from "@/lib/i18n";
import { DeviceCanvas } from "@/components/DeviceCanvas";
import { opensInside, SLOT_CELLS } from "./dialSlot";
import { supportsKindAt, typeIdOf, typeInfo, useProfileTypes } from "@/lib/profileTypes";
import { isItem, pathFolders, ringItems } from "@/overlay/config/items";
import { useOverlayEditor } from "@/overlay/config/store";
import { wrapForType } from "./model";
import { clearCell, dropItem, insertItem, isEmptyCell, moveCell } from "./cells";
import { cellAhead } from "./step";

/// Margin around the scaled deck, in canvas px: clear of the action bar at the bottom.
const GRID_INSET = { top: 24, right: 24, bottom: 68, left: 24 };

export function GridCanvas({ onRefused, toolbar }) {
  const { model, profile, path, setPath, ring, selected, setSelectedId, target, setTargetId, commit, index } = useOverlayEditor();
  const frameRef = useRef(null);
  const shellRef = useRef(null);
  const listRef = useRef(null);
  const undoToast = useUndoToast();
  const key = model.itemsKey;
  const clip = useEditorClipboard(key);
  // A dial slot is a container: opened, its cells are its actions (a stack's dials, a wheel's tiles,
  // a trigger's left / press / right); closed, its tile shows its first action.
  const inSlot = pathFolders(profile, path, key).at(-1)?.kind?.type === "dial_slot";
  const slotLayout = inSlot ? pathFolders(profile, path, key).at(-1).kind.layout ?? "single" : null;
  // What the canvas shows is the host's view of this profile and the folder or slot open in it: every
  // tile final (title, icon, a dial's display). `ring` is the editor's copy, for editing only.
  const container = path.at(-1) ?? null;
  const view = useDeckPreview(profile?.id, container, TILE_INK);
  useProfileTypes();

  const selIdx = selected ? ring.indexOf(selected) : -1;
  const selType = selected?.kind?.type;
  // The bar acts on the selected item; with an empty cell picked, only Paste (into it) does.
  const onItem = !target && selIdx >= 0 && selType !== "back" && selType !== "empty";

  /// Run a grid edit: refused ones toast and change nothing; done ones select the cell they report.
  const edit = (fn, select = true) => {
    const dry = fn(structuredClone(ring));
    if (dry.error) { onRefused?.(dry.error); return; }
    let id = null;
    commit((p) => {
      const slices = ringItems(p, path, key);
      id = slices[fn(slices).idx]?.id ?? null;
    });
    if (select) setSelectedId(id);
  };

  const deviceMatrix = view?.matrix ?? [];

  const goUp = () => { if (path.length) { setPath(path.slice(0, -1)); setSelectedId(null); } };

  const onSlice = (_ring, idx) => {
    listRef.current?.focus({ preventScroll: true }); // the canvas keeps the keyboard, not the clicked cell
    const cell = ring[idx];
    if (cell?.kind?.type === "back") return goUp();
    if (isItem(cell)) setSelectedId(cell.id);
    else if (cell?.kind?.type === "empty") setTargetId(cell.id); // the item stays selected underneath
  };

  const onDropSlice = (payload, hit) => {
    const others = (index?.profiles ?? []).filter((p) => p.id !== profile.id);
    const dropped = model.itemFromPayload(payload, model.typeNames, others);
    const item = dropped && (inSlot ? dropped : wrapForType(dropped, typeIdOf(profile)));
    if (!item) return;
    if (!model.allowType(item.kind.type, path, profile)) { onRefused?.(inSlot ? "notify_kind_not_here" : "notify_folder_in_folder"); return; }
    if (inSlot ? !SLOT_CELLS[slotLayout].includes(hit.slice) : !supportsKindAt(typeIdOf(profile), hit.slice, item.kind.type)) { onRefused?.("notify_kind_not_here"); return; }
    edit((slices) => dropItem(slices, hit.slice, structuredClone(item), { isTypeCard: payload.startsWith("slice-type:") }));
  };

  const onMoveSlice = (src, dst) => {
    // A layout's controls each take their own kinds, and a slot's cells are the ones its layout uses:
    // a move must suit both cells.
    const type = typeIdOf(profile);
    const fits = (from, to) => (inSlot ? SLOT_CELLS[slotLayout].includes(to) : supportsKindAt(type, to, ring[from]?.kind?.type));
    if (!fits(src.slice, dst.slice) || !fits(dst.slice, src.slice)) { onRefused?.("notify_kind_not_here"); return; }
    edit((slices) => moveCell(slices, src.slice, dst.slice));
  };

  /// The cells an item of `type` may go in: a slot's cells, or the layout's controls that take it.
  const allowedFor = (type) => (inSlot ? (i) => SLOT_CELLS[slotLayout].includes(i) : (i) => supportsKindAt(typeIdOf(profile), i, type));
  /// Put a fresh copy of `item` in the picked empty cell, else the first one that takes it.
  const place = (item) => {
    const [copy] = model.withFreshIds([structuredClone(item)]);
    if (!model.allowType(copy.kind.type, path, profile)) { onRefused?.(inSlot ? "notify_kind_not_here" : "notify_folder_in_folder"); return; }
    const allowed = allowedFor(copy.kind.type);
    const at = target ? ring.indexOf(target) : -1;
    if (at >= 0) {
      if (!allowed(at)) { onRefused?.("notify_kind_not_here"); return; }
      edit((slices) => dropItem(slices, at, copy));
    } else {
      edit((slices) => insertItem(slices, copy, { cols: 8, rows: 8, allowed }));
    }
  };
  const duplicate = () => { if (onItem) place(selected); };
  const copy = () => { if (onItem) clip.set(selected); };
  const paste = () => { if (clip.item) place(clip.item); };
  const remove = () => {
    if (!onItem) return;
    const label = selected?.label;
    edit((slices) => clearCell(slices, selIdx), false);
    setSelectedId(null);
    undoToast(label);
  };
  const cut = () => { if (!onItem) return; clip.set(selected); remove(); };
  const openFolder = () => { setPath([...path, selected.id]); setSelectedId(null); };
  const t = strings.overlay;
  const d = strings.deck;

  /// Where cell `idx` is, in words.
  const placeOf = (idx) => {
    if (deviceMatrix.length || inSlot) return d.cell_nth.replace("{n}", idx + 1);
    const [col, row] = deckPosition(idx);
    return d.cell_at.replace("{row}", row + 1).replace("{col}", col + 1);
  };
  const current = ring.indexOf(target ?? selected);
  /// The ARIA of cell `idx` in the canvas's list of cells.
  const optionFor = (idx) => {
    const cell = ring[idx];
    const type = cell?.kind?.type ?? "empty";
    const name = type === "back" ? strings.overlay.back : type === "empty" ? d.empty_cell
      : [cell.label || strings.common.unnamed, t.type_names[type]].filter(Boolean).join(", ");
    return { id: optionId(idx), role: "option", tabIndex: -1, "aria-selected": idx === current, "aria-label": `${name}, ${placeOf(idx)}` };
  };
  /// Ctrl/⌘ arrows: the item itself goes to the next cell, or swaps with what is there.
  const move = (dir) => {
    if (!onItem) return;
    const to = cellAhead(profile, path, ring, selIdx, dir);
    if (to < 0) return;
    onMoveSlice({ slice: selIdx }, { slice: to });
    announce(t.moved_to.replace("{name}", selected.label || strings.common.unnamed).replace("{place}", placeOf(to)));
  };
  useEditorKeys({ onCopy: copy, onCut: cut, onPaste: paste, onDuplicate: duplicate, onMove: move });

  const full = !ring.some(isEmptyCell);
  const actions = (
    <CanvasActions label={t.item_actions} groups={[
      [
        { key: "cut", label: t.cut, icon: Scissors, onClick: cut, disabled: !onItem },
        { key: "copy", label: t.copy, icon: Copy, onClick: copy, disabled: !onItem },
        { key: "paste", label: t.paste, icon: ClipboardPaste, onClick: paste, disabled: !clip.item || (!target && full) },
      ],
      [{ key: "duplicate", label: t.duplicate, icon: CopyPlus, onClick: duplicate, disabled: !onItem || full }],
      [onItem && opensInside(selected) && { key: "open", label: t.open_folder, icon: FolderOpen, onClick: openFolder }],
      [{ key: "delete", label: strings.sliceConfig.delete, icon: Trash2, onClick: remove, disabled: !onItem, danger: true }],
    ]} />
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col" data-tour="editor">
      <Breadcrumb profile={profile} folders={pathFolders(profile, path, key)} onNavigate={(i) => { setPath(path.slice(0, i)); setSelectedId(null); }} hint={strings.deck.canvas_hint} actions={toolbar} />
      <CanvasFrame frameRef={frameRef} mat={profileMat(profile)}>
        <div
          ref={listRef}
          {...canvasList(d.canvas_label, current)}
          className="canvas-list absolute flex items-center justify-center rounded-2xl"
          style={GRID_INSET}
          onContextMenu={(e) => { e.preventDefault(); goUp(); }}
        >
          {!view ? null : deviceMatrix.length ? (
            // A hardware layout (keys, strip, dials) the plugin declared: keys, dial displays, dials, in the grid's look.
            <DeviceCanvas
              view={view}
              profile={profile}
              container={container}
              strip={typeInfo(typeIdOf(profile))?.strip}
              slices={ring}
              selectedSliceId={target?.id ?? selected?.id ?? null}
              colors={{}}
              onSlice={onSlice}
              onCellContextMenu={undefined}
              onDropSlice={onDropSlice}
              onMoveSlice={onMoveSlice}
              optionFor={optionFor}
            />
          ) : (
            <DeckSurface
              settings={{}}
              view={view}
              slices={ring}
              selectedSliceId={target?.id ?? selected?.id ?? null}
              onSlice={onSlice}
              onDropSlice={onDropSlice}
              onMoveSlice={onMoveSlice}
              optionFor={optionFor}
              overlayRef={shellRef}
              fitToParent
              className="flex h-full w-full items-center justify-center"
            />
          )}
        </div>
        {actions}
      </CanvasFrame>
    </div>
  );
}
