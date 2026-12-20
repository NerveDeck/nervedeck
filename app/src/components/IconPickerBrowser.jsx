import { KnobLoader } from "@/components/KnobLoader";
import { useEffect, useMemo, useReducer, useRef, useState } from "react";
import { Binary, ChevronDown, ImagePlus, Link, Search, X } from "lucide-react";
import { Button } from "@/components/ui/button";
import { api } from "@/lib/tauri";
import { listIcons, loadIconsForRefs, resolveIconUri } from "@/lib/icons";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { userError } from "@/lib/userError";

const PAGE = 120;

/// "volume-2" and "discord/mute.svg" both match "volume 2" / "mute".
const searchKey = (value) => value.toLowerCase().replace(/\.[a-z0-9]+$/, "").replace(/[-_/\s]+/g, " ");

/// An animated icon is drawn as its first frame (a canvas, drawn once and kept) and plays only
/// while the pointer is on its tile: the GIF is laid over the canvas while hovered and removed
/// after, so the first frame is always what shows at rest.
function IconThumb({ uri, animated, playing }) {
  const canvas = useRef(null);
  useEffect(() => {
    if (!animated || !uri || !canvas.current) return;
    let live = true;
    const img = new Image();
    img.onload = () => {
      const c = canvas.current;
      if (!live || !c) return;
      c.width = img.naturalWidth; c.height = img.naturalHeight;
      c.getContext("2d")?.drawImage(img, 0, 0);
    };
    img.src = uri;
    return () => { live = false; };
  }, [animated, uri]);
  if (!uri) return <span className="size-14" />;
  if (!animated) return <img src={uri} alt="" className="size-14 object-contain" draggable={false} />;
  return (
    <span className="relative block size-14">
      <canvas ref={canvas} className="size-14 object-contain" />
      {playing && <img src={uri} alt="" className="absolute inset-0 size-14 object-contain" draggable={false} />}
    </span>
  );
}

/// One icon button. Animated ones carry a dashed border: they do not move until hovered.
function IconTile({ value, label, uri, animated, selected, onPick }) {
  const [hover, setHover] = useState(false);
  return (
    <button
      type="button"
      title={animated ? `${label} · ${strings.iconPicker.animated}` : label}
      onClick={() => onPick(value)}
      onMouseEnter={() => setHover(true)}
      onMouseLeave={() => setHover(false)}
      className={cn(
        "flex size-20 items-center justify-center rounded-lg hover:bg-accent",
        animated && "border border-dashed border-primary/70",
        selected && "bg-accent ring-2 ring-primary",
      )}
    >
      <IconThumb uri={uri} animated={animated} playing={hover} />
    </button>
  );
}

/// A collapsible group of icons: a header (title, count) and a grid that shows `PAGE` at a time.
function Section({ id, title, lead, count, open, onToggle, shown, onMore, children }) {
  return (
    <section className="border-b border-border/60 last:border-b-0">
      <button type="button" aria-expanded={open} onClick={() => onToggle(id)}
        className="flex h-10 w-full items-center gap-2 px-3 text-left text-[13px] font-medium hover:bg-accent/50">
        <ChevronDown className={cn("size-4 shrink-0 text-muted-foreground transition-transform", !open && "-rotate-90")} />
        {lead}
        <span className="min-w-0 flex-1 truncate">{title}</span>
        <span className="text-xs tabular-nums text-muted-foreground">{count}</span>
      </button>
      {open && (
        <div className="px-2 pb-2">
          {children}
          {shown < count && (
            <Button variant="ghost" size="sm" className="mt-1 w-full" onClick={() => onMore(id)}>
              {strings.iconPicker.show_more.replace("{n}", String(count - shown))}
            </Button>
          )}
        </div>
      )}
    </section>
  );
}

