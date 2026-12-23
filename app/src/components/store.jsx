// Store building blocks shared by Plugins and Themes (UI_PERSONALITY_PLAN.md §6):
// a big page title, store tabs, a featured hero that rotates, shelves that scroll sideways, and
// the GET pill that turns into a progress ring and then into OPEN.
import { Children, useEffect, useState } from "react";
import { Check } from "lucide-react";
import { KnobLoader } from "@/components/KnobLoader";
import { cn } from "@/lib/utils";

/// The store page's scroller and gutter.
export function StorePage({ children, className }) {
  return (
    <main className="min-w-0 flex-1 overflow-y-auto scroll-thin">
      <div className={cn("mx-auto flex w-full max-w-[1280px] animate-rise-in flex-col gap-8 px-8 pb-16 pt-8", className)}>{children}</div>
    </main>
  );
}

/// Title, a line under it, and trailing controls.
export function StoreHeader({ eyebrow, title, description, actions, children }) {
  return (
    <header className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-x-8 gap-y-3">
        <div className="flex min-w-0 max-w-[680px] flex-col gap-1">
          {eyebrow && <span className="text-xs text-muted-foreground">{eyebrow}</span>}
          <h1 className="font-display text-[28px] font-semibold leading-tight">{title}</h1>
          {description && <p className="text-sm text-muted-foreground">{description}</p>}
        </div>
        {actions && <div className="flex shrink-0 flex-wrap items-center gap-1">{actions}</div>}
      </div>
      {children}
    </header>
  );
}

/// Discover | Library | Updates as a segmented control; `tabs`: [[id, label, count?]].
export function StoreTabs({ value, onChange, tabs }) {
  return (
    <div role="tablist" className="inline-flex h-9 items-center gap-1 self-start rounded-xl bg-[var(--seg)] p-1">
      {tabs.map(([id, label, count]) => {
        const on = value === id;
        return (
          <button key={id} type="button" role="tab" aria-selected={on} onClick={() => onChange(id)}
            className={cn("press inline-flex h-full items-center gap-2 rounded-lg px-3 text-sm font-semibold outline-none focus-visible:ring-2 focus-visible:ring-ring",
              on ? "bg-[var(--seg-on)] text-foreground shadow-soft" : "text-muted-foreground hover:text-foreground")}>
            {label}
            {count > 0 && <span className="text-xs tabular-nums text-primary">{count}</span>}
          </button>
        );
      })}
    </div>
  );
}

/// Category filter: `options` [[id, label]], "all" first.
export function ChipBar({ value, onChange, options }) {
  return (
    <div className="flex flex-wrap gap-1">
      {options.map(([id, label]) => (
        <button key={id} type="button" onClick={() => onChange(id)} aria-pressed={value === id}
          className={cn("press h-8 shrink-0 rounded-lg px-3 text-[13px] outline-none focus-visible:ring-2 focus-visible:ring-ring/50",
            value === id ? "bg-secondary font-medium text-foreground ring-1 ring-border" : "text-muted-foreground hover:bg-[var(--hover)] hover:text-foreground")}>
          {label}
        </button>
      ))}
    </div>
  );
}

/// A small quiet label on a card: "NerveDeck", "New", "Update".
export function StoreBadge({ tone = "muted", children }) {
  const tones = {
    brand: "bg-card text-foreground shadow-soft",
    new: "bg-primary-soft text-primary",
    featured: "bg-secondary text-secondary-foreground",
    update: "bg-[var(--primary-fill)] text-[var(--on-fill)]",
    muted: "bg-secondary text-muted-foreground",
    warn: "bg-warning/15 text-warning",
  };
  return <span className={cn("inline-flex h-5 items-center rounded-md px-2 text-xs font-semibold", tones[tone])}>{children}</span>;
}

/// The store's action pill. `state`: "get" | "busy" | "done" | "open" | "update" | "setup".
export function GetButton({ state = "get", label, onClick, disabled, className, large = false }) {
  const busy = state === "busy";
  return (
    <button type="button" disabled={disabled || busy} onClick={(e) => { e.stopPropagation(); onClick?.(e); }}
      className={cn("press relative z-10 inline-flex shrink-0 items-center justify-center gap-1 overflow-hidden rounded-full font-semibold outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60",
        large ? "h-10 min-w-[104px] px-5 text-[13px]" : "h-7 min-w-[64px] px-3 text-xs",
        state === "setup" ? "bg-warning/15 text-warning hover:bg-warning/25"
          : state === "done" ? "bg-success/15 text-success"
          : state === "update" ? "btn-brand"
          : "bg-secondary text-foreground hover:bg-accent",
        className)}>
      {busy ? <KnobLoader size={large ? 18 : 14} /> : state === "done" ? <Check className="size-3.5 animate-fade-in" /> : null}
      {!busy && label}
    </button>
  );
}

/// A section title, the same on every shelf and list.
export function ShelfTitle({ children, count }) {
  return (
    <h2 className="flex items-baseline gap-2 font-display text-[18px] font-semibold leading-tight">
      {children}
      {count != null && <span className="font-sans text-[13px] font-normal tabular-nums text-muted-foreground">{count}</span>}
    </h2>
  );
}

