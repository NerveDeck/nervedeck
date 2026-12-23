// Canvas chrome shared by the overlay and deck editors.
import { Fragment, useEffect, useReducer, useRef, useState } from "react";
import { ChevronRight, Keyboard } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Keycaps } from "@/components/Keycaps";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { ProfileTile } from "@/components/Icon";
import { toast as sonner } from "sonner";
import { useOverlayEditor } from "@/overlay/config/store";
import { LAYOUT } from "@/components/shell";
import { strings } from "@/lib/i18n";
import { api, listen } from "@/lib/tauri";
import { onIconsReset } from "@/lib/icons";
import { cn } from "@/lib/utils";
import { IS_MAC } from "@/lib/platform.js";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";

/// An overlay canvas as a client of the host: it points at overlay profile `profileId` and gets what
/// each of its items shows (id → { icon, label, error, value? }, the host's one processed copy),
/// again whenever any of it changes. `ink`: the colour vectors are drawn in; `null` waits for it.
export function useOverlayViews(profileId, ink) {
  const [views, setViews] = useState({});
  const client = useRef(null);
  if (!client.current) client.current = `ov-${Math.random().toString(36).slice(2, 10)}`;
  const [appearance, bump] = useReducer((x) => x + 1, 0);
  useEffect(() => onIconsReset(bump), []); // the appearance changed: the vectors are drawn again
  useEffect(() => {
    if (!profileId || ink === null) return undefined;
    let live = true;
    let unlisten = null;
    listen("overlay-views", ({ payload }) => { if (live && payload?.client === client.current) setViews(payload.views ?? {}); })
      .then((f) => { if (live) unlisten = f; else f(); });
    api.overlayViewOpen(client.current, profileId, ink).then((v) => { if (live) setViews(v ?? {}); }).catch(() => {});
    return () => { live = false; unlisten?.(); };
  }, [profileId, ink, appearance]);
  useEffect(() => () => { api.overlayViewClose(client.current).catch(() => {}); }, []);
  return views;
}

/// A deck canvas as a client of the host: it points at `profileId` (and `container`, the folder or
/// dial slot open in it) and gets that page of the one processed profile set (`deck_view` in the
/// host), again whenever the profile or the state of anything in it changes. The view's tiles are
/// final (title, icon, dial, dial window, the profile `cell` each one is): the canvas only draws
/// them. Editing is separate: it saves the profile, and the new page arrives the same way.
/// `ink`: the colour vectors are drawn in (default: the app's appearance, followed when it changes).
export function useDeckPreview(profileId, container, ink) {
  const [view, setView] = useState(null);
  const [appearance, bump] = useReducer((x) => x + 1, 0);
  const client = useRef(null);
  if (!client.current) client.current = `ed-${Math.random().toString(36).slice(2, 10)}`;
  useEffect(() => onIconsReset(bump), []);
  useEffect(() => {
    if (!profileId || ink === null) { setView(null); return undefined; }
    let live = true;
    let unlisten = null;
    listen("deck-preview", ({ payload }) => { if (live && payload?.client === client.current) setView(payload.view); })
      .then((f) => { if (live) unlisten = f; else f(); });
    api.deckPreviewOpen(client.current, profileId, container ?? null, ink).then((v) => { if (live) setView(v); }).catch(() => {});
    return () => { live = false; unlisten?.(); };
  }, [profileId, container, ink, appearance]);
  useEffect(() => () => { api.deckPreviewClose(client.current).catch(() => {}); }, []);
  return view && view.profile === profileId ? view : null;
}

/// The selected item's outline, in canvas px.
export const SELECTION_RING = { color: "var(--select)", edge: "var(--select-edge)", width: 3, offset: 3 };

/// The canvas box: the open profile's desk mat (`mat`, a CSS colour), with its ring or deck lying on
/// it. `frameRef` is the box (for sizing and hit tests).
export function CanvasFrame({ frameRef, children, mat }) {
  return (
    <div ref={frameRef} style={{ "--mat": mat }}
      className="desk-mat relative mb-3 ml-1 mr-3 min-h-0 flex-1 overflow-hidden rounded-3xl transition-[background-color] duration-300">
      {children}
    </div>
  );
}

