import { KnobLoader } from "@/components/KnobLoader";
import { useEffect, useState } from "react";
import { ArrowUpRight, Bot, ChevronRight, Download, Info, ShieldCheck, SlidersHorizontal } from "lucide-react";
import { toast } from "@/lib/notifyToast";
import { Markdown } from "@/components/Markdown";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { LEGAL, SOURCE, ISSUES } from "@/legal";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { Page, PageHeader, SettingsGroup, SettingsRow, StatusLight } from "@/components/app-ui";
import { SidebarBody, SidebarItem, SidebarPortal, SidebarSection } from "@/components/shell";
import { api, listen } from "@/lib/tauri";
import { strings } from "@/lib/i18n";
import { useConfigStore } from "./store";
import { IS_LINUX, IS_MAC } from "@/lib/platform";
import { userError, isCancelled, withError } from "@/lib/userError";

/// macOS privacy permissions: live status (re-checked every 2s while shown,
/// so granting in System Settings shows up immediately) plus a button that
/// opens the right pane.
// Fallback commands (no polkit agent): the same udev rules Allow installs.
// uaccess applies at once, no re-login.
const LINUX_INPUT_RULE_CMD =
  "echo 'SUBSYSTEM==\"input\", KERNEL==\"event*\", TAG+=\"uaccess\"' | " +
  "sudo tee /etc/udev/rules.d/60-nervedeck-input.rules && sudo udevadm control --reload && " +
  "sudo udevadm trigger --subsystem-match=input";
const LINUX_UINPUT_RULE_CMD =
  "echo 'KERNEL==\"uinput\", SUBSYSTEM==\"misc\", TAG+=\"uaccess\", OPTIONS+=\"static_node=uinput\"' | " +
  "sudo tee /etc/udev/rules.d/60-nervedeck-uinput.rules && echo uinput | sudo tee /etc/modules-load.d/nervedeck-uinput.conf && " +
  "sudo modprobe uinput && sudo udevadm control --reload && sudo udevadm trigger";

export function PermissionsGroup() {
  const [perms, setPerms] = useState(null);
  // They are given outside this window, which nothing announces: looked at every 2 s until both are
  // there, and whenever the window comes back to the front.
  const granted = !!perms?.accessibility && !!perms?.input_monitoring;
  useEffect(() => {
    let alive = true;
    const load = () => api.getInputPermissions().then((p) => alive && setPerms(p)).catch(() => {});
    load();
    window.addEventListener("focus", load);
    const timer = granted ? null : setInterval(() => { if (!document.hidden) load(); }, 2000);
    return () => { alive = false; clearInterval(timer); window.removeEventListener("focus", load); };
  }, [granted]);
  const t = strings.settingsDrawer;
  // Linux: access comes from udev rules. Allow installs them through polkit;
  // the command stays as a fallback (no polkit agent).
  const linuxFix = { accessibility: LINUX_INPUT_RULE_CMD, input_monitoring: LINUX_UINPUT_RULE_CMD };
  // One polkit prompt grants whatever is missing (the input and uinput udev rules).
  const [busy, setBusy] = useState(false);
  const grantLinux = async () => {
    setBusy(true);
    try {
      setPerms(await api.requestInputPermissions());
    } catch (e) {
      if (!isCancelled(e)) toast.error(userError(e));
    } finally {
      setBusy(false);
    }
  };
  const row = (kind, label, hint) => {
    const granted = perms?.[kind];
    return (
      <SettingsRow key={kind} label={label} hint={hint}>
        {granted ? (
          <StatusLight className="text-sm">{t.permission_granted}</StatusLight>
        ) : IS_LINUX ? (
          <div className="flex gap-2">
            <Button type="button" size="sm" disabled={!perms || busy} onClick={grantLinux}>{busy && <KnobLoader size={16} />} {t.permission_linux_allow}</Button>
            <Button type="button" size="sm" variant="ghost" disabled={!perms} onClick={() => {
              navigator.clipboard.writeText(linuxFix[kind])
                .then(() => toast.success(t.permission_linux_copied))
                .catch(() => toast.error(linuxFix[kind]));
            }}>{t.permission_linux_copy}</Button>
          </div>
        ) : (
          <Button type="button" size="sm" variant="outline" disabled={!perms} onClick={() => {
            api.requestInputPermissions().catch(() => {});
            api.openPermissionSettings(kind).catch(() => {});
          }}>{t.permission_grant}</Button>
        )}
      </SettingsRow>
    );
  };
  return (
    <SettingsGroup>
      {IS_LINUX ? <>
        {row("accessibility", t.permission_linux_input, t.permission_linux_input_hint)}
        {row("input_monitoring", t.permission_linux_uinput, t.permission_linux_uinput_hint)}
      </> : <>
        {row("accessibility", t.permission_accessibility, t.permission_accessibility_hint)}
        {row("input_monitoring", t.permission_input_monitoring, t.permission_input_monitoring_hint)}
      </>}
    </SettingsGroup>
  );
}

