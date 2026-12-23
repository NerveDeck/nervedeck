// Ctrl/⌘ K: type a few letters of a page, profile or plugin and Enter goes there.
import { useEffect, useState } from "react";
import { defaultFilter } from "cmdk";
import { Disc3, Grid2x2, Palette, Puzzle, Settings, Smartphone } from "lucide-react";
import { Command, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from "@/components/ui/command";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { InkIcon } from "@/components/Icon";
import { Keycaps } from "@/components/Keycaps";
import { deckApi } from "@/deck/config/model";
import { strings } from "@/lib/i18n";
import { profileColor } from "@/lib/kinds";
import { IS_MAC } from "@/lib/platform";
import { getPlugins } from "@/lib/plugins";
import { openProfileIn, overlayApi } from "@/overlay/config/store";

const PAGES = [
  ["overlays", Disc3, "key"], ["decks", Grid2x2, "orange"], ["devices", Smartphone, "pink"],
  ["plugins", Puzzle, "folder"], ["themes", Palette, "indigo"], ["settings", Settings, "green"],
];
const PROFILES = [["overlays", overlayApi, "items", Disc3], ["decks", deckApi, "slices", Grid2x2]];

/// Matches what an entry says, not the id it is told apart by.
const byName = (_, search, keywords) => defaultFilter((keywords ?? []).join(" "), search);

/// Whether the event is this window's Go to shortcut (Ctrl+K stays the Mac's own in text fields).
const isShortcut = (e) => (IS_MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k";

function Entry({ value, keywords, color, icon, children, hint, onSelect }) {
  return (
    <CommandItem value={value} keywords={keywords} onSelect={onSelect} className="h-11 gap-3 rounded-xl px-2.5 font-medium">
      <span aria-hidden className="cap flex size-7 shrink-0 items-center justify-center rounded-lg" style={{ "--c": color }}>{icon}</span>
      <span className="min-w-0 flex-1 truncate">{children}</span>
      {hint && <span className="shrink-0 text-xs font-normal text-muted-foreground">{hint}</span>}
    </CommandItem>
  );
}

/// `onPage(view)` shows a page (an editor's own one, not its settings); `onPlugin(id)` a plugin's.
export function QuickSwitch({ open, onOpenChange, onPage, onPlugin }) {
  const t = strings.quickSwitch;
  // null until read, and the list waits for it: what comes first in it is what Enter picks.
  const [profiles, setProfiles] = useState(null);
  useEffect(() => {
    const onKey = (e) => {
      if (!isShortcut(e)) return;
      // Another dialog is asking something: that comes first.
      if (!open && document.querySelector("[role=dialog],[role=alertdialog]")) return;
      e.preventDefault();
      onOpenChange(!open);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onOpenChange]);
  // Read as it opens: profiles may have changed on a page that isn't open.
  useEffect(() => {
    if (!open) return undefined;
    let live = true;
    setProfiles(null);
    Promise.all(PROFILES.map(async ([view, api, key, Glyph]) => {
      const index = await api.getIndex().catch(() => null);
      return (index?.profiles ?? []).map((p) => ({ ...p, view, key, Glyph }));
    })).then((lists) => { if (live) setProfiles(lists.flat()); });
    return () => { live = false; };
  }, [open]);

  // The built-in actions are no plugin to look at.
  const plugins = open ? getPlugins().filter((p) => p.supported && p.pluginId !== "nervedeck-actions") : [];
  const go = (then) => () => { onOpenChange(false); then(); };
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent plain className="top-[18%] max-w-[560px] translate-y-0 gap-0 overflow-hidden rounded-3xl p-0">
        <DialogTitle className="sr-only">{t.title}</DialogTitle>
        <DialogDescription className="sr-only">{t.hint}</DialogDescription>
        <Command label={t.title} loop filter={byName} className="bg-transparent">
          <CommandInput placeholder={t.placeholder} className="h-14 text-[15px]" />
          <CommandList className="max-h-[min(420px,60vh)] px-1.5 pb-1.5 scroll-thin">
            {profiles && <CommandEmpty>{t.empty}</CommandEmpty>}
            {profiles?.length > 0 && (
              <CommandGroup heading={t.profiles}>
                {profiles.map(({ id, name, icon, view, key, Glyph, ...p }) => (
                  <Entry key={`${view}:${id}`} value={`${view}:${id}`} keywords={[name, strings.nav[view]]} color={profileColor({ id, name, icon, ...p })}
                    icon={<InkIcon value={icon ?? null} className="size-4" fallback={<Glyph className="size-4" />} />} hint={strings.nav[view]}
                    onSelect={go(() => { openProfileIn(key, id); onPage(view); })}>
                    {name}
                  </Entry>
                ))}
              </CommandGroup>
            )}
            {profiles && <CommandGroup heading={t.pages}>
              {PAGES.map(([view, Glyph, color], i) => (
                <Entry key={view} value={`page:${view}`} keywords={[strings.nav[view]]} color={`var(--kind-${color})`} icon={<Glyph className="size-4" />}
                  hint={view === "settings" ? null : <Keycaps keys={[IS_MAC ? "⌘" : "Ctrl", String(i + 1)]} />} onSelect={go(() => onPage(view))}>
                  {strings.nav[view]}
                </Entry>
              ))}
            </CommandGroup>}
            {profiles && plugins.length > 0 && (
              <CommandGroup heading={t.plugins}>
                {plugins.map((p) => (
                  <Entry key={p.pluginId} value={`plugin:${p.pluginId}`} keywords={[p.pluginName]} color="var(--kind-folder)"
                    icon={<InkIcon value={p.pluginIcon ?? null} className="size-4" fallback={<Puzzle className="size-4" />} />} onSelect={go(() => onPlugin(p.pluginId))}>
                    {p.pluginName}
                  </Entry>
                ))}
              </CommandGroup>
            )}
          </CommandList>
        </Command>
      </DialogContent>
    </Dialog>
  );
}
