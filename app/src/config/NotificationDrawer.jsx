import { Bell } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { EmptyState } from "@/components/app-ui";
import { cn } from "@/lib/utils";
import { strings } from "@/lib/i18n";

/// The level as a status light, like StatusLight's: red for errors, green for done, dim for info.
const LEVEL_LIGHT = {
  error: "bg-destructive",
  success: "bg-success",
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
  const t = strings.notifications;
  const label = errorCount ? t.button_errors.replace("{n}", errorCount) : t.button_title;

  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button variant="ghost" size="icon" title={label} aria-label={label} className="relative">
          <Bell />
          {errorCount > 0 && (
            <span className="absolute right-2 top-2 size-2 rounded-full bg-destructive" />
          )}
        </Button>
      </PopoverTrigger>
      <PopoverContent align="end" sideOffset={6} className="flex max-h-[min(480px,70vh)] w-[360px] flex-col overflow-hidden p-0">
        <div className="flex items-center justify-between gap-3 py-3 pl-4 pr-2">
          <div className="flex min-w-0 flex-col gap-1">
            <h2 className="text-[15px] font-semibold leading-tight">{t.sheet_title}</h2>
            <span className="text-xs text-muted-foreground">{strings.notifications.description}</span>
          </div>
          <Button variant="ghost" size="sm" onClick={onClearAll} disabled={notifications.length === 0}>
            {strings.notifications.clear_all}
          </Button>
        </div>
        <div className="min-h-0 flex-1 overflow-y-auto border-t scroll-thin">
          {notifications.length === 0 ? (
            <EmptyState title={t.empty} message={t.empty_hint} />
          ) : notifications.map(n => (
            <div key={n.id} className="flex items-start gap-3 border-b px-4 py-3 last:border-b-0">
              <span aria-hidden className="flex h-5 shrink-0 items-center">
                <span className={cn("size-2 rounded-full", LEVEL_LIGHT[n.level] ?? "bg-muted-foreground/50")} />
              </span>
              <div className="flex min-w-0 flex-col gap-0.5">
                <span className="select-text break-words text-sm leading-5">
                  <span className="sr-only">{t[`level_${n.level}`] ?? t.level_info}: </span>{n.message}
                </span>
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
