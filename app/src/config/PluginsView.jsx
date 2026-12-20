import { useEffect, useMemo, useRef, useState } from "react";
import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
import { Blocks, ChevronLeft, Download, FileText, FolderOpen, LayoutGrid, Play, RefreshCw, Settings2, Square, X } from "lucide-react";
import { CardGrid, ChipBar, GetButton, HeroCarousel, HeroSlide, Shelf, ShelfTitle, StoreCard, StoreHeader, StorePage, StoreTabs } from "@/components/store";
import { profileColor } from "@/lib/kinds";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle,
} from "@/components/ui/dialog";
import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent,
  AlertDialogDescription, AlertDialogFooter, AlertDialogHeader, AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { toast } from "@/lib/notifyToast";
import { api, listen } from "@/lib/tauri";
import { CompanionBadge, CompanionLinks } from "@/components/PluginNeeds";
import { companionStatus, missingCompanions, usePluginCompanions } from "@/lib/plugins/companions";
import { Icon, InkIcon } from "@/components/Icon";
import { isCustomIcon } from "@/lib/icons";
import { KnobLoader } from "@/components/KnobLoader";
import { Markdown } from "@/components/Markdown";
import { Page, PageHeader, SettingsGroup, SettingsRow, StatusBadge, groupBoxClass } from "@/components/app-ui";
import { SidebarBody, SidebarCard, SidebarItem, SidebarPortal, SidebarSection, WithRightPanel } from "@/components/shell";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useConfigStore } from "@/config/store";
import { SearchField } from "@/components/ui/search-field";
import { cn } from "@/lib/utils";
import { resolveIconRef } from "@/lib/plugins";
import { strings } from "@/lib/i18n";
import { isNewerVersion } from "@/lib/version";
import { PLATFORM_NAME, supportsPlatform } from "@/lib/platform";
import { actionReads } from "@/lib/context-labels";
import { InfoHint } from "@/overlay/config/form";
import { withError, userError } from "@/lib/userError";

/// A plugin's app icon. A logo (image file or registry URL) sits on a white tile; a plain glyph
/// is drawn white on a tile of the plugin's colour.
/// A plugin's full app icon (`icons/app-icon.svg`, a squircle tile made for this): shown edge to edge.
const isAppIcon = (v) => typeof v === "string" && /(^|\/)app-icon\.(svg|png)$/i.test(v.split("?")[0]);

function PluginAvatar({ plugin, className = "size-10" }) {
  const glyphOnly = !!plugin.iconRef && !isCustomIcon(plugin.iconRef) && !plugin.iconUrl;
  const appIcon = isAppIcon(plugin.iconUrl) ? plugin.iconUrl : isAppIcon(plugin.iconRef) ? plugin.iconRef : null;
  if (appIcon) {
    return (
      <div className={cn("flex shrink-0 items-center justify-center overflow-hidden rounded-[22%]", className)}>
        {appIcon === plugin.iconUrl
          ? <img src={appIcon} alt="" draggable={false} className="size-full object-contain" />
          : <Icon value={appIcon} className="size-full object-contain p-0" />}
      </div>
    );
  }
  const fallback = <Blocks className="size-1/2" />;
  if (glyphOnly || (!plugin.iconRef && !plugin.iconUrl)) {
    const c = pluginColor(plugin);
    return (
      <div className={cn("flex shrink-0 items-center justify-center overflow-hidden rounded-[22%] text-white shadow-[inset_0_1px_0_rgb(255_255_255/0.3)]", className)}
        style={{ background: `linear-gradient(160deg, color-mix(in oklab, ${c} 62%, white), ${c} 55%, color-mix(in oklab, ${c} 70%, black))` }}>
        {plugin.iconRef ? <InkIcon value={plugin.iconRef} className="size-[54%]" fallback={fallback} /> : fallback}
      </div>
    );
  }
  return (
    <div className={cn("flex shrink-0 items-center justify-center overflow-hidden rounded-[22%] border bg-white", className)}>
      {plugin.iconRef && isCustomIcon(plugin.iconRef) ? (
        <Icon value={plugin.iconRef} className="size-full p-[16%]" fallback={fallback} />
      ) : (
        <img src={plugin.iconUrl} alt="" draggable={false} className="size-full object-contain p-[16%]" />
      )}
    </div>
  );
}

/// The line for a plugin NerveDeck's policy disabled or withdrew (`policy` from `get_plugins`).
function policyNote(policy) {
  if (policy?.disabled) return strings.plugins.disabled_by_nervedeck.replace("{reason}", policy.disabled);
  if (policy?.yanked) return strings.plugins.version_withdrawn.replace("{reason}", policy.yanked);
  return null;
}

function unsupportedText() {
  return strings.plugins.unsupported_badge.replace("{os}", PLATFORM_NAME);
}

function SectionNote({ children }) {
  return <div className="px-4 py-6 text-center text-sm text-muted-foreground">{children}</div>;
}

/// A plugin's tint: its own colour slot, picked from its id (lib/kinds.js), so its cards,
/// hero and detail header always match.
const pluginColor = (plugin) => profileColor({ id: plugin.registry?.portableId ?? plugin.id });
const FOURTEEN_DAYS = 14 * 24 * 3600 * 1000;
const isNew = (plugin) => { const t = Date.parse(plugin.registry?.released ?? ""); return Number.isFinite(t) && Date.now() - t < FOURTEEN_DAYS; };
const isFirstParty = (plugin) => !!plugin.registry?.firstParty || plugin.registry?.badges?.includes?.("nervedeck") || plugin.authorText === "NerveDeck";

/// The pill a plugin card carries: Get → (progress) → Open; Set up / Update when it needs one.
function pluginPill(plugin, { installingId, onInstallFromRegistry, onSetup, onOpen }) {
  const p = strings.plugins;
  if (installingId === plugin.id) return <GetButton state="busy" />;
  if (!plugin.installed) return <GetButton state="get" label={p.get} disabled={plugin.unsupported} onClick={() => onInstallFromRegistry(plugin)} />;
  if (plugin.setupRequired) return <GetButton state="setup" label={p.set_up} onClick={() => onSetup(plugin.id, plugin.name)} />;
  if (plugin.updateAvailable) return <GetButton state="update" label={p.update} onClick={() => onInstallFromRegistry(plugin)} />;
  return <GetButton state="open" label={p.open} onClick={() => onOpen(plugin.id)} />;
}

/// The run dot of an installed plugin: green running, red crashed, grey stopped.
function RunDot({ status, className }) {
  if (!status) return null;
  return (
    <span title={strings.plugins[`status_${status}`] ?? status}
      className={cn("size-2 shrink-0 rounded-full", status === "running" ? "bg-success" : status === "crashed" ? "bg-destructive" : "bg-muted-foreground/40", className)} />
  );
}

/// Who made it and which version, set as quiet mono meta; "New" in the accent when it is.
function PluginMeta({ plugin, className }) {
  const who = isFirstParty(plugin) ? strings.plugins.badge_nervedeck : plugin.authorText;
  return (
    <span className={cn("min-w-0 truncate text-xs tabular-nums text-muted-foreground", className)}>
      {[who, plugin.versionText].filter(Boolean).join(" · ")}
      {isNew(plugin) && !plugin.installed && <span className="text-primary"> · {strings.plugins.badge_new}</span>}
    </span>
  );
}