/// A hint shown for the first few sessions only: it teaches once, then gets out of the way.
const HINT_SESSIONS = 3;
export function useFirstSessionsHint(key) {
  const [show] = useState(() => {
    try {
      const k = `nervedeck.hintSeen.${key}`;
      const n = Number(localStorage.getItem(k)) || 0;
      if (!sessionStorage.getItem(k)) { sessionStorage.setItem(k, "1"); localStorage.setItem(k, String(n + 1)); }
      return n < HINT_SESSIONS;
    } catch { return true; }
  });
  return show;
}

/// The level on screen is the page's heading.
const Crumb = ({ current, children }) => (current ? <h1 className="flex min-w-0">{children}</h1> : children);

const CTRL = IS_MAC ? "⌘" : "Ctrl";
/// The editor's mouse and keyboard, behind a small keyboard button: what each key does, as keycaps.
function CanvasHelp({ mouse }) {
  const k = strings.canvasKeys;
  const rows = [
    [["←", "↑", "→", "↓"], k.step], [[CTRL, "→"], k.move], [["Enter"], k.open], [["Esc"], k.up],
    [[CTRL, "D"], k.duplicate], [[CTRL, "C"], k.copy], [[CTRL, "V"], k.paste], [[IS_MAC ? "⌫" : "Del"], k.remove], [[CTRL, "Z"], k.undo], [["A–Z"], k.find],
  ];
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="ghost" size="icon" className="size-8 shrink-0 text-muted-foreground" title={k.title} aria-label={k.title}><Keyboard /></Button>
      </PopoverTrigger>
      <PopoverContent align="start" collisionPadding={12} className="w-[340px]">
        <h2 className="text-[15px] font-semibold">{k.title}</h2>
        <dl className="mt-3 grid grid-cols-[auto_1fr] items-center gap-x-4 gap-y-2 text-sm">
          {rows.map(([keys, text]) => (
            <Fragment key={text}>
              <dt><Keycaps keys={keys} /></dt>
              <dd>{text}</dd>
            </Fragment>
          ))}
        </dl>
        <p className="mt-3 border-t pt-3 text-xs text-muted-foreground">{mouse}</p>
      </PopoverContent>
    </Popover>
  );
}

/// profile › folder › folder, the canvas's keys (`hint`: what the mouse does), and on the trailing
/// side `actions` (the profile's settings, ProfileBar). One row: the name truncates before
/// anything wraps. `onNavigate(depth)` opens that level.
export function Breadcrumb({ profile, folders, onNavigate, hint, actions }) {
  return (
    <div className="flex h-12 shrink-0 flex-nowrap items-center gap-x-3 pl-1 pr-3">
      <nav className="flex min-w-0 items-center gap-0.5" aria-label={strings.overlay.breadcrumb}>
        {[profile, ...folders].map((n, i) => (
          <span key={n.id} className="flex min-w-0 animate-slide-in items-center gap-0.5">
            {i > 0 && <ChevronRight aria-hidden className="size-4 shrink-0 text-muted-foreground" />}
            <Crumb current={i === folders.length}><button
              type="button"
              aria-current={i === folders.length ? "page" : undefined}
              onClick={() => onNavigate(i)}
              className={cn("press flex min-w-0 items-center gap-2 truncate rounded-lg px-2 py-1 hover:bg-[var(--hover)]",
                i === folders.length ? "text-[18px] font-bold text-foreground" : "text-sm font-medium text-muted-foreground")}
            >
              {i === 0 && <ProfileTile profile={profile} className="size-7 rounded-[8px]" iconClassName="size-4" />}
              <span className="truncate">{(i === 0 ? n.name : n.label) || strings.common.unnamed}</span>
            </button></Crumb>
          </span>
        ))}
      </nav>
      {hint && <CanvasHelp mouse={hint} />}
      {actions && <div className="ml-auto shrink-0">{actions}</div>}
    </div>
  );
}

/// Words lying on the desk mat: on a card of their own, so they read on every mat.
export function MatNote({ children, className }) {
  return (
    <p className={cn("pointer-events-none absolute inset-x-0 mx-auto w-fit max-w-[80%] rounded-full bg-card px-4 py-2 text-center text-sm font-medium text-foreground shadow-soft", className)}>
      {children}
    </p>
  );
}

