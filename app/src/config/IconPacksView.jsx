// The Icons page: the installed icon packs (a card each: thumbnail, name, author, version,
// description, icon count, licence) and the Install button. An icon pack is a ZIP in the Stream Deck
// icon pack layout; the host validates and unpacks it (`install_icon_pack`). Its icons are listed in
// the icon picker, under the pack's name.
import { useEffect, useState } from "react";
import { PackageOpen, Trash2 } from "lucide-react";
import { KnobLoader } from "@/components/KnobLoader";
import { Button } from "@/components/ui/button";
import { useConfirm } from "@/components/confirm";
import { StorePage } from "@/components/store";
import { useIconUri } from "@/hooks/useIconUri";
import { api } from "@/lib/tauri";
import { listIcons } from "@/lib/icons";
import { strings } from "@/lib/i18n";
import { userError } from "@/lib/userError";

const t = () => strings.iconPacks;

function PackCard({ pack, removing, onRemove }) {
  const thumb = useIconUri(pack.thumbnail);
  return (
    <article className="flex gap-4 rounded-2xl bg-card p-4 ring-1 ring-border">
      <div className="flex size-16 shrink-0 items-center justify-center overflow-hidden rounded-xl bg-muted">
        {thumb ? <img src={thumb} alt="" className="size-full object-cover" draggable={false} /> : <PackageOpen className="size-7 text-muted-foreground/60" />}
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <div className="flex items-baseline gap-2">
          <h3 className="truncate font-display text-[16px] font-semibold">{pack.name}</h3>
          {pack.version && <span className="shrink-0 text-xs tabular-nums text-muted-foreground">v{pack.version}</span>}
        </div>
        <p className="text-[13px] text-muted-foreground">
          {[pack.author && t().by_author.replace("{author}", pack.author), t().icons_count.replace("{n}", String(pack.count)), pack.license ? t().license : null].filter(Boolean).join(" · ")}
        </p>
        {pack.description && <p className="line-clamp-3 text-[13px]">{pack.description}</p>}
        {pack.url && /^https?:\/\//.test(pack.url) && (
          <a href={pack.url} target="_blank" rel="noreferrer" className="w-fit text-[13px] text-primary hover:underline">{t().website}</a>
        )}
      </div>
      <Button variant="ghost" size="sm" className="self-start text-muted-foreground hover:text-destructive" disabled={removing} onClick={() => onRemove(pack)}>
        {removing ? <KnobLoader size={16} /> : <Trash2 />} {t().remove}
      </Button>
    </article>
  );
}

export function IconPacksPage(props) {
  return <StorePage><IconPacksView {...props} /></StorePage>;
}

function IconPacksView({ onError }) {
  const confirm = useConfirm();
  const [packs, setPacks] = useState(null);
  const [installing, setInstalling] = useState(false);
  const [removing, setRemoving] = useState(null);

  const refresh = async () => {
    // The picker keeps its own list: make it read the folder again.
    listIcons(true);
    try { setPacks(await api.listIconPacks()); } catch (e) { onError?.(userError(e)); setPacks([]); }
  };
  useEffect(() => { refresh(); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const install = async () => {
    setInstalling(true);
    try {
      await api.installIconPack();
      await refresh();
    } catch (e) {
      onError?.(userError(e));
    } finally {
      setInstalling(false);
    }
  };

  const remove = async (pack) => {
    const ok = await confirm({
      title: t().remove_title.replace("{name}", pack.name),
      message: t().remove_message,
      confirmLabel: t().remove,
      destructive: true,
    });
    if (!ok) return;
    setRemoving(pack.id);
    try {
      await api.removeIconPack(pack.id);
      await refresh();
    } catch (e) {
      onError?.(userError(e));
    } finally {
      setRemoving(null);
    }
  };

  return (
    <section className="flex flex-col gap-3">
      <div className="flex items-start justify-between gap-4">
        <div className="flex flex-col gap-1">
          <h2 className="font-display text-[20px] font-semibold">{t().title}</h2>
          <p className="max-w-[640px] text-[14px] text-muted-foreground">{t().hint}</p>
        </div>
        <Button size="sm" disabled={installing} onClick={install}>
          {installing ? <KnobLoader size={16} /> : <PackageOpen />} {t().install}
        </Button>
      </div>
      {packs === null ? null : packs.length === 0 ? (
        <p className="rounded-2xl border border-dashed border-border p-8 text-center text-[14px] text-muted-foreground">{t().empty}</p>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(440px,1fr))] gap-4">
          {packs.map((p) => <PackCard key={p.id} pack={p} removing={removing === p.id} onRemove={remove} />)}
        </div>
      )}
    </section>
  );
}
