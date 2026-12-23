// Themes (top-level view, next to Plugins): a full-width gallery of preview GIFs. One theme styles
// the overlay and every phone connected to this PC (the phone gets the id through the gateway,
// `get_theme` / the `theme` event, and downloads the theme's phone counterpart itself). Clicking a
// card picks `settings.theme.id`; user themes (imported or downloaded) can be deleted. Registry themes
// not installed yet are listed below with their GIF and a Download button. A theme with colour
// presets shows them as chips under its card (`settings.theme.presets[id]`).
//
// Every card is a GIF, never a live render: the built-ins ship `preview.gif` in their folder (Auto
// shows Midnight's or Daylight's, whichever it resolves to), a downloaded theme keeps the registry's
// GIF in its folder, and until it has one the registry's URL is used. Next to it, the phone deck in
// that theme and its chosen preset (a pre-rendered picture, lib/themePreviews.js).
//
// The page has no sidebar (ConfigApp hides it); Import theme shows only with Developer options on.
import { useEffect, useRef, useState } from "react";
import { Check, FolderInput, Palette, Trash2 } from "lucide-react";
import { GetButton, StoreBadge, StoreCard, StoreHeader, StorePage, StoreTabs } from "@/components/store";
import { IconPacksView } from "./IconPacksView";
import { KnobLoader } from "@/components/KnobLoader";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { isNewerVersion } from "@/lib/version";
import { deckPreviewSources, presetOf } from "@/lib/themePreviews";
import { useConfigStore } from "./store";
import { BUILTIN_THEMES, DEFAULT_THEME, ENGINE_VERSION, onSchemeChange, resolveTheme, themeUrl } from "@/overlay/runtime/theme";
import { userError } from "@/lib/userError";

/// A card's picture: the first of `sources` that loads, else a plain placeholder.
/// A theme's preview GIF. With `playing` false it shows the first frame (drawn once on a canvas),
/// so a gallery of GIFs stays calm and cheap until the pointer is on one.
function ThemeGif({ sources, className, playing = true }) {
  const list = sources.filter(Boolean);
  const key = list.join("\n");
  const [failed, setFailed] = useState({ key, count: 0 });
  const count = failed.key === key ? failed.count : 0;
  const src = list[count];
  const canvas = useRef(null);
  useEffect(() => {
    if (playing || !src || !canvas.current) return;
    const img = new Image();
    img.onload = () => {
      const c = canvas.current;
      if (!c) return;
      c.width = img.naturalWidth; c.height = img.naturalHeight;
      c.getContext("2d")?.drawImage(img, 0, 0);
    };
    img.onerror = () => setFailed({ key, count: count + 1 });
    img.src = src;
  }, [playing, src]); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <div className={cn("flex items-center justify-center overflow-hidden", className)}>
      {!src ? <Palette className="size-10 text-muted-foreground" />
        : playing ? <img key={src} src={src} alt="" draggable={false} className="size-full object-cover" onError={() => setFailed({ key, count: count + 1 })} />
        : <canvas ref={canvas} className="size-full object-cover" />}
    </div>
  );
}

/// theme.json's description and backdrop, plus each preset's accent colour (for swatches).
function useThemeInfo(id) {
  const [info, setInfo] = useState({ presets: [] });
  useEffect(() => {
    let live = true;
    const base = themeUrl(id);
    fetch(`${base}/theme.json`).then((r) => r.json()).then(async (d) => {
      const names = Array.isArray(d.presets) ? d.presets : [];
      const presets = await Promise.all(names.map((name) => fetch(`${base}/presets/${encodeURIComponent(name)}.json`)
        .then((r) => r.json()).then((p) => ({ name, accent: p.colors?.["accent-color"] ?? null })).catch(() => ({ name, accent: null }))));
      if (live) setInfo({ description: d.description, backdrop: d.previewBackground, accent: d.colors?.["accent-color"], presets });
    }).catch(() => live && setInfo({ presets: [] }));
    return () => { live = false; };
  }, [id]);
  return info;
}

function previewSources(th, registryPreview) {
  const id = resolveTheme(th.id);
  if (BUILTIN_THEMES.includes(id)) return [`/overlay-themes/${id}/preview.gif`];
  return [th.hasPreview && `${themeUrl(id)}/preview.gif`, registryPreview[id]];
}

