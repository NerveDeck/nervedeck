import { useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DECK_COLS, TILE_INK } from "@/lib/deck";
import { IconImage } from "@/components/IconImage";
import { strings } from "@/lib/i18n";
import { typeBadgeBody } from "@/lib/typeBadge";
import { SELECTION_RING } from "@/components/editor";
import { titleFontSize } from "@/lib/titleFit";

const TITLE_FAMILY = '-apple-system, BlinkMacSystemFont, "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif';

// A deck cell's selection: a thin line, enough to say which (cells sit close together).
export const DECK_RING = { outline: `1.5px solid ${SELECTION_RING.color}`, outlineOffset: 1 };
// Drag-drop-target highlight.
export const RING_SHADOW = "0 0 0 2px var(--foreground), 0 0 0 5px color-mix(in srgb, var(--foreground) 38%, transparent)";

/// One tile of the host's view (`nervedeck_core::deck_view::Tile`): drawn as it comes. Its title is
/// already empty when it is not to show, its icon is the processed image, its badge the host's.
export function DeckCell({
  tile, size, width = size, height = size, colors, selected = false, selectedStyle = null, isDropTarget = false, radius = null,
  onClick, onContextMenu, onPointerDown, onPointerUp, onPointerCancel,
  draggable = false, onDragStart, onDragEnd, onDragOver, onDragLeave, onDrop,
}) {
  const isEmpty = !tile || tile.kind === "empty";
  const hasError = !isEmpty && !!tile.error;
  const badge = isEmpty ? null : tile.badge ?? null;
  const isBack = !isEmpty && tile.kind === "back";
  // Same ring as the selection border below — painted while a drag (move or
  // new-action drop) is hovering directly over this cell. This is the ONLY
  // state-driven visual change a cell ever gets — no hover effects, no
  // per-slice background tinting; just a plain bordered box.
  const ringStyle = isDropTarget ? { boxShadow: RING_SHADOW } : selected ? selectedStyle : null;

  if (isEmpty) {
    return (
      <div
        className="deck-mica-cell"
        data-empty="true"
        data-deck-interactive="true"
        style={{ width, height, ...(radius ? { borderRadius: radius } : {}), ...(ringStyle ?? {}) }}
        onClick={onClick}
        onContextMenu={onContextMenu}
        onDragOver={onDragOver}
        onDragLeave={onDragLeave}
        onDrop={onDrop}
      />
    );
  }

  // A cell need not be square (a dial's display section): what is inside fits its shorter side.
  const unit = Math.min(width, height);
  const label = tile.title ?? "";
  const showTitle = !!label;
  // `tile.icon` is the host's processed image (lib/iconImage.js), already drawn in this surface's ink.
  const icon = tile.icon && typeof tile.icon === "object" ? tile.icon : null;
  const hasIcon = !!icon;
  const withLabel = hasIcon && showTitle;
  // Images bring their own background: with no title they fill the whole cell (its shape crops them).
  const fullBleed = !!icon?.image && !withLabel;
  // One size with or without a title: a title only moves the icon up.
  const iconSize = unit * 0.52;
  const labelBase = 10 * (unit / 46);
  // The label's letter spacing (0.2px a character) is outside what the canvas measures.
  const labelFs = titleFontSize(label.toUpperCase(), labelBase, width - unit * 0.14 - label.length * 0.2, `700 {size} ${TITLE_FAMILY}`);

  return (
    <Button
      type="button"
      variant="ghost"
      className={"deck-mica-cell h-auto w-auto p-0 hover:bg-transparent hover:text-inherit hover:border-transparent"}
      data-empty="false"
      data-deck-interactive="true"
      draggable={draggable}
      style={{
        width,
        height,
        display: "flex",
        overflow: "hidden",
        flexDirection: "column",
        alignItems: "center",
        justifyContent: "center",
        touchAction: "none",
        ...(radius ? { borderRadius: radius } : {}),
        ...(ringStyle ?? {}),
      }}
      onClick={onClick}
      onContextMenu={onContextMenu}
      onPointerDown={onPointerDown}
      onPointerUp={onPointerUp}
      onPointerCancel={onPointerCancel}
      onDragStart={onDragStart}
      onDragEnd={onDragEnd}
      onDragOver={onDragOver}
      onDragLeave={onDragLeave}
      onDrop={onDrop}
    >
      {hasIcon && (
        <IconImage
          icon={icon}
          fit={fullBleed ? "cover" : "contain"}
          style={{
            width: fullBleed ? "100%" : iconSize, height: fullBleed ? "100%" : iconSize, flexShrink: 0,
            marginBottom: withLabel ? unit * 0.02 : 0,
          }}
        />
      )}
      {showTitle && (
        <span
          className="deck-mica-cell-label"
          style={{
            fontSize: labelFs, fontFamily: TITLE_FAMILY, fontWeight: 700,
            // The line keeps its height as the font shrinks, so the icon never moves with it.
            textTransform: "uppercase", lineHeight: `${labelBase * 1.15}px`, textAlign: "center",
            maxWidth: "100%", overflow: "hidden",
            whiteSpace: "nowrap", padding: "0 2px", flexShrink: 0,
          }}
        >
          {label}
        </span>
      )}
      {badge && (
        <svg
          aria-hidden="true"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2.25}
          strokeLinecap="round"
          strokeLinejoin="round"
          style={{
            position: "absolute", top: unit * 0.07, right: unit * 0.07,
            width: Math.max(10, unit * 0.22), height: Math.max(10, unit * 0.22),
            opacity: 0.8,
            // Over a full-bleed image the glyph gets a plate so it stays readable.
            ...(fullBleed ? {
              padding: 1.5, borderRadius: 4, boxSizing: "content-box", opacity: 1,
              background: "color-mix(in srgb, #000 70%, transparent)",
            } : {}),
          }}
          dangerouslySetInnerHTML={{ __html: typeBadgeBody(badge) }}
        />
      )}
      {isBack && (
        <span
          aria-hidden="true"
          title={strings.sliceConfig.back_locked_title}
          style={{
            position: "absolute", top: unit * 0.05, right: unit * 0.05,
            fontSize: Math.max(10, unit * 0.22), lineHeight: 1,
          }}
        >
          🔒
        </span>
      )}
      {hasError && (
        <div
          style={{
            position: "absolute", top: unit * 0.18, right: unit * 0.18,
            width: Math.round(16 * (unit / 46)), height: Math.round(16 * (unit / 46)),
            borderRadius: "50%", border: "1.5px solid #000000", backgroundColor: "#fff",
            display: "flex", alignItems: "center", justifyContent: "center",
          }}
        >
          <span style={{ color: colors.error ?? "#FF6B6B", fontWeight: "bold", fontSize: Math.round(12 * (unit / 46)), lineHeight: 1 }}>!</span>
        </div>
      )}
    </Button>
  );
}

