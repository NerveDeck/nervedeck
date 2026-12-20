// What a plugin needs before its actions work: setup, or a companion (an add-on inside another
// app). Used on placed actions (ItemConfig) and on the plugin page.
import { CircleAlert, ExternalLink } from "lucide-react";
import { Button } from "@/components/ui/button";
import { StatusBadge } from "@/components/app-ui";
import { getPluginInfo } from "@/lib/actions";
import { strings } from "@/lib/i18n";
import { companionStatus, usePluginCompanions } from "@/lib/plugins/companions";
import { api } from "@/lib/tauri";

const open = (url) => api.openExternal(url).catch(() => {});

/// The places to get a companion: its store listings, else its download page.
export function companionLinks(companion) {
  const stores = (companion.stores ?? []).filter((s) => s?.url && s?.name);
  if (stores.length) return stores;
  return companion.url ? [{ name: strings.plugins.companion_download, url: companion.url }] : [];
}

/// One small button per store ("Chrome Web Store ↗"). `inline`: no wrapper, for a row that
/// holds other buttons too.
export function CompanionLinks({ companion, inline = false }) {
  const links = companionLinks(companion);
  if (!links.length) return null;
  return (
    <div className={inline ? "contents" : "flex flex-wrap gap-1.5"}>
      {links.map((l) => (
        <Button key={l.url} variant="outline" size="sm" className="h-7 max-w-full px-2.5 text-xs" onClick={() => open(l.url)}>
          <span className="truncate">{l.name}</span> <ExternalLink className="size-3" />
        </Button>
      ))}
    </div>
  );
}

/// Connected / Not connected / Checking…, or nothing while the plugin isn't running.
export function CompanionBadge({ status, detail }) {
  const t = strings.plugins;
  if (status === "connected") return <StatusBadge tone="success" className="max-w-full"><span className="truncate" title={detail}>{t.companion_connected}</span></StatusBadge>;
  if (status === "missing") return <StatusBadge tone="warning">{t.companion_missing}</StatusBadge>;
  if (status === "waiting") return <StatusBadge>{t.companion_checking}</StatusBadge>;
  return null;
}

/// Its own card, shaped like the item form's sections, in the destructive colour: the action
/// won't work until this is dealt with. `action`: one button on the trailing side.
function Notice({ title, hint, action }) {
  return (
    <section role="alert" className="flex items-center gap-3 rounded-xl border border-destructive/35 bg-destructive/[0.06] px-3.5 py-2.5 text-sm shadow-soft">
      <CircleAlert className="size-4 shrink-0 text-destructive" />
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <p className="break-words font-medium leading-snug text-destructive">{title}</p>
        {hint && <p className="text-xs leading-snug text-muted-foreground">{hint}</p>}
      </div>
      {action}
    </section>
  );
}

/// On a placed action: its plugin needs setup, or no companion is connected right now. The
/// companion notice is live, never stored: it shows whenever no companion is connected, whether it
/// isn't installed or its app is closed (NerveDeck can't tell which), and points to the plugin
/// page, where the companion's store links are. `openPluginSetup(id)` / `openPlugin(id)` come from
/// the config store (absent elsewhere).
export function ActionNeeds({ pluginId, openPluginSetup, openPlugin }) {
  const live = usePluginCompanions();
  const info = pluginId && pluginId !== "nervedeck-actions" ? getPluginInfo(pluginId) : null;
  if (!info) return null;
  const s = strings.sliceConfig;
  if (info.setupRequired) {
    return (
      <Notice title={s.needs_setup.replace("{plugin}", info.pluginName)}
        action={openPluginSetup && <Button variant="outline" size="sm" className="h-7 shrink-0 px-3 text-xs" onClick={() => openPluginSetup(pluginId)}>{s.set_up}</Button>} />
    );
  }
  const notFound = (info.companions ?? []).filter((c) => companionStatus(live, pluginId, c.id).status !== "connected");
  if (!notFound.length) return null;
  return notFound.map((c) => (
    <Notice key={c.id} title={s.companion_not_found.replace("{name}", c.name)} hint={s.companion_not_found_hint}
      action={openPlugin && <Button variant="outline" size="sm" className="h-7 shrink-0 px-3 text-xs" onClick={() => openPlugin(pluginId)}>{s.open_plugin}</Button>} />
  ));
}