/// A store card: the plugin's app icon, its name with the run dot, two lines, then meta and the pill.
function PluginCard({ plugin, focused, onFocus, onOpen, pill }) {
  const status = plugin.installed && !plugin.setupRequired ? plugin.status : null;
  return (
    <StoreCard selected={focused} onClick={() => onFocus(plugin.id)} onOpen={() => onOpen(plugin.id)} title={plugin.descriptionText}
      className="flex-row items-start gap-4 p-4">
      <PluginAvatar plugin={plugin} className="size-14" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex min-w-0 items-center gap-2">
          <h3 className="truncate text-[15px] font-medium leading-5">{plugin.name}</h3>
          <RunDot status={status} />
        </div>
        <p className="line-clamp-2 min-h-[36px] text-[13px] leading-[18px] text-muted-foreground">{plugin.registry?.summary || plugin.descriptionText}</p>
        <div className="mt-2 flex items-center justify-between gap-3">
          <PluginMeta plugin={plugin} />
          {pill}
        </div>
      </div>
    </StoreCard>
  );
}

// ── Discover while the registry loads ─────────────────────────────────────────
// The same pieces as the loaded page (featured spot, category chips, the three shelves with their
// real titles, cards of the real size), so loading fills them in instead of swapping the layout.

function PluginCardSkeleton() {
  return (
    <div aria-hidden className="flex h-full flex-row items-start gap-4 overflow-hidden rounded-2xl bg-card p-4 ring-1 ring-border">
      <div className="skeleton-shimmer size-14 shrink-0 rounded-[22%]" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex h-5 items-center"><div className="skeleton-shimmer h-3.5 w-32 rounded" /></div>
        <div className="flex min-h-[36px] flex-col justify-center gap-1.5">
          <div className="skeleton-shimmer h-3 w-full rounded" />
          <div className="skeleton-shimmer h-3 w-2/3 rounded" />
        </div>
        <div className="mt-2 flex items-center justify-between gap-3">
          <div className="skeleton-shimmer h-3 w-24 rounded" />
          <div className="skeleton-shimmer h-7 w-16 rounded-full" />
        </div>
      </div>
    </div>
  );
}

function DiscoverSkeleton() {
  const p = strings.plugins;
  const shelf = (title, n) => (
    <section className="flex flex-col gap-4">
      <ShelfTitle>{title}</ShelfTitle>
      <CardGrid min={300}>{Array.from({ length: n }, (_, i) => <PluginCardSkeleton key={i} />)}</CardGrid>
    </section>
  );
  return (
    <>
      {/* HeroCarousel + HeroSlide */}
      <section aria-hidden className="relative">
        <div className="relative h-[216px] overflow-hidden rounded-[20px] bg-card ring-1 ring-border">
          <div className="grid h-full grid-cols-1 sm:grid-cols-[minmax(0,1fr)_minmax(0,40%)]">
            <div className="flex min-w-0 flex-col justify-center gap-2 px-8 pb-8">
              <span className="text-xs text-muted-foreground">{p.badge_featured}</span>
              <div className="flex h-[35px] items-center"><div className="skeleton-shimmer h-6 w-56 rounded-md" /></div>
              <div className="flex max-w-[520px] flex-col gap-1.5 py-0.5">
                <div className="skeleton-shimmer h-3.5 w-full rounded" />
                <div className="skeleton-shimmer h-3.5 w-3/5 rounded" />
              </div>
              <div className="skeleton-shimmer h-3 w-28 rounded" />
              <div className="mt-2 flex items-center gap-2">
                <div className="skeleton-shimmer h-7 w-16 rounded-full" />
                <div className="skeleton-shimmer h-7 w-16 rounded-full" />
              </div>
            </div>
            <div className="relative hidden items-center justify-center border-l border-border sm:flex" style={{ background: "var(--stage)" }}>
              <div className="skeleton-shimmer size-[112px] rounded-[22%]" />
            </div>
          </div>
        </div>
        <div className="absolute bottom-6 left-8 flex gap-2">
          {Array.from({ length: 5 }, (_, i) => <span key={i} className={cn("size-1.5 rounded-full bg-foreground", i ? "opacity-20" : "opacity-80")} />)}
        </div>
      </section>
      {/* ChipBar */}
      <div aria-hidden className="flex flex-wrap gap-1">
        {[56, 72, 64, 88, 60, 76, 68].map((w, i) => <div key={i} className="skeleton-shimmer h-8 rounded-lg" style={{ width: w }} />)}
      </div>
      {/* "New & updated" is left out: it shows only when something is recent, so guessing it would make the page jump. */}
      {shelf(p.shelf_first_party, 6)}
      {shelf(p.shelf_all, 6)}
    </>
  );
}

