import { Check, Disc3, Grid2x2, Palette, PanelLeft, PanelRight, Puzzle, Redo2, Search, Settings, Share, Smartphone, Undo2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { strings } from "@/lib/i18n";
import { NotificationDrawer } from "./NotificationDrawer";
import { LogsButton } from "./LogsDialog";
import { TOOLBAR_H } from "@/components/shell";
import { IS_MAC } from "@/lib/platform";
import { useLayoutEffect, useEffect, useRef, useState } from "react";
import { KnobLoader } from "@/components/KnobLoader";

/// Autosave: "Saving…" while it writes, then a tick that fades; a failed save stays.
function SaveState({ status, error }) {
  const [justSaved, setJustSaved] = useState(false);
  const prev = useRef(status);
  useEffect(() => {
    if (prev.current !== "saved" && status === "saved") {
      setJustSaved(true);
      const t = setTimeout(() => setJustSaved(false), 1400);
      prev.current = status;
      return () => clearTimeout(t);
    }
    prev.current = status;
    return undefined;
  }, [status]);
  if (error) {
    return (
      <span role="status" title={error} className="max-w-56 truncate text-xs text-destructive">
        {strings.titleBar.not_saved.replace("{reason}", error)}
      </span>
    );
  }
  if (status === "saved") {
    return (
      <span role="status" aria-live="polite"
        className={cn("inline-flex items-center gap-1 text-xs font-medium text-success transition-[opacity,transform] duration-500 ease-[var(--ease-out)]", justSaved ? "opacity-100" : "translate-y-0.5 opacity-0")}>
        <Check className="size-3.5" />{strings.titleBar.status_saved ?? "Saved"}
      </span>
    );
  }
  return <span role="status" className="inline-flex items-center gap-1.5 text-xs text-muted-foreground"><KnobLoader size={12} />{strings.titleBar.status_saving}</span>;
}

const NAV = [["overlays", Disc3], ["decks", Grid2x2], ["devices", Smartphone], ["plugins", Puzzle], ["themes", Palette]];

/// Overlay | Deck | Devices | Plugins | Themes: icon + label segments with an aqua key that slides to
/// the open one (the overlay glyph turns like a knob). Ctrl/⌘ 1–5 switch too.
export function NavSwitch({ value, onChange }) {
  const refs = useRef({});
  const [pill, setPill] = useState(null);
  const valueRef = useRef(value);
  valueRef.current = value;
  const measure = () => {
    const el = refs.current[valueRef.current];
    const next = el ? { left: el.offsetLeft, width: el.offsetWidth } : null;
    setPill((cur) => (cur?.left === next?.left && cur?.width === next?.width ? cur : next));
  };
  useLayoutEffect(measure, [value]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    let live = true;
    document.fonts?.ready.then(() => live && measure()).catch(() => {});
    window.addEventListener("resize", measure);
    return () => { live = false; window.removeEventListener("resize", measure); };
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    const onKey = (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey || e.shiftKey) return;
      const i = NAV.findIndex((_, n) => String(n + 1) === e.key);
      if (i < 0) return;
      e.preventDefault();
      onChange(NAV[i][0]);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [onChange]);
  return (
    <nav data-tour="surface" aria-label={strings.topBar.surface}
      className="relative flex h-10 items-center gap-0.5 rounded-[14px] bg-card p-1 shadow-soft">
      <span aria-hidden className={cn("btn-brand absolute inset-y-1 rounded-[10px] transition-[left,width,opacity] duration-300 ease-[var(--ease-out)]", !pill && "opacity-0")}
        style={pill ?? undefined} />
      {NAV.map(([id, Glyph], i) => {
        const on = value === id;
        return (
          <button key={id} ref={(el) => { refs.current[id] = el; }} type="button" aria-current={on ? "page" : undefined}
            title={`${strings.nav[id]} (${IS_MAC ? "⌘" : "Ctrl+"}${i + 1})`}
            onClick={() => onChange(id)}
            className={cn("press relative z-10 flex h-full min-w-[92px] items-center justify-center gap-2 rounded-[10px] px-3 text-sm font-semibold outline-none focus-visible:ring-2 focus-visible:ring-ring",
              on ? "text-[var(--on-fill)]" : "text-muted-foreground hover:text-foreground")}>
            <Glyph className={cn("size-4 transition-transform duration-500 ease-[var(--ease-out)]", on && id === "overlays" && "rotate-[120deg]")} />
            {strings.nav[id]}
          </button>
        );
      })}
    </nav>
  );
}

/// The switch centred on the whole window, over the sidebar and content columns alike, so neither
/// the sidebar nor the inspector opening or closing moves it. Clicks beside it fall through to the
/// bar's drag region.
export function NavBar({ view, onNavigate }) {
  return (
    <div className="pointer-events-none absolute inset-x-0 top-0 z-20 flex items-center justify-center" style={{ height: TOOLBAR_H }}>
      <div className="pointer-events-auto">
        <NavSwitch value={view === "settings" ? "" : view} onChange={onNavigate} />
      </div>
    </div>
  );
}

function IconButton({ title, children, ...props }) {
  return (
    <Button variant="ghost" size="icon" title={title} aria-label={title} {...props}>
      {children}
    </Button>
  );
}

/// The content column's toolbar:
/// - leading: the sidebar button while the sidebar is hidden, then undo/redo in an editor;
/// - centre: Overlay | Deck | Devices | Plugins | Themes (none chosen in Settings);
/// - trailing: save status, Go to (Ctrl/⌘ K), Share (the open overlay/deck profile; disabled on every other
///   page), notifications, Settings, and the inspector button in an editor or Plugins.
/// `view` null: an empty, draggable bar (splash and first run).
export function TopBar({
  view, onToggleSettings, onQuickSwitch,
  saveStatus, saveError, developerMode, notifications, onClearNotifications,
  inStudio, onShare, onUndo, onRedo, canUndo, canRedo,
  sidebarHidden, onToggleSidebar, noSidebar = false,
  showInspectorButton, inspectorShown, onToggleInspector,
}) {
  const [sharing, setSharing] = useState(false);
  return (
    <header
      data-tauri-drag-region
      className="grid shrink-0 select-none grid-cols-[1fr_auto_1fr] items-center gap-2 px-3"
      style={{ height: TOOLBAR_H }}
    >
      <div data-tauri-drag-region className="flex min-w-0 items-center gap-1">
        {IS_MAC && (view == null || sidebarHidden || noSidebar) && <div aria-hidden data-tauri-drag-region className="w-[68px] shrink-0" />}
        {view != null && sidebarHidden && !noSidebar && (
          <IconButton title={strings.topBar.toggle_sidebar} onClick={onToggleSidebar}><PanelLeft /></IconButton>
        )}
        {view != null && inStudio && (
          <>
            <IconButton title={strings.topBar.undo} onClick={onUndo} disabled={!canUndo}><Undo2 /></IconButton>
            <IconButton title={strings.topBar.redo} onClick={onRedo} disabled={!canRedo}><Redo2 /></IconButton>
          </>
        )}
      </div>

      {/* The switch itself is NavBar, laid over the window's centre by ConfigApp. */}
      <div />

      <div data-tauri-drag-region className="flex min-w-0 items-center justify-end gap-1">
        {view != null && (
          <>
            {inStudio && <span className="mr-1 min-w-0"><SaveState status={saveStatus} error={saveError} /></span>}
            <IconButton title={strings.quickSwitch.button.replace("{keys}", IS_MAC ? "⌘K" : "Ctrl+K")} onClick={onQuickSwitch}><Search /></IconButton>
            <IconButton
              title={onShare ? strings.profileTransfer.share : strings.profileTransfer.share_hint}
              disabled={!onShare || sharing}
              onClick={() => {
                if (!onShare) return;
                setSharing(true);
                Promise.resolve(onShare()).finally(() => setSharing(false));
              }}
            >
              {sharing ? <KnobLoader size={16} /> : <Share />}
            </IconButton>
            {developerMode && <LogsButton />}
            <NotificationDrawer notifications={notifications} onClearAll={onClearNotifications} />
            <IconButton
              title={strings.nav.settings}
              aria-pressed={view === "settings"}
              className={cn(view === "settings" && "bg-accent text-accent-foreground")}
              onClick={onToggleSettings}
            >
              <Settings />
            </IconButton>
            {showInspectorButton && (
              <IconButton
                title={strings.topBar.toggle_inspector}
                aria-pressed={inspectorShown}
                className={cn(inspectorShown && "bg-accent text-accent-foreground")}
                onClick={onToggleInspector}
              >
                <PanelRight />
              </IconButton>
            )}
          </>
        )}
      </div>
    </header>
  );
}
