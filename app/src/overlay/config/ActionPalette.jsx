// The editor's drawer of actions, in the right panel: every item type and action as a keycap in the
// colour of what it does (lib/kinds.js), its name under it. A search on top, then a Keys tab and a
// Dials tab (one at a time), each in groups: Layout first (the host's own kinds that go on that
// control), then one group per plugin. Drag a cap onto the canvas (or a folder, or a workflow's step
// list), or click it to add it to the open ring or grid; Enter in the search adds the first one.
// One drawer shared by the Overlay and Deck editors (config/Studio.jsx).
import { useRef, useState } from "react";
import { IconWell, InkIcon } from "@/components/Icon";
import { isCustomIcon } from "@/lib/icons";
import { announce } from "@/lib/announce";
import { actionColor, kindColor } from "@/lib/kinds";
import { SearchField } from "@/components/ui/search-field";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { getActionsByPlugin } from "@/lib/actions";
import { actionReads } from "@/lib/context-labels";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useOverlayEditor } from "./store";
import { useFirstSessionsHint } from "@/components/editor";
import { Button } from "@/components/ui/button";
import { EmptyState } from "@/components/app-ui";
import { useOptionalConfigStore } from "@/config/store";
import { useProfileTypes } from "@/lib/profileTypes";

/// The two tabs: which item type and catalog action type each gathers. A layout kind named
/// `dial_…` belongs on the Dials tab, every other one on Keys (it is assigned to a key).
const SECTIONS = [
  { id: "key", title: () => strings.actionPalette.filter_keys, layout: (k) => !k.startsWith("dial_") },
  { id: "dial", title: () => strings.actionPalette.filter_dials, layout: (k) => k.startsWith("dial_") },
];

/// One draggable cap. `unavailable`: a reason it can't be placed (its plugin needs setup).
function Item({ payload, icon, iconValue, name, tip, onAdd, color, unavailable }) {
  const cap = useRef(null);
  return (
    <button
      type="button"
      data-cap={unavailable ? undefined : payload}
      draggable={!unavailable}
      aria-disabled={unavailable ? true : undefined}
      onDragStart={(e) => { if (unavailable) { e.preventDefault(); return; }
        e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("slice-kind", payload);
        // Only the cap itself, not its name.
        e.dataTransfer.setDragImage(cap.current, cap.current.offsetWidth / 2, cap.current.offsetHeight / 2); }}
      onClick={() => { if (!unavailable) onAdd(payload); }}
      title={[name, unavailable, tip].filter(Boolean).join("\n")}
      style={{ "--c": color }}
      className={cn("press flex min-w-0 flex-col items-center gap-1.5 rounded-xl px-1 py-2 outline-none focus-visible:ring-2 focus-visible:ring-ring",
        unavailable ? "opacity-55 saturate-50" : "hover:bg-[var(--hover)]")}
    >
      <span ref={cap} className="cap flex size-12 shrink-0 items-center justify-center rounded-[14px]">
        {iconValue !== undefined
          ? <InkIcon value={iconValue} className={isCustomIcon(iconValue) ? "size-6" : "size-[22px]" /* a plugin's icon has a margin of its own */} fallback={<span className="text-lg font-bold leading-none">{(name || "?").trim().slice(0, 1).toUpperCase()}</span>} />
          : <span className="[&_svg]:size-[22px]">{icon}</span>}
      </span>
      <span className="line-clamp-2 w-full text-balance text-center text-xs leading-tight text-foreground">{name}</span>
    </button>
  );
}

/// A headed group of caps; the heading stays in view while its caps scroll. `extra` sits at its end.
function Group({ title, icon, extra, children }) {
  return (
    <section className="pb-3">
      <div className="sticky top-0 z-10 flex h-9 items-center gap-2 bg-panel px-2">
        {icon && <IconWell value={icon} className="size-5 rounded-md" glyphClassName="size-4" />}
        <h2 className="min-w-0 flex-1 truncate text-sm font-semibold">{title}</h2>
        {extra}
      </div>
      <div className="grid grid-cols-3 gap-1">{children}</div>
    </section>
  );
}