/// The Plugins store: Discover (the NerveDeck registry: featured hero, categories, shelves),
/// Library (what's installed), Updates and the OpenAction community. Search, applied by the
/// caller to the registry and installed lists, narrows them. Click a card to show it in the right
/// panel, double-click (or Open) for its page.
export function PluginListPage({ busy, pending, search, setSearch, setupRequiredPlugins, installedPlugins, availablePlugins, registry, community, onLoadCommunity, onRetryRegistry, focusId, onFocus, onOpen, onInstall, onLoadUnpacked, onInstallFromRegistry, installingId, onSetup, developerMode = false }) {
  const p = strings.plugins;
  const [tab, setTab] = useState("discover");
  const [category, setCategory] = useState("all");
  const searching = !!search.trim();
  const library = [...setupRequiredPlugins, ...installedPlugins];
  const updates = library.filter((x) => x.updateAvailable);
  const pillFor = (plugin) => pluginPill(plugin, { installingId, onInstallFromRegistry, onSetup, onOpen });
  const card = (plugin) => <PluginCard key={plugin.id} plugin={plugin} focused={plugin.id === focusId} onFocus={onFocus} onOpen={onOpen} pill={pillFor(plugin)} />;
  const grid = (list) => <CardGrid min={300}>{list.map(card)}</CardGrid>;
  useEffect(() => { if (tab === "community") onLoadCommunity(); }, [tab]);
  const q = search.trim().toLowerCase();
  const communityShown = community.items.filter((x) => !searching || `${x.name} ${x.authorText} ${x.descriptionText}`.toLowerCase().includes(q));

  // Everything Discover can show: what's in the registry, installed or not.
  const everything = [...library.filter((x) => x.registry), ...availablePlugins];
  const tagCounts = new Map();
  for (const x of everything) for (const t of x.registry?.tags ?? []) tagCounts.set(t, (tagCounts.get(t) ?? 0) + 1);
  const categories = [...tagCounts].sort((a, b) => b[1] - a[1]).slice(0, 10).map(([t]) => t);
  const inCategory = (x) => category === "all" || (x.registry?.tags ?? []).includes(category);
  const featured = everything.filter((x) => x.registry?.featured).slice(0, 5);
  const firstParty = availablePlugins.filter((x) => isFirstParty(x) && inCategory(x));
  const fresh = everything.filter((x) => isNew(x) && inCategory(x));

  // Package and folder installs are for plugin makers: Settings → Developer options shows them.
  const header = (
    <StoreHeader title={p.page_title} description={p.page_description}
      actions={developerMode ? (
        <>
          <Button variant="ghost" size="sm" onClick={onInstall} disabled={busy}>{pending === "file" ? <KnobLoader size={16} /> : <Download />} {p.install_grid_title}…</Button>
          <Button variant="ghost" size="sm" onClick={onLoadUnpacked} disabled={busy}>{pending === "unpacked" ? <KnobLoader size={16} /> : <FolderOpen />} {p.load_unpacked_grid_title}…</Button>
        </>
      ) : null}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <StoreTabs value={tab} onChange={setTab} tabs={[["discover", p.tab_discover], ["library", p.tab_library, setupRequiredPlugins.length], ["updates", p.tab_updates, updates.length], ["community", p.tab_community]]} />
        <SearchField className="w-[280px]" value={search} onChange={setSearch} placeholder={p.search_placeholder} />
      </div>
    </StoreHeader>
  );

  const registryState = registry.status === "loading" ? <DiscoverSkeleton /> : registry.status === "error" ? (
    <SectionNote>
      <p>{p.registry_failed.replace("{err}", registry.error)}</p>
      <Button variant="outline" size="sm" className="mt-3" onClick={onRetryRegistry}>{strings.common.retry}</Button>
    </SectionNote>
  ) : null;

  return (
    <StorePage>
      {header}
      {tab === "discover" && (
        searching ? (
          [...library, ...availablePlugins].length ? grid([...library, ...availablePlugins]) : <SectionNote>{p.registry_no_match}</SectionNote>
        ) : (
          <>
            {registryState}
            {registry.status === "ready" && (
              <>
                <HeroCarousel slides={featured.map((x) => ({
                  key: x.id,
                  content: (
                    <HeroSlide eyebrow={p.badge_featured} title={x.name} text={x.registry?.summary || x.descriptionText}
                      meta={<PluginMeta plugin={x} />}
                      color={pluginColor(x)}
                      action={(
                        <div className="flex items-center gap-2">
                          {pillFor(x)}
                          <Button variant="ghost" size="sm" className="h-7 rounded-full" onClick={() => onOpen(x.id)}>{strings.common.details}</Button>
                        </div>
                      )}
                      art={<PluginAvatar plugin={x} className="size-[112px] shadow-[0_12px_32px_-8px_rgb(0_0_0/0.28)]" />} />
                  ),
                }))} />
                {categories.length > 1 && (
                  <ChipBar value={category} onChange={setCategory} options={[["all", p.all_categories], ...categories.map((t) => [t, t])]} />
                )}
                <Shelf title={p.shelf_first_party} min={300}>{firstParty.map(card)}</Shelf>
                <Shelf title={p.shelf_new} min={300}>{fresh.map(card)}</Shelf>
                <section className="flex flex-col gap-4">
                  <ShelfTitle count={availablePlugins.filter(inCategory).length || null}>{category === "all" ? p.shelf_all : category}</ShelfTitle>
                  {availablePlugins.filter(inCategory).length ? grid(availablePlugins.filter(inCategory)) : <SectionNote>{p.registry_all_installed}</SectionNote>}
                </section>
              </>
            )}
          </>
        )
      )}
      {tab === "library" && (
        library.length ? (
          <>
            {setupRequiredPlugins.length > 0 && (
              <section className="flex flex-col gap-4">
                <ShelfTitle count={setupRequiredPlugins.length}>{p.shelf_needs_setup}</ShelfTitle>
                {grid(setupRequiredPlugins)}
              </section>
            )}
            <section className="flex flex-col gap-4">
              <ShelfTitle count={installedPlugins.length}>{p.shelf_installed}</ShelfTitle>
              {grid(installedPlugins)}
            </section>
          </>
        ) : <SectionNote>{p.library_empty}</SectionNote>
      )}
      {tab === "community" && (
        <section className="flex flex-col gap-4">
          <SectionNote>{p.community_note}</SectionNote>
          {community.status === "loading" && <DiscoverSkeleton />}
          {community.status === "error" && (
            <SectionNote>
              <p>{p.community_failed.replace("{err}", community.error)}</p>
              <Button variant="outline" size="sm" className="mt-3" onClick={onLoadCommunity}>{strings.common.retry}</Button>
            </SectionNote>
          )}
          {community.status === "ready" && (communityShown.length ? grid(communityShown) : <SectionNote>{p.community_empty}</SectionNote>)}
        </section>
      )}
      {tab === "updates" && (
        updates.length ? (
          <section className="flex flex-col gap-4">
            <div className="flex items-center justify-between gap-3">
              <ShelfTitle count={updates.length}>{p.tab_updates}</ShelfTitle>
              <Button size="sm" disabled={busy} onClick={async () => { for (const x of updates) await onInstallFromRegistry(x); }}>{p.update_all}</Button>
            </div>
            {grid(updates)}
          </section>
        ) : (
          <div className="flex flex-col items-center gap-3 py-16 text-center">
            <KnobLoader size={64} state="success" />
            <p className="text-sm text-muted-foreground">{p.no_updates}</p>
          </div>
        )
      )}
    </StorePage>
  );
}

const ACTION_TYPE_LABEL = {
  key: strings.sliceConfig.type_key,
  dial: strings.sliceConfig.type_dial,
};

function ActionCard({ pluginId, action }) {
  return (
    <div className={cn("flex items-center gap-3 rounded-lg px-2 py-2", action.disabled && "opacity-60")} title={action.disabled ?? undefined}>
      <span className="flex size-8 shrink-0 items-center justify-center overflow-hidden rounded-lg border bg-background">
        <Icon value={resolveIconRef(pluginId, action.icon)} className="size-full p-2" fallback={<Blocks className="size-4 text-muted-foreground" />} />
      </span>
      <span className="flex min-w-0 flex-col">
        <span className="truncate text-sm">{action.label}</span>
        <span className="truncate text-xs text-muted-foreground">
          {[action.disabled ?? ACTION_TYPE_LABEL[action.type] ?? action.type, !action.disabled && actionReads(action.needs)].filter(Boolean).join(" · ")}
        </span>
      </span>
    </div>
  );
}

function LogPanel({ text, loading, onRefresh }) {
  const ref = useRef(null);
  // Newest lines are at the bottom; keep them in view.
  useEffect(() => { if (ref.current) ref.current.scrollTop = ref.current.scrollHeight; }, [text]);
  return (
    <div className={groupBoxClass}>
      <div className="flex items-center justify-between border-b px-4 py-2">
        <span className="text-sm font-medium">{strings.plugins.log_title}</span>
        <Button variant="outline" size="sm" disabled={loading} onClick={onRefresh}>{loading ? <KnobLoader size={16} /> : <RefreshCw />} {strings.plugins.refresh_log}</Button>
      </div>
      <pre ref={ref} aria-label={strings.plugins.log_title} className="max-h-[520px] min-h-[260px] select-text overflow-auto whitespace-pre-wrap break-words px-4 py-3 font-mono text-xs leading-5">
        {loading && !text ? strings.plugins.loading_log : text}
      </pre>
    </div>
  );
}

/// Notes under a plugin's title: what NerveDeck's policy says about it and a host version it needs.
function PluginNotices({ plugin }) {
  const t = strings.plugins;
  const notes = [
    plugin.policyNote && [plugin.policyNote, "text-destructive"],
    plugin.needsHost && [t.needs_host.replace("{version}", plugin.needsHost), "text-warning"],
  ].filter(Boolean);
  if (notes.length === 0) return null;
  return (
    <div className="flex flex-col gap-1.5 text-sm">
      {notes.map(([text, tone]) => <p key={text} className={tone}>{text}</p>)}
    </div>
  );
}

