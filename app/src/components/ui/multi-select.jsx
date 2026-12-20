import * as React from "react";
import { ChevronDown } from "lucide-react";

import { cn } from "@/lib/utils";

/// What the closed field shows: the first labels, then "+N".
function summary(labels, shown) {
  return labels.length <= shown ? labels.join(", ") : `${labels.slice(0, shown).join(", ")} +${labels.length - shown}`;
}

/// A multiple-choice drop-down made of the platform's own controls: a button styled like
/// `NativeSelect` that opens an HTML `popover` (drawn by the browser above everything, so no
/// container clips it, and it closes on an outside click or Escape by itself) holding plain
/// checkboxes, and a plain search box when there are many. The only CSS here puts the popover
/// under the button. (A native `<select multiple>` is always an open list box, so it can't be
/// the drop-down.)
///
/// `options`: `[{ value, label? }]`; `value`: the chosen values; `onChange(values)` in option
/// order. `placeholder` shows while nothing is chosen.
export function MultiSelect({
  value = [], onChange, options, placeholder = "", searchPlaceholder = "Search…", emptyLabel = "No matches",
  clearLabel = "Clear", shown = 3, disabled, label, className,
}) {
  const id = React.useId();
  const button = React.useRef(null);
  const panel = React.useRef(null);
  const [query, setQuery] = React.useState("");
  const opts = React.useMemo(() => options.map((o) => ({ value: o.value, label: o.label ?? o.value })), [options]);
  // A chosen value the plugin no longer offers stays listed, so it can be unticked.
  const all = React.useMemo(() => [...opts, ...value.filter((v) => !opts.some((o) => o.value === v)).map((v) => ({ value: v, label: v }))], [opts, value]);
  const labels = all.filter((o) => value.includes(o.value)).map((o) => o.label);
  const q = query.trim().toLowerCase();
  const visible = q ? all.filter((o) => `${o.label} ${o.value}`.toLowerCase().includes(q)) : all;
  const toggle = (v) => onChange(all.map((o) => o.value).filter((x) => (x === v ? !value.includes(v) : value.includes(x))));

  // Under the button (above it when there is no room), as wide as the button.
  React.useEffect(() => {
    const el = panel.current;
    const onToggle = (e) => {
      if (e.newState !== "open") return setQuery("");
      const r = button.current.getBoundingClientRect();
      const below = window.innerHeight - r.bottom - 8;
      const up = below < 200 && r.top > below;
      const room = Math.max(120, (up ? r.top : below) - 8);
      Object.assign(el.style, {
        left: `${r.left}px`, minWidth: `${r.width}px`, maxHeight: `${Math.min(320, room)}px`,
        top: up ? "auto" : `${r.bottom + 2}px`, bottom: up ? `${window.innerHeight - r.top + 2}px` : "auto",
      });
    };
    el.addEventListener("toggle", onToggle);
    return () => el.removeEventListener("toggle", onToggle);
  }, []);

  return (
    <>
      <button
        ref={button}
        type="button"
        popovertarget={id}
        aria-label={label}
        disabled={disabled}
        className={cn(
          "relative flex h-9 w-full min-w-0 cursor-default items-center truncate rounded-lg border border-input bg-field pl-3 pr-8 text-left text-sm transition-[border-color,box-shadow] hover:border-[color-mix(in_oklab,var(--foreground)_22%,transparent)] focus:border-ring focus:outline-none focus:ring-[3px] focus:ring-ring/25 disabled:cursor-not-allowed disabled:opacity-50",
          !labels.length && "text-muted-foreground",
          className,
        )}
      >
        <span className="truncate">{summary(labels, shown) || placeholder}</span>
        <ChevronDown className="pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 opacity-60" />
      </button>
      <div ref={panel} id={id} popover="auto" style={{ position: "fixed", margin: 0, inset: "auto", overflowY: "auto", color: "CanvasText", background: "Canvas" }}>
        {all.length > 8 && <input type="search" value={query} onChange={(e) => setQuery(e.target.value)} placeholder={searchPlaceholder} style={{ display: "block", width: "100%" }} />}
        {visible.map((o) => (
          <label key={o.value} style={{ display: "flex", gap: 6, alignItems: "center", padding: "2px 4px" }}>
            <input type="checkbox" checked={value.includes(o.value)} onChange={() => toggle(o.value)} />
            {o.label}
          </label>
        ))}
        {!visible.length && <div style={{ padding: "2px 4px" }}>{emptyLabel}</div>}
        {value.length > 0 && <button type="button" onClick={() => onChange([])} style={{ display: "block", width: "100%" }}>{clearLabel} ({value.length})</button>}
      </div>
    </>
  );
}
