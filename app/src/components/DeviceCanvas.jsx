// The canvas for a hardware layout: keys, and dials, optionally with a display strip. The plugin
// only declares where they are (`ProfileType.matrix`); the host's view of the profile carries it
// (`view.matrix`) with every tile final. It is drawn as the deck grid is,
// not as a picture of the device: the key rows, the display strip's sections edge to edge across the
// keys' width (only a filled one has a plate), a row of dials under the sections. It decides nothing about what a tile or a
// dial's display shows.
//
// For a normal tile the place it is dropped and the place it is drawn are one (a key). A dial is not:
// the dial is where it is dropped and selected, and its tile is drawn in the display above it.
//
// Empty slots and selection are the grid's. A filled key or strip section is the picture the plugin
// draws for its device (`deck_preview_art`, black where the device's screen is), so the canvas and
// the hardware match. Until it arrives, or when the plugin
// isn't running, the tile is drawn here instead.
//
// Sizes are the deck grid's design units (a key is 46), laid out at the scale that fits the space.
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Disc3 } from "lucide-react";
import { DECK_RING, DeckCell, dragKey, RING_SHADOW } from "@/components/DeckSurface";
import { SELECTION_RING } from "@/components/editor";
import { IconImage } from "@/components/IconImage";
import { DECK_COLS, TILE_INK } from "@/lib/deck";
import { api } from "@/lib/tauri";
import { titleFontSize } from "@/lib/titleFit";

const KEY = 46;
const GAP = 10;
const INNER = 16; // the deck's body around its keys

/// Where everything of a layout's `matrix` is, in design units: its rows from the top, each centred;
/// a strip row edge to edge across the layout, split among its sections, with each section's dial
/// centred under it. The strip's height follows the size the plugin declared (`size`, in the
/// device's px), 2:1 sections without one. `i` counts keys, sections and dials each in reading order.
export function deviceLayout(matrix, size = null) {
  const at = (i) => i * (KEY + GAP);
  const w = at(Math.max(1, ...matrix.filter((r) => !r.includes("strip")).map((r) => r.length))) - GAP;
  const out = { w, h: 0, keys: [], strips: [], sections: [], knobs: [] };
  let y = 0;
  for (const row of matrix) {
    const n = row.filter((c) => c === "strip").length;
    if (n) {
      const h = size?.w && size?.h ? (w * size.h) / size.w : w / n / 2;
      out.strips.push({ x: 0, y, w, h });
      for (let i = 0; i < n; i++) out.sections.push({ i: out.sections.length, x: (i * w) / n, y, w: w / n, h });
      y += h + GAP;
      continue;
    }
    const left = (w - (at(row.length) - GAP)) / 2;
    row.forEach((control, col) => {
      const x = left + at(col);
      if (control === "key") out.keys.push({ i: out.keys.length, x, y, w: KEY, h: KEY });
      if (control === "dial") {
        const i = out.knobs.length;
        const over = out.sections[i];
        const d = over ? Math.min(KEY, over.w) : KEY;
        out.knobs.push({ i, x: over ? over.x + (over.w - d) / 2 : x, y, w: d, h: d });
      }
    });
    y += KEY + GAP;
  }
  out.h = Math.max(0, y - GAP);
  return out;
}

const px = (n, u) => Math.max(1, Math.round(n * u));

