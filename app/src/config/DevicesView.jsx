// Devices: the top-level page for the NerveDeck phone app (Overlay | Deck | Devices | Plugins).
//
//   sidebar   Pair a phone (with the number of waiting requests) · one card per paired phone
//   pairing   the phone remote switch, the QR to scan with three short steps, and the phones
//             asking to connect (Approve / Deny, with the code the phone shows)
//   a phone   the phone drawn at its own screen shape with its background (click it to change),
//             its name (rename), status, Remove, and its deck Profiles. A phone is a deck.
//
// The pairing panel is also the first-run "phone" step (`PhonePairing`).
import { useCallback, useEffect, useRef, useState } from "react";
import { Check, Cpu, Image as ImageIcon, Palette, Pencil, Power, QrCode, Smartphone, Trash2, Wifi, X } from "lucide-react";
import { QRCodeSVG } from "qrcode.react";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Checkbox } from "@/components/ui/checkbox";
import { NativeSelect } from "@/components/ui/native-select";
import { ProfileTile } from "@/components/Icon";
import { profileType } from "@/deck/config/tags";
import { toast } from "@/lib/notifyToast";
import { api } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { cn } from "@/lib/utils";
import { Page, PageHeader, StatusLight, groupBoxClass } from "@/components/app-ui";
import { SidebarBody, SidebarCard, SidebarItem, SidebarPortal, SidebarSection } from "@/components/shell";
import { KnobLoader } from "@/components/KnobLoader";
import { useConfirm } from "@/components/confirm";
import { phoneBackgroundSources, presetOf } from "@/lib/themePreviews";
import { withError, userError } from "@/lib/userError";

// ── Data ─────────────────────────────────────────────────────────────────────

function formatTime(unixSecs) {
  const n = Number(unixSecs);
  if (!n) return "";
  try { return new Date(n * 1000).toLocaleDateString(undefined, { dateStyle: "medium" }); } catch { return ""; }
}

/// "123 456": easier to compare with the phone at a glance.
function formatCode(code) {
  return code ? `${code.slice(0, 3)} ${code.slice(3)}` : "";
}

// `id` = the gateway's stable PC id (as in /discover): the phone keys this PC by it, so a
// later address change doesn't make it a second PC. `link_key` = the PC's link key: the phone
// pins it, so a QR pairing needs no pairing code. `urls` = every address the phone may try, the
// default route's first, then any VPN or overlay one (older phones read only `ws`, the first).
function buildQrPayload(httpUrl, httpUrls, name, id, key) {
  if (!httpUrl) return null;
  const toWs = (u) => u.replace(/^http/, "ws") + "/ws";
  const wsUrls = (httpUrls?.length ? httpUrls : [httpUrl]).map(toWs);
  return JSON.stringify({
    http: httpUrl, ws: toWs(httpUrl), name: name || "NerveDeck PC",
    ...(wsUrls.length > 1 ? { urls: wsUrls } : {}),
    ...(id ? { id } : {}), ...(key ? { link_key: key } : {}),
  });
}

/// The gateway's address and the paired / waiting phones, polled every 3 s.
function useDevices() {
  const [info, setInfo] = useState({ enabled: false, port: 0, url: null });
  const [clients, setClients] = useState({ approved: [], pending: [] });
  // False until the first reply, so the QR shows the loader and not "phone remote off".
  const [loaded, setLoaded] = useState(false);
  const [hardware, setHardware] = useState([]);
  const refresh = useCallback(() => Promise.all([
    api.getGatewayInfo().then(setInfo).catch((e) => console.error("Failed to load gateway info:", e)),
    api.listWebClients().then(setClients).catch((e) => console.error("Failed to load devices:", e)),
    api.listPluginDevices().then((r) => setHardware(r?.devices ?? [])).catch((e) => console.error("Failed to load hardware devices:", e)),
  ]).then(() => setLoaded(true)), []);
  useEffect(() => {
    refresh();
    const t = setInterval(refresh, 3000);
    return () => clearInterval(t);
  }, [refresh]);
  return { info, approved: clients.approved ?? [], pending: clients.pending ?? [], hardware, loaded, refresh };
}

// ── Pieces ───────────────────────────────────────────────────────────────────

/// A phone's tile: the phone glyph on a neutral square. `connected` lights its LED (the
/// device page's big tile; the sidebar says it in the subtitle instead).
function PhoneTile({ connected, className, iconClassName = "size-5", ringClassName = "ring-card" }) {
  return (
    <span className={cn("relative flex shrink-0 items-center justify-center rounded-xl bg-muted text-muted-foreground ring-1 ring-border", className)}>
      <Smartphone className={iconClassName} strokeWidth={1.75} />
      {connected && <span aria-hidden className={cn("absolute right-1.5 top-1.5 size-2.5 rounded-full bg-primary ring-2", ringClassName)} />}
    </span>
  );
}