/// The preset names a theme declares in its theme.json (Auto: the theme it resolves to).
/// Preset swatches: the theme's own accent first ("Default"), then each preset's.
function PresetSwatches({ themeId, ts, onChange, info, large = false }) {
  const key = resolveTheme(themeId);
  if (info.presets.length === 0) return null;
  const current = ts.presets?.[key] ?? null;
  const pick = (name) => onChange({ ...ts, id: themeId, presets: { ...ts.presets, [key]: name } });
  return (
    <div role="radiogroup" aria-label={strings.overlay.theme_presets} className="relative z-10 flex flex-wrap items-center gap-2">
      {[{ name: null, accent: info.accent }, ...info.presets].map(({ name, accent }) => {
        const on = current === name;
        return (
          <button key={name ?? ""} type="button" role="radio" aria-checked={on} title={name ?? strings.overlay.preset_default} onClick={(e) => { e.stopPropagation(); pick(name); }}
            className={cn("press flex items-center gap-1.5 rounded-full outline-none focus-visible:ring-2 focus-visible:ring-ring", large && "h-9 pl-1.5 pr-3.5 text-sm font-medium",
              large && (on ? "bg-secondary font-semibold" : "hover:bg-[var(--hover)]"))}>
            <span className={cn("rounded-full ring-offset-2 ring-offset-card", large ? "size-6" : "size-5", on && !large && "ring-2 ring-foreground")}
              style={{ background: accent ?? "conic-gradient(#64d2ff, #a78bfa, #ff6b9a, #ffb340, #64d2ff)", boxShadow: "inset 0 0 0 1px rgb(0 0 0 / 0.15)" }} />
            {large && <span>{name ?? strings.overlay.preset_default}</span>}
          </button>
        );
      })}
    </div>
  );
}

/// The active theme, big: its name and swatches on the card, itself playing on its own backdrop.
function ThemeHero({ theme, ts, onChange, sources }) {
  const info = useThemeInfo(theme.id);
  return (
    <section className="grid animate-rise-in grid-cols-1 overflow-hidden rounded-3xl bg-card shadow-soft md:grid-cols-[1fr_auto] md:grid-rows-[300px]">
      <div className="flex min-w-0 flex-col justify-center gap-3 p-8">
        <span className="text-sm font-medium text-muted-foreground">{strings.overlay.theme_in_use}</span>
        <h2 className="text-[40px] font-bold leading-none">{theme.name}</h2>
        <p className="max-w-[440px] text-sm leading-relaxed text-muted-foreground">{info.description ?? `${theme.author}${theme.version ? ` · v${theme.version}` : ""}`}</p>
        <div className="mt-1"><PresetSwatches themeId={theme.id} ts={ts} onChange={onChange} info={info} large /></div>
      </div>
      <div className="flex min-h-0" style={{ background: info.backdrop ?? "#2a3040" }}>
        {/* The GIF is square: shown whole, at the hero's height, so the overlay is never cropped. */}
        <ThemeGif sources={sources} className="h-[260px] md:aspect-square md:h-full" />
        <div className="hidden items-center pr-6 lg:flex">
          <DeckPreview themeId={theme.id} preset={presetOf(ts, theme.id)} className="size-[252px] rounded-[22px] shadow-lift" />
        </div>
      </div>
    </section>
  );
}

/// The phone deck in a theme (its preset's picture, else the theme's); nothing when it has none.
function DeckPreview({ themeId, preset, className }) {
  const list = deckPreviewSources(themeId, preset);
  const key = list.join("\n");
  const [failed, setFailed] = useState({ key, count: 0 });
  const count = failed.key === key ? failed.count : 0;
  const src = list[count];
  return (
    <div className={cn("shrink-0 overflow-hidden bg-muted", className)}>
      {src && <img key={src} src={src} alt="" draggable={false} className="size-full object-cover" onError={() => setFailed({ key, count: count + 1 })} />}
    </div>
  );
}

// A card's picture row: the overlay GIF and the deck preview, both square (the GIFs are 360×360),
// side by side, so neither is cropped.
const PICTURE_ROW = "grid w-full grid-cols-2";
const GIF_SQUARE = "relative aspect-square overflow-hidden";
const DECK_SQUARE = "aspect-square w-full border-l border-black/5 dark:border-white/5";
const CARD_GRID = "grid grid-cols-[repeat(auto-fill,minmax(400px,1fr))] gap-5";