/// A dial's display section: what the host says it shows. A single or a stack has its current
/// action (icon over title, dots for a stack); a wheel or a trigger its actions in a row, the one a
/// press runs in the middle and bigger. Everything is sized to stay inside the section.
function DialDisplay({ tile, width, height, selectedStyle, selected, ...rest }) {
  const d = tile.dial;
  const row = d.items?.length > 0;
  const dots = !row && d.count > 1;
  const icon = (ic, size, opacity = 1) => (ic && typeof ic === "object"
    ? <IconImage icon={ic} style={{ width: size, height: size, opacity, flexShrink: 0 }} />
    : null);
  const titleBase = height * 0.18;
  const title = (text, room = width * 0.88) => (text ? (
    <span className="deck-mica-cell-label" style={{ fontSize: titleFontSize(text, titleBase, room - text.length * 0.2, "600 {size} system-ui, sans-serif"), lineHeight: `${titleBase * 1.15}px`, flexShrink: 0 }}>{text}</span>
  ) : null);
  const column = { display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center", minWidth: 0 };
  const dot = Math.max(3, Math.round(height * 0.07));
  return (
    <div
      {...rest}
      className="deck-mica-cell"
      data-empty="false"
      style={{ width, height, boxSizing: "border-box", padding: `${Math.round(height * 0.06)}px ${Math.round(height * 0.06)}px ${dots ? dot * 2 : Math.round(height * 0.06)}px`, display: "flex", flexDirection: row ? "row" : "column", alignItems: "center", justifyContent: "center", gap: 2, ...(selected ? selectedStyle : {}) }}
    >
      {row ? (
        d.items.map((it, i) => {
          const centre = d.focus?.includes(i);
          return (
            <div key={i} style={{ ...column, flex: centre ? "2 1 0" : "1 1 0" }}>
              {icon(it?.icon, Math.round(Math.min(height * (centre ? 0.45 : 0.3), width * (centre ? 0.4 : 0.2))), centre ? 1 : 0.55)}
              {centre && title(it?.title, width * 0.46)}
            </div>
          );
        })
      ) : (
        <>
          {icon(tile.icon, Math.round(height * 0.5))}
          {title(tile.title)}
          {dots && (
            <span aria-hidden="true" style={{ position: "absolute", left: 0, right: 0, bottom: Math.round(dot * 0.6), display: "flex", justifyContent: "center", gap: dot }}>
              {Array.from({ length: d.count }, (_, k) => (
                <span key={k} style={{ width: dot, height: dot, borderRadius: "50%", background: k === d.index ? "var(--aqua)" : "color-mix(in oklab, var(--foreground) 22%, transparent)" }} />
              ))}
            </span>
          )}
        </>
      )}
    </div>
  );
}

/// The plugin's pictures of `profile` / `container`, by `region:index`; null without them. Asked
/// again whenever the host's view changes (an edit, a live value).
function usePluginArt(profile, container, view) {
  const [art, setArt] = useState(null);
  const of = `${profile?.id}:${container ?? ""}`;
  useEffect(() => {
    if (!profile) return undefined;
    let live = true;
    api.deckPreviewArt(profile, container)
      .then((a) => { if (live) setArt(a?.images?.length ? { of, by: new Map(a.images.map((i) => [`${i.region}:${i.index}`, `data:image/png;base64,${i.png}`])) } : null); })
      .catch(() => { if (live) setArt(null); });
    return () => { live = false; };
  }, [view, of]); // eslint-disable-line react-hooks/exhaustive-deps
  return art?.of === of ? art.by : null;
}

export function DeviceCanvas({ view, profile, container = null, strip, slices = [], selectedSliceId, colors, readOnly = false, onSlice, onCellContextMenu, onMoveSlice, onDropSlice, optionFor }) {
  const matrix = view?.matrix ?? [];
  // The host's tiles by the cell of the profile they are.
  const byCell = useMemo(() => new Map((view?.tiles ?? []).map((t) => [t.cell ?? t.row * DECK_COLS + t.col, t])), [view]);
  const art = usePluginArt(profile, container, view);
  const boxRef = useRef(null);
  const [u, setU] = useState(1);
  const [over, setOver] = useState(-1);
  const lay = deviceLayout(matrix, strip);
  // The profile's item of key / dial `i`: the keys first, then the dials.
  const dialItem = (i) => lay.keys.length + i;

  // Fit the whole layout to the space it has, at most three times its design size (as the grid does).
  useLayoutEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    const measure = () => {
      if (!el.clientWidth || !el.clientHeight) return;
      setU(Math.max(0.1, Math.min(3, el.clientWidth / (lay.w + 2 * INNER), el.clientHeight / (lay.h + 2 * INNER))));
    };
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [lay.w, lay.h]);

  const handlers = (idx) => ({
    onDragOver: (ev) => {
      const t = ev.dataTransfer.types;
      if (!t.includes("slice-move") && !t.includes("slice-kind")) return;
      ev.preventDefault();
      ev.dataTransfer.dropEffect = t.includes("slice-move") ? "move" : "copy";
      setOver(idx);
    },
    onDragLeave: () => setOver((cur) => (cur === idx ? -1 : cur)),
    onDrop: (ev) => {
      ev.preventDefault();
      setOver(-1);
      const move = ev.dataTransfer.getData("slice-move");
      const kind = ev.dataTransfer.getData("slice-kind");
      if (move) onMoveSlice?.(JSON.parse(move), { ring: 0, slice: idx });
      else if (kind) onDropSlice?.(kind, { ring: 0, slice: idx });
    },
  });
  const dragStart = (idx) => (ev) => {
    ev.dataTransfer.setData("slice-move", JSON.stringify({ ring: 0, slice: idx }));
    ev.dataTransfer.effectAllowed = "move";
    dragKey(ev);
  };
  const selectedStyle = DECK_RING;
  const select = (idx) => (readOnly ? {} : {
    onClick: () => onSlice?.(0, idx),
    onContextMenu: (ev) => { ev.preventDefault(); onCellContextMenu?.(0, idx, ev.clientX, ev.clientY); },
  });
  const at = (r) => ({ position: "absolute", left: r.x * u, top: r.y * u, width: px(r.w, u), height: px(r.h, u) });
  const filledAt = (idx) => { const t = byCell.get(idx); return t && t.kind !== "empty" ? t : null; };
  // The cell's own id in the profile: the editor's selection is by it.
  const sliceIdAt = (idx) => slices?.[idx]?.id ?? byCell.get(idx)?.id;
  const isSel = (idx) => selectedSliceId != null && sliceIdAt(idx) === selectedSliceId;

  const tile = (idx, r, picture, { isDropTarget = false, bare = false } = {}) => {
    const ring = !bare && isSel(idx);
    const t = filledAt(idx);
    const common = { draggable: !readOnly, onDragStart: readOnly ? undefined : dragStart(idx), onDragEnd: () => setOver(-1), ...select(idx) };
    // A dial's display is a picture of the dial below it, which is the list's own item.
    const a11y = bare ? { "aria-hidden": true, tabIndex: -1 } : optionFor?.(idx);
    // The plugin's own picture of it, in the cell's frame.
    if (t && picture) {
      return (
        <div className="deck-mica-cell" data-empty="false" style={{ width: px(r.w, u), height: px(r.h, u), ...(isDropTarget ? { boxShadow: RING_SHADOW } : ring ? selectedStyle : {}) }} {...a11y} {...common}>
          <img src={picture} alt={t.title ?? ""} draggable={false} style={{ width: "100%", height: "100%", display: "block" }} />
        </div>
      );
    }
    // A dial's display is drawn from what the host says it shows (its action, or its wheel's actions).
    if (t?.kind === "dial_slot" && t.dial) return <DialDisplay tile={t} width={px(r.w, u)} height={px(r.h, u)} selectedStyle={selectedStyle} selected={ring} {...a11y} {...common} />;
    return (
      <DeckCell
        tile={t} size={px(r.w, u)} height={px(r.h, u)}
        colors={colors} selectedStyle={selectedStyle} selected={ring} isDropTarget={isDropTarget} a11y={a11y}
        {...common}
      />
    );
  };
  const ringAt = (idx) => (over === idx ? { boxShadow: RING_SHADOW } : isSel(idx) ? selectedStyle : {});
  // A strip section's ring is drawn inside it, over its picture: it never reaches its neighbour.
  const stripMark = (idx) => (isSel(idx) ? <div aria-hidden="true" style={{ position: "absolute", inset: 0, boxShadow: `inset 0 0 0 2.5px ${SELECTION_RING.color}`, pointerEvents: "none" }} /> : null);

  return (
    <div ref={boxRef} className="deck-mica-shell flex h-full w-full select-none items-center justify-center" style={{ padding: 0, ["--deck-text"]: TILE_INK }}>
      <div className="deck-mica-frame" style={{ flex: "0 0 auto" }}>
        <div style={{ padding: Math.round(INNER * u) }}>
          <div style={{ position: "relative", width: px(lay.w, u), height: px(lay.h, u) }}>
            {lay.keys.map((r) => {
              const idx = r.i;
              return (
                <div key={`k${r.i}`} data-cell-idx={idx} data-deck-interactive="true" style={at(r)} {...(readOnly ? {} : handlers(idx))}>
                  {tile(idx, r, art?.get(`keys:${r.i}`), { isDropTarget: over === idx })}
                </div>
              );
            })}
            {/* One screen with one border; its sections have none of their own. */}
            {lay.strips.map((r) => <div key={r.y} aria-hidden="true" className="deck-strip-frame" style={at(r)} />)}
            {lay.sections.map((r) => {
              const idx = dialItem(r.i);
              const place = { position: "absolute", left: r.x * u, top: r.y * u, width: r.w * u, height: r.h * u };
              const size = { x: r.x, y: r.y, w: r.w, h: r.h };
              // The dial's display: its tile is drawn here (an empty one as an empty cell); the dial
              // below is where it is dropped.
              return (
                <div key={`s${r.i}`} data-cell-idx={idx} data-deck-interactive="true" className="deck-strip" style={place}>
                  {filledAt(idx)
                    ? tile(idx, size, art?.get(`dials:${r.i}`), { bare: true })
                    : <div className="deck-mica-cell" data-empty="true" {...select(idx)} />}
                  {stripMark(idx)}
                </div>
              );
            })}
            {lay.knobs.map((r) => {
              const idx = dialItem(r.i);
              return (
                <div
                  key={`d${r.i}`}
                  data-deck-interactive="true"
                  className="deck-mica-cell deck-knob"
                  data-empty="false"
                  style={{ ...at(r), borderRadius: "50%", display: "flex", alignItems: "center", justifyContent: "center", color: "var(--muted-foreground)", ...ringAt(idx) }}
                  {...optionFor?.(idx)}
                  {...select(idx)}
                  {...(readOnly ? {} : handlers(idx))}
                >
                  <Disc3 style={{ width: px(r.w * 0.5, u), height: px(r.h * 0.5, u) }} strokeWidth={1.5} aria-hidden="true" />
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </div>
  );
}