/// The Companion group: on the plugin page's side column and in the right panel. One row per
/// companion: its name and connection state, its one-line summary from the registry ("Browser
/// extension, needed to control your browser"; where it runs before a registry lists one), then its
/// store links.
/// `groupProps`: passed to its SettingsGroup (the plugin page lines its header up with the tabs).
function CompanionGroup({ plugin, groupProps }) {
  const live = usePluginCompanions();
  const companions = plugin.companions ?? [];
  if (companions.length === 0) return null;
  return (
    <SettingsGroup title={strings.plugins.companion_title} {...groupProps}>
      {companions.map((c) => {
        const st = plugin.installed ? companionStatus(live, plugin.id, c.id) : { status: null };
        const about = c.summary || c.runsIn;
        return (
          <div key={c.id} className="flex flex-col gap-2 px-4 py-3">
            <div className="flex flex-col gap-0.5">
              <div className="flex items-start justify-between gap-2">
                <span className="text-sm font-medium leading-snug">{c.name}</span>
                <span className="shrink-0"><CompanionBadge status={st.status} detail={st.detail} /></span>
              </div>
              {about && <p className="text-xs leading-snug text-muted-foreground">{about}</p>}
            </div>
            <CompanionLinks companion={c} />
          </div>
        );
      })}
    </SettingsGroup>
  );
}