/// `onRefused(key)`: a `strings.configApp` key when an item can't be added here.
///
/// `filters`: an optional `[state, setState]` pair holding `{ search, tab }`, so the owner
/// keeps them while the list is away (the Studio, across editors). `tab`: the one picked, "key" or "dial".
export function ActionPalette({ onRefused, filters }) {
  const { model, profile, path, commit, ring, setSelectedId, target, index } = useOverlayEditor();
  const openPluginSetup = useOptionalConfigStore()?.openPluginSetup;
  const s = strings.sliceConfig;
  const own = useState({ search: "", tab: "key" });
  const [{ search, tab: tabChoice }, setFilters] = filters ?? own;
  const setSearch = (v) => setFilters((f) => ({ ...f, search: v }));
  const q = search.trim().toLowerCase();
  const t = strings.overlay;
  const ap = strings.actionPalette;
  const showHint = useFirstSessionsHint("palette");

  const add = (payload) => {
    if (!profile) return;
    const item = model.itemFromPayload(payload, model.typeNames, (index?.profiles ?? []).filter((p) => p.id !== profile.id));
    if (!item) return;
    if (!model.allowType(item.kind.type, path, profile)) { onRefused?.("notify_folder_in_folder"); return; }
    let placed = false;
    // Into the empty cell picked on the canvas, when it takes this kind.
    commit(() => { placed = model.insertItem(ring, item, profile, path, target ? ring.indexOf(target) : -1); });
    if (placed) { setSelectedId(item.id); announce(t.added.replace("{name}", item.label || strings.common.unnamed)); }
    else onRefused?.("notify_grid_full");
  };

  // Only the kinds this profile's type supports (`lib/profileTypes.js`).
  useProfileTypes();
  const offered = (k) => model.allowType(k, path, profile) && (model.supports?.(profile, k) ?? true);
  const layoutKinds = model.ITEM_TYPES.filter((k) => !model.ACTION_FILTER[k] && offered(k) && !model.paletteHidden?.includes(k));
  const matches = (...texts) => !q || texts.some((x) => x?.toLowerCase().includes(q));

  // A tab is there when this level has something for it, whatever the search says.
  const tabs = SECTIONS.map((sec) => {
    const actionType = model.ITEM_TYPES.includes(sec.id) && offered(sec.id) ? model.ACTION_FILTER[sec.id] : null;
    const plugins = (actionType ? getActionsByPlugin([actionType]) : [])
      // NerveDeck's own first, plugins that need setup last.
      .sort((a, b) => (a.pluginId === "nervedeck-actions" ? -1 : b.pluginId === "nervedeck-actions" ? 1
        : (a.setupRequired - b.setupRequired) || a.pluginName.localeCompare(b.pluginName)))
      .filter((p) => p.items.length);
    const layout = layoutKinds.filter((k) => sec.layout(k));
    return { ...sec, any: plugins.length > 0 || layout.length > 0,
      plugins: plugins.map((p) => ({ ...p, items: p.items.filter((a) => matches(a.label, a.id, p.pluginName)) })).filter((p) => p.items.length),
      layout: layout.filter((k) => matches(model.typeNames[k])) };
  }).filter((sec) => sec.any);
  // A picked tab this level doesn't have (a wheel's actions are all keys) shows the one it has;
  // the pick is kept for when it is back.
  const tab = tabs.some((x) => x.id === tabChoice) ? tabChoice : tabs[0]?.id;
  const setTab = (id) => setFilters((f) => ({ ...f, tab: id }));

  return (
    <section data-palette className="flex min-h-0 flex-1 flex-col">
      <Tabs value={tab ?? ""} onValueChange={setTab} className="flex min-h-0 flex-1 flex-col">
        <div className="flex flex-col gap-2 p-3 pb-2">
          <SearchField value={search} onChange={setSearch} placeholder={strings.actionPanel.search_placeholder} aria-label={strings.actionPanel.search_placeholder}
            onEnter={() => { if (q) document.querySelector("[data-palette] [data-state=active] [data-cap]")?.click(); }} />
          {/* A level that only takes keys needs no choice. */}
          {tabs.length > 1 && (
            <TabsList className="grid w-full auto-cols-fr grid-flow-col">
              {tabs.map((sec) => (
                <TabsTrigger key={sec.id} value={sec.id} className="gap-1.5">
                  {sec.title()}
                </TabsTrigger>
              ))}
            </TabsList>
          )}
          {showHint && <p className="text-xs text-muted-foreground">{t.palette_hint}</p>}
        </div>
        {/* Each tab scrolls on its own. */}
        {tabs.map((sec) => (
          <TabsContent key={sec.id} value={sec.id} className="mt-0 min-h-0 flex-1 overflow-y-auto rounded-b-2xl px-2 scroll-thin">
            {sec.layout.length > 0 && (
              <Group title={ap.section_layout}>
                {sec.layout.map((k) => {
                  const TypeIcon = model.TYPE_ICONS[k];
                  return <Item key={k} payload={`slice-type:${k}`} icon={<TypeIcon />} name={model.typeNames[k]} onAdd={add} color={kindColor(k)} />;
                })}
              </Group>
            )}
            {sec.plugins.map((p) => {
              return (
                <Group key={p.pluginId} title={p.pluginName} icon={p.pluginIcon}
                  extra={p.setupRequired && (openPluginSetup
                    ? <Button variant="outline" size="sm" className="h-6 shrink-0 px-2 text-xs" title={strings.plugins.setup_required_badge} onClick={() => openPluginSetup(p.pluginId)}>{s.set_up}</Button>
                    : <span className="shrink-0 text-xs font-medium text-warning">{strings.plugins.setup_required_badge}</span>)}>
                  {p.items.map((a) => (
                    <Item key={a.id} payload={`action:${p.pluginId}/${a.id}`} iconValue={a.icon ?? null}
                      name={a.label} tip={actionReads(a.needs)} onAdd={add} color={actionColor({ ...a, pluginId: p.pluginId })}
                      unavailable={p.setupRequired ? s.needs_setup.replace("{plugin}", p.pluginName) : undefined} />
                  ))}
                </Group>
              );
            })}
            {!sec.layout.length && !sec.plugins.length && <EmptyState title={ap.no_match} message={ap.no_match_hint} />}
          </TabsContent>
        ))}
        {tabs.length === 0 && <EmptyState title={ap.no_match} message={ap.no_match_hint} />}
      </Tabs>
    </section>
  );
}