/// A gallery card: still preview, plays on hover; the check pops in on the one in use.
function ThemeCard({ theme, sources, active, onPick, ts, onChange, badge, children, footer }) {
  const [hover, setHover] = useState(false);
  const info = useThemeInfo(theme.id);
  return (
    <StoreCard selected={active} radio={!footer} onClick={onPick} name={theme.name}>
      <div className={cn("overflow-hidden", PICTURE_ROW)} onMouseEnter={() => setHover(true)} onMouseLeave={() => setHover(false)}>
        <div className={GIF_SQUARE}>
          <ThemeGif sources={sources} playing={hover || active} className="size-full bg-muted" />
          {badge && <span className="absolute left-3 top-3">{badge}</span>}
          <span className={cn("absolute right-3 top-3 flex size-7 items-center justify-center rounded-full bg-[var(--primary-fill)] text-[var(--on-fill)] shadow-soft transition-[transform,opacity] duration-200 ease-[var(--ease-out)]", active ? "scale-100 opacity-100" : "scale-75 opacity-0")}>
            <Check strokeWidth={2.5} className="size-4" />
          </span>
          {children}
        </div>
        <DeckPreview themeId={theme.id} preset={presetOf(ts, theme.id)} className={DECK_SQUARE} />
      </div>
      <div className="flex flex-1 flex-col gap-2.5 px-4 pb-4 pt-3">
        <div className="flex items-center justify-between gap-3">
          <span className="flex min-w-0 flex-col">
            <span className="truncate text-[15px] font-semibold">{theme.name}</span>
            <span className="truncate text-[12px] text-muted-foreground">{theme.author}{theme.version ? ` · v${theme.version}` : ""}</span>
          </span>
          {footer}
        </div>
        {!footer && <PresetSwatches themeId={theme.id} ts={ts} onChange={onChange} info={info} />}
      </div>
    </StoreCard>
  );
}

/// What a card looks like while the registry loads: the same picture row and text lines.
function ThemeCardSkeleton() {
  return (
    <div aria-hidden className="flex h-full flex-col overflow-hidden rounded-2xl bg-card shadow-soft">
      <div className={PICTURE_ROW}>
        <div className={cn("skeleton-shimmer", GIF_SQUARE)} />
        <div className={cn("skeleton-shimmer", DECK_SQUARE)} />
      </div>
      <div className="flex items-center justify-between gap-3 px-4 pb-4 pt-3">
        <div className="flex flex-col gap-1.5">
          <div className="skeleton-shimmer h-[15px] w-28 rounded" />
          <div className="skeleton-shimmer h-[12px] w-20 rounded" />
        </div>
        <div className="skeleton-shimmer h-8 w-24 rounded-full" />
      </div>
    </div>
  );
}