/// A phone asking to connect: its code, Approve / Deny. `onApproved(id)` opens its page.
function PairingRequest({ client, onDone, onApproved }) {
  const t = strings.webClients;
  const d = strings.devices;
  const [busy, setBusy] = useState(null);
  const run = (kind, work) => {
    setBusy(kind);
    work().finally(() => { setBusy(null); onDone?.(); });
  };
  const approve = () => run("approve", () => api.approveWebClient(client.id)
    .then(() => { toast.success(t.toast_approved); onApproved?.(client.id); })
    .catch((e) => toast.error(withError(t.toast_approve_failed, e))));
  const deny = () => run("deny", () => api.denyWebClient(client.id)
    .catch((e) => toast.error(withError(t.toast_deny_failed, e))));
  return (
    <div role="alert" className={cn(groupBoxClass, "flex animate-rise-in flex-col gap-4 p-5")}>
      <div className="flex flex-wrap items-center gap-3">
        <PhoneTile className="size-11" />
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="truncate text-[15px] font-medium text-foreground">{client.label || client.addr || client.id}</span>
          <StatusLight tone="wait" className="min-w-0 text-xs text-muted-foreground">
            <span className="truncate">{d.wants_to_pair} · <span className="tabular-nums">{client.addr}</span></span>
          </StatusLight>
        </div>
        {client.code && (
          <div className="flex flex-col items-end gap-1">
            <span className="text-xs text-muted-foreground">{t.pairing_code_hint}</span>
            <span className="font-mono text-xl font-medium tabular-nums tracking-wider text-foreground">{formatCode(client.code)}</span>
          </div>
        )}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Button size="sm" disabled={!!busy} onClick={approve}>{busy === "approve" ? <KnobLoader size={16} /> : <Check />} {t.approve_title}</Button>
        <Button size="sm" variant="outline" disabled={!!busy} onClick={deny}>{busy === "deny" ? <KnobLoader size={16} /> : <X />} {t.deny_title}</Button>
      </div>
    </div>
  );
}

/// The first-run "phone" step: the pairing panel with its own polling.
export function PhonePairing() {
  const devices = useDevices();
  return <div className="p-5"><PairCard devices={devices} /></div>;
}

/// One numbered step beside the QR.
function Step({ n, title, children }) {
  return (
    <li className="flex gap-3">
      <span className="keycap mt-px !h-6 !min-w-6 !text-xs tabular-nums">{n}</span>
      <div className="flex min-w-0 flex-col gap-0.5 pt-0.5">
        <span className="text-sm font-medium leading-tight">{title}</span>
        <span className="text-[13px] leading-snug text-muted-foreground">{children}</span>
      </div>
    </li>
  );
}

