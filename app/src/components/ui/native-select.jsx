import * as React from "react";
import { ChevronDown } from "lucide-react";
import { cn } from "@/lib/utils";

/// A `<select>` styled like the other fields that opens the system's own pop-up
/// (GTK on Linux, the native list on Windows, the pop-up menu on macOS).
/// Unless a width is given it sizes itself to its widest option, like a macOS pop-up
/// button. Every pop-up in the webview window is one of these.
///
/// `onValueChange(value)` like the Radix select it replaced (or a plain `onChange`);
/// `placeholder` shows while `value` is empty. Children are `<option>`s / `<optgroup>`s.
const NativeSelect = React.forwardRef(({
  className, wrapperClassName, children, value, onValueChange, onChange, placeholder, ...props
}, ref) => {
  const empty = value == null || value === "";
  const innerRef = React.useRef(null);
  const setRefs = React.useCallback((node) => {
    innerRef.current = node;
    if (typeof ref === "function") ref(node); else if (ref) ref.current = node;
  }, [ref]);

  // With nothing chosen yet and exactly one real option to choose from, pick it, so
  // the user needn't open a pop-up whose only entry is the answer. An enabled
  // empty-valued option ("None", "Default") is a real choice, so that blocks it.
  React.useEffect(() => {
    const el = innerRef.current;
    if (!empty || !el || el.disabled || !onValueChange) return;
    const choices = [...el.options].filter((o) => !o.disabled);
    if (choices.length === 1 && choices[0].value !== "") onValueChange(choices[0].value);
  });

  return (
    <span className={cn("relative inline-flex min-w-0", wrapperClassName)}>
      <select
        ref={setRefs}
        value={empty ? "" : value}
        onChange={(e) => { onChange?.(e); onValueChange?.(e.target.value); }}
        className={cn(
          "h-9 w-full min-w-0 cursor-default appearance-none truncate rounded-lg border border-input bg-field py-0 pl-3 pr-8 text-sm transition-[border-color,box-shadow] hover:border-[color-mix(in_oklab,var(--foreground)_22%,transparent)] focus:border-ring focus:outline-none focus:ring-[3px] focus:ring-ring/25 disabled:cursor-not-allowed disabled:opacity-50 [&_option]:bg-popover [&_option]:text-popover-foreground [&_optgroup]:bg-popover",
          empty && placeholder && "text-muted-foreground",
          className
        )}
        {...props}>
        {(empty || placeholder) && placeholder != null && <option value="" disabled hidden>{placeholder}</option>}
        {children}
      </select>
      <ChevronDown aria-hidden className="pointer-events-none absolute right-2.5 top-1/2 size-4 -translate-y-1/2 opacity-50" />
    </span>
  );
});
NativeSelect.displayName = "NativeSelect";

export { NativeSelect };