/// The live update status from updates.rs: the first read, then every `update-status` event.
export function useUpdateStatus() {
  const [status, setStatus] = useState(null);
  useEffect(() => {
    let alive = true;
    let un = null;
    api.getUpdateStatus().then((s) => alive && setStatus(s)).catch(() => {});
    listen("update-status", (ev) => alive && setStatus(ev.payload)).then((f) => {
      if (alive) un = f; else f();
    });
    return () => { alive = false; if (un) un(); };
  }, []);
  return [status, setStatus];
}

/// Version, update status and its one action, the auto-install switch (macOS), and a
/// "Move to Applications" banner when the app runs where it can't replace itself.
function UpdatesGroup({ autoUpdates, onAutoUpdatesChange }) {
  const t = strings.updates;
  const [status, setStatus] = useUpdateStatus();
  const [busy, setBusy] = useState(false);
  if (!status) return null;
  const v = status.version ?? "";
  const phase = status.phase;
  const line = !status.supported ? t.unsupported
    : phase === "checking" ? t.checking
    : phase === "up_to_date" ? t.up_to_date.replace("{v}", status.current)
    : phase === "available" ? t.available.replace("{v}", v)
    : phase === "downloading" ? (v ? t.downloading.replace("{v}", v) : t.installing)
    : phase === "ready" ? t.ready.replace("{v}", v)
    : phase === "error" ? withError(t.error, status.error)
    : t.not_checked.replace("{v}", status.current);
  // The status light: up to date is on, anything waiting on you is amber.
  const tone = !status.supported ? "off"
    : phase === "up_to_date" ? "on"
    : phase === "error" ? "error"
    : phase === "available" || phase === "downloading" || phase === "ready" ? "wait"
    : "off";

  // `what` names the button that started it ("move", "apply", "check"), for its spinner.
  const run = (fn, what) => async () => {
    setBusy(what);
    try {
      const next = await fn();
      if (next && typeof next === "object") setStatus(next);
    } catch (e) {
      if (!isCancelled(e)) toast.error(userError(e)); // a dismissed password prompt
    } finally {
      setBusy(false);
    }
  };
  // install: macOS in place; store: winget, else the Store page; package: Linux package manager
  // (a password prompt), then restart; open: the release page.
  const actionLabel = { install: phase === "ready" ? t.restart : t.install, store: t.install, package: t.install_package, open: t.download }[status.action];
  const showAction = (phase === "available" || phase === "ready") && actionLabel;
  const toggleAuto = (checked) => {
    onAutoUpdatesChange(!!checked);
    // Turning it on with an update already found: check again, which downloads it.
    if (checked && phase === "available" && status.action === "install") api.checkForUpdate().then(setStatus).catch(() => {});
  };

  return (
    <SettingsGroup>
      {IS_MAC && status.move_to_applications && (
        <SettingsRow label={t.move_title} hint={t.move_hint}>
          <Button type="button" size="sm" onClick={run(api.moveToApplications, "move")} disabled={!!busy}>{busy === "move" && <KnobLoader size={16} />} {t.move_button}</Button>
        </SettingsRow>
      )}
      <SettingsRow label={t.status} hint={<StatusLight tone={tone}>{status.action === "package" && phase === "available" ? `${line}. ${t.package_hint}` : line}</StatusLight>}>
        <div className="flex gap-2">
          {showAction && (
            <Button type="button" size="sm" disabled={!!busy || phase === "downloading" || (status.action === "install" && status.move_to_applications)}
              onClick={run(api.applyUpdate, "apply")}>
              {(busy === "apply" || phase === "downloading") && status.action !== "open" && <KnobLoader size={16} />}
              {busy === "apply" && status.action !== "open" ? t.installing : actionLabel}
            </Button>
          )}
          <Button type="button" size="sm" variant="outline" disabled={!!busy || !status.supported || phase === "checking" || phase === "downloading"}
            onClick={run(api.checkForUpdate, "check")}>{(busy === "check" || phase === "checking") && <KnobLoader size={16} />} {t.check}</Button>
        </div>
      </SettingsRow>
      {status.notes && (phase === "available" || phase === "downloading" || phase === "ready") && (
        <div className="px-4 py-3 text-sm">
          <div className="mb-1 font-medium">{t.notes}</div>
          <Markdown>{status.notes}</Markdown>
        </div>
      )}
      {IS_MAC && status.supported && (
        <SettingsRow label={t.auto} hint={t.auto_hint} htmlFor="auto-updates">
          <Switch id="auto-updates" checked={autoUpdates !== false} onCheckedChange={toggleAuto} />
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}

/// The local control API switch and how to add NerveDeck to an AI assistant as an MCP server.
function AutomationGroup({ enabled, onChange }) {
  const t = strings.settingsDrawer;
  const [setup, setSetup] = useState(null);
  const load = () => api.getMcpSetup().then(setSetup).catch(() => {});
  useEffect(() => { load(); }, []);
  const toggle = async (checked) => {
    await onChange(!!checked);
    load();
  };
  const copy = (text) => navigator.clipboard.writeText(text)
    .then(() => toast.success(t.mcp_copied))
    .catch(() => toast.error(text));
  return (
    <SettingsGroup>
      <SettingsRow label={t.control_api} hint={t.control_api_hint} htmlFor="control-api">
        <Switch id="control-api" checked={!!enabled} onCheckedChange={toggle} />
      </SettingsRow>
      <SettingsRow label={t.mcp_title} hint={enabled ? t.mcp_hint : t.mcp_needs_api}>
        <div className="flex flex-wrap justify-end gap-2">
          <Button type="button" size="sm" variant="outline" disabled={!enabled || !setup} onClick={() => copy(setup.config)}>{t.mcp_copy_config}</Button>
          <Button type="button" size="sm" variant="outline" disabled={!enabled || !setup} onClick={() => copy(setup.claude_code)}>{t.mcp_copy_claude_code}</Button>
        </div>
      </SettingsRow>
      {enabled && setup && (
        <div className="px-4 py-3">
          <pre className="overflow-x-auto rounded-md bg-muted p-3 text-xs">{setup.config}</pre>
        </div>
      )}
    </SettingsGroup>
  );
}

/// Version, bundled legal text (works offline), support and diagnostics.
function AboutGroup() {
  const t = strings.about;
  const [version, setVersion] = useState("");
  const [doc, setDoc] = useState(null);
  useEffect(() => { api.getDiagnostics().then((d) => setVersion(d.version)).catch(() => {}); }, []);
  const copyDiagnostics = async () => {
    try {
      const d = await api.getDiagnostics();
      const plugins = (JSON.parse(await api.getPlugins()).plugins ?? [])
        .map((p) => `${p.manifest?.name ?? p.manifest?.id} ${p.manifest?.version ?? ""}`.trim());
      const text = [
        `NerveDeck ${d.version}`,
        d.os,
        `Plugins: ${plugins.join(", ") || "none"}`,
        "--- last log lines ---",
        d.log_tail,
      ].join("\n");
      await navigator.clipboard.writeText(text);
      toast.success(t.diagnostics_copied);
    } catch (e) {
      toast.error(userError(e));
    }
  };
  const docs = [["terms", t.terms], ["privacy", t.privacy], ["notices", t.notices]];
  return (
    <SettingsGroup>
      <SettingsRow label={t.version}><span className="text-sm tabular-nums text-muted-foreground">{version}</span></SettingsRow>
      {docs.map(([id, label]) => (
        <SettingsRow key={id} label={label}>
          <Button type="button" size="sm" variant="ghost" onClick={() => setDoc(id)}>{t.open} <ChevronRight /></Button>
        </SettingsRow>
      ))}
      <SettingsRow label={t.source}>
        <Button type="button" size="sm" variant="ghost" onClick={() => api.openExternal(SOURCE).catch(() => {})}>{t.open} <ArrowUpRight /></Button>
      </SettingsRow>
      <SettingsRow label={t.support}>
        <Button type="button" size="sm" variant="ghost" onClick={() => api.openExternal(ISSUES).catch(() => {})}>{t.open} <ArrowUpRight /></Button>
      </SettingsRow>
      <SettingsRow label={t.open_logs}>
        <Button type="button" size="sm" variant="ghost" onClick={() => api.openLogsFolder().catch((e) => toast.error(userError(e)))}>{t.open} <ArrowUpRight /></Button>
      </SettingsRow>
      <SettingsRow label={t.copy_diagnostics}>
        <Button type="button" size="sm" variant="outline" onClick={copyDiagnostics}>{t.copy}</Button>
      </SettingsRow>
      <Dialog open={!!doc} onOpenChange={(o) => !o && setDoc(null)}>
        <DialogContent className="max-h-[80vh] max-w-2xl overflow-y-auto">
          <DialogHeader><DialogTitle>{docs.find(([id]) => id === doc)?.[1]}</DialogTitle></DialogHeader>
          {doc && <Markdown>{LEGAL[doc]}</Markdown>}
        </DialogContent>
      </Dialog>
    </SettingsGroup>
  );
}

/// App-wide settings in the System Settings layout: panes listed in the window
/// sidebar, the chosen pane's grouped form on the right. The last pane is remembered.
export function SettingsView({ startMinimized, onStartMinimizedChange, autoUpdates, onAutoUpdatesChange, privateContext, onPrivateContextChange, controlApi, onControlApiChange }) {
  const [autostart, setAutostart] = useState(null);
  const [pane, setPane] = useState(() => {
    try { return localStorage.getItem("nervedeck.settingsPane") || "general"; } catch { return "general"; }
  });
  const choose = (id) => { setPane(id); try { localStorage.setItem("nervedeck.settingsPane", id); } catch { /* not remembered */ } };
  const { startTour, developerMode, onDeveloperModeChange } = useConfigStore();

  const loadSystemFlags = () => {
    api.getAutostart().then(setAutostart).catch((e) => { console.error("Failed to load autostart state:", e); setAutostart(false); });
  };
  useEffect(loadSystemFlags, []);

  const setSystemFlag = (apply) => async (checked) => {
    try {
      await apply(!!checked);
    } catch (e) {
      console.error("Failed to change setting:", e);
      toast.error(userError(e));
    }
    loadSystemFlags();
  };

  const sections = [
    {
      id: "general", color: "key", icon: SlidersHorizontal, title: strings.settingsDrawer.section_general, description: strings.settingsDrawer.general_description,
      body: (
        <SettingsGroup>
          <SettingsRow label={strings.settingsDrawer.start_on_boot} hint={strings.settingsDrawer.start_on_boot_hint} htmlFor="start-on-boot">
            <Switch id="start-on-boot" checked={!!autostart} disabled={autostart === null} onCheckedChange={setSystemFlag(api.setAutostart)} />
          </SettingsRow>
          <SettingsRow label={strings.settingsDrawer.start_minimized} hint={strings.settingsDrawer.start_minimized_hint} htmlFor="start-minimized">
            <Switch id="start-minimized" checked={!!startMinimized} onCheckedChange={(c) => onStartMinimizedChange(!!c)} />
          </SettingsRow>
          <SettingsRow label={strings.settingsDrawer.private_context} hint={strings.settingsDrawer.private_context_hint} htmlFor="private-context">
            <Switch id="private-context" checked={!!privateContext} onCheckedChange={(c) => onPrivateContextChange(!!c)} />
          </SettingsRow>
          <SettingsRow label={strings.settingsDrawer.developer_mode} hint={strings.settingsDrawer.developer_mode_hint} htmlFor="developer-mode">
            <Switch id="developer-mode" checked={!!developerMode} onCheckedChange={(c) => onDeveloperModeChange(!!c)} />
          </SettingsRow>
          <SettingsRow label={strings.settingsDrawer.replay_tour} hint={strings.settingsDrawer.replay_tour_hint}>
            <Button type="button" size="sm" variant="outline" onClick={startTour}>{strings.settingsDrawer.replay_tour_button}</Button>
          </SettingsRow>
        </SettingsGroup>
      ),
    },
    ...(IS_MAC || IS_LINUX ? [{
      id: "permissions", color: "green", icon: ShieldCheck, title: strings.settingsDrawer.section_permissions,
      description: IS_LINUX ? strings.settingsDrawer.permissions_description_linux : strings.settingsDrawer.permissions_description,
      body: <PermissionsGroup />,
    }] : []),
    // The local API and MCP are for people wiring up their own tools: shown with Developer options,
    // and while the API is on (so it can always be turned off).
    ...(developerMode || controlApi ? [{
      id: "automation", color: "folder", icon: Bot, title: strings.settingsDrawer.section_automation, description: strings.settingsDrawer.automation_description,
      body: <AutomationGroup enabled={controlApi} onChange={onControlApiChange} />,
    }] : []),
    {
      id: "updates", color: "orange", icon: Download, title: strings.updates.section, description: strings.updates.description,
      body: <UpdatesGroup autoUpdates={autoUpdates} onAutoUpdatesChange={onAutoUpdatesChange} />,
    },
    { id: "about", color: "pink", icon: Info, title: strings.about.section_about, description: strings.about.about_description, body: <AboutGroup /> },
  ];

  const current = sections.find((x) => x.id === pane) ?? sections[0];

  return (
    <main className="min-h-0 flex-1 overflow-hidden">
      <SidebarPortal>
        <SidebarBody>
          <SidebarSection title={strings.nav.settings}>
            {sections.map(({ id, color, icon: Glyph, title }) => (
              <SidebarItem key={id} selected={id === current.id} onClick={() => choose(id)} icon={<Glyph />} color={`var(--kind-${color})`} title={title} />
            ))}
          </SidebarSection>
        </SidebarBody>
      </SidebarPortal>
      <Page key={current.id} className="max-w-[680px]">
        <PageHeader title={current.title} description={current.description} />
        {current.body}
      </Page>
    </main>
  );
}