/// The QR to scan and how to pair (`devices` = useDevices()). `onTurnOn`: off → a button.
function PairCard({ devices, onTurnOn }) {
  const { info, pending, loaded } = devices;
  const d = strings.devices;
  const qrPayload = info.enabled ? buildQrPayload(info.url, info.urls, info.name, info.id, info.key) : null;
  const name = info.name || d.this_computer;
  const off = loaded && !info.enabled;
  return (
    <section className={cn(groupBoxClass, "grid items-center gap-7 p-6 md:grid-cols-[15rem_1fr]")}>
      <div className="flex flex-col items-center gap-3">
        <div className={cn("relative flex aspect-square w-full max-w-[15rem] items-center justify-center rounded-xl",
          qrPayload ? "bg-white p-4 ring-1 ring-black/5" : "bg-muted")}>
          {qrPayload
            ? <QRCodeSVG value={qrPayload} size={512} level="M" includeMargin={false} className="size-full" />
            : off ? <Power className="size-10 text-muted-foreground" /> : <KnobLoader size={48} />}
        </div>
        {qrPayload && (
          <div className="flex max-w-full flex-col items-center gap-0.5 text-center">
            <span className="max-w-full truncate text-sm font-medium">{name}</span>
            <span className="max-w-full truncate font-mono text-xs text-muted-foreground">{info.url}</span>
            {info.other_urls?.length > 0 && (
              <span className="max-w-full truncate font-mono text-xs text-muted-foreground">
                {d.also_at} {info.other_urls.map((u) => u.replace(/^http:\/\//, "")).join(", ")}
              </span>
            )}
          </div>
        )}
      </div>
      {off ? (
        <div className="flex flex-col items-start gap-3">
          <h2 className="font-display text-[20px] font-semibold">{d.remote_off_title}</h2>
          <p className="text-sm leading-relaxed text-muted-foreground">{d.remote_off_body}</p>
          {onTurnOn && <Button size="sm" onClick={onTurnOn}><Power /> {d.turn_on_remote}</Button>}
        </div>
      ) : (
        <div className="flex flex-col gap-5">
          <ol className="flex flex-col gap-4">
            <Step n={1} title={d.step_open_title}>{d.step_open_body}</Step>
            <Step n={2} title={d.step_scan_title}>
              {d.step_scan_body.split("{name}").flatMap((part, i) => (i ? [<strong key={i} className="font-medium text-foreground">{name}</strong>, part] : [part]))}
            </Step>
            <Step n={3} title={d.step_approve_title}>{d.step_approve_body}</Step>
          </ol>
          {!pending.length && (
            <p className="flex items-center gap-2 text-xs text-muted-foreground">
              <Wifi className="size-3.5 shrink-0" /> {info.other_urls?.length > 0 ? d.same_network_or_vpn : d.same_network}
            </p>
          )}
        </div>
      )}
    </section>
  );
}

/// Pair a phone: the remote switch, waiting requests first, then the QR card.
function PairPage({ devices, lanGateway, onLanGatewayChange, onApproved }) {
  const d = strings.devices;
  const { pending, refresh } = devices;
  const setRemote = (on) => Promise.resolve(onLanGatewayChange(on)).then(refresh);
  return (
    <Page className="max-w-[860px]">
      <PageHeader title={d.nav_pair} description={d.pair_description}
        actions={(
          <label htmlFor="phone-remote" title={strings.settingsDrawer.phone_remote_hint}
            className="flex cursor-pointer items-center gap-3 text-sm font-medium">
            {strings.settingsDrawer.phone_remote}
            <Switch id="phone-remote" checked={lanGateway !== false} onCheckedChange={(c) => setRemote(!!c)} />
          </label>
        )} />
      {pending.map((c) => <PairingRequest key={c.id} client={c} onDone={refresh} onApproved={onApproved} />)}
      <PairCard devices={devices} onTurnOn={() => setRemote(true)} />
    </Page>
  );
}

/// The phone's name in the header; click (or the pencil) to rename.
function DeviceName({ client, onRenamed, rename }) {
  const [editing, setEditing] = useState(false);
  const ref = useRef(null);
  const done = useRef(false);
  const name = client.label || client.id;
  useEffect(() => { if (editing) { done.current = false; ref.current?.focus(); ref.current?.select(); } }, [editing]);
  const finish = (commit) => {
    if (done.current) return;
    done.current = true;
    const v = ref.current?.value.trim();
    setEditing(false);
    if (commit && v && v !== name) {
      (rename ?? ((n) => api.renameWebClient(client.id, n)))(v).then(onRenamed).catch((e) => toast.error(userError(e)));
    }
  };
  if (editing) {
    return (
      <input ref={ref} defaultValue={name} aria-label={strings.devices.rename} spellCheck={false} maxLength={60}
        onKeyDown={(e) => {
          if (e.key === "Enter") { e.preventDefault(); finish(true); }
          else if (e.key === "Escape") { e.preventDefault(); finish(false); }
        }}
        onBlur={() => finish(true)}
        className="h-10 w-full min-w-0 max-w-[420px] rounded-lg border border-ring bg-field px-2 font-display text-[26px] font-semibold outline-none ring-[3px] ring-ring/25" />
    );
  }
  return (
    <button type="button" onClick={() => setEditing(true)} title={strings.devices.rename}
      className="group/name flex min-w-0 items-center gap-2 rounded-lg text-left outline-none focus-visible:ring-[3px] focus-visible:ring-ring/40">
      <h1 className="truncate font-display text-[30px] font-semibold leading-tight">{name}</h1>
      <Pencil className="size-4 shrink-0 text-muted-foreground opacity-0 transition-opacity group-hover/name:opacity-100 group-focus-visible/name:opacity-100" />
    </button>
  );
}

// The phone's background is portrait art like the themes' (the phone covers its screen with it).
// It is cut to the phone's own shape once the phone has reported its screen (`client.screen`, dp,
// short side first), else to a tall phone's.
const BG_W = 1080;
const BG_H_DEFAULT = 2340;
const PHONE_ASPECT = 0.46;

/// width / height of the phone's screen held upright.
function screenAspect(screen) {
  return screen?.width && screen?.height ? screen.width / screen.height : PHONE_ASPECT;
}

/// A picked image, centre-cropped to the phone's screen shape: base64 JPEG (no data: prefix).
async function toPhoneBackground(file, screen) {
  const url = URL.createObjectURL(file);
  try {
    const img = await new Promise((resolve, reject) => {
      const i = new Image();
      i.onload = () => resolve(i);
      i.onerror = () => reject(new Error(strings.devices.background_unreadable));
      i.src = url;
    });
    const bgH = screen ? Math.min(2560, Math.max(1440, Math.round(BG_W / screenAspect(screen)))) : BG_H_DEFAULT;
    const canvas = document.createElement("canvas");
    canvas.width = BG_W;
    canvas.height = bgH;
    const scale = Math.max(BG_W / img.naturalWidth, bgH / img.naturalHeight);
    const w = img.naturalWidth * scale;
    const h = img.naturalHeight * scale;
    canvas.getContext("2d").drawImage(img, (BG_W - w) / 2, (bgH - h) / 2, w, h);
    return canvas.toDataURL("image/jpeg", 0.85).split(",")[1];
  } finally {
    URL.revokeObjectURL(url);
  }
}

/// The theme's own background (its preset's), as the phone shows it with no image of its own.
function ThemeBackgroundThumb({ themeSettings }) {
  const list = phoneBackgroundSources(themeSettings?.id, presetOf(themeSettings, themeSettings?.id));
  const key = list.join("\n");
  const [failed, setFailed] = useState({ key, count: 0 });
  const count = failed.key === key ? failed.count : 0;
  if (!list[count]) return <Palette className="size-5 text-muted-foreground" />;
  return <img key={list[count]} src={list[count]} alt="" draggable={false} className="size-full object-cover" onError={() => setFailed({ key, count: count + 1 })} />;
}

/// The phone's own background (Devices → a phone): the theme's, or an image of the user's.
function usePhoneBackground(client, onChanged) {
  const t = strings.devices;
  const input = useRef(null);
  const [preview, setPreview] = useState(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let live = true;
    if (!client.background) { setPreview(null); return undefined; }
    api.getDeviceBackground(client.id).then((u) => live && setPreview(u)).catch(() => live && setPreview(null));
    return () => { live = false; };
  }, [client.id, client.background]);
  const save = (data) => {
    setBusy(true);
    return api.setDeviceBackground(client.id, data)
      .then(onChanged)
      .catch((e) => toast.error(withError(t.save_failed, e)))
      .finally(() => setBusy(false));
  };
  const pick = async (e) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    try { await save(await toPhoneBackground(file, client.screen)); } catch (err) { toast.error(userError(err)); }
  };
  return { input, preview, busy, pick, choose: () => input.current?.click(), useTheme: () => save(null) };
}

/// The phone drawn at its own shape (its reported screen), wearing the background it shows.
function PhoneMockup({ client, themeSettings, bg }) {
  const height = 296;
  const bezel = 7;
  const width = Math.round(height * screenAspect(client.screen));
  // The corner follows the screen's width (a real phone's is about a sixth of it), and the
  // screen inside takes the outer radius less the bezel, so the two curves stay concentric.
  const outer = Math.round(width * 0.17);
  return (
    <div aria-hidden style={{ width, height, padding: bezel, borderRadius: outer }}
      className="relative shrink-0 bg-neutral-900 shadow-[0_28px_48px_-20px_rgb(0_0_0/0.5)] ring-1 ring-black/40">
      <div style={{ borderRadius: outer - bezel }} className="relative flex size-full items-center justify-center overflow-hidden bg-card">
        {client.background && bg.preview ? <img src={bg.preview} alt="" draggable={false} className="size-full object-cover" />
          : client.background ? <KnobLoader size={20} /> : <ThemeBackgroundThumb themeSettings={themeSettings} />}
      </div>
    </div>
  );
}

/// One row of the device's details: a label and its value.
function InfoRow({ label, children }) {
  return (
    <div className="flex min-h-11 items-center justify-between gap-6 px-4 py-2 text-sm">
      <span className="text-muted-foreground">{label}</span>
      <span className="min-w-0 truncate text-right tabular-nums">{children}</span>
    </div>
  );
}

/// Devices → a device → Profiles: which deck profiles it can open (of its type), and the one it
/// starts on. No saved set = every profile of its type, new ones included.
function DeckProfiles({ client, onChanged, saveScope }) {
  const t = strings.devices;
  const [index, setIndex] = useState(null);
  // What the user just chose, shown until the saved device list catches up.
  const [pending, setPending] = useState(null);
  useEffect(() => { api.getDeckIndex().then(setIndex).catch((e) => console.error("Failed to load deck profiles:", e)); }, []);
  const type = client.profile_type ?? "grid";
  const typeName = strings.deck.profile_types[type] ?? client.profile_type_label ?? type;
  const mine = (index?.profiles ?? []).filter((p) => profileType(p) === type);
  const chosen = pending ? pending.profiles : client.deck_profiles;
  const all = chosen == null;
  const inSet = (id) => all || chosen.includes(id);
  const set = mine.filter((p) => inSet(p.id));
  const wanted = pending ? pending.def : client.deck_default;
  const def = set.some((p) => p.id === wanted) ? wanted : "";

  const save = (profiles, defaultProfile) => {
    setPending({ profiles, def: defaultProfile });
    (saveScope ?? ((p, d) => api.setWebClientDeck(client.id, p, d)))(profiles, defaultProfile)
      .catch((e) => toast.error(withError(t.save_failed, e)))
      .finally(() => Promise.resolve(onChanged()).then(() => setPending(null)));
  };
  const setAll = (on) => save(on ? null : mine.map((p) => p.id), def || null);
  const toggle = (id, on) => {
    const next = mine.filter((p) => (p.id === id ? on : inSet(p.id))).map((p) => p.id);
    if (next.length === 0) return;
    save(next, next.includes(def) ? def || null : null);
  };

  return (
    <section className="flex flex-col gap-2">
      <div className="flex flex-col gap-0.5 px-1">
        <h2 className="text-[15px] font-semibold">{t.deck_profiles_title}</h2>
        <p className="text-sm text-muted-foreground">{t.deck_profiles_description.replace("{type}", typeName)}</p>
      </div>
      <div className={cn(groupBoxClass, "divide-y")}>
        <div className="flex min-h-14 items-center gap-4 px-4 py-3">
          <label htmlFor={`deck-all-${client.id}`} className="flex min-w-0 flex-1 cursor-pointer flex-col gap-0.5">
            <span className="text-sm font-medium leading-tight">{t.deck_profiles_all.replace("{type}", typeName)}</span>
            <span className="text-xs leading-snug text-muted-foreground">{t.deck_profiles_all_hint}</span>
          </label>
          <Switch id={`deck-all-${client.id}`} checked={all} onCheckedChange={(c) => setAll(!!c)} />
        </div>
        <div className="flex min-h-14 items-center gap-4 px-4 py-3">
          <label htmlFor={`deck-default-${client.id}`} className="min-w-0 flex-1 text-sm font-medium">{t.deck_default_label}</label>
          <NativeSelect id={`deck-default-${client.id}`} value={def} disabled={set.length === 0} onValueChange={(v) => save(chosen, v || null)}>
            <option value="">{t.deck_default_first}</option>
            {set.map((p) => <option key={p.id} value={p.id}>{p.name || strings.common.unnamed}</option>)}
          </NativeSelect>
        </div>
        {index && mine.length === 0 && <p className="px-4 py-3 text-sm text-muted-foreground">{t.deck_no_profiles}</p>}
        {mine.map((p) => {
          const on = inSet(p.id);
          const last = on && set.length === 1;
          const id = `deck-profile-${client.id}-${p.id}`;
          return (
            <div key={p.id} className="flex min-h-12 items-center gap-3 px-4 py-2">
              <Checkbox id={id} checked={on} disabled={last} title={last ? t.deck_last_profile : undefined} onCheckedChange={(c) => toggle(p.id, !!c)} />
              <ProfileTile profile={p} className="size-8 rounded-lg" iconClassName="size-4" />
              <label htmlFor={id} className="min-w-0 flex-1 cursor-pointer truncate text-sm font-medium">{p.name || strings.common.unnamed}</label>
            </div>
          );
        })}
      </div>
    </section>
  );
}

/// One paired phone: status, Remove, a switch per mode, and its background.
export function DevicePage({ client, onChanged, onRemoved, themeSettings }) {
  const t = strings.devices;
  const w = strings.webClients;
  const confirm = useConfirm();
  const remove = async () => {
    const ok = await confirm({
      title: t.remove_confirm_title.replace("{name}", client.label || client.id),
      message: t.remove_confirm_body,
      confirmLabel: t.remove,
      destructive: true,
    });
    if (!ok) return;
    api.revokeWebClient(client.id)
      .then(() => { toast.success(w.toast_revoked); onRemoved(); })
      .catch((e) => toast.error(withError(w.toast_revoke_failed, e)));
  };
  const bg = usePhoneBackground(client, onChanged);
  return (
    <Page className="max-w-[1080px]">
      <div className={cn(groupBoxClass, "flex flex-wrap items-stretch gap-6 p-4")}>
        <div className="flex w-[300px] shrink-0 grow flex-col items-center justify-center gap-6 rounded-2xl bg-muted/50 px-6 py-8 sm:grow-0">
          <PhoneMockup client={client} themeSettings={themeSettings} bg={bg} />
          <div className="flex flex-col items-center gap-1">
            <Button size="sm" className="rounded-full px-4" disabled={bg.busy} onClick={bg.choose}><ImageIcon /> {t.background_choose}</Button>
            {client.background
              ? <Button variant="link" size="sm" disabled={bg.busy} onClick={bg.useTheme}>{t.background_use_theme}</Button>
              : <span className="text-xs text-muted-foreground">{t.background_theme}</span>}
          </div>
        </div>
        <div className="flex min-w-0 flex-1 basis-72 flex-col justify-center gap-5 py-4 pr-4">
          <DeviceName client={client} onRenamed={onChanged} />
          <div className="divide-y overflow-hidden rounded-xl border bg-muted/40">
            <InfoRow label={t.info_status}><StatusLight tone={client.connected ? "on" : "off"}>{client.connected ? t.connected : t.offline}</StatusLight></InfoRow>
            {client.connected && client.addr && <InfoRow label={t.info_address}>{client.addr}</InfoRow>}
            <InfoRow label={t.info_screen}>{client.screen ? t.screen_size.replace("{w}", client.screen.width).replace("{h}", client.screen.height) : "—"}</InfoRow>
            <InfoRow label={t.info_paired}>{client.approved_at ? formatTime(client.approved_at) : "—"}</InfoRow>
            <button type="button" onClick={remove}
              className="flex min-h-11 w-full items-center px-4 py-2 text-left text-sm font-medium text-destructive outline-none transition-colors duration-150 hover:bg-destructive/10 focus-visible:bg-destructive/10">
              {t.remove}
            </button>
          </div>
        </div>
        <input ref={bg.input} type="file" accept="image/*" className="hidden" onChange={bg.pick} />
      </div>

      {/* Below the device: its deck Profiles. */}
      <DeckProfiles client={client} onChanged={onChanged} />
    </Page>
  );
}

/// One hardware device a plugin brings: status, an on/off switch (off until switched on), its
/// deck Profiles, Forget. It is a deck.
export /// An image picked by the user as base64 (no data: prefix); the host cuts it to the device's size.
function readBase64(file) {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result).split(",")[1] ?? "");
    r.onerror = () => reject(new Error(strings.devices.hardware.bg_unreadable));
    r.readAsDataURL(file);
  });
}