/// The canvas as one Tab stop: a list whose current option the arrow keys move (`useEditorKeys`).
/// Spread on the element that takes the focus; its options have `id`s made by `optionId`.
export const optionId = (i) => `canvas-item-${i}`;
export function canvasList(label, activeIndex) {
  return {
    role: "listbox", tabIndex: 0, "aria-label": label, "data-canvas": "",
    "aria-activedescendant": activeIndex >= 0 ? optionId(activeIndex) : undefined,
  };
}

/// The editor's main column: `children` (breadcrumb and canvas) over `dock` (the selected item's
/// settings), which has a fixed height. Without a `dock` the canvas has the column.
export function CanvasWithDock({ dock, children }) {
  return (
    <main className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">{children}</div>
      {dock && <div className="mb-3 ml-1 mr-3 flex shrink-0 flex-col overflow-hidden rounded-2xl bg-panel shadow-soft" style={{ height: LAYOUT.dock }}>{dock}</div>}
    </main>
  );
}

/// The editors' clipboard: one item (with whatever it holds) per editor, keyed by the model's
/// items key ("items" for the overlay, "slices" for the deck: their shapes differ). It lives for
/// the session and is shared across profiles, so an item can be copied from one profile to another.
const clipboard = new Map();
const clipboardSubs = new Set();
export function useEditorClipboard(kind) {
  const [, rerender] = useReducer((x) => x + 1, 0);
  useEffect(() => {
    clipboardSubs.add(rerender);
    return () => { clipboardSubs.delete(rerender); };
  }, []);
  return {
    item: clipboard.get(kind) ?? null,
    set: (item) => { clipboard.set(kind, structuredClone(item)); clipboardSubs.forEach((f) => f()); },
  };
}

const MOD = IS_MAC ? "⌘" : "Ctrl+";
/// Shortcut labels for the canvas actions' tooltips.
export const SHORTCUTS = { cut: `${MOD}X`, copy: `${MOD}C`, paste: `${MOD}V`, duplicate: `${MOD}D`, delete: IS_MAC ? "⌫" : "Del", open: "Enter" };

/// Left and right (Home, End) go along a toolbar's buttons.
function toolbarKeys(e) {
  const all = [...e.currentTarget.querySelectorAll("button:not(:disabled)")];
  const at = all.indexOf(document.activeElement);
  const to = { ArrowLeft: at - 1, ArrowRight: at + 1, Home: 0, End: all.length - 1 }[e.key];
  if (at < 0 || to === undefined) return;
  e.preventDefault();
  all[(to + all.length) % all.length].focus();
}

/// The selected item's actions, in one fixed bar at the bottom of the canvas (the same place on
/// the overlay and the deck). `groups`: arrays of { key, label, icon, onClick, disabled?, danger?,
/// pressed? }, drawn with a divider between groups; a falsy entry is skipped.
export function CanvasActions({ groups, label }) {
  const shown = groups.map((g) => g.filter(Boolean)).filter((g) => g.length);
  return (
    <TooltipProvider delayDuration={300}>
      <div role="toolbar" aria-label={label} onKeyDown={toolbarKeys}
        className="absolute bottom-3 left-1/2 z-10 flex -translate-x-1/2 animate-fade-in items-center gap-0.5 rounded-full bg-popover/90 p-1 shadow-lift ring-1 ring-black/5 backdrop-blur dark:ring-white/10">
        {shown.map((group, gi) => (
          <Fragment key={gi}>
            {gi > 0 && <span aria-hidden className="mx-1 h-4 w-px bg-border" />}
            {group.map(({ key, label: text, icon: Glyph, onClick, disabled, danger, pressed }) => (
              <Tooltip key={key}>
                <TooltipTrigger asChild>
                  <button type="button" aria-label={text} aria-pressed={pressed} onClick={onClick} disabled={disabled}
                    className={cn("press flex size-8 items-center justify-center rounded-full text-foreground/80 outline-none transition-colors focus-visible:ring-2 focus-visible:ring-ring disabled:pointer-events-none disabled:opacity-35",
                      danger ? "hover:bg-destructive hover:text-destructive-foreground" : "hover:bg-[var(--primary-fill)] hover:text-[var(--on-fill)]",
                      pressed && "bg-primary/15 text-primary")}>
                    <Glyph className="size-4" />
                  </button>
                </TooltipTrigger>
                <TooltipContent side="top">
                  {text}{SHORTCUTS[key] && <span className="ml-2 opacity-60">{SHORTCUTS[key]}</span>}
                </TooltipContent>
              </Tooltip>
            ))}
          </Fragment>
        ))}
      </div>
    </TooltipProvider>
  );
}