/// `value` is `settings.theme` ({ id, presets }).
export function ThemesView({ value, onChange, onError }) {
  const ts = value ?? {};
  const t = strings.overlay;
  const { developerMode } = useConfigStore();
  const [userThemes, setUserThemes] = useState([]);
  const [registry, setRegistry] = useState([]);
  const [registryFailed, setRegistryFailed] = useState(null);
  const [registryLoading, setRegistryLoading] = useState(true);
  const [downloading, setDownloading] = useState(null);
  const [importing, setImporting] = useState(false);
  const [deleting, setDeleting] = useState(null);
  // Two sub-pages: the themes, and the installed icon packs.
  const [tab, setTab] = useState("themes");
  const selected = ts.id || DEFAULT_THEME;
  // Auto's card follows the system appearance.
  const [, setScheme] = useState(0);
  useEffect(() => onSchemeChange(() => setScheme((n) => n + 1)), []);

  const refresh = () => invoke("list_overlay_themes").then(setUserThemes).catch((e) => onError?.(userError(e)));
  useEffect(() => { refresh(); }, []); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    invoke("fetch_overlay_theme_registry").then((text) => setRegistry(JSON.parse(text).themes ?? [])).catch((e) => setRegistryFailed(userError(e))).finally(() => setRegistryLoading(false));
  }, []);

  const themes = [
    ...BUILTIN_THEMES.map((id) => ({ id, name: t.builtin_names[id] ?? id, author: "NerveDeck" })),
    ...userThemes,
  ];
  const registryPreview = Object.fromEntries(registry.filter((r) => r.preview).map((r) => [r.id, r.preview]));
  const installedVersion = (id) => userThemes.find((u) => u.id === id)?.version;
  // The registry's version of an installed theme, when it is newer: its card offers the update.
  const updateFor = (id) => {
    const published = registry.find((r) => r.id === id)?.version;
    return isNewerVersion(published, installedVersion(id)) ? published : null;
  };
  // Not installed yet.
  const available = registry.filter((r) => !installedVersion(r.id) && (r.engine ?? 1) <= ENGINE_VERSION);

  const download = async (id) => {
    setDownloading(id);
    try {
      await invoke("install_overlay_theme", { id });
      await refresh();
      onChange({ ...ts, id });
    } catch (e) {
      onError?.(userError(e));
    } finally {
      setDownloading(null);
    }
  };

  /// Install the registry's version over an installed theme; the selected theme stays as it is.
  const update = async (id) => {
    setDownloading(id);
    try {
      await invoke("install_overlay_theme", { id });
      await refresh();
      // Same id, new files: tell the overlay to load them again (and the phones the new version).
      if (id === selected) onChange({ ...ts });
    } catch (e) {
      onError?.(userError(e));
    } finally {
      setDownloading(null);
    }
  };

  const importTheme = async () => {
    setImporting(true);
    try {
      const id = await invoke("import_overlay_theme");
      if (!id) return;
      await refresh();
      onChange({ ...ts, id });
    } catch (e) {
      onError?.(userError(e));
    } finally {
      setImporting(false);
    }
  };

  const deleteTheme = async (id) => {
    setDeleting(id);
    try {
      await invoke("delete_overlay_theme", { id });
      if (id === selected) onChange({ ...ts, id: DEFAULT_THEME });
      await refresh();
    } catch (e) {
      onError?.(userError(e));
    } finally {
      setDeleting(null);
    }
  };

  const activeTheme = themes.find((th) => th.id === selected) ?? themes[0];
  return (
    <StorePage>
      <StoreHeader eyebrow={strings.plugins.store_eyebrow} title={t.themes_title} description={developerMode ? `${t.themes_hint} ${t.themes_hint_import}` : t.themes_hint}
        actions={developerMode && tab === "themes" ? <Button variant="ghost" size="sm" disabled={importing} onClick={importTheme}>{importing ? <KnobLoader size={16} /> : <FolderInput />} {t.import_theme}</Button> : null} />
      <StoreTabs value={tab} onChange={setTab} tabs={[["themes", strings.iconPacks.tab_themes], ["icons", strings.iconPacks.tab_icons]]} />
      {tab === "icons" ? <IconPacksView onError={onError} /> : <>
      {activeTheme && <ThemeHero theme={activeTheme} ts={ts} onChange={onChange} sources={previewSources(activeTheme, registryPreview)} />}

      <section className="flex flex-col gap-3">
        <h2 className="text-[20px] font-bold">{t.your_themes}</h2>
        <div role="radiogroup" aria-label={t.themes_title} className={cn("stagger", CARD_GRID)}>
          {themes.map((th, i) => {
            const active = th.id === selected;
            return (
              <div key={th.id} style={{ "--i": i }}>
                <ThemeCard theme={th} sources={previewSources(th, registryPreview)} active={active} ts={ts} onChange={onChange}
                  onPick={() => onChange({ ...ts, id: th.id })}
                  badge={updateFor(th.id) ? <StoreBadge tone="update">{t.update_theme}</StoreBadge> : BUILTIN_THEMES.includes(th.id) ? <StoreBadge tone="brand">NerveDeck</StoreBadge> : null}>
                  <div className="absolute bottom-3 right-3 z-10 flex gap-1.5 opacity-0 transition-opacity focus-within:opacity-100 group-hover/card:opacity-100">
                    {updateFor(th.id) && (
                      <GetButton state={downloading === th.id ? "busy" : "update"} label={`${t.update_theme} · v${updateFor(th.id)}`} disabled={downloading !== null} onClick={() => update(th.id)} />
                    )}
                    {!BUILTIN_THEMES.includes(th.id) && (
                      <button type="button" title={t.delete_theme} aria-label={t.delete_theme} disabled={deleting !== null}
                        onClick={(e) => { e.stopPropagation(); deleteTheme(th.id); }}
                        className="press flex size-7 items-center justify-center rounded-full bg-card text-destructive shadow-soft outline-none hover:bg-destructive hover:text-destructive-foreground focus-visible:ring-2 focus-visible:ring-ring">
                        {deleting === th.id ? <KnobLoader size={14} /> : <Trash2 className="size-3.5" />}
                      </button>
                    )}
                  </div>
                </ThemeCard>
              </div>
            );
          })}
        </div>
      </section>

      {(available.length > 0 || registryFailed || registryLoading) && (
        <section className="flex flex-col gap-3">
          <h2 className="flex items-center gap-2 text-[20px] font-bold">{t.available_themes}</h2>
          {registryLoading && (
            <div className={CARD_GRID}>
              {Array.from({ length: 4 }, (_, i) => <ThemeCardSkeleton key={i} />)}
            </div>
          )}
          {registryFailed && <p className="text-[14px] text-muted-foreground">{t.registry_unavailable}</p>}
          {available.length > 0 && <div className={cn("stagger", CARD_GRID)}>
            {available.map((th, i) => (
              <div key={th.id} style={{ "--i": i }}>
                <ThemeCard theme={th} sources={[th.preview]} active={false} onPick={() => downloading === null && download(th.id)}
                  footer={<GetButton state={downloading === th.id ? "busy" : "get"} label={t.download_theme} disabled={downloading !== null} onClick={() => download(th.id)} />} />
              </div>
            ))}
          </div>}
        </section>
      )}
      </>}
    </StorePage>
  );
}