/// One background of a hardware deck: the whole screen, or the display strip alone.
function DeviceBackground({ device, which, size, themeSettings, onChanged }) {
  const t = strings.devices;
  const h = t.hardware;
  const input = useRef(null);
  const [preview, setPreview] = useState(null);
  const [busy, setBusy] = useState(false);
  const own = which === "full" ? device.background : device.strip_background;
  useEffect(() => {
    let live = true;
    if (!own) { setPreview(null); return undefined; }
    api.getPluginDeviceBackground(device.id, which).then((u) => live && setPreview(u)).catch(() => live && setPreview(null));
    return () => { live = false; };
  }, [device.id, which, own]);
  const save = (data) => {
    setBusy(true);
    return api.setPluginDeviceBackground(device.id, which, data)
      .then(onChanged)
      .catch((e) => toast.error(withError(t.save_failed, e)))
      .finally(() => setBusy(false));
  };
  const pick = async (e) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    try { await save(await readBase64(file)); } catch (err) { toast.error(userError(err)); }
  };
  const title = which === "full" ? h.bg_screen_title : h.bg_strip_title;
  const hint = (which === "full" ? h.bg_screen_hint : h.bg_strip_hint).replace("{w}", size.w).replace("{h}", size.h);
  return (
    <div className="flex items-center gap-4 px-4 py-3">
      <div className="flex h-14 w-24 shrink-0 items-center justify-center overflow-hidden rounded-lg border bg-black">
        {own && preview ? <img src={preview} alt="" draggable={false} className="size-full object-cover" />
          : own ? <KnobLoader size={20} />
            : which === "full" ? <ThemeBackgroundThumb themeSettings={themeSettings} /> : null}
      </div>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className="text-sm font-medium leading-tight">{title}</span>
        <span className="text-xs leading-snug text-muted-foreground">{hint}</span>
        <span className="text-xs text-muted-foreground">{own ? null : which === "full" ? h.bg_theme : h.bg_none}</span>
      </div>
      <div className="flex shrink-0 flex-col items-end gap-1">
        <input ref={input} type="file" accept="image/*" className="hidden" onChange={pick} />
        <Button size="sm" className="rounded-full px-4" disabled={busy} onClick={() => input.current?.click()}><ImageIcon /> {h.bg_choose}</Button>
        {own && <Button variant="link" size="sm" disabled={busy} onClick={() => save(null)}>{which === "full" ? h.bg_use_theme : h.bg_remove}</Button>}
      </div>
    </div>
  );
}

