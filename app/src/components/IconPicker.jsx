// Icon picker: the icon well button opens the icon browser in a popover
// anchored to it (as macOS pickers do), floating over the canvas instead of
// taking a column, so it fits any window width.
import { lazy, Suspense, useState } from "react";
import { Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Icon } from "@/components/Icon";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";

const IconPickerBrowser = lazy(() => import("./IconPickerBrowser.jsx").then((mod) => ({ default: mod.IconPickerBrowser })));

export function IconPicker({ value, onChange, disabled = false, className, imageClassName, side = "left", align = "start", children }) {
  const [open, setOpen] = useState(false);
  return (
    <Popover open={open && !disabled} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="outline"
          disabled={disabled}
          aria-expanded={open}
          className={cn("min-w-10 w-full justify-center px-2", open && "ring-1 ring-ring", className)}
          title={disabled ? strings.iconPicker.controlled_tooltip : strings.iconPicker.choose_tooltip}
        >
          <Icon value={value} className={cn("size-7", imageClassName)} fallback={<Plus className="text-muted-foreground" />} />
          {children}
        </Button>
      </PopoverTrigger>
      <PopoverContent
        side={side}
        align={align}
        sideOffset={10}
        collisionPadding={12}
        className="flex h-[min(620px,var(--radix-popover-content-available-height))] w-[min(500px,calc(100vw-24px))] flex-col overflow-hidden p-0"
      >
        <Suspense fallback={<IconPickerFallback />}>
          <IconPickerBrowser
            value={value}
            onPick={(v) => { onChange?.(v); setOpen(false); }}
            onClose={() => setOpen(false)}
            className="h-full w-full border-l-0 bg-transparent"
          />
        </Suspense>
      </PopoverContent>
    </Popover>
  );
}

function IconPickerFallback() {
  return (
    <div className="flex min-h-0 flex-1 items-center justify-center p-6 text-xs text-muted-foreground">
      {strings.iconPicker.loading}
    </div>
  );
}
