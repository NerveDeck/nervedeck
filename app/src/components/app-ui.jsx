// Page building blocks for Settings, Devices, Plugins, Themes and the
// inspectors, laid out as macOS-style grouped forms (a pane title,
// groups of rows with the label leading and the control trailing) in plain
// shadcn/ui card styling.
import { cn } from "@/lib/utils";
import { KnobLoader } from "@/components/KnobLoader";

/// Scrollable page body.
export function Page({ children, className }) {
  return (
    <div className="h-full overflow-y-auto scroll-thin">
      <div className={cn("mx-auto flex w-full max-w-[880px] animate-rise-in flex-col gap-8 px-8 pb-12 pt-8", className)}>{children}</div>
    </div>
  );
}

/// Pane title with an optional description and trailing actions.
export function PageHeader({ title, description, className, actions }) {
  return (
    <div className={cn("flex flex-wrap items-end justify-between gap-3", className)}>
      <div className="flex min-w-0 flex-col gap-1">
        <h1 className="font-display text-[30px] font-semibold leading-tight">{title}</h1>
        {description ? <p className="text-sm text-muted-foreground">{description}</p> : null}
      </div>
      {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
    </div>
  );
}

/// The bordered box of a group (shadcn Card).
export const groupBoxClass = "overflow-hidden rounded-2xl border bg-card text-card-foreground shadow-soft";

/// A titled group of rows, separated by borders.
/// `headerClassName`: e.g. a fixed height, so the header lines up with a row beside it.
export function SettingsGroup({ title, description, actions, children, className, headerClassName }) {
  return (
    <section className={cn("flex flex-col gap-2", className)}>
      {(title || description || actions) && (
        <div className={cn("flex items-end justify-between gap-3 px-1", headerClassName)}>
          <div className="flex flex-col gap-0.5">
            {title && <h2 className="text-[15px] font-semibold">{title}</h2>}
            {description && <p className="text-sm text-muted-foreground">{description}</p>}
          </div>
          {actions}
        </div>
      )}
      <div className={cn(groupBoxClass, "divide-y")}>{children}</div>
    </section>
  );
}

/// Label (+ hint) on the leading side, control on the trailing side.
export function SettingsRow({ label, hint, htmlFor, children, controlClassName = "shrink-0" }) {
  return (
    <div className="flex min-h-[52px] items-center justify-between gap-4 px-4 py-3">
      <div className="flex min-w-0 flex-col gap-1">
        <label htmlFor={htmlFor} className="text-sm font-medium leading-none">{label}</label>
        {hint ? <span className="text-xs text-muted-foreground">{hint}</span> : null}
      </div>
      <div className={cn("flex items-center", controlClassName)}>{children}</div>
    </div>
  );
}

export function SectionCard({ className, children }) {
  return <section className={cn(groupBoxClass, className)}>{children}</section>;
}

export function SectionHeader({ title, description, count, className, actions }) {
  return (
    <div className={cn("flex flex-wrap items-center justify-between gap-3 border-b px-4 py-3", className)}>
      <div className="flex min-w-0 flex-col gap-0.5">
        <div className="flex flex-wrap items-center gap-1.5">
          <h2 className="text-sm font-semibold">{title}</h2>
          {count != null ? <span className="text-xs text-muted-foreground">{count}</span> : null}
        </div>
        {description ? <p className="text-sm text-muted-foreground">{description}</p> : null}
      </div>
      {actions ? <div className="flex shrink-0 items-center gap-2">{actions}</div> : null}
    </div>
  );
}

export function EmptyState({ icon: Icon, title, message, action, className }) {
  return (
    <div className={cn("flex animate-fade-in flex-col items-center gap-2 px-6 py-10 text-center", className)}>
      {Icon ? <span className="mb-1 flex size-14 items-center justify-center rounded-2xl bg-muted text-muted-foreground"><Icon className="size-7" strokeWidth={1.75} /></span> : <KnobLoader size={56} state="idle" className="mb-1 opacity-90" />}
      <div className="flex max-w-md flex-col gap-1">
        {title ? <p className="text-sm font-semibold">{title}</p> : null}
        {message ? <p className="text-sm text-muted-foreground">{message}</p> : null}
      </div>
      {action ?? null}
    </div>
  );
}

/// Status label (shadcn Badge). State is never colour-only: the text always says it.
export function StatusBadge({ children, tone = "muted", className }) {
  const tones = {
    muted: "bg-secondary text-secondary-foreground",
    success: "bg-success/15 text-success",
    warning: "bg-warning/15 text-warning",
    danger: "bg-destructive/15 text-destructive",
    info: "bg-primary text-primary-foreground",
  };
  return (
    <span className={cn("inline-flex items-center gap-1 rounded-md border border-transparent px-2 py-0.5 text-xs font-medium", tones[tone] ?? tones.muted, className)}>
      {children}
    </span>
  );
}

/// A live state read like a hardware indicator: a small LED and the words for it. The dot
/// is never the only signal, the text always says the state. Takes the surrounding text size.
const LIGHTS = {
  on: "bg-primary",              // granted, active, up to date
  wait: "bg-warning",            // needs a step from you: an update
  error: "bg-destructive",
  off: "bg-muted-foreground/50", // not active, not checked
};
export function StatusLight({ tone = "on", children, className }) {
  return (
    <span className={cn("inline-flex items-start gap-2", className)}>
      {/* On the first line's middle when the text wraps (0.36em ≈ half the line minus the dot). */}
      <span aria-hidden className={cn("mt-[0.36em] size-2 shrink-0 rounded-full", LIGHTS[tone] ?? LIGHTS.off)} />
      {children}
    </span>
  );
}
