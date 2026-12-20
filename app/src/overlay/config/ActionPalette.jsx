// The editor's action list, in the right panel: the model's item types and actions. A search on
// top, then a Keys tab and a Dials tab (one at a time), each a list in groups: Layout first (the
// host's own kinds that go on that control), then one group per plugin. Drag a row onto the canvas (or a
// folder, or a workflow's step list), or click it to add it to the open ring or grid.
// One list shared by the Overlay and Deck editors (config/Studio.jsx).
import { useRef, useState } from "react";
import { IconWell, InkIcon } from "@/components/Icon";
import { kindColor } from "@/lib/kinds";
import { SearchField } from "@/components/ui/search-field";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { getActionsByPlugin } from "@/lib/actions";
import { actionReads } from "@/lib/context-labels";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { useOverlayEditor } from "./store";
import { useFirstSessionsHint } from "@/components/editor";
import { Button } from "@/components/ui/button";
import { useOptionalConfigStore } from "@/config/store";
import { useProfileTypes } from "@/lib/profileTypes";

/// The two tabs: which item type and catalog action type each gathers. A layout kind named
/// `dial_…` belongs on the Dials tab, every other one on Keys (it is assigned to a key).
const SECTIONS = [
  { id: "key", color: "key", title: () => strings.actionPalette.filter_keys, layout: (k) => !k.startsWith("dial_") },
  { id: "dial", color: "dial", title: () => strings.actionPalette.filter_dials, layout: (k) => k.startsWith("dial_") },
];

/// One draggable row. `unavailable`: a reason it can't be placed (its plugin needs setup).
function Item({ payload, icon, iconValue, name, tip, onAdd, round, color, unavailable }) {
  const tile = useRef(null);
  return (
    <button
      type="button"
      draggable={!unavailable}
      aria-disabled={unavailable ? true : undefined}
      onDragStart={(e) => { if (unavailable) { e.preventDefault(); return; }
        e.dataTransfer.effectAllowed = "copy"; e.dataTransfer.setData("slice-kind", payload);
        // Preview just the icon tile, not the whole row.
        e.dataTransfer.setDragImage(tile.current, tile.current.offsetWidth / 2, tile.current.offsetHeight / 2); }}
      onClick={() => { if (!unavailable) onAdd(payload); }}
      title={[name, unavailable, tip].filter(Boolean).join("\n")}
      style={{ "--c": color }}
      className={cn("press flex w-full items-center gap-2.5 rounded-lg px-2 py-1 text-left outline-none focus-visible:ring-[3px] focus-visible:ring-ring/40",
        unavailable ? "cursor-default opacity-45 saturate-0" : "hover:bg-[var(--hover)]")}
    >
      <span ref={tile}
        className={cn("flex size-8 shrink-0 items-center justify-center text-[var(--c)] ring-1 ring-[color-mix(in_oklab,var(--c)_22%,transparent)]",
          round ? "rounded-full" : "rounded-[9px]")}
        style={{ background: "linear-gradient(180deg, var(--card), color-mix(in oklab, var(--c) 12%, var(--card)))" }}>
        {iconValue !== undefined
          ? <InkIcon value={iconValue} className="size-4" fallback={<span className="size-1.5 rounded-full bg-current" />} />
          : <span className="[&_svg]:size-4">{icon}</span>}
      </span>
      <span className="min-w-0 flex-1 truncate text-[13px] text-foreground">{name}</span>
    </button>
  );
}

/// A headed group of rows; the heading stays in view while its rows scroll. `extra` sits at its end.
function Group({ title, icon, extra, children }) {
  return (
    <div className="pb-2">
      <div className="sticky top-0 z-10 flex h-8 items-center gap-2 bg-background/95 px-2 backdrop-blur">
        {icon && <IconWell value={icon} className="size-5 rounded-md bg-card ring-1 ring-border" glyphClassName="size-3.5" />}
        <h3 className="min-w-0 flex-1 truncate text-[13px] font-semibold">{title}</h3>
        {extra}
      </div>
      <div className="flex flex-col">{children}</div>
    </div>
  );
}

/// `onRefused(key)`: a `strings.configApp` key when an item can't be added here.
///
/// `filters`: an optional `[state, setState]` pair holding `{ search, tab }`, so the owner
/// keeps them while the list is away (the Studio, across editors). `tab`: the one picked, "key" or "dial".
export function ActionPalette({ onRefused, filters }) {
  const { model, profile, path, commit, ring, setSelectedId, index } = useOverlayEditor();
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
    commit(() => { placed = model.insertItem(ring, item, profile, path); });
    if (placed) setSelectedId(item.id);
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
    <section data-palette className="flex min-h-0 flex-1 flex-col bg-background">
      <Tabs value={tab ?? ""} onValueChange={setTab} className="flex min-h-0 flex-1 flex-col">
        <div className="flex flex-col gap-2 border-b p-3">
          <SearchField value={search} onChange={setSearch} placeholder={strings.actionPanel.search_placeholder} />
          {tabs.length > 0 && (
            <TabsList className="grid w-full auto-cols-fr grid-flow-col">
              {tabs.map((sec) => (
                <TabsTrigger key={sec.id} value={sec.id} className="gap-1.5">
                  <span aria-hidden className="size-2 rounded-full" style={{ background: kindColor(sec.color) }} />
                  {sec.title()}
                </TabsTrigger>
              ))}
            </TabsList>
          )}
          {showHint && <p className="text-xs text-muted-foreground">{t.palette_hint}</p>}
        </div>
        {/* Each tab scrolls on its own. */}
        {tabs.map((sec) => (
          <TabsContent key={sec.id} value={sec.id} className="mt-0 min-h-0 flex-1 overflow-y-auto px-1.5 py-1 scroll-thin">
            {sec.layout.length > 0 && (
              <Group title={ap.section_layout}>
                {sec.layout.map((k) => {
                  const TypeIcon = model.TYPE_ICONS[k];
                  return <Item key={k} payload={`slice-type:${k}`} icon={<TypeIcon />} name={model.typeNames[k]} onAdd={add} round={model.roundItems} color={kindColor(k)} />;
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
                      name={a.label} tip={actionReads(a.needs)} onAdd={add} round={model.roundItems} color={kindColor(sec.color)}
                      unavailable={p.setupRequired ? s.needs_setup.replace("{plugin}", p.pluginName) : undefined} />
                  ))}
                </Group>
              );
            })}
            {!sec.layout.length && !sec.plugins.length && <p className="px-2.5 py-1 text-xs text-muted-foreground">{ap.no_match}</p>}
          </TabsContent>
        ))}
        {tabs.length === 0 && <p className="px-4 py-3 text-xs text-muted-foreground">{ap.no_match}</p>}
      </Tabs>
    </section>
  );
}