/// The deck grid, drawn from the host's view of a profile (`view.tiles`, `view.cols` × `view.rows`).
/// A tile sits where the host put it and is drawn as it is; nothing here decides what a cell shows.
/// `slices`: the profile's cells (the editor's copy), only for the selection's ids; it never
/// decides what is drawn.
export function DeckSurface({
  settings,
  view,
  slices = [],
  selectedSliceId = null,
  onSlice,
  onHubClick,
  onSlicePress,
  onSliceRelease,
  onCellPointerDown,
  onCellPointerUp,
  onCellPointerCancel,
  onCellContextMenu,
  onMoveSlice,
  onDropSlice,
  onTouchStart,
  onTouchEnd,
  fitToParent = false,
  hideFrame = false,
  className,
  style,
  overlayRef,
}) {
  const pressRef = useRef(null);
  const shellRef = useRef(null);
  const contentRef = useRef(null);
  const [fitScale, setFitScale] = useState(1);
  // The cell currently highlighted as the drag/drop target.
  const [dragOverCells, setDragOverCells] = useState([]);
  // dragleave's `relatedTarget` (used to tell "left for a child of this same
  // cell" apart from "left the cell entirely") isn't reliably populated in
  // every Chromium/WebView2 embedding, so instead of trusting it we debounce:
  // dragleave schedules a clear a tick later, and any dragover (including one
  // that immediately re-fires because the pointer only crossed onto a child
  // element like the icon or label) cancels it first.
  const dragClearTimerRef = useRef(null);
  const cancelDragOverClear = () => {
    if (dragClearTimerRef.current != null) {
      clearTimeout(dragClearTimerRef.current);
      dragClearTimerRef.current = null;
    }
  };
  const scheduleDragOverClear = (sliceIdx) => {
    cancelDragOverClear();
    dragClearTimerRef.current = setTimeout(() => {
      dragClearTimerRef.current = null;
      setDragOverCells((cur) => (sliceIdx == null || cur.includes(sliceIdx) ? [] : cur));
    }, 40);
  };
  useEffect(() => () => cancelDragOverClear(), []);
  const colors = settings?.colors ?? {};
  const tiles = view?.tiles ?? [];
  const contentGridCols = Math.max(1, view?.cols ?? 8);
  const contentGridRows = Math.max(1, view?.rows ?? 8);
  const outerGridCols = contentGridCols;
  const outerGridRows = contentGridRows;
  // A tile's cell in the profile's 8-wide grid (the host says; a view without it is the grid itself).
  const cellOf = (t) => t.cell ?? t.row * DECK_COLS + t.col;
  const byCell = useMemo(() => new Map(tiles.map((t) => [cellOf(t), t])), [tiles]);
  // Base sizes (46 px keys, 10 px gaps, 18 px inner padding). Fitted to a parent, they are
  // multiplied by `fitScale` and laid out at that size, never drawn small and stretched with a
  // CSS transform: a stretched layer goes soft in the webview as soon as something in it
  // animates (the hover lift), which blurred the whole deck editor.
  const k = fitToParent ? fitScale : 1;
  const CELL_GAP = Math.max(2, Math.round(10 * k));
  const cellSize = Math.max(8, Math.floor(46 * k));
  const innerPad = hideFrame ? 0 : Math.round(18 * k);
  const FRAME_PAD = hideFrame ? 0 : 32; // .deck-mica-frame's own padding, 16 px a side (not scaled)
  // At scale 1, for the fit below.
  const baseWidth = outerGridCols * 46 + Math.max(0, outerGridCols - 1) * 10 + (hideFrame ? 0 : 36);
  const baseHeight = outerGridRows * 46 + Math.max(0, outerGridRows - 1) * 10 + (hideFrame ? 0 : 36);

  useEffect(() => {
    if (!fitToParent || !shellRef.current) { setFitScale(1); return; }
    const update = () => {
      const el = shellRef.current;
      if (!el) return;
      const availW = el.clientWidth;
      const availH = el.clientHeight;
      if (!availW || !availH) return;
      setFitScale(Math.max(0.1, Math.min(3, (availW - FRAME_PAD) / baseWidth, (availH - FRAME_PAD) / baseHeight)));
    };
    update();
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(update) : null;
    if (ro) ro.observe(shellRef.current);
    else window.addEventListener("resize", update);
    return () => {
      if (ro) ro.disconnect();
      else window.removeEventListener("resize", update);
    };
  }, [fitToParent, baseWidth, baseHeight, FRAME_PAD]);

  // A key is pressed on pointer down and released on pointer up: the plugin hears `keyDown` and `keyUp`.
  const handlePress = (sliceIdx, ev) => {
    if (!onSlicePress || byCell.get(sliceIdx)?.kind !== "key") return;
    pressRef.current = { sliceIdx, pointerId: ev.pointerId };
    try { ev.currentTarget.setPointerCapture(ev.pointerId); } catch {}
    onSlicePress(0, sliceIdx);
  };
  const handleRelease = (sliceIdx, ev) => {
    const p = pressRef.current;
    if (!p || p.sliceIdx !== sliceIdx || p.pointerId !== ev.pointerId) return;
    pressRef.current = null;
    try { ev.currentTarget.releasePointerCapture(ev.pointerId); } catch {}
    onSliceRelease?.(0, sliceIdx);
  };

  const dragOverCellSet = useMemo(() => new Set(dragOverCells), [dragOverCells]);
  const selectedStyle = DECK_RING;
  // The cell's own id in the profile (the editor's selection is by it).
  const sliceIdAt = (idx) => slices?.[idx]?.id ?? byCell.get(idx)?.id;
  const isSelectedAt = (idx) => selectedSliceId != null && sliceIdAt(idx) === selectedSliceId;

  const makeDropHandlers = (sliceIdx) => ({
    onDragOver: (ev) => {
      const hasSliceMove = ev.dataTransfer.types.includes("slice-move");
      const hasSliceKind = ev.dataTransfer.types.includes("slice-kind");
      if (!hasSliceMove && !hasSliceKind) return;
      ev.preventDefault();
      ev.dataTransfer.dropEffect = hasSliceMove ? "move" : "copy";
      cancelDragOverClear();
      setDragOverCells((cur) => (cur.length === 1 && cur[0] === sliceIdx ? cur : [sliceIdx]));
    },
    onDragLeave: () => {
      // Debounced instead of clearing immediately: dragleave also fires when
      // the pointer merely crosses onto a CHILD element (icon, label
      // thumb/track, …) inside this same cell, not just when it truly exits
      // — the very next onDragOver (from that same cell, bubbling) cancels
      // this before the timeout runs, so a real exit is the only case that
      // actually clears it.
      scheduleDragOverClear(sliceIdx);
    },
    onDrop: (ev) => {
      const moveData = ev.dataTransfer.getData("slice-move");
      const kind = ev.dataTransfer.getData("slice-kind");
      cancelDragOverClear();
      setDragOverCells([]);
      if (!moveData && !kind) return;
      ev.preventDefault();
      if (moveData) {
        let parsedMove = null;
        try { parsedMove = JSON.parse(moveData); } catch {}
        onMoveSlice?.(parsedMove ?? JSON.parse(moveData), { ring: 0, slice: sliceIdx });
      } else if (kind) {
        onDropSlice?.(kind, { ring: 0, slice: sliceIdx });
      }
    },
  });

  const makeDragHandlers = (sliceIdx) => ({
    onDragStart: (ev) => {
      ev.dataTransfer.setData("slice-move", JSON.stringify({ ring: 0, slice: sliceIdx }));
      ev.dataTransfer.effectAllowed = "move";
      const ghost = document.createElement("canvas");
      ghost.width = ghost.height = 1;
      document.body.appendChild(ghost);
      ev.dataTransfer.setDragImage(ghost, 0, 0);
      requestAnimationFrame(() => ghost.remove());
    },
    onDragEnd: () => {
      cancelDragOverClear();
      setDragOverCells([]);
    },
  });

  const cells = [];
  for (const tile of tiles) {
    const origIdx = cellOf(tile);
    const gridColumn = tile.col + 1;
    const gridRow = tile.row + 1;
    const dropHandlers = makeDropHandlers(origIdx);


    const filled = tile.kind !== "empty";
    const dragHandlers = !filled || !onMoveSlice ? {} : makeDragHandlers(origIdx);
    cells.push(
      <div key={tile.id} data-cell-idx={origIdx}
        style={{ gridColumn, gridRow }}>
        <DeckCell
          tile={tile}
          size={cellSize}
          colors={colors}
          selectedStyle={selectedStyle}
          selected={isSelectedAt(origIdx)}
          isDropTarget={dragOverCellSet.has(origIdx)}
          onClick={() => onSlice?.(0, origIdx)}
          onContextMenu={(ev) => {
            ev.preventDefault();
            onCellContextMenu?.(0, origIdx, ev.clientX, ev.clientY);
          }}
          onPointerDown={(ev) => {
            onCellPointerDown?.(origIdx, ev);
            handlePress(origIdx, ev);
          }}
          onPointerUp={(ev) => {
            onCellPointerUp?.(origIdx, ev);
            handleRelease(origIdx, ev);
          }}
          onPointerCancel={(ev) => {
            onCellPointerCancel?.(origIdx, ev);
            handleRelease(origIdx, ev);
          }}
          draggable={filled && !!onMoveSlice}
          {...dragHandlers}
          {...dropHandlers}
        />
      </div>
    );
  }

  return (
    <div
      ref={(el) => {
        shellRef.current = el;
        if (overlayRef) overlayRef.current = el;
      }}
      className={"deck-mica-shell" + (className ? ` ${className}` : "")}
      onTouchStart={onTouchStart}
      onTouchEnd={onTouchEnd}
      onClick={(ev) => {
        if (ev.target?.closest?.("[data-deck-interactive='true']")) return;
        onHubClick?.();
      }}
      style={{
        ["--deck-text"]: settings?.colors?.label ?? TILE_INK,
        ...(fitToParent ? { padding: 0 } : {}),
        ...style,
      }}
    >
      <div ref={contentRef} style={fitToParent ? { flex: "0 0 auto" } : undefined}>
        <div className={hideFrame ? undefined : "deck-mica-frame"} style={{ width: "fit-content" }}>
          <div className="inline-block" data-deck-drag-surface="true" style={{ padding: innerPad }}>
          <div
            className="deck-mica-grid"
            style={{
              gridTemplateColumns: `repeat(${outerGridCols}, ${cellSize}px)`,
              gridTemplateRows: `repeat(${outerGridRows}, ${cellSize}px)`,
              ["--deck-grid-gap"]: `${CELL_GAP}px`,
            }}
          >
            {cells}
          </div>
        </div>
      </div>
      </div>
    </div>
  );
}