/// The Information group: versions, author, actions, what it uses, where its source is.
/// `showUses`: false on the plugin page, which has its own Uses tab.
function PluginInfoGroup({ plugin: p, groupProps, showUses = true }) {
  const sourceUrl = /^https:\/\//.test(p.registry?.repositoryUrl ?? "") ? p.registry.repositoryUrl : null;
  const value = (children) => <span className="min-w-0 truncate text-sm tabular-nums text-muted-foreground">{children}</span>;
  return (
    <SettingsGroup title={strings.plugins.info_title} {...groupProps}>
      {p.installedVersion && <SettingsRow label={strings.plugins.info_installed}>{value(`v${p.installedVersion}`)}</SettingsRow>}
      {p.latestVersion && <SettingsRow label={strings.plugins.info_latest}>{value(`v${p.latestVersion}`)}</SettingsRow>}
      <SettingsRow label={strings.plugins.info_author} controlClassName="min-w-0">{value(p.authorText)}</SettingsRow>
      {p.installed && <SettingsRow label={strings.plugins.info_actions}>{value(p.actions.length)}</SettingsRow>}
      {showUses && p.uses?.length > 0 && (
        <div className="flex flex-col gap-2 px-4 py-3">
          <span className="flex items-center gap-1 text-sm font-medium">{strings.plugins.info_uses}<InfoHint hint={strings.plugins.info_uses_hint} /></span>
          <span className="flex flex-wrap gap-1">
            {p.uses.map((n) => strings.plugins.uses[n] ?? n).map((u) => <span key={u} className="rounded-md bg-secondary px-2 py-0.5 text-xs text-muted-foreground">{u}</span>)}
          </span>
        </div>
      )}
      {sourceUrl && (
        <SettingsRow label={strings.plugins.info_source} controlClassName="min-w-0">
          <button type="button" className="min-w-0 truncate rounded-sm text-sm underline underline-offset-4 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring" onClick={() => api.openExternal(sourceUrl).catch(() => {})}>
            {sourceUrl.replace(/^https:\/\//, "")}
          </button>
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}

/// Install / Update / Set up / Start / Stop for a plugin, as one row of buttons.
/// The first one that applies is the filled one; Start / Stop and a re-run Setup are outlined.
function PluginActions({ plugin: p, busy, pending, installing, onInstallFromRegistry, onStart, onStop, onSetup }) {
  const t = strings.plugins;
  const canSetup = p.installed && !!p.settingsPage;
  const canRun = p.installed && !p.setupRequired;
  const spin = (key, icon) => (pending === key ? <KnobLoader size={16} /> : icon);
  return (
    <div className="flex flex-wrap items-center gap-2">
      {canRun && (p.status === "running"
        ? <Button variant="outline" disabled={busy} title={t.stop_tooltip} onClick={() => onStop(p.id, p.name)}>{spin(`stop:${p.id}`, <Square />)} {t.stop}</Button>
        : <Button variant="outline" disabled={busy} title={t.start_tooltip} onClick={() => onStart(p.id, p.name)}>{spin(`start:${p.id}`, <Play />)} {t.start}</Button>)}
      {canSetup && !p.setupRequired && (
        <Button variant="outline" disabled={busy} title={t.setup_rerun_tooltip} onClick={() => onSetup(p.id, p.name)}>{spin(`setup:${p.id}`, <Settings2 />)} {t.setup}</Button>
      )}
      {!p.installed && p.registry && !p.needsHost && (
        <Button disabled={busy} onClick={() => onInstallFromRegistry(p)}>
          {installing ? <KnobLoader size={16} /> : <Download />} {installing ? t.installing : t.install_cta}
        </Button>
      )}
      {p.updateAvailable && !p.needsHost && (
        <Button disabled={busy} onClick={() => onInstallFromRegistry(p)}>
          {installing ? <KnobLoader size={16} /> : <RefreshCw />} {installing ? t.installing : t.update_to.replace("{version}", p.latestVersion)}
        </Button>
      )}
      {p.setupRequired && canSetup && (
        <Button disabled={busy} title={t.setup_tooltip} onClick={() => onSetup(p.id, p.name)}>{spin(`setup:${p.id}`, <Settings2 />)} {t.setup}</Button>
      )}
    </div>
  );
}

/// One quiet line under a plugin's name: run state, maker and version, then built in / unpacked.
function PluginStatusLine({ plugin: p }) {
  const t = strings.plugins;
  const status = p.installed && !p.setupRequired ? p.status : null;
  const parts = [
    status && (t[`status_${status}`] ?? status),
    isFirstParty(p) ? t.badge_nervedeck : p.authorText,
    p.versionText,
    p.builtin && t.label_builtin,
    p.unpacked && t.label_unpacked,
    !p.installed && t.not_installed,
  ].filter(Boolean);
  return (
    <span className="flex min-w-0 items-center gap-2 text-sm tabular-nums text-muted-foreground">
      <RunDot status={status} />
      <span className="truncate first-letter:uppercase">{parts.join(" · ")}</span>
    </span>
  );
}

/// The side column's group headers take the tabs row's height (h-9) and gap (gap-4), so their
/// boxes start level with the tab's content beside them.
const alignedGroup = { className: "gap-4", headerClassName: "h-9 items-center" };

/// A plugin's page: back, a header with its actions, then the Overview | Actions | Uses | Log tabs beside
/// a column with its companion apps and information. It has no right panel: everything is here once.
export function PluginDetailPage({
  plugin, busy, pending, installing, logText, loadingLog, readmeText, loadingReadme, activeTab, setActiveTab,
  onBack, onSetup, onInstallFromRegistry, onStart, onStop, onRemove, onRefreshLog,
}) {
  const t = strings.plugins;
  const warnings = [plugin.unsupported && unsupportedText(), plugin.setupRequired && t.setup_required_badge].filter(Boolean);
  const canRemove = plugin.installed && !plugin.builtin;
  const uses = (plugin.uses ?? []).map((n) => t.uses[n] ?? n);
  return (
    <div className="h-full overflow-y-auto scroll-thin">
      <div className="mx-auto flex w-full max-w-[1280px] flex-col gap-8 px-8 pb-16 pt-6">
        <div className="flex flex-col gap-4">
          <Button variant="ghost" size="sm" className="-ml-2 self-start text-muted-foreground" onClick={onBack}>
            <ChevronLeft /> {t.back_to_plugins}
          </Button>

          {/* Top-aligned, so the buttons stay put whatever the description's length. */}
          <header className="flex flex-wrap items-start gap-x-6 gap-y-4">
            <PluginAvatar plugin={plugin} className="size-20" />
            <div className="flex min-w-[16rem] flex-1 flex-col gap-1">
              <h1 className="font-display text-[28px] font-semibold leading-tight">{plugin.name}</h1>
              <p className="max-w-[640px] text-sm text-muted-foreground">{plugin.descriptionText}</p>
              <div className="mt-1 flex flex-wrap items-center gap-2">
                <PluginStatusLine plugin={plugin} />
                {warnings.map((w) => <StatusBadge key={w} tone="warning">{w}</StatusBadge>)}
              </div>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              {canRemove && (
                <Button variant="ghost" className="text-destructive hover:bg-destructive/10 hover:text-destructive" disabled={busy} onClick={() => onRemove(plugin.id, plugin.name)}>
                  {pending === `remove:${plugin.id}` && <KnobLoader size={16} />} {t.remove_plugin}…
                </Button>
              )}
              <PluginActions plugin={plugin} busy={busy} pending={pending} installing={installing}
                onInstallFromRegistry={onInstallFromRegistry} onStart={onStart} onStop={onStop} onSetup={onSetup} />
            </div>
          </header>
          <PluginNotices plugin={plugin} />
        </div>

        <div className="flex flex-wrap items-start gap-8">
          <div className="flex min-w-0 flex-[1_1_480px] flex-col gap-4">
            <div className="flex">
              <Tabs value={activeTab} onValueChange={setActiveTab}>
                <TabsList>
                  <TabsTrigger value="details">{t.overview_tab}</TabsTrigger>
                  <TabsTrigger value="actions" className="gap-1.5">
                    {t.actions_tab}
                    {plugin.installed && <span className="text-xs tabular-nums text-muted-foreground">{plugin.actions.length}</span>}
                  </TabsTrigger>
                  {uses.length > 0 && <TabsTrigger value="uses">{t.info_uses}</TabsTrigger>}
                  {plugin.installed && <TabsTrigger value="log">{t.log_tab}</TabsTrigger>}
                </TabsList>
              </Tabs>
            </div>

            {activeTab === "details" ? (
              <article className={cn(groupBoxClass, "select-text p-6")}>
                {loadingReadme ? <p className="flex items-center gap-2 text-sm text-muted-foreground"><KnobLoader size={16} /> {t.loading_readme}</p>
                  : readmeText ? <Markdown>{readmeText}</Markdown>
                  : <p className="text-sm text-muted-foreground">{t.readme_empty}</p>}
              </article>
            ) : activeTab === "actions" ? (
              !plugin.installed ? <SectionNote>{t.actions_not_installed}</SectionNote>
                : plugin.actions.length ? (
                  <div className={cn(groupBoxClass, "grid grid-cols-[repeat(auto-fill,minmax(220px,1fr))] gap-1 p-2")}>
                    {plugin.actions.map((action) => <ActionCard key={action.id} pluginId={plugin.id} action={action} />)}
                  </div>
                ) : <SectionNote>{t.no_actions}</SectionNote>
            ) : activeTab === "uses" ? (
              <div className={cn(groupBoxClass, "flex flex-col gap-3 p-6")}>
                <span className="flex flex-wrap gap-2">
                  {uses.map((u) => <span key={u} className="rounded-md bg-secondary px-2.5 py-1 text-sm text-secondary-foreground">{u}</span>)}
                </span>
                <p className="max-w-[640px] text-xs text-muted-foreground">{t.info_uses_hint}</p>
              </div>
            ) : (
              <LogPanel text={logText} loading={loadingLog} onRefresh={onRefreshLog} />
            )}
          </div>

          <aside className="flex min-w-[260px] flex-[0_1_320px] flex-col gap-6">
            <CompanionGroup plugin={plugin} groupProps={alignedGroup} />
            <PluginInfoGroup plugin={plugin} groupProps={alignedGroup} showUses={false} />
            {plugin.builtin && <p className="px-1 text-xs text-muted-foreground">{t.builtin_note}</p>}
          </aside>
        </div>
      </div>
    </div>
  );
}

/// The list's right panel, quick details of the clicked card: icon, name and badges with
/// Install/Update; its status with Start/Stop and Setup; companions; information; then Details
/// and Remove…. A plugin's own page has no right panel.
export function PluginInspector({ plugin, busy, pending, installing, onInstallFromRegistry, onStart, onStop, onSetup, onOpen, onRemove }) {
  if (!plugin) {
    return <p className="p-4 text-sm text-muted-foreground">{strings.plugins.select_hint}</p>;
  }
  const p = plugin;
  const canSetup = p.installed && !!p.settingsPage;
  const canRun = p.installed && !p.setupRequired;
  const running = p.status === "running";
  const canRemove = p.installed && !p.builtin;
  const badges = [
    p.unsupported && [unsupportedText(), "warning"],
    p.setupRequired && [strings.plugins.setup_required_badge, "warning"],
    p.unpacked && [strings.plugins.label_unpacked, "muted"],
    p.builtin && [strings.plugins.label_builtin, "muted"],
  ].filter(Boolean);
  return (
    <div className="flex flex-col gap-5 p-4">
      <SettingsGroup>
        <div className="flex flex-col items-center gap-2 py-4 text-center">
          <PluginAvatar plugin={p} className="size-16" />
          <span className="mt-1 font-display text-[18px] font-semibold leading-tight">{p.name}</span>
          <PluginMeta plugin={p} />
          {badges.length > 0 && (
            <div className="flex flex-wrap justify-center gap-1">
              {badges.map(([text, tone]) => <StatusBadge key={text} tone={tone}>{text}</StatusBadge>)}
            </div>
          )}
          <PluginNotices plugin={p} />
        </div>
        {!p.installed && p.registry && !p.needsHost && (
          <SettingsRow label={strings.plugins.not_installed}>
            <Button size="sm" disabled={busy} onClick={() => onInstallFromRegistry(p)}>
              {installing && <KnobLoader size={16} />} {installing ? strings.plugins.installing : strings.plugins.install_cta}
            </Button>
          </SettingsRow>
        )}
        {p.updateAvailable && !p.needsHost && (
          <SettingsRow label={strings.plugins.update_badge}>
            <Button size="sm" disabled={busy} onClick={() => onInstallFromRegistry(p)}>
              {installing && <KnobLoader size={16} />} {installing ? strings.plugins.installing : strings.plugins.update_to.replace("{version}", p.latestVersion)}
            </Button>
          </SettingsRow>
        )}
      </SettingsGroup>

      {p.installed && (canRun || canSetup) && (
        <SettingsGroup>
          {canRun && (
            <SettingsRow label={(
              <span className="flex items-center gap-2">
                <RunDot status={p.status} />
                {strings.plugins[`status_${p.status}`] ?? p.status}
              </span>
            )}>
              {running
                ? <Button variant="outline" size="sm" disabled={busy} title={strings.plugins.stop_tooltip} onClick={() => onStop(p.id, p.name)}>{pending === `stop:${p.id}` ? <KnobLoader size={16} /> : <Square />} {strings.plugins.stop}</Button>
                : <Button variant="outline" size="sm" disabled={busy} title={strings.plugins.start_tooltip} onClick={() => onStart(p.id, p.name)}>{pending === `start:${p.id}` ? <KnobLoader size={16} /> : <Play />} {strings.plugins.start}</Button>}
            </SettingsRow>
          )}
          {canSetup && (
            <SettingsRow label={strings.plugins.setup} hint={p.setupRequired ? strings.plugins.setup_tooltip : strings.plugins.setup_rerun_tooltip}>
              <Button variant={p.setupRequired ? "default" : "outline"} size="sm" disabled={busy} onClick={() => onSetup(p.id, p.name)}>
                {pending === `setup:${p.id}` ? <KnobLoader size={16} /> : <Settings2 />} {strings.plugins.setup}
              </Button>
            </SettingsRow>
          )}
        </SettingsGroup>
      )}

      <CompanionGroup plugin={p} />

      <PluginInfoGroup plugin={p} />

      <div className="flex flex-col gap-2">
        <div className="flex items-center gap-2">
          <Button variant="outline" size="sm" onClick={() => onOpen(p.id)}><FileText /> {strings.plugins.details_tab}</Button>
          {canRemove && (
            <Button variant="ghost" size="sm" className="ml-auto text-destructive hover:bg-destructive/10 hover:text-destructive" disabled={busy} onClick={() => onRemove(p.id, p.name)}>
              {pending === `remove:${p.id}` && <KnobLoader size={16} />} {strings.plugins.remove_plugin}…
            </Button>
          )}
        </div>
        {p.builtin && <p className="text-xs text-muted-foreground">{strings.plugins.builtin_note}</p>}
      </div>
    </div>
  );
}

/// The shape every card, page and panel of an installed plugin reads (one place, so the shape is tested).
export function toInstalledView(entry, pluginMeta, actions, status, published = null) {
  return {
    id: entry.id,
    name: entry.name,
    installed: true,
    unpacked: !!entry.unpacked,
    iconRef: pluginMeta.pluginIcon,
    iconUrl: published?.iconUrl ?? null,
    authorText: pluginMeta.author || entry.id,
    installedVersion: pluginMeta.version ?? null,
    latestVersion: published?.version ?? null,
    // Unpacked plugins are dev folders; the registry never overwrites them.
    updateAvailable: !entry.unpacked && !!published && isNewerVersion(published.version, pluginMeta.version),
    policyNote: null,
    versionText: pluginMeta.version ? `v${pluginMeta.version}` : "",
    descriptionText: pluginMeta.description?.trim() || strings.plugins.description_empty,
    setupRequired: false,
    settingsPage: (actions ?? []).some((a) => a.pi),
    unsupported: !supportsPlatform(pluginMeta.platforms),
    uses: pluginMeta.uses ?? [],
    companions: pluginMeta.companions?.length ? pluginMeta.companions : (published?.companions ?? []),
    actions: actions ?? [],
    status: status ?? "stopped",
    registry: published,
  };
}

/// The same shape for a registry plugin that isn't installed.
export function toAvailableView(plugin) {
  return {
    id: plugin.id,
    name: plugin.name,
    installed: false,
    unpacked: false,
    iconRef: null,
    iconUrl: plugin.iconUrl ?? null,
    authorText: plugin.author || plugin.id,
    installedVersion: null,
    latestVersion: plugin.version,
    updateAvailable: false,
    policyNote: null,
    versionText: `v${plugin.version}`,
    descriptionText: plugin.description || plugin.summary || strings.plugins.description_empty,
    setupRequired: false,
    settingsPage: false,
    unsupported: !supportsPlatform(plugin.platforms),
    uses: [],
    companions: plugin.companions ?? [],
    actions: [],
    status: null,
    registry: plugin,
  };
}

export function PluginsView() {
  const [entries, setEntries] = useState([]);
  const [manifests, setManifests] = useState({});
  const [actionsByPlugin, setActionsByPlugin] = useState({});
  const [busy, setBusy] = useState(false);
  const [confirmRemove, setConfirmRemove] = useState(null);
  const [confirmCommunity, setConfirmCommunity] = useState(null);
  const [community, setCommunity] = useState({ status: "idle", items: [], error: null });
  // Plugins in the NerveDeck registry: { status: "loading" | "ready" | "error", plugins, error }.
  const [registry, setRegistry] = useState({ status: "loading", plugins: [], error: null });
  // The plugin page open in the main area (null: the gallery), and the plugin the right panel shows.
  const [selectedPluginId, setSelectedPluginIdRaw] = useState(null);
  const [focusId, setFocusId] = useState(null);
  const setSelectedPluginId = (id) => { setSelectedPluginIdRaw(id); if (id) setFocusId(id); };
  const { showInspector, setPluginPageOpen, pendingSetup, clearPendingSetup, pendingOpen, clearPendingOpen, developerMode } = useConfigStore();
  const liveCompanions = usePluginCompanions();
  const [search, setSearch] = useState("");
  const [installingId, setInstallingId] = useState(null);
  // What is running right now ("file", "unpacked", "start:<id>", "stop:<id>", "remove:<id>", "setup:<id>"), for the spinner on that button.
  const [pending, setPending] = useState(null);
  const setWorking = (what) => { setBusy(!!what); setPending(what); };
  const [logText, setLogText] = useState("");
  const [loadingLog, setLoadingLog] = useState(false);
  const [readmeText, setReadmeText] = useState("");
  const [loadingReadme, setLoadingReadme] = useState(false);
  const [activeTab, setActiveTab] = useState("details");
  // { pluginId -> "running" | "stopped" }, polled while this view is mounted
  // (see the effect below) — there's no push event for process start/stop,
  // so this is refreshed on an interval plus right after any action that's
  // known to change it (start/stop clicks, catalog/connect events).
  const [pluginStatuses, setPluginStatuses] = useState({});

  const meta = (id) => {
    const m = manifests[id];
    if (!m) return {};
    return {
      pluginId: m.id,
      pluginName: m.name,
      pluginIcon: resolveIconRef(m.id, m.icon),
      version: m.version ?? null,
      author: m.author ?? null,
      description: m.description ?? null,
      setupRequired: false,
      platforms: Array.isArray(m.platforms) ? m.platforms : null,
      uses: Array.isArray(m.uses) ? m.uses : [],
      companions: m._companions ?? [],
    };
  };

  const refresh = async () => {
    try {
      const registryEntries = JSON.parse(await api.listPlugins());
      setEntries(registryEntries);
      const catalog = JSON.parse(await api.getPlugins());
      const manifestMap = {};
      const nextActions = {};
      for (const plugin of catalog?.plugins ?? []) {
        // `companions`: merged by the backend from the manifest and the registry's list.
        manifestMap[plugin.manifest.id] = { ...plugin.manifest, _companions: plugin.companions ?? [] };
        nextActions[plugin.manifest.id] = Array.isArray(plugin.actions?.actions) ? plugin.actions.actions.map((action) => ({ id: action.id, label: action.label ?? action.id, icon: action.icon ?? null, type: action.type ?? "button", needs: Array.isArray(action.needs) ? action.needs : [], pi: !!action.oa?.pi, disabled: typeof action.disabled === "string" ? action.disabled : null })) : [];
      }
      setManifests(manifestMap);
      setActionsByPlugin(nextActions);
    } catch (e) {
      toast.error(withError(strings.plugins.toast_load_failed, e));
    }
  };

  const refreshStatuses = async () => {
    try {
      setPluginStatuses(await api.getPluginStatuses());
    } catch (error) {
      console.error("Failed to refresh plugin statuses:", error);
    }
  };

  const loadLog = async (pluginId) => {
    if (!pluginId) return;
    setLoadingLog(true);
    try {
      const text = await api.getPluginLog(pluginId);
      setLogText(text?.trim() ? text : strings.plugins.log_empty);
    } catch (e) {
      setLogText(withError(strings.plugins.log_failed, e));
    } finally {
      setLoadingLog(false);
    }
  };

  const loadRegistry = async () => {
    setRegistry((prev) => ({ ...prev, status: "loading", error: null }));
    try {
      setRegistry({ status: "ready", plugins: JSON.parse(await api.fetchPluginRegistry()), error: null });
    } catch (e) {
      setRegistry({ status: "error", plugins: [], error: userError(e) });
    }
  };

  // The installed plugin's readme.md, else the one published with the registry entry.
  const loadReadme = async (pluginId, installed, readmeUrl) => {
    if (!pluginId) return;
    setLoadingReadme(true);
    try {
      let text = installed ? await api.getPluginReadme(pluginId) : "";
      if (!text?.trim() && readmeUrl) text = await api.fetchRegistryReadme(readmeUrl);
      setReadmeText(text?.trim() ? text : "");
    } catch (e) {
      setReadmeText(withError(strings.plugins.readme_failed, e));
    } finally {
      setLoadingReadme(false);
    }
  };

  useEffect(() => { refresh(); refreshStatuses(); loadRegistry(); }, []);

  const selectedInstalled = entries.some((entry) => entry.id === selectedPluginId);
  const selectedReadmeUrl = registry.plugins.find((plugin) => plugin.id === selectedPluginId)?.readmeUrl ?? null;

  // Poll process status while this view is mounted (it's only ever mounted
  // when the Plugins tab is active — see ConfigApp.jsx — so this is cheap).
  // There's no push event for a plugin process starting/stopping/crashing,
  // so polling is the only way to keep Start/Stop reliably in sync with
  // reality (e.g. a plugin that crashes on its own, outside any button
  // click here, still needs its buttons to flip back to "stopped").
  useEffect(() => {
    const t = setInterval(refreshStatuses, 2500);
    return () => clearInterval(t);
  }, []);

  useEffect(() => {
    let unlistenCatalog = null;
    let unlistenConnected = null;
    (async () => {
      unlistenCatalog = await listen("plugin-catalog-changed", async () => {
        await refresh();
        await refreshStatuses();
        if (selectedPluginId) {
          await loadReadme(selectedPluginId, selectedInstalled, selectedReadmeUrl);
          await loadLog(selectedPluginId);
        }
      });
      unlistenConnected = await listen("plugin-connected", async () => {
        await refreshStatuses();
        if (selectedPluginId) await loadLog(selectedPluginId);
      });
    })();
    return () => {
      unlistenCatalog?.();
      unlistenConnected?.();
    };
  }, [selectedPluginId, selectedInstalled, selectedReadmeUrl]);

  useEffect(() => {
    setActiveTab("details");
  }, [selectedPluginId]);

  // Reload when the selection changes, or when it gets installed / its registry entry arrives.
  useEffect(() => {
    setLogText("");
    setReadmeText("");
    if (!selectedPluginId) return;
    loadReadme(selectedPluginId, selectedInstalled, selectedReadmeUrl);
    if (selectedInstalled) loadLog(selectedPluginId);
  }, [selectedPluginId, selectedInstalled, selectedReadmeUrl]);

  const install = async () => {
    setWorking("file");
    try {
      const res = await api.pickAndInstallPlugin();
      if (res) {
        const plugin = JSON.parse(res);
        toast.success(strings.plugins.toast_installed);
        await refresh();
        setSelectedPluginId(plugin?.manifest?.id ?? plugin?.id ?? null);
      }
    } catch (e) {
      toast.error(withError(strings.plugins.toast_install_failed, e));
    } finally {
      setWorking(null);
    }
  };

  const loadCommunity = async () => {
    setCommunity((c) => (c.status === "ready" ? c : { ...c, status: "loading", error: null }));
    try {
      const list = JSON.parse(await api.fetchOpenactionCatalogue());
      setCommunity({ status: "ready", error: null, items: list.map((x) => ({
        id: x.id, communityUuid: x.uuid, community: true, name: x.name, authorText: x.author, versionText: "",
        descriptionText: x.description || strings.plugins.description_empty, repository: x.repository,
        iconRef: null, iconUrl: null, installed: false, unsupported: false, setupRequired: false, updateAvailable: false,
      })) });
    } catch (e) {
      setCommunity({ status: "error", items: [], error: userError(e) });
    }
  };

  const installCommunity = async (plugin) => {
    setBusy(true);
    setInstallingId(plugin.id);
    try {
      await api.installOpenactionPlugin(plugin.communityUuid);
      toast.success(strings.plugins.toast_installed);
      await refresh();
      await refreshStatuses();
    } catch (e) {
      toast.error(withError(strings.plugins.toast_install_failed, e));
    } finally {
      setInstallingId(null);
      setBusy(false);
    }
  };

  const installFromRegistry = async (plugin) => {
    // A community plugin isn't reviewed by NerveDeck: ask first.
    if (plugin.community) { setConfirmCommunity(plugin); return; }
    setBusy(true);
    setInstallingId(plugin.id);
    try {
      await api.installRegistryPlugin(plugin.registry.uuid);
      toast.success(plugin.installed
        ? strings.plugins.toast_updated.replace("{name}", plugin.name).replace("{version}", plugin.latestVersion)
        : strings.plugins.toast_installed);
      await refresh();
      await refreshStatuses();
    } catch (e) {
      toast.error(withError(strings.plugins.toast_install_failed, e));
    } finally {
      setInstallingId(null);
      setBusy(false);
    }
  };

  const loadUnpacked = async () => {
    setWorking("unpacked");
    try {
      const res = await api.pickAndLoadUnpacked();
      if (res) {
        const plugin = JSON.parse(res);
        toast.success(strings.plugins.toast_unpacked_loaded);
        await refresh();
        setSelectedPluginId(plugin?.manifest?.id ?? plugin?.id ?? null);
      }
    } catch (e) {
      toast.error(withError(strings.plugins.toast_unpack_failed, e));
    } finally {
      setWorking(null);
    }
  };

  const startPlugin = async (id, name) => {
    setWorking(`start:${id}`);
    try {
      await api.restartPlugin(id);
      toast.success(strings.plugins.toast_restarted.replace("{name}", name));
    } catch (e) {
      toast.error(withError(strings.plugins.toast_restart_failed, e));
    } finally {
      setWorking(null);
      await refreshStatuses();
    }
  };

  const stopPlugin = async (id, name) => {
    setWorking(`stop:${id}`);
    try {
      await api.stopPlugin(id);
      toast.success(strings.plugins.toast_stopped.replace("{name}", name));
    } catch (e) {
      toast.error(withError(strings.plugins.toast_stop_failed, e));
    } finally {
      setWorking(null);
      await refreshStatuses();
    }
  };

  const confirmAndRemove = (id, name) => setConfirmRemove({ id, name });

  const remove = async () => {
    if (!confirmRemove) return;
    const { id, name } = confirmRemove;
    setConfirmRemove(null);
    setWorking(`remove:${id}`);
    try {
      await api.removePlugin(id);
      toast.success(strings.plugins.toast_removed.replace("{name}", name));
      await refresh();
      setSelectedPluginId(null);
      setFocusId(null);
    } catch (e) {
      toast.error(withError(strings.plugins.toast_remove_failed, e));
    } finally {
      setWorking(null);
    }
  };

  // A plugin's settings page (its Property Inspector), opened for the plugin as a whole.
  const setup = async (id) => {
    try {
      await api.openPluginSettings(id);
    } catch (e) {
      toast.error(withError(strings.plugins.toast_setup_failed, e));
    }
  };

  // A placed action's "Open plugin" (its companion isn't connected): show that plugin's page.
  useEffect(() => {
    if (!pendingOpen) return;
    clearPendingOpen?.();
    setSelectedPluginId(pendingOpen);
  }, [pendingOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  const registryById = useMemo(() => new Map(registry.plugins.map((plugin) => [plugin.id, plugin])), [registry.plugins]);
  const installedPlugins = useMemo(() => entries.map((entry) => toInstalledView(entry, meta(entry.id), actionsByPlugin[entry.id], pluginStatuses[entry.id], registryById.get(entry.id))), [entries, manifests, actionsByPlugin, pluginStatuses, registryById]);
  const availablePlugins = useMemo(() => {
    const have = new Set(entries.map((entry) => entry.id));
    // An entry with no download for this OS isn't offered.
    return registry.plugins.filter((plugin) => !have.has(plugin.id) && supportsPlatform(plugin.platforms)).map(toAvailableView);
  }, [registry.plugins, entries]);

  const query = search.trim().toLowerCase();
  const matches = (plugin) => !query || [plugin.name, plugin.authorText, plugin.descriptionText, ...(plugin.registry?.tags ?? [])]
    .some((value) => value?.toLowerCase().includes(query));
  const shownInstalled = installedPlugins.filter(matches);
  const setupRequiredPlugins = shownInstalled.filter((plugin) => plugin.setupRequired);
  const readyPlugins = shownInstalled.filter((plugin) => !plugin.setupRequired);
  const communityView = useMemo(() => {
    const have = new Set(entries.map((e) => e.id));
    return { ...community, items: community.items.map((x) => (have.has(x.id) ? { ...x, installed: true, status: pluginStatuses[x.id] ?? "stopped" } : x)) };
  }, [community, entries, pluginStatuses]);
  const shownAvailable = availablePlugins.filter(matches);

  const pluginById = (id) => installedPlugins.find((p) => p.id === id) ?? availablePlugins.find((p) => p.id === id) ?? null;
  const selectedPlugin = pluginById(selectedPluginId);
  // The right panel always shows a plugin: the clicked card's, else the first installed or available.
  const focusedPlugin = pluginById(focusId) ?? installedPlugins[0] ?? availablePlugins[0] ?? null;

  // A plugin's page has no right panel; the toolbar hides its toggle while one is open.
  const pageOpen = !!selectedPlugin;
  useEffect(() => {
    setPluginPageOpen?.(pageOpen);
    return () => setPluginPageOpen?.(false);
  }, [pageOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  return (
    <div className="flex min-h-0 min-w-0 flex-1">
      <SidebarPortal>
        <SidebarBody>
          <SidebarSection title={strings.nav.plugins}>
            <SidebarItem selected={!selectedPlugin} onClick={() => setSelectedPluginId(null)} icon={<LayoutGrid />} title={strings.plugins.page_title} />
          </SidebarSection>
          {installedPlugins.length > 0 && (
            <SidebarSection title={strings.plugins.installed_title}>
              <div className="flex flex-col gap-1">
                {installedPlugins.map((plugin) => (
                  <SidebarCard
                    key={plugin.id}
                    selected={selectedPlugin?.id === plugin.id}
                    color={pluginColor(plugin)}
                    onClick={() => setSelectedPluginId(plugin.id)}
                    tile={<PluginAvatar plugin={plugin} className="size-9" />}
                    title={plugin.name}
                    subtitle={plugin.setupRequired
                      ? <span className="text-warning">{strings.plugins.setup_required_badge}</span>
                      : missingCompanions(liveCompanions, plugin.id, plugin.companions).length > 0
                        ? <span className="truncate text-warning">{strings.plugins.companion_missing_badge}</span>
                      : plugin.updateAvailable
                        ? <span className="text-primary">{strings.plugins.update_to.replace("{version}", plugin.latestVersion)}</span>
                        : (
                          <>
                            <RunDot status={plugin.status} className="size-1.5" />
                            <span className="truncate">{[strings.plugins[`status_${plugin.status}`] ?? plugin.status, plugin.versionText].filter(Boolean).join(" · ")}</span>
                          </>
                        )}
                  />
                ))}
              </div>
            </SidebarSection>
          )}
        </SidebarBody>
      </SidebarPortal>

      {/* A flex column, so the page's own scroller (StorePage's flex-1 main, the detail
          page's h-full box) gets this height instead of growing past it and being clipped. */}
      {selectedPlugin ? (
        <div key={selectedPlugin.id} className="flex min-h-0 min-w-0 flex-1 flex-col">
          <PluginDetailPage
            plugin={selectedPlugin}
            busy={busy}
            pending={pending}
            installing={installingId === selectedPlugin.id}
            logText={logText}
            loadingLog={loadingLog}
            readmeText={readmeText}
            loadingReadme={loadingReadme}
            activeTab={activeTab}
            setActiveTab={setActiveTab}
            onBack={() => setSelectedPluginId(null)}
            onSetup={setup}
            onInstallFromRegistry={installFromRegistry}
            onStart={startPlugin}
            onStop={stopPlugin}
            onRemove={confirmAndRemove}
            onRefreshLog={() => loadLog(selectedPlugin.id)}
          />
        </div>
      ) : (
        <WithRightPanel
          show={showInspector}
          panel={(
            <PluginInspector
              key={focusedPlugin?.id ?? "none"}
              plugin={focusedPlugin}
              busy={busy}
              pending={pending}
              installing={installingId === focusedPlugin?.id}
              onInstallFromRegistry={installFromRegistry}
              onStart={startPlugin}
              onStop={stopPlugin}
              onSetup={setup}
              onOpen={setSelectedPluginId}
              onRemove={confirmAndRemove}
            />
          )}
        >
          <div className="flex min-h-0 flex-1 flex-col">
            <PluginListPage
              busy={busy}
              pending={pending}
              setupRequiredPlugins={setupRequiredPlugins}
              installedPlugins={readyPlugins}
              availablePlugins={shownAvailable}
              registry={registry}
              onRetryRegistry={loadRegistry}
              community={communityView}
              onLoadCommunity={loadCommunity}
              search={search}
              setSearch={setSearch}
              focusId={focusedPlugin?.id}
              onFocus={setFocusId}
              onOpen={setSelectedPluginId}
              onInstall={install}
              onLoadUnpacked={loadUnpacked}
              developerMode={!!developerMode}
              onInstallFromRegistry={installFromRegistry}
              installingId={installingId}
              onSetup={setup}
            />
          </div>
        </WithRightPanel>
      )}

      <AlertDialog open={!!confirmCommunity} onOpenChange={(open) => { if (!open) setConfirmCommunity(null); }}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{strings.plugins.confirm_community_title.replace("{name}", confirmCommunity?.name ?? "")}</AlertDialogTitle>
            <AlertDialogDescription>{strings.plugins.confirm_community_desc}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{strings.plugins.confirm_cancel}</AlertDialogCancel>
            <AlertDialogAction onClick={() => { const x = confirmCommunity; setConfirmCommunity(null); installCommunity(x); }}>{strings.plugins.confirm_community_install}</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

      <AlertDialog open={!!confirmRemove} onOpenChange={(open) => { if (!open) setConfirmRemove(null); }}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{strings.plugins.confirm_remove_title.replace("{name}", confirmRemove?.name ?? "")}</AlertDialogTitle>
            <AlertDialogDescription>{strings.plugins.confirm_remove_desc}</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{strings.plugins.confirm_cancel}</AlertDialogCancel>
            <AlertDialogAction onClick={remove}>{strings.plugins.confirm_remove}</AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>

    </div>
  );
}