export function HardwarePage({ device, onChanged, onForgotten, themeSettings }) {
  const t = strings.devices;
  const h = t.hardware;
  const confirm = useConfirm();
  const client = { ...device, label: device.name || device.label };
  const [on, setOn] = useState(device.enabled);
  useEffect(() => setOn(device.enabled), [device.enabled]);
  const toggle = (v) => {
    setOn(v);
    api.setPluginDeviceEnabled(device.id, v)
      .catch((e) => { setOn(!v); toast.error(withError(t.save_failed, e)); })
      .finally(onChanged);
  };
  const forget = async () => {
    const ok = await confirm({ title: h.forget_title.replace("{name}", client.label || device.id), message: h.forget_body, confirmLabel: h.forget, destructive: true });
    if (!ok) return;
    api.forgetPluginDevice(device.id).then(onForgotten).catch((e) => toast.error(withError(h.forget_failed, e)));
  };
  return (
    <Page className="max-w-[1080px]">
      <div className={cn(groupBoxClass, "flex flex-wrap items-stretch gap-6 p-4")}>
        <div className="flex w-[200px] shrink-0 grow items-center justify-center rounded-2xl bg-muted/50 px-6 py-8 sm:grow-0">
          <Cpu className={cn("size-16", on ? "text-foreground" : "text-muted-foreground")} />
        </div>
        <div className="flex min-w-0 flex-1 basis-72 flex-col justify-center gap-5 py-4 pr-4">
          <DeviceName client={client} onRenamed={onChanged} rename={(n) => api.renamePluginDevice(device.id, n)} />
          <div className="divide-y overflow-hidden rounded-xl border bg-muted/40">
            <InfoRow label={t.info_status}><StatusLight tone={device.connected ? "on" : "off"}>{device.connected ? t.connected : t.offline}</StatusLight></InfoRow>
            <InfoRow label={h.info_type}>{device.profile_type_label ?? device.profile_type}</InfoRow>
            <InfoRow label={h.info_plugin}>{device.plugin}</InfoRow>
            <button type="button" onClick={forget} disabled={device.connected} title={device.connected ? h.forget_plugged : undefined}
              className="flex min-h-11 w-full items-center px-4 py-2 text-left text-sm font-medium text-destructive outline-none transition-colors duration-150 hover:bg-destructive/10 focus-visible:bg-destructive/10 disabled:opacity-50 disabled:hover:bg-transparent">
              {h.forget}
            </button>
          </div>
        </div>
      </div>
      <div className="grid items-start gap-6 md:grid-cols-2">
        <section className="flex flex-col gap-2">
          <div className={cn(groupBoxClass, "divide-y")}>
            <div className="flex min-h-16 items-center gap-4 px-4 py-3">
              <label htmlFor={`hw-on-${device.id}`} className="flex min-w-0 flex-1 cursor-pointer flex-col gap-0.5">
                <span className="text-sm font-medium leading-tight">{h.enabled_title}</span>
                <span className="text-xs leading-snug text-muted-foreground">{h.enabled_hint}</span>
              </label>
              <Switch id={`hw-on-${device.id}`} checked={on} onCheckedChange={(c) => toggle(!!c)} />
            </div>
          </div>
          {!on && <div role="status" className="rounded-xl border px-4 py-3 text-sm"><StatusLight tone="wait">{h.off_banner}</StatusLight></div>}
        </section>
        <DeckProfiles client={client} onChanged={onChanged} saveScope={(p, d) => api.setPluginDeviceDeck(device.id, p, d)} />
      </div>
      {(device.screen || device.strip) && (
        <section className={cn(groupBoxClass, "divide-y")}>
          {device.screen && <DeviceBackground device={device} which="full" size={device.screen} themeSettings={themeSettings} onChanged={onChanged} />}
          {device.strip && <DeviceBackground device={device} which="strip" size={device.strip} themeSettings={themeSettings} onChanged={onChanged} />}
        </section>
      )}
    </Page>
  );
}