/// "Removed Mute · Undo": a toast after something leaves the canvas, whose button steps the
/// editor's history back. Not kept in the notification history.
/// `stepHistory`: for callers outside the editor's provider (the studios themselves).
export function useUndoToast(stepHistoryArg) {
  const ctx = useOverlayEditor();
  const stepHistory = stepHistoryArg ?? ctx?.stepHistory;
  return (label) => sonner(strings.overlay.removed_toast.replace("{name}", label || strings.common.unnamed), {
    duration: 5000,
    action: { label: strings.overlay.undo_action, onClick: () => stepHistory?.("undo") },
  });
}

/// Whether `el` is a control in use from the keyboard: the arrows, Enter and Delete are its own then,
/// not the canvas's. One that a click left focused has no claim, so a picked action can be moved
/// about or deleted right after it was clicked in the list.
export const ownsKeys = (el) => !!el && el.tagName !== "BODY" && !el.closest("[data-canvas]") && el.matches(":focus-visible");
const onCanvas = (el) => !el || el.tagName === "BODY" || !!el.closest("[data-canvas]");

const isTyping = (el) => ["input", "textarea", "select"].includes(el?.tagName?.toLowerCase()) || el?.isContentEditable;

/// The editors' keyboard, outside text fields and dialogs. The canvas is one Tab stop
/// (`data-canvas`); the keys also work while nothing else on the page has a use for them:
///   Delete / Backspace → `onDelete` (the Mac's delete key sends Backspace)
///   Esc → `onEscape` (up a level, else clear the selection) · Enter → `onEnter` (open a folder)
///   arrows → `onArrow("left" | "right" | "up" | "down")` · Ctrl/⌘ arrows → `onMove` (the item itself)
///   Ctrl/⌘ C, X, V, D → `onCopy`, `onCut`, `onPaste`, `onDuplicate`
///   a letter or digit → into the palette's search, so typing finds an action · Ctrl/⌘ F → the search
export function useEditorKeys(handlers) {
  const ref = useRef(handlers);
  ref.current = handlers;
  useEffect(() => {
    const onKey = (e) => {
      const el = document.activeElement;
      if (e.defaultPrevented || isTyping(el) || document.querySelector("[role=dialog],[role=alertdialog]")) return;
      const h = ref.current;
      if (h.disabled) return;
      const mod = e.ctrlKey || e.metaKey;
      if (mod && !e.altKey && e.key.toLowerCase() === "f") {
        const search = document.querySelector("[data-palette] input");
        if (search) { e.preventDefault(); search.focus(); search.select(); }
        return;
      }
      // Selected page text keeps the system's copy.
      const clip = mod && !e.altKey && !e.shiftKey && !window.getSelection()?.toString()
        && { c: h.onCopy, x: h.onCut, v: h.onPaste, d: h.onDuplicate }[e.key.toLowerCase()];
      if (clip) { e.preventDefault(); clip(); return; }
      const dir = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" }[e.key];
      if (e.altKey || (dir && ownsKeys(el))) return;
      if (mod) { if (dir && h.onMove) { e.preventDefault(); h.onMove(dir); } return; }
      if (["Delete", "Backspace", "Escape", "Enter"].includes(e.key) && ownsKeys(el)) return;
      if (e.key === "Delete" || e.key === "Backspace") { if (h.onDelete) { e.preventDefault(); h.onDelete(); } return; }
      if (e.key === "Escape") { h.onEscape?.(); return; }
      if (e.key === "Enter") { if (onCanvas(el)) h.onEnter?.(); return; }
      if (dir) { if (h.onArrow) { e.preventDefault(); h.onArrow(dir); } return; }
      if (e.key.length === 1 && /[\p{L}\p{N}]/u.test(e.key)) {
        const search = document.querySelector("[data-palette] input");
        if (!search) return;
        e.preventDefault();
        search.focus();
        // Through the native setter so React's onChange sees it.
        const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
        set.call(search, e.key);
        search.dispatchEvent(new Event("input", { bubbles: true }));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
