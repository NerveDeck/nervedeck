// The config window's frame, laid out like a macOS window (sidebar, toolbar,
// content, inspector) but drawn with plain shadcn/ui:
//
//   ┌ sidebar ─────────┬ content ─────────────────────────────────────────┐
//   │ [≡]   [sidebar+] │ [↶ ↷]      [ Overlay | Deck | Plugins ]    [… 🔔 ⚙ ▥] │  toolbar row
//   ├──────────────────┼──────────────────────────────────┬───────────────┤
//   │ Section          │ main                             │ right panel   │
//   │  row             │                                  │ (inspector)   │
//   └──────────────────┴──────────────────────────────────┴───────────────┘
//
// The right panel lives inside the content column, so the toolbar's centred
// Overlay | Deck | Plugins control stays put when the panel is shown or hidden.
import { createContext, useContext } from "react";
import { createPortal } from "react-dom";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { PanelLeft } from "lucide-react";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { IS_MAC } from "@/lib/platform";
import { strings } from "@/lib/i18n";

/// Toolbar row height (sidebar and content share it).
export const TOOLBAR_H = 52;

/// Fixed sizes in CSS px. The window's design size (lib.rs MAIN_W/H) holds them all; a bigger
/// window zooms the whole page rather than changing any of these.
export const LAYOUT = {
  sidebar: 280,
  panel: 360,
  dock: 347, // the selected item's settings: its left column down to Show title
};

/// Constructing the window handle can throw outside a real Tauri webview.
export function safeCurrentWindow() {
  try { return getCurrentWindow(); } catch { return null; }
}

// ── Sidebar ──────────────────────────────────────────────────────────────────

const SidebarSlot = createContext({ element: null, toolbar: null });

/// Provides the sidebar's body and toolbar elements, so the open view can fill them.
export function SidebarSlotProvider({ element, toolbar, children }) {
  return <SidebarSlot.Provider value={{ element, toolbar }}>{children}</SidebarSlot.Provider>;
}

/// Renders `children` into the sidebar body (keeps the caller's React context).
export function SidebarPortal({ children }) {
  const { element } = useContext(SidebarSlot);
  return element ? createPortal(children, element) : null;
}

/// Renders `children` into the sidebar's own toolbar, beside the sidebar button
/// (where a macOS app puts a sidebar's toolbar items, e.g. New Profile).
export function SidebarToolbarPortal({ children }) {
  const { toolbar } = useContext(SidebarSlot);
  return toolbar ? createPortal(children, toolbar) : null;
}

/// The sidebar column: its toolbar row (sidebar button, then the view's
/// sidebar items), then the view's sections. A fixed width, shown or collapsed.
/// Stays mounted when hidden so views keep their portals.
export function Sidebar({ slotRef, toolbarRef, hidden, onToggle, tour }) {
  return (
    <aside
      data-tour={tour}
      aria-hidden={hidden || undefined}
      style={{ width: LAYOUT.sidebar }}
      className={cn("flex shrink-0 flex-col border-r bg-sidebar text-sidebar-foreground", hidden && "hidden")}
    >
      <div data-tauri-drag-region className="flex shrink-0 items-center gap-1 border-b px-2" style={{ height: TOOLBAR_H }}>
        {IS_MAC && <div aria-hidden data-tauri-drag-region className="w-[68px] shrink-0" />}
        <Button variant="ghost" size="icon" title={strings.topBar.toggle_sidebar} aria-label={strings.topBar.toggle_sidebar} onClick={onToggle}>
          <PanelLeft />
        </Button>
        <div data-tauri-drag-region className="h-full flex-1" />
        <div ref={toolbarRef} className="flex items-center gap-1" />
      </div>
      <div ref={slotRef} className="flex min-h-0 flex-1 flex-col" />
    </aside>
  );
}

/// A scrolling list of sidebar sections.
export function SidebarBody({ children, className }) {
  return <nav className={cn("flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto px-2 py-2 scroll-thin", className)}>{children}</nav>;
}