/// A titled section of cards in a wrapping grid (never sideways scrolling). Shows the first
/// `limit` cards with "Show all (n)" for the rest. `min`: the narrowest a card gets.
export function Shelf({ title, icon: Glyph, action, children, limit = 6, min = 260 }) {
  const [all, setAll] = useState(false);
  const items = Children.toArray(children);
  if (!items.length) return null;
  const shown = all ? items : items.slice(0, limit);
  return (
    <section className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-3">
        <ShelfTitle>
          {Glyph && <Glyph className="size-[18px] self-center text-muted-foreground" />}{title}
        </ShelfTitle>
        {action ?? (items.length > limit && (
          <button type="button" onClick={() => setAll((v) => !v)}
            className="press rounded-md px-2 py-1 text-[13px] font-medium text-primary hover:bg-primary-soft">
            {all ? "Show less" : `Show all (${items.length})`}
          </button>
        ))}
      </div>
      <CardGrid min={min}>{shown}</CardGrid>
    </section>
  );
}

/// The store's card grid: as many columns as fit, cards stretch to fill the row.
export function CardGrid({ children, min = 260 }) {
  return (
    <div className="grid gap-4" style={{ gridTemplateColumns: `repeat(auto-fill, minmax(min(100%, ${min}px), 1fr))` }}>
      {Children.map(children, (c) => <div className="min-w-0">{c}</div>)}
    </div>
  );
}

/// The featured spot: one wide card at a time, cross-fading every few seconds (paused on hover),
/// with dots to pick one. `slides`: [{ key, content }].
export function HeroCarousel({ slides, interval = 7000 }) {
  const [i, setI] = useState(0);
  const [paused, setPaused] = useState(false);
  const n = slides.length;
  useEffect(() => {
    if (n < 2 || paused) return undefined;
    const t = setInterval(() => setI((x) => (x + 1) % n), interval);
    return () => clearInterval(t);
  }, [n, paused, interval]);
  if (!n) return null;
  const at = i % n;
  return (
    <section className="relative" onMouseEnter={() => setPaused(true)} onMouseLeave={() => setPaused(false)}>
      <div className="relative h-[232px] overflow-hidden rounded-3xl bg-card shadow-soft">
        {slides.map((s, k) => (
          <div key={s.key} inert={k === at ? undefined : ""}
            className={cn("absolute inset-0 transition-opacity duration-500 ease-[var(--ease-out)]", k === at ? "opacity-100" : "pointer-events-none opacity-0")}>
            {s.content}
          </div>
        ))}
      </div>
      {n > 1 && (
        <div className="absolute bottom-6 left-8 flex gap-2">
          {slides.map((s, k) => (
            <button key={s.key} type="button" aria-label={`${k + 1} / ${n}`} aria-current={k === at || undefined} onClick={() => setI(k)}
              className={cn("size-1.5 rounded-full bg-foreground transition-opacity duration-200", k === at ? "opacity-80" : "opacity-20 hover:opacity-50")} />
          ))}
        </div>
      )}
    </section>
  );
}

/// The featured spot's layout: text on the left, `art` on a flat stage tinted `color` on the right.
export function HeroSlide({ eyebrow = "Featured", title, text, meta, action, art, color }) {
  return (
    <div className="grid h-full grid-cols-1 sm:grid-cols-[minmax(0,1fr)_minmax(0,40%)]">
      <div className="flex min-w-0 flex-col justify-center gap-2 px-8 pb-6 pt-2">
        <span className="text-xs text-muted-foreground">{eyebrow}</span>
        <h2 className="text-[28px] font-bold leading-tight">{title}</h2>
        {text && <p className="line-clamp-2 max-w-[520px] text-sm text-muted-foreground">{text}</p>}
        {meta && <p className="text-xs text-muted-foreground">{meta}</p>}
        {action && <div className="mt-2">{action}</div>}
      </div>
      {art && (
        <div className="relative hidden items-center justify-center sm:flex"
          style={{ background: color ? `color-mix(in oklab, ${color} 26%, var(--card))` : "var(--stage)" }}>
          {art}
        </div>
      )}
    </div>
  );
}

/// Store card frame: one button named `name` covers the card, and the controls on it (`relative z-10`)
/// lie over that. Click → `onClick`, double-click or Enter → `onOpen`. `radio`: the card is one choice
/// of a group, `selected` or not.
export function StoreCard({ onClick, onOpen, selected, radio = false, className, children, name, title }) {
  return (
    <article title={title}
      className={cn("group/card relative flex h-full flex-col overflow-hidden rounded-2xl bg-card shadow-soft transition-[box-shadow,background-color] duration-150 ease-[var(--ease-out)] hover:shadow-lift",
        selected && "outline-3 outline-[var(--primary-fill)]", className)}>
      {children}
      <button type="button" aria-label={name} onClick={onClick} onDoubleClick={onOpen}
        {...(radio ? { role: "radio", "aria-checked": !!selected } : { "aria-pressed": selected })}
        onKeyDown={(e) => { if (e.key === "Enter" && onOpen) { e.preventDefault(); onOpen(); } }}
        className="absolute inset-0 rounded-2xl outline-none focus-visible:shadow-[inset_0_0_0_3px_var(--ring)]" />
    </article>
  );
}