/// One search field over every icon, in groups: your imports (files, URLs, base64, app icons,
/// images plugins ship), Lucide, then one group per installed icon pack. Searching a pack's
/// name lists all of its icons.
export function IconPickerBrowser({ value, onPick, onClose, className }) {
  const [all, setAll] = useState({ lucide: [], imports: [], packs: [] });
  const [query, setQuery] = useState("");
  const [closed, setClosed] = useState(() => new Set());
  const [limits, setLimits] = useState({});
  const [importing, setImporting] = useState(false);
  const [pasteMode, setPasteMode] = useState(null); // null | "url" | "base64"
  const [pasted, setPasted] = useState("");
  const [importError, setImportError] = useState("");
  const [, repaint] = useReducer((x) => x + 1, 0);
  const inputRef = useRef(null);

  useEffect(() => { listIcons().then(setAll); }, []);
  useEffect(() => { inputRef.current?.focus(); }, []);
  useEffect(() => { setLimits({}); }, [query]);

  const q = searchKey(query.trim());
  const sections = useMemo(() => {
    const hit = (v) => !q || searchKey(v).includes(q);
    const out = [];
    out.push({
      id: "imports", title: strings.iconPicker.section_imports,
      items: all.imports.filter((i) => hit(i.value)).map((i) => ({ value: i.value, label: i.value.replace(/^imports\//, ""), animated: i.animated })),
    });
    out.push({ id: "lucide", title: strings.iconPicker.section_lucide, items: all.lucide.filter(hit).map((v) => ({ value: v, label: v })) });
    for (const pack of all.packs) {
      const whole = !!q && (searchKey(pack.name).includes(q) || searchKey(pack.id).includes(q));
      const items = pack.icons
        .filter((i) => whole || hit(i.name) || (i.tags ?? []).some(hit))
        .map((i) => ({ value: i.value, label: i.name, animated: i.animated }));
      out.push({ id: `pack:${pack.id}`, title: pack.name, thumbnail: pack.thumbnail, items });
    }
    return out;
  }, [all, q]);

  const openOf = (id, count) => (q ? count > 0 : !closed.has(id));
  const limitOf = (id) => limits[id] ?? PAGE;
  const toggle = (id) => setClosed((c) => { const n = new Set(c); if (n.has(id)) n.delete(id); else n.add(id); return n; });
  const more = (id) => setLimits((l) => ({ ...l, [id]: limitOf(id) + PAGE }));

  const visible = sections.flatMap((s) => (openOf(s.id, s.items.length) ? s.items.slice(0, limitOf(s.id)).map((i) => i.value) : []));
  const thumbs = sections.map((s) => s.thumbnail).filter(Boolean);
  const wanted = [...visible, ...thumbs];
  useEffect(() => {
    let live = true;
    loadIconsForRefs(wanted).then(() => { if (live) repaint(); });
    return () => { live = false; };
    // `wanted` is derived from these.
  }, [sections, closed, limits]); // eslint-disable-line react-hooks/exhaustive-deps

  /// Run an import, then add the new icon to the list and pick it.
  const runImport = async (doImport) => {
    setImporting(true);
    setImportError("");
    try {
      const next = await doImport();
      if (next) {
        setAll(await listIcons(true));
        setPasted("");
        setPasteMode(null);
        onPick(next);
      }
    } catch (e) {
      setImportError(userError(e));
    } finally {
      setImporting(false);
    }
  };

  return (
    <div className={cn("flex min-h-0 w-[420px] flex-col border-l border-border bg-card", className)}>
      <div className="flex items-center gap-1.5 border-b border-border p-2">
        <div className="relative flex-1">
          <Search className="pointer-events-none absolute left-2.5 top-1/2 size-4 -translate-y-1/2 text-muted-foreground" />
          <input
            ref={inputRef}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Escape") onClose?.(); }}
            placeholder={strings.iconPicker.search_placeholder}
            className="flex h-9 w-full rounded-md border border-input bg-transparent pl-8 pr-3 text-sm shadow-sm outline-none placeholder:text-muted-foreground focus-visible:ring-1 focus-visible:ring-ring"
          />
        </div>
        {onClose && (
          <Button variant="ghost" size="icon" onClick={onClose} title={strings.iconPicker.close}>
            <X />
          </Button>
        )}
      </div>

      <div className="flex flex-col gap-1.5 border-b border-border px-2 py-1.5">
        <div className="flex flex-wrap gap-1.5">
          <Button variant="outline" size="sm" className="flex-1" onClick={() => runImport(api.pickAndImportIcon)} disabled={importing} title={strings.iconPicker.import_hint}>
            {importing ? <KnobLoader size={16} /> : <ImagePlus />} {strings.iconPicker.import_image}
          </Button>
          {[["url", Link, strings.iconPicker.from_url], ["base64", Binary, strings.iconPicker.paste_base64]].map(([mode, ModeIcon, label]) => (
            <Button key={mode} variant={pasteMode === mode ? "secondary" : "outline"} size="sm" disabled={importing}
              onClick={() => { setPasteMode((m) => (m === mode ? null : mode)); setPasted(""); setImportError(""); }}>
              <ModeIcon /> {label}
            </Button>
          ))}
          <Button variant="ghost" size="sm" onClick={() => onPick(null)} disabled={!value}>
            {strings.iconPicker.no_icon}
          </Button>
        </div>
        {pasteMode && (
          <div className="flex flex-col gap-2">
            {pasteMode === "url" ? (
              <input
                key="url"
                autoFocus
                value={pasted}
                onChange={(e) => setPasted(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter" && pasted.trim()) runImport(() => api.importUrlIcon(pasted)); }}
                placeholder={strings.iconPicker.url_placeholder}
                spellCheck={false}
                className="h-9 w-full rounded-lg border border-border bg-background px-2 text-sm outline-none transition-colors focus:border-primary/60"
              />
            ) : (
              <textarea
                key="base64"
                autoFocus
                value={pasted}
                onChange={(e) => setPasted(e.target.value)}
                placeholder={strings.iconPicker.base64_placeholder}
                rows={3}
                spellCheck={false}
                className="w-full resize-none rounded-lg border border-border bg-background p-2 font-mono text-xs outline-none transition-colors focus:border-primary/60 scroll-thin"
              />
            )}
            <Button size="sm" disabled={importing || !pasted.trim()}
              onClick={() => runImport(() => (pasteMode === "url" ? api.importUrlIcon(pasted) : api.importBase64Icon(pasted)))}>
              {importing && <KnobLoader size={16} />} {strings.iconPicker.add_icon}
            </Button>
          </div>
        )}
        {importError && <p className="break-words text-xs text-destructive">{importError}</p>}
      </div>

      <div className="min-h-0 flex-1 overflow-y-auto scroll-thin">
        {sections.every((s) => s.items.length === 0) && q ? (
          <p className="p-6 text-center text-sm text-muted-foreground">{strings.iconPicker.no_results}</p>
        ) : (
          sections.filter((s) => !q || s.items.length > 0).map((s) => {
            const open = openOf(s.id, s.items.length);
            const items = s.items.slice(0, limitOf(s.id));
            const thumb = s.thumbnail ? resolveIconUri(s.thumbnail) : null;
            return (
              <Section key={s.id} id={s.id} title={s.title} count={s.items.length} open={open} onToggle={toggle} shown={items.length} onMore={more}
                lead={s.thumbnail ? (thumb ? <img src={thumb} alt="" className="size-5 shrink-0 rounded-[4px] object-cover" draggable={false} /> : <span className="size-5 shrink-0" />) : null}>
                {items.length === 0 ? (
                  <p className="p-3 text-center text-xs text-muted-foreground">{s.id === "imports" ? strings.iconPicker.no_imports : strings.iconPicker.no_results}</p>
                ) : (
                  <div className="grid grid-cols-[repeat(5,88px)] justify-center gap-1">
                    {items.map((i) => (
                      <IconTile key={i.value} value={i.value} label={i.label} uri={resolveIconUri(i.value)} animated={!!i.animated} selected={i.value === value} onPick={onPick} />
                    ))}
                  </div>
                )}
              </Section>
            );
          })
        )}
      </div>
    </div>
  );
}