// ── The page ─────────────────────────────────────────────────────────────────

const PAGE_KEY = "nervedeck.devicesPage";

export function DevicesView({ lanGateway, onLanGatewayChange, themeSettings }) {
  const t = strings.devices;
  const devices = useDevices();
  const { approved, pending, hardware, loaded, refresh } = devices;
  // "pair" | "device:<client id>"; the last one is remembered.
  const [page, setPage] = useState(() => {
    try { return localStorage.getItem(PAGE_KEY) || null; } catch { return null; }
  });
  const choose = useCallback((p) => { setPage(p); try { localStorage.setItem(PAGE_KEY, p); } catch { /* not remembered */ } }, []);
  const deviceId = page?.startsWith("device:") ? page.slice(7) : null;
  const device = deviceId ? approved.find((c) => c.id === deviceId) : null;
  // Nothing chosen yet, or the phone was removed: a request first, else the first phone, else pairing.
  const hwId = page?.startsWith("hardware:") ? page.slice(9) : null;
  const hw = hwId ? hardware.find((d) => d.id === hwId) : null;
  const shown = !loaded ? page
    : page === "pair" || device || hw ? page
      : pending.length ? "pair"
        : approved[0] ? `device:${approved[0].id}` : "pair";
  const shownDevice = shown?.startsWith("device:") ? approved.find((c) => `device:${c.id}` === shown) : null;
  // A phone just approved: open its page once it is listed.
  const approvedNow = useCallback((id) => {
    choose(`device:${id}`);
    setTimeout(refresh, 400);
  }, [choose, refresh]);

  return (
    <div className="flex min-h-0 min-w-0 flex-1">
      <SidebarPortal>
        <SidebarBody>
          <SidebarSection>
            <SidebarItem selected={shown === "pair"} onClick={() => choose("pair")} icon={<QrCode />} title={t.nav_pair}
              detail={pending.length
                ? <StatusLight tone="wait" className="tabular-nums text-foreground">{pending.length}</StatusLight>
                : lanGateway === false ? <span>{t.remote_off_badge}</span> : null} />
          </SidebarSection>
          {hardware.length > 0 && (
            <SidebarSection title={t.section_hardware}>
              <div className="flex flex-col gap-1">
                {hardware.map((d) => (
                  <SidebarCard key={d.id} selected={shown === `hardware:${d.id}`} onClick={() => choose(`hardware:${d.id}`)}
                    tile={<span className="flex size-10 items-center justify-center rounded-xl bg-muted"><Cpu className="size-5" /></span>}
                    title={d.name || d.label || d.id}
                    subtitle={<StatusLight tone={d.connected ? "on" : "off"} className="min-w-0"><span className="truncate">{d.connected ? (d.enabled ? t.connected : t.hardware.off_label) : t.offline}</span></StatusLight>} />
                ))}
              </div>
            </SidebarSection>
          )}
          <SidebarSection title={t.section_phones}>
            <div className="flex flex-col gap-1">
              {pending.map((c) => (
                <SidebarCard key={c.id} selected={false} onClick={() => choose("pair")}
                  tile={<PhoneTile className="size-10" />}
                  title={c.label || c.addr || c.id}
                  subtitle={<StatusLight tone="wait" className="min-w-0"><span className="truncate">{t.wants_to_pair}</span></StatusLight>} />
              ))}
              {approved.map((c) => (
                <SidebarCard key={c.id} selected={shownDevice?.id === c.id} onClick={() => choose(`device:${c.id}`)}
                  tile={<PhoneTile className="size-10" />}
                  title={c.label || c.id}
                  subtitle={<StatusLight tone={c.connected ? "on" : "off"} className="min-w-0"><span className="truncate">{c.connected ? t.connected : t.offline}</span></StatusLight>} />
              ))}
              {loaded && approved.length === 0 && pending.length === 0 && (
                <p className="px-2 py-1 text-xs text-muted-foreground">{t.no_phones}</p>
              )}
            </div>
          </SidebarSection>
        </SidebarBody>
      </SidebarPortal>

      <main key={shown ?? "loading"} className="min-w-0 flex-1 overflow-hidden">
        {!loaded ? (
          <div className="flex h-full items-center justify-center"><KnobLoader size={48} /></div>
        ) : shown?.startsWith("hardware:") && hw ? (
          <HardwarePage key={hw.id} device={hw} themeSettings={themeSettings} onChanged={refresh} onForgotten={() => { choose("pair"); refresh(); }} />
        ) : shownDevice ? (
          <DevicePage key={shownDevice.id} client={shownDevice} themeSettings={themeSettings} onChanged={refresh} onRemoved={() => { choose("pair"); refresh(); }} />
        ) : (
          <PairPage devices={devices} lanGateway={lanGateway} onLanGatewayChange={onLanGatewayChange} onApproved={approvedNow} />
        )}
      </main>
    </div>
  );
}