/// A sidebar group: label, then its rows.
export function SidebarSection({ title, action, children, className }) {
  return (
    <section className={cn("flex flex-col", className)}>
      {title && (
        <div className="flex h-7 shrink-0 items-center justify-between px-2 text-xs font-medium text-muted-foreground">
          <span>{title}</span>
          {action}
        </div>
      )}
      <div className="flex flex-col gap-0.5">{children}</div>
    </section>
  );
}

/// A sidebar row: icon (or a coloured `tile`), title, trailing detail. The selected row
/// is a raised card, so the current place reads at a glance.
export function SidebarItem({ icon, tile, title, detail, selected, onClick, onKeyDown, className, children, ...props }) {
  return (
    <div
      role="button"
      tabIndex={0}
      aria-current={selected ? "true" : undefined}
      data-active={selected || undefined}
      onClick={onClick}
      onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onClick?.(e); } onKeyDown?.(e); }}
      className={cn(
        "group/row press flex w-full select-none items-center gap-2 overflow-hidden rounded-lg px-2 text-left text-[14px] outline-none ring-sidebar-ring hover:bg-[var(--hover)] focus-visible:ring-2 active:scale-[0.985] data-[active=true]:bg-card data-[active=true]:font-medium data-[active=true]:shadow-soft data-[active=true]:ring-1 data-[active=true]:ring-black/[0.04] dark:data-[active=true]:bg-sidebar-accent dark:data-[active=true]:ring-white/[0.06] [&_svg]:size-4 [&_svg]:shrink-0",
        tile ? "h-10" : "h-9",
        className,
      )}
      {...props}
    >
      {tile ?? (icon && <span className="flex size-6 shrink-0 items-center justify-center text-sidebar-foreground/70 group-data-[active=true]/row:text-primary">{icon}</span>)}
      <span className="min-w-0 flex-1 truncate">{title}</span>
      {detail != null && <span className="flex shrink-0 items-center gap-1 text-xs font-normal text-muted-foreground">{detail}</span>}
      {children}
    </div>
  );
}

/// A sidebar card: a big tile, the title and a second line, wide and tall enough to read at a
/// glance (profiles, plugins). The tile carries the colour; the selected card is a neutral
/// raised row like SidebarItem. `color` is exposed as `--c` for the tile. Extra props go to the card.
export function SidebarCard({ tile, title, subtitle, trailing, selected, color = "var(--aqua)", onClick, onKeyDown, className, ...props }) {
  return (
    <div
      role="button"
      tabIndex={0}
      aria-current={selected ? "true" : undefined}
      data-active={selected || undefined}
      onClick={onClick}
      onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onClick?.(e); } onKeyDown?.(e); }}
      style={{ "--c": color }}
      className={cn(
        "group/card press flex min-h-[56px] w-full select-none items-center gap-3 rounded-xl px-2 py-2 text-left outline-none ring-sidebar-ring hover:bg-[var(--hover)] focus-visible:ring-2 active:scale-[0.985]",
        "data-[active=true]:bg-card data-[active=true]:shadow-soft data-[active=true]:ring-1 data-[active=true]:ring-black/[0.04]",
        "dark:data-[active=true]:bg-sidebar-accent dark:data-[active=true]:ring-white/[0.06]",
        className,
      )}
      {...props}
    >
      {tile}
      <span className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="truncate text-[14px] font-medium leading-tight">{title}</span>
        {subtitle != null && <span className="flex min-w-0 items-center gap-1 truncate text-xs leading-tight text-muted-foreground">{subtitle}</span>}
      </span>
      {trailing != null && <span className="flex shrink-0 items-center gap-1">{trailing}</span>}
    </div>
  );
}

// ── Right panel ──────────────────────────────────────────────────────────────

/// `children` (the canvas or page) with the fixed-width right panel beside it when `show`.
export function WithRightPanel({ show, panel, children, tour }) {
  return (
    <div className="flex min-h-0 min-w-0 flex-1 overflow-hidden">
      <div className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden">
        {children}
      </div>
      {show && (
        <aside data-tour={tour} style={{ width: LAYOUT.panel }} className="flex min-h-0 shrink-0 flex-col overflow-y-auto border-l bg-background scroll-thin">
          {panel}
        </aside>
      )}
    </div>
  );
}
