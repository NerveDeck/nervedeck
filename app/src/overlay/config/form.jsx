// The inspector's grouped-form pieces (`Row`, `InfoLabel`, `IconHeader`): sections
// are bordered groups of rows, every row is a label on the leading side and its
// control on the trailing side, and a hint is an ⓘ with a tooltip so rows stay
// one line high.
import { createContext, useContext, useId } from "react";
import { Info, Minus, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/// A bordered group of rows with an optional small header above it. Every
/// direct child is one row (falsy children render nothing).
export function FormSection({ title, header, children, className, groupClassName, ...rest }) {
  return (
    <section className={cn("flex flex-col gap-1.5", className)} {...rest}>
      {(header || title) && <div className="px-2 text-xs font-medium text-muted-foreground">{header ?? title}</div>}
      <div className={cn("flex flex-col divide-y divide-border overflow-hidden rounded-xl border border-border bg-card text-sm shadow-soft *:px-3.5 *:py-2", groupClassName)}>
        {children}
      </div>
    </section>
  );
}

/// A hint behind an ⓘ: the tooltip on hover/focus, the text for screen readers.
export function InfoHint({ hint }) {
  if (!hint) return null;
  return (
    <TooltipProvider delayDuration={200}>
      <Tooltip>
        <TooltipTrigger asChild>
          <button type="button" className="inline-flex shrink-0 rounded-full text-muted-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" aria-label={hint}>
            <Info className="size-3.5" />
          </button>
        </TooltipTrigger>
        <TooltipContent className="max-w-64">{hint}</TooltipContent>
      </Tooltip>
    </TooltipProvider>
  );
}

/// A row label with its hint behind an ⓘ.
export function InfoLabel({ title, hint, htmlFor }) {
  return (
    <span className="flex min-w-0 shrink-0 items-center gap-1 text-sm text-foreground">
      {htmlFor ? <label htmlFor={htmlFor}>{title}</label> : <span>{title}</span>}
      <InfoHint hint={hint} />
    </span>
  );
}

/// How a `Row` lays out: "inline" (label leading, control trailing; a grouped form) or "stack"
/// (a small label over a full-width control; the item dock's panels).
export const FormLayout = createContext("inline");

function StackLabel({ label, hint, htmlFor }) {
  return (
    <span className="flex min-w-0 text-xs font-medium text-muted-foreground [&>span]:text-xs [&>span]:text-inherit">
      <InfoLabel title={label} hint={hint} htmlFor={htmlFor} />
    </span>
  );
}

/// One form row.
export function Row({ label, hint, children, className, htmlFor }) {
  const layout = useContext(FormLayout);
  if (layout === "stack") {
    return (
      <div className={cn("flex min-w-0 flex-col gap-1.5", className)}>
        <StackLabel label={label} hint={hint} htmlFor={htmlFor} />
        <div className="flex min-h-8 min-w-0 flex-wrap items-center gap-1.5 [&_.max-w-56]:max-w-none [&>div]:min-w-0 [&>div]:flex-1">{children}</div>
      </div>
    );
  }
  return (
    <div className={cn("flex min-h-10 items-center justify-between gap-3", className)}>
      <InfoLabel title={label} hint={hint} htmlFor={htmlFor} />
      <div className="flex min-w-0 flex-1 items-center justify-end gap-1.5">{children}</div>
    </div>
  );
}

/// A row whose control sits under its label (multi-line text only).
export function StackedRow({ label, hint, accessory, children }) {
  if (useContext(FormLayout) === "stack") {
    return (
      <div className="col-span-full flex min-w-0 flex-col gap-1.5">
        <div className="flex items-center justify-between gap-2"><StackLabel label={label} hint={hint} />{accessory}</div>
        {children}
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex min-h-8 items-center justify-between gap-2">
        <InfoLabel title={label} hint={hint} />
        {accessory}
      </div>
      {children}
    </div>
  );
}

/// A row with a switch on the trailing side.
export function SwitchRow({ label, hint, checked, onCheckedChange, disabled }) {
  const id = useId();
  const control = <Switch id={id} checked={!!checked} disabled={disabled} onCheckedChange={(v) => onCheckedChange?.(!!v)} />;
  if (useContext(FormLayout) === "stack") {
    // One line either way: the label leads, the switch trails.
    return (
      <div className="flex min-h-9 min-w-0 items-center justify-between gap-3">
        <StackLabel label={label} hint={hint} htmlFor={id} />
        {control}
      </div>
    );
  }
  return <Row label={label} hint={hint} htmlFor={id}>{control}</Row>;
}

/// The inspector's header: the icon well(s), the name as a big inline
/// field (click and type, no "Title" row), and `chips` (type, plugin, key) under it.
export function Hero({ icons, title, onTitle, titleLabel, placeholder, chips }) {
  return (
    <section className="relative flex animate-rise-in flex-col items-center gap-3 px-3 pb-4 pt-5">
      <div className="flex items-end justify-center gap-4">{icons}</div>
      <input aria-label={titleLabel} value={title ?? ""} placeholder={placeholder} spellCheck={false}
        onChange={(e) => onTitle(e.target.value)}
        className="font-display h-10 w-full min-w-0 rounded-lg border border-transparent bg-transparent px-2 text-center text-[20px] font-bold outline-none transition-[background-color,border-color,box-shadow] placeholder:text-muted-foreground hover:bg-[var(--hover)] focus:border-ring focus:bg-field focus:ring-[3px] focus:ring-ring/25" />
      {chips && <div className="flex flex-wrap items-center justify-center gap-1.5">{chips}</div>}
    </section>
  );
}

/// A small pill: a coloured dot or icon, then text.
export function Chip({ color, icon: Glyph, children, title }) {
  return (
    <span title={title} className="inline-flex h-6 max-w-full items-center gap-1.5 truncate rounded-md bg-card px-2 text-xs font-medium text-foreground ring-1 ring-border">
      {Glyph ? <Glyph className="size-3.5 shrink-0" style={{ color }} />
        : color ? <span className="size-2 shrink-0 rounded-full" style={{ background: color }} /> : null}
      <span className="truncate">{children}</span>
    </span>
  );
}

/// The icon well(s), centred at the top of a section.
export function IconHeader({ children }) {
  return <div className="flex justify-center gap-4 py-3!">{children}</div>;
}

/// The control width of a text field or pop-up inside a row.
export const FIELD = "w-full max-w-56";

/// A small right-aligned number field.
export function NumberField({ value, onChange, min, max, label, className }) {
  return (
    <Input type="number" min={min} max={max} aria-label={label} value={value}
      className={cn("h-8 w-20 text-right", className)}
      onChange={(e) => {
        const n = Number(e.target.value);
        if (e.target.value !== "" && Number.isFinite(n)) onChange(n);
      }} />
  );
}

/// − value + within [min, max].
export function Stepper({ value, onChange, min, max, label }) {
  return (
    <div className="flex items-center gap-1" role="group" aria-label={label}>
      <span className="w-6 text-center tabular-nums">{value}</span>
      <Button variant="outline" size="icon" className="size-7" disabled={value <= min} aria-label={strings.common.less} onClick={() => onChange(value - 1)}>
        <Minus className="size-3" />
      </Button>
      <Button variant="outline" size="icon" className="size-7" disabled={value >= max} aria-label={strings.common.more} onClick={() => onChange(value + 1)}>
        <Plus className="size-3" />
      </Button>
    </div>
  );
}

/// A segmented button group (one choice of a few), sized to its segments.
export function ButtonGroup({ value, onChange, options, disabled, label, className }) {
  return (
    <ToggleGroup type="single" size="sm" value={value} disabled={disabled} aria-label={label}
      onValueChange={(v) => v && onChange(v)} className={cn("inline-grid w-auto max-w-full gap-1 rounded-xl bg-[var(--seg)] p-1", className)}
      style={{ gridTemplateColumns: `repeat(${options.length}, minmax(0, 1fr))` }}>
      {options.map(([v, text]) => (
        <ToggleGroupItem key={v} value={v}
          className="h-7 min-w-0 truncate px-3 text-muted-foreground hover:text-foreground data-[state=on]:bg-[var(--seg-on)] data-[state=on]:text-foreground data-[state=on]:shadow-soft">
          {text}
        </ToggleGroupItem>
      ))}
    </ToggleGroup>
  );
}
