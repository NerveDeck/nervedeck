// "Insert placeholder" for action fields that take placeholders (`placeholders: true` on the
// input: built-in Open URL / Run Command / Launch arguments, and plugin inputs marked with the
// SDK's `.accepts_placeholders()`). Inserts the token at the cursor of the field it belongs to.
// The tokens are nervedeck_os::placeholders' names.
import { useState } from "react";
import { Braces } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { strings } from "@/lib/i18n";
import { IS_MAC } from "@/lib/platform.js";

// `{document}` is read from macOS's Accessibility only.
export const PLACEHOLDER_TOKENS = ["selection", "files", "clipboard", "app", "title", "url", ...(IS_MAC ? ["document"] : []), "date", "time", "input"];
/// What each menu entry inserts; `{input:…}` comes with an example prompt to edit.
const INSERTS = { input: "{input:Prompt}" };

/// Insert `token` into `el` (an input or textarea) at its selection, returning the new value.
export function insertAtCursor(el, value, token) {
  const text = value ?? "";
  const start = el?.selectionStart ?? text.length;
  const end = el?.selectionEnd ?? text.length;
  return { next: text.slice(0, start) + token + text.slice(end), caret: start + token.length };
}

export function PlaceholderMenu({ inputRef, value, onInsert }) {
  const [open, setOpen] = useState(false);
  const t = strings.placeholders;
  const pick = (name) => {
    const el = inputRef.current;
    const { next, caret } = insertAtCursor(el, value, INSERTS[name] ?? `{${name}}`);
    onInsert(next);
    setOpen(false);
    // Put the cursor after the token once React has rendered the new value.
    requestAnimationFrame(() => { el?.focus(); el?.setSelectionRange?.(caret, caret); });
  };
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button type="button" variant="ghost" size="icon" className="size-7 shrink-0" aria-label={t.insert} title={t.insert}>
          <Braces className="size-4" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" className="w-64 p-1">
        <div className="px-2 pb-1 pt-1.5 text-xs font-medium text-muted-foreground">{t.insert}</div>
        {PLACEHOLDER_TOKENS.map((name) => (
          <button key={name} type="button" onClick={() => pick(name)}
            className="flex w-full items-center justify-between gap-3 rounded-sm px-2 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:bg-accent">
            <span>{t.names[name]}</span>
            <code className="text-xs text-muted-foreground">{INSERTS[name] ?? `{${name}}`}</code>
          </button>
        ))}
        <p className="px-2 pb-1.5 pt-1 text-xs text-muted-foreground">{t.help}</p>
      </PopoverContent>
    </Popover>
  );
}
