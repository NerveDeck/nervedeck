// A button that records keys: what it holds as keycaps, or that it is listening.
import { forwardRef } from "react";
import { Button } from "@/components/ui/button";
import { Keycaps } from "@/components/Keycaps";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";

/// `label` ("Ctrl + Alt + Space") or `keys` (["Ctrl", "Alt"]): the binding it holds, if any.
/// `name`: what is recorded, for screen readers. The rest goes to the button.
export const RecordButton = forwardRef(({ recording, recordingText = strings.topBar.recording_short, label, keys, name, placeholder, className, ...props }, ref) => {
  const shown = keys?.length ? keys.join(" + ") : label;
  return (
    <Button ref={ref} type="button" variant="outline" size="sm" title={strings.topBar.keybind_tooltip}
      aria-label={[name, recording ? recordingText : shown || placeholder].filter(Boolean).join(": ")}
      className={cn("min-w-0 flex-1 justify-center", recording && "border-destructive/50 bg-destructive/5 ring-[3px] ring-destructive/15", className)} {...props}>
      {recording ? (
        <span className="flex min-w-0 items-center gap-2 truncate text-destructive">
          <span aria-hidden className="size-2 shrink-0 rounded-full bg-destructive [animation:pulse-dot_1s_ease-in-out_infinite]" />
          {recordingText}
        </span>
      ) : shown ? (
        <Keycaps label={label} keys={keys?.length ? keys : undefined} animate className="overflow-hidden" />
      ) : (
        <span className="truncate text-muted-foreground">{placeholder}</span>
      )}
    </Button>
  );
});
RecordButton.displayName = "RecordButton";
