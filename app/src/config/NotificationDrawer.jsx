import { Bell } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { cn } from "@/lib/utils";
import { strings } from "@/lib/i18n";

/// The level as a status light, like StatusLight's: red for errors, aqua for done, dim for info.
const LEVEL_LIGHT = {
  error: "bg-destructive",
  success: "bg-primary",
};

/// Today: the time. Earlier: a short date and the time (the year only when it differs).
function formatTime(iso) {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  const now = new Date();
  const time = d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (d.toDateString() === now.toDateString()) return time;
  const date = d.toLocaleDateString(undefined, d.getFullYear() === now.getFullYear()
    ? { month: "short", day: "numeric" }
    : { year: "numeric", month: "short", day: "numeric" });
  return `${date}, ${time}`;
}

function formatFullTime(iso) {
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? iso : d.toLocaleString();
}

/// Toolbar item that opens the activity history in a popover.
export function NotificationDrawer({ notifications, onClearAll }) {
  const errorCount = notifications.filter(n => n.level === "error").length;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="ghost" size="icon" title={strings.notifications.button_title} aria-label={strings.notifications.button_title} className="relative">
          <Bell />
          {errorCount > 0 && (
            <span className="absolute right-2 top-2 size-2 rounded-full bg-destructive" />
          )}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" sideOffset={6} className="flex max-h-[min(480px,70vh)] w-[360px] flex-col p-0">
        <div className="flex items-center justify-between gap-3 py-3 pl-4 pr-2">
          <div className="flex min-w-0 flex-col gap-1">
            <span className="text-sm font-medium leading-none">{strings.notifications.sheet_title}</span>
            <span className="text-xs text-muted-foreground">{strings.notifications.description}</span>
          </div>
          <Button variant="ghost" size="sm" onClick={onClearAll} disabled={notifications.length === 0}>
            {strings.notifications.clear_all}
          </Button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto border-t scroll-thin">
          {notifications.length === 0 ? (
            <p className="py-8 text-center text-sm text-muted-foreground">{strings.notifications.empty}</p>
          ) : notifications.map(n => (
            <div key={n.id} className="flex items-start gap-3 border-b px-4 py-3 last:border-b-0">
              <span aria-hidden className="flex h-5 shrink-0 items-center">
                <span className={cn("size-2 rounded-full", LEVEL_LIGHT[n.level] ?? "bg-muted-foreground/50")} />
              </span>
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="select-text break-words text-sm leading-5">{n.message}</span>
                <time dateTime={n.timestamp} title={formatFullTime(n.timestamp)} className="text-xs tabular-nums text-muted-foreground">
                  {formatTime(n.timestamp)}
                </time>
              </div>
            </div>
          ))}
        </div>
      </PopoverContent>
    </Popover>
  );
}
