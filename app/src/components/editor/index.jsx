// Canvas chrome shared by the overlay and deck editors.
import { Fragment, useEffect, useReducer, useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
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
export const SELECTION_RING = { color: "var(--aqua-glow)", width: 3, offset: 3 };

/// The canvas box; `frameRef` is the box (for sizing and hit tests). `backdrop`: a CSS
/// background for the stage (the overlay's theme backdrop), else the app's dotted stage.
/// `glow`: a colour lighting the middle of the stage (the open profile's).
export function CanvasFrame({ frameRef, children, backdrop, glow }) {
  return (
    <div ref={frameRef}
      className={cn("relative mx-3 mb-3 min-h-0 flex-1 overflow-hidden rounded-2xl shadow-[inset_0_0_0_1px_rgb(0_0_0/0.06),inset_0_2px_10px_rgb(0_0_0/0.10)] dark:shadow-[inset_0_0_0_1px_rgb(255_255_255/0.05),inset_0_2px_14px_rgb(0_0_0/0.5)]",
        !backdrop && "bg-stage canvas-dots")}
      style={backdrop ? { background: backdrop } : undefined}>
      {glow && (
        <div aria-hidden className="pointer-events-none absolute inset-0 transition-[background] duration-700"
          style={{ background: `radial-gradient(circle at 50% 50%, color-mix(in oklab, ${glow} ${backdrop ? 30 : 16}%, transparent), transparent 62%)` }} />
      )}
      {backdrop && <div aria-hidden className="canvas-dots pointer-events-none absolute inset-0 opacity-60 [--foreground:#fff]" />}
      {children}
    </div>
  );
}

/// A canvas hint shown for the first few sessions only (UI_PERSONALITY_PLAN.md F13): it teaches
/// once, then gets out of the way. Hover the breadcrumb row's ⓘ to read it again.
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

/// profile › folder › folder, the canvas hint, and on the trailing side `actions` (the profile's
/// settings, ProfileBar). One row: the name truncates and the hint hides before anything wraps.
/// `onNavigate(depth)` opens that level.
export function Breadcrumb({ profile, folders, onNavigate, hint, actions }) {
  const showHint = useFirstSessionsHint("canvas");
  return (
    <div className="flex h-12 shrink-0 flex-nowrap items-center gap-x-3 px-3">
      <nav className="flex min-w-0 items-center gap-0.5" aria-label={strings.overlay.breadcrumb}>
        {[profile, ...folders].map((n, i) => (
          <span key={n.id} className="flex min-w-0 animate-slide-in items-center gap-0.5">
            {i > 0 && <ChevronRight className="size-4 shrink-0 text-muted-foreground/60" />}
            <button
              type="button"
              onClick={() => onNavigate(i)}
              className={cn("press flex min-w-0 items-center gap-2 truncate rounded-lg px-2 py-1 hover:bg-[var(--hover)]",
                i === folders.length ? "font-display text-[16px] font-semibold text-foreground" : "text-[14px] font-medium text-muted-foreground")}
            >
              {i === 0 && <ProfileTile profile={profile} className="size-[22px] rounded-[6px]" iconClassName="size-3" />}
              <span className="truncate">{(i === 0 ? n.name : n.label) || strings.common.unnamed}</span>
            </button>
          </span>
        ))}
      </nav>
      {hint && <p title={hint} className={cn("min-w-0 flex-1 basis-0 truncate text-right text-xs text-muted-foreground transition-opacity", !showHint && "sr-only")}>{hint}</p>}
      {actions && <div className="ml-auto shrink-0">{actions}</div>}
    </div>
  );
}

/// The editor's main column: `children` (breadcrumb and canvas) over `dock` (the selected item's
/// settings), which has a fixed height. Without a `dock` the canvas has the column.
export function CanvasWithDock({ dock, children }) {
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
      <div className="flex min-h-0 flex-1 flex-col overflow-hidden">{children}</div>
      {dock && <div className="flex shrink-0 flex-col overflow-hidden border-t" style={{ height: LAYOUT.dock }}>{dock}</div>}
    </div>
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

/// The selected item's actions, in one fixed bar at the bottom of the canvas (the same place on
/// the overlay and the deck). `groups`: arrays of { key, label, icon, onClick, disabled?, danger?,
/// pressed? }, drawn with a divider between groups; a falsy entry is skipped.
export function CanvasActions({ groups, label }) {
  const shown = groups.map((g) => g.filter(Boolean)).filter((g) => g.length);
  return (
    <TooltipProvider delayDuration={300}>
      <div role="toolbar" aria-label={label}
        className="absolute bottom-3 left-1/2 z-10 flex -translate-x-1/2 animate-fade-in items-center gap-0.5 rounded-full bg-popover/90 p-1 shadow-lift ring-1 ring-black/5 backdrop-blur dark:ring-white/10">
        {shown.map((group, gi) => (
          <Fragment key={gi}>
            {gi > 0 && <span aria-hidden className="mx-1 h-4 w-px bg-border" />}
            {group.map(({ key, label: text, icon: Glyph, onClick, disabled, danger, pressed }) => (
              <Tooltip key={key}>
                <TooltipTrigger asChild>
                  <button type="button" aria-label={text} aria-pressed={pressed} onClick={onClick} disabled={disabled}
                    className={cn("press flex size-8 items-center justify-center rounded-full text-foreground/80 transition-colors disabled:pointer-events-none disabled:opacity-35",
                      danger ? "hover:bg-destructive hover:text-white" : "hover:bg-primary hover:text-white",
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

const isTyping = (el) => ["input", "textarea", "select"].includes(el?.tagName?.toLowerCase()) || el?.isContentEditable;

/// The editors' keyboard (UI_PERSONALITY_PLAN.md F4–F6), outside text fields and dialogs:
///   Delete / Backspace → `onDelete` (the Mac's delete key sends Backspace)
///   Esc → `onEscape` (up a level, else clear the selection) · Enter → `onEnter` (open a folder)
///   arrows → `onArrow("left" | "right" | "up" | "down")`
///   Ctrl/⌘ C, X, V, D → `onCopy`, `onCut`, `onPaste`, `onDuplicate`
///   a letter or digit → into the palette's search, so typing finds an action · Ctrl/⌘ F → the search
export function useEditorKeys(handlers) {
  const ref = useRef(handlers);
  ref.current = handlers;
  useEffect(() => {
    const onKey = (e) => {
      if (e.defaultPrevented || isTyping(document.activeElement) || document.querySelector("[role=dialog],[role=alertdialog]")) return;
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
      if (mod || e.altKey) return;
      if (e.key === "Delete" || e.key === "Backspace") { if (h.onDelete) { e.preventDefault(); h.onDelete(); } return; }
      if (e.key === "Escape") { h.onEscape?.(); return; }
      if (e.key === "Enter" && document.activeElement === document.body) { h.onEnter?.(); return; }
      const dir = { ArrowLeft: "left", ArrowRight: "right", ArrowUp: "up", ArrowDown: "down" }[e.key];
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
