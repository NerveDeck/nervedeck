import { lazy, Suspense, useEffect, useReducer, useRef, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, listen } from "@/lib/tauri";
import { initPlugins } from "@/lib/actions";
import { setNotifySink } from "@/lib/notifyToast";
import { toast as sonnerToast } from "sonner";
import { useNotifications } from "@/hooks/useNotifications";
import { Button } from "@/components/ui/button";
import { ConfigStoreProvider } from "./store";
import { TopBar, NavBar } from "./TopBar";
import { Sidebar, SidebarSlotProvider } from "@/components/shell";
import { IS_MAC } from "@/lib/platform";
import { ConfirmProvider } from "@/components/confirm";
import { KnobLoader } from "@/components/KnobLoader";
import { Onboarding } from "./Onboarding";
import { FirstRun } from "./FirstRun";
import { QuickSwitch } from "./QuickSwitch";
import { applyLocale, DEFAULT_LOCALE, strings } from "@/lib/i18n";
import { Studio } from "./Studio";
import { withError, userError } from "@/lib/userError";

const PluginsView = lazy(() => import("./PluginsView").then((mod) => ({ default: mod.PluginsView })));
const DevicesView = lazy(() => import("./DevicesView").then((mod) => ({ default: mod.DevicesView })));
const ThemesView = lazy(() => import("./ThemesView").then((mod) => ({ default: mod.ThemesView })));
const SettingsView = lazy(() => import("./SettingsView").then((mod) => ({ default: mod.SettingsView })));

function SplashScreen() {
  return (
    <div className="flex flex-1 select-none items-center justify-center">
      <div className="flex animate-fade-in flex-col items-center gap-5">
        <KnobLoader size={112} state="bloom" />
        <span className="font-display text-[22px] font-bold">{strings.common.app_name}</span>
      </div>
    </div>
  );
}

function ViewFallback() {
  return (
    <div className="flex flex-1 animate-fade-in flex-col items-center justify-center gap-3 p-6 text-sm text-muted-foreground">
      <KnobLoader size={56} />
      {strings.common.loading}
    </div>
  );
}

function StartupErrorScreen({ message }) {
  return (
    <div className="flex flex-1 items-center justify-center p-6">
      <div className="flex w-[320px] animate-fade-in flex-col items-center gap-3 text-center">
        <img src="/logo.png" alt="" className="size-16" draggable={false} />
        <div className="flex flex-col gap-1">
          <span className="text-base font-semibold">{strings.configApp.startup_error_title}</span>
          <p className="select-text break-words text-sm text-muted-foreground">{message}</p>
        </div>
        <div className="mt-2 flex gap-2">
          <Button type="button" variant="outline" onClick={() => getCurrentWindow().close().catch(() => {})}>
            {strings.common.close}
          </Button>
          <Button type="button" onClick={() => window.location.reload()}>
            {strings.common.retry}
          </Button>
        </div>
      </div>
    </div>
  );
}

/// The config window: top bar, view routing, app settings and notifications.
/// The overlay and deck editors (studios) own their data, saves and history.
export function ConfigApp() {
  const [, bump] = useReducer(x => x + 1, 0);
  const [ready, setReady] = useState(false);
  const [startupError, setStartupError] = useState(null);
  // Top-level destination: "overlays" | "decks" | "devices" | "plugins" | "themes" | "settings".
  const [configView, setConfigView] = useState(() => {
    try { const v = localStorage.getItem("nervedeck.lastView"); return ["overlays", "decks", "devices", "plugins", "themes"].includes(v) ? v : "overlays"; } catch { return "overlays"; }
  });
  useEffect(() => { try { if (configView !== "settings") localStorage.setItem("nervedeck.lastView", configView); } catch { /* not remembered */ } }, [configView]);
  // Closing Settings goes back to the page it was opened from.
  const lastPage = useRef(configView);
  if (configView !== "settings") lastPage.current = configView;
  // Which way the view slides in: from the side of the tab it comes from.
  const VIEW_ORDER = ["overlays", "decks", "devices", "plugins", "themes", "settings"];
  const prevView = useRef(configView);
  const slideFrom = VIEW_ORDER.indexOf(configView) >= VIEW_ORDER.indexOf(prevView.current) ? "18px" : "-18px";
  useEffect(() => { prevView.current = configView; }, [configView]);
  const { notifications, notify, clearAll: clearNotifications } = useNotifications();
  // The open studio's undo/redo/save state, reported through `onHistory`.
  const [studioHistory, setStudioHistory] = useState(null);
  // App-wide settings, persisted to settings.json.
  const [, setLocale] = useState(DEFAULT_LOCALE);
  const [startMinimized, setStartMinimized] = useState(false);
  const [privateContext, setPrivateContext] = useState(false);
  // Settings → General → Developer options: shows Import theme, Install .ndplugin and Load unpacked.
  const [developerMode, setDeveloperMode] = useState(false);
  const [controlApi, setControlApi] = useState(false);
  const [lanGateway, setLanGateway] = useState(true);
  const [autoUpdates, setAutoUpdates] = useState(true);
  const [dynamicActionsPreviewSide, setDynamicActionsPreviewSide] = useState("left");
  const [overlaySettings, setOverlaySettings] = useState({});
  // The theme (overlay + connected phones): `settings.theme` = { id, presets }.
  const [themeSettings, setThemeSettings] = useState({});
  const [showTour, setShowTour] = useState(false);
  const [quickSwitch, setQuickSwitch] = useState(false);
  // The sidebar's body and toolbar elements, which the open view fills (SidebarPortal, SidebarToolbarPortal).
  const [sidebarEl, setSidebarEl] = useState(null);
  const [sidebarToolbarEl, setSidebarToolbarEl] = useState(null);
  const [sidebarShown, setSidebarShown] = useState(true);
  const toggleSidebar = () => setSidebarShown((v) => !v);
  // The editors' own pages.
  const [overlayPage, setOverlayPage] = useState("editor"); // "editor" | "settings"
  const [deckPage, setDeckPage] = useState("editor"); // "editor" | "settings"
  // A plugin whose page the Plugins view should open.
  const [pendingOpen, setPendingOpen] = useState(null);
  // The right panel (item inspector, plugin info), shown or hidden from the toolbar.
  const [showInspector, setShowInspector] = useState(true);
  // A plugin's own page is open: it has no right panel, so the toolbar drops its toggle.
  const [pluginPageOpen, setPluginPageOpen] = useState(false);
  // First-run / terms gate: { status, returning, savedStep } while it must be shown.
  const [flow, setFlow] = useState(null);
  const appSettingsRef = useRef({
    language: DEFAULT_LOCALE,
    start_minimized: false,
    private_context: false,
    developer_mode: false,
    dynamic_actions_preview_side: "left",
    onboarding_done: false,
  });
  const flowFor = (st, s) => {
    const returning = !!(s.first_run_done || s.onboarding_done);
    return returning && st.terms_ok ? null : { status: st, returning, savedStep: s.first_run_step };
  };

  // ── Startup ──────────────────────────────────────────────────────────────────
  useEffect(() => {
    (async () => {
      try {
        initPlugins(JSON.parse(await api.getPlugins()));
        try {
          const s = JSON.parse((await api.getSettings()) || "{}");
          // The theme used to live in `overlay` (theme, themePresets); it is app-wide now.
          const { theme: oldThemeId, themePresets: oldPresets, ...overlayRest } = s.overlay ?? {};
          const migrateTheme = !s.theme && (oldThemeId !== undefined || oldPresets !== undefined);
          if (migrateTheme) {
            s.theme = { id: oldThemeId, presets: oldPresets ?? {} };
            s.overlay = overlayRest;
          }
          const loadedLocale = applyLocale(s.language ?? DEFAULT_LOCALE);
          const loadedStartMinimized = !!s.start_minimized;
          const loadedDynamicPreviewSide = s.dynamic_actions_preview_side === "right" ? "right" : "left";
          appSettingsRef.current = {
            language: loadedLocale,
            start_minimized: loadedStartMinimized,
            private_context: !!s.private_context,
            developer_mode: s.developer_mode === true,
            dynamic_actions_preview_side: loadedDynamicPreviewSide,
            onboarding_done: !!s.onboarding_done,
            overlay: s.overlay ?? {},
            theme: s.theme ?? {},
            terms_accepted: s.terms_accepted,
            first_run_step: s.first_run_step,
            first_run_done: !!s.first_run_done,
            updates: s.updates, // read by updates.rs; kept so saves don't drop it
            controlApi: s.controlApi, // read by control_api.rs; kept so saves don't drop it
            lanGateway: s.lanGateway, // read by control_gateway.rs; kept so saves don't drop it
          };
          setFlow(flowFor(await api.getTermsStatus(), s));
          setOverlaySettings(s.overlay ?? {});
          setThemeSettings(s.theme ?? {});
          if (migrateTheme) persistAppSettings({});
          setShowTour(!s.onboarding_done);
          setLocale(loadedLocale);
          setStartMinimized(loadedStartMinimized);
          setPrivateContext(!!s.private_context);
          setDeveloperMode(s.developer_mode === true);
          setControlApi(s.controlApi?.enabled === true);
          setLanGateway(s.lanGateway?.enabled !== false);
          setAutoUpdates(s.updates?.auto !== false);
          setDynamicActionsPreviewSide(loadedDynamicPreviewSide);
        } catch (error) {
          console.error("Failed to load app settings:", error);
        }
        setReady(true);
      } catch (e) {
        setStartupError(userError(e, "startup"));
        notify("error", withError(strings.configApp.notify_load_failed, e));
        setReady(true);
      }
    })();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  useEffect(() => {
    let un = null;
    (async () => {
      un = await listen("web-client-pending", (ev) => {
        const { client_id, label, addr, code } = ev.payload ?? {};
        const who = label || addr || client_id;
        // Approved on Devices → Pair a phone.
        notify("info", code
          ? strings.configApp.notify_web_device_code.replace("{label}", who).replace("{code}", `${code.slice(0, 3)} ${code.slice(3)}`)
          : strings.configApp.notify_web_device.replace("{label}", who),
        { duration: 30000, action: { label: strings.devices.review, onClick: () => setConfigView("devices") } });
      });
    })();
    return () => { if (un) un(); };
  }, [notify]);

  // Backend plugin notices: crashes, "setup required" (setup runs from the Plugins view).
  // Every toast from the config views, and every backend warning/error that goes
  // to the log (WebView2 "access denied" and the like), also lands in the history.
  useEffect(() => {
    setNotifySink(notify);
    let un = null;
    (async () => {
      un = await listen("app-log", (ev) => notify("error", ev.payload?.message ?? ""));
    })();
    return () => { setNotifySink(null); if (un) un(); };
  }, [notify]);

  useEffect(() => {
    let un = null;
    (async () => {
      un = await listen("plugin-notice", (ev) => {
        const { level, message } = ev.payload ?? {};
        notify(level === "error" ? "error" : "info", message);
      });
    })();
    return () => { if (un) un(); };
  }, [notify]);

  useEffect(() => {
    let un = null;
    (async () => {
      un = await listen("plugin-catalog-changed", async () => {
        try {
          initPlugins(JSON.parse(await api.getPlugins()));
          bump();
        } catch (e) { console.error("catalog reload failed:", e); }
      });
    })();
    return () => { if (un) un(); };
  }, []);

  // One toast per update found (and again when a macOS update is ready), with a way to act.
  useEffect(() => {
    const seen = new Set();
    let un = null;
    let alive = true;
    listen("update-status", (ev) => {
      const st = ev.payload ?? {};
      if (st.phase !== "available" && st.phase !== "ready") return;
      // Auto-download on macOS: skip "available", the "ready" toast follows.
      if (IS_MAC && st.phase === "available" && st.action === "install" && appSettingsRef.current.updates?.auto !== false && !st.move_to_applications) return;
      const key = `${st.phase}:${st.version ?? st.action}`;
      if (seen.has(key)) return;
      seen.add(key);
      const t = strings.updates;
      const msg = st.phase === "ready" ? t.toast_ready.replace("{v}", st.version)
        : t.toast_available.replace("{v}", st.version ?? "");
      sonnerToast.info(msg, {
        duration: 15000,
        action: st.phase === "ready"
          ? { label: t.restart, onClick: () => api.applyUpdate().catch((e) => notify("error", userError(e))) }
          : { label: t.toast_view, onClick: () => setConfigView("settings") },
      });
    }).then((f) => { if (alive) un = f; else f(); });
    return () => { alive = false; if (un) un(); };
  }, [notify]);

  // Live app-settings sync — picks up language/start-minimized changes made from
  // another window (overlay/web) or another config-window instance.
  useEffect(() => {
    let un = null;
    (async () => {
      un = await listen("settings-changed", (ev) => {
        const s = ev?.payload ?? {};
        if (s.updates && typeof s.updates === "object") {
          appSettingsRef.current.updates = s.updates;
          setAutoUpdates(s.updates.auto !== false);
        }
        if (typeof s.language === "string") {
          const nextLocale = applyLocale(s.language);
          if (nextLocale !== appSettingsRef.current.language) {
            appSettingsRef.current.language = nextLocale;
            setLocale(nextLocale);
          }
        }
        if (typeof s.start_minimized === "boolean" && s.start_minimized !== appSettingsRef.current.start_minimized) {
          appSettingsRef.current.start_minimized = s.start_minimized;
          setStartMinimized(s.start_minimized);
        }
        if (typeof s.private_context === "boolean" && s.private_context !== appSettingsRef.current.private_context) {
          appSettingsRef.current.private_context = s.private_context;
          setPrivateContext(s.private_context);
        }
        if (typeof s.developer_mode === "boolean" && s.developer_mode !== appSettingsRef.current.developer_mode) {
          appSettingsRef.current.developer_mode = s.developer_mode;
          setDeveloperMode(s.developer_mode);
        }
        if (s.controlApi && typeof s.controlApi === "object") {
          appSettingsRef.current.controlApi = s.controlApi;
          setControlApi(s.controlApi.enabled === true);
        }
        if (s.lanGateway && typeof s.lanGateway === "object") {
          appSettingsRef.current.lanGateway = s.lanGateway;
          setLanGateway(s.lanGateway.enabled !== false);
        }
        if (typeof s.dynamic_actions_preview_side === "string") {
          const side = s.dynamic_actions_preview_side === "right" ? "right" : "left";
          if (side !== appSettingsRef.current.dynamic_actions_preview_side) {
            appSettingsRef.current.dynamic_actions_preview_side = side;
            setDynamicActionsPreviewSide(side);
          }
        }
      });
    })();
    return () => { if (un) un(); };
  }, []);

  // ── Undo / redo: routed to the open studio ─────────────────────────────────
  const inStudio = (configView === "overlays" && overlayPage === "editor") || (configView === "decks" && deckPage === "editor");
  const history = inStudio ? studioHistory : null;
  // Overlay and Deck share one Studio (and its action palette), so switching between them doesn't remount it.
  const studioView = configView === "overlays" || configView === "decks";
  const stepHistoryRef = useRef(null);
  stepHistoryRef.current = (dir) => history?.step(dir);
  useEffect(() => {
    const handler = (e) => {
      if (!(e.ctrlKey || e.metaKey) || e.altKey) return;
      const k = e.key.toLowerCase();
      const dir = k === "z" ? (e.shiftKey ? "redo" : "undo") : k === "y" ? "redo" : null;
      if (!dir) return;
      const el = document.activeElement;
      // Text fields keep their native undo.
      if (["input", "textarea"].includes(el?.tagName?.toLowerCase()) || el?.isContentEditable) return;
      e.preventDefault();
      stepHistoryRef.current(dir);
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, []);

  // ── App-wide settings ─────────────────────────────────────────────────────────
  const persistAppSettings = (patch) => {
    const merged = { ...appSettingsRef.current, ...patch };
    appSettingsRef.current = merged;
    return api.saveSettings(JSON.stringify(merged, null, 2))
      .catch(e => notify("error", withError(strings.configApp.notify_autosave_failed, e)));
  };

  const handleOverlaySettingsChange = (overlay) => {
    setOverlaySettings(overlay);
    persistAppSettings({ overlay });
  };

  const handleThemeSettingsChange = (theme) => {
    setThemeSettings(theme);
    persistAppSettings({ theme });
  };

  const handleStartMinimizedChange = (checked) => {
    setStartMinimized(checked);
    persistAppSettings({ start_minimized: checked });
  };

  const handleDeveloperModeChange = (checked) => {
    setDeveloperMode(checked);
    persistAppSettings({ developer_mode: checked });
  };

  const handlePrivateContextChange = (checked) => {
    setPrivateContext(checked);
    persistAppSettings({ private_context: checked });
  };

  const handleControlApiChange = (checked) => {
    setControlApi(checked);
    return persistAppSettings({ controlApi: { ...(appSettingsRef.current.controlApi ?? {}), enabled: checked } });
  };

  const handleLanGatewayChange = (checked) => {
    setLanGateway(checked);
    return persistAppSettings({ lanGateway: { ...(appSettingsRef.current.lanGateway ?? {}), enabled: checked } });
  };

  const handleAutoUpdatesChange = (checked) => {
    setAutoUpdates(checked);
    persistAppSettings({ updates: { ...(appSettingsRef.current.updates ?? {}), auto: checked } });
  };

  const handleDynamicActionsPreviewSideChange = (side) => {
    const normalized = side === "right" ? "right" : "left";
    setDynamicActionsPreviewSide(normalized);
    persistAppSettings({ dynamic_actions_preview_side: normalized });
  };

  const finishTour = () => {
    setShowTour(false);
    if (!appSettingsRef.current.onboarding_done) persistAppSettings({ onboarding_done: true });
  };

  const finishFirstRun = () => {
    const wasFresh = !appSettingsRef.current.onboarding_done;
    persistAppSettings({ first_run_done: true, first_run_step: undefined });
    setFlow(null);
    if (wasFresh) { setConfigView("decks"); setDeckPage("editor"); setShowTour(true); }
  };

  // Splash, startup error and first run have no toolbar items (only a drag
  // area for the macOS traffic lights).
  if (!ready || startupError || flow) {
    return (
      <div className="flex h-screen flex-col overflow-hidden bg-background text-foreground">
        {IS_MAC && <TopBar view={null} />}
        {ready && !startupError && flow ? (
          <FirstRun
            initialStatus={flow.status}
            returning={flow.returning}
            savedStep={flow.savedStep}
            persist={persistAppSettings}
            onFinish={finishFirstRun}
          />
        ) : startupError ? <StartupErrorScreen message={startupError} /> : <SplashScreen />}
      </div>
    );
  }

  const onError = (msg) => notify("error", msg);
  /// A page, on the editor itself where it has one.
  const openPage = (view) => {
    if (view === "overlays") setOverlayPage("editor");
    if (view === "decks") setDeckPage("editor");
    setConfigView(view);
  };
  const openPlugin = (id) => { setPendingOpen(id); setConfigView("plugins"); };
  const store = {
    configView, setConfigView, goToNav: setConfigView,
    notifications, notify, clearNotifications,
    showInspector, setShowInspector,
    setPluginPageOpen,
    developerMode, onDeveloperModeChange: handleDeveloperModeChange,
    controlApi,
    startMinimized, onStartMinimizedChange: handleStartMinimizedChange,
    dynamicActionsPreviewSide, onDynamicActionsPreviewSideChange: handleDynamicActionsPreviewSideChange,
    startTour: () => { setConfigView("decks"); setDeckPage("editor"); setShowTour(true); },
    // A plugin is set up from its own page, so both lead there.
    openPluginSetup: openPlugin, openPlugin,
    pendingOpen, clearPendingOpen: () => setPendingOpen(null),
    onPluginsChanged: async () => {
      try { initPlugins(JSON.parse(await api.getPlugins())); bump(); }
      catch (e) { notify("error", withError(strings.configApp.notify_plugin_reload_failed, e)); }
    },
  };

  return (
    <ConfigStoreProvider value={store}>
      <ConfirmProvider>
      <div className="relative flex h-screen overflow-hidden bg-background text-foreground">
        {configView != null && <NavBar view={configView} onNavigate={setConfigView} />}
        {/* Themes is one gallery: nothing to list beside it. */}
        <Sidebar slotRef={setSidebarEl} toolbarRef={setSidebarToolbarEl} hidden={!sidebarShown || configView === "themes"} onToggle={toggleSidebar} />
        <SidebarSlotProvider element={sidebarEl} toolbar={sidebarToolbarEl}>
        <div className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <TopBar
          view={configView}
          onQuickSwitch={() => setQuickSwitch(true)}
          onToggleSettings={() => setConfigView(configView === "settings" ? lastPage.current : "settings")}
          saveStatus={history?.saveStatus ?? "saved"}
          saveError={history?.saveError ?? null}
          developerMode={developerMode}
          notifications={notifications}
          onClearNotifications={clearNotifications}
          inStudio={inStudio}
          onShare={history?.share ?? null}
          onUndo={() => stepHistoryRef.current("undo")}
          onRedo={() => stepHistoryRef.current("redo")}
          canUndo={!!history?.canUndo}
          canRedo={!!history?.canRedo}
          sidebarHidden={!sidebarShown}
          onToggleSidebar={toggleSidebar}
          noSidebar={configView === "themes"}
          showInspectorButton={inStudio || (configView === "plugins" && !pluginPageOpen)}
          inspectorShown={showInspector}
          onToggleInspector={() => setShowInspector((v) => !v)}
        />
        <div key={studioView ? "studio" : configView} className="flex min-h-0 min-w-0 flex-1 animate-slide-in overflow-hidden" style={{ "--slide-from": slideFrom }}>
          {studioView && (
            <Studio
              kind={configView === "overlays" ? "overlay" : "deck"}
              overlayPage={overlayPage}
              onOverlayPage={setOverlayPage}
              deckPage={deckPage}
              onDeckPage={setDeckPage}
              onHistory={setStudioHistory}
              onError={onError}
              overlaySettings={overlaySettings}
              onOverlaySettingsChange={handleOverlaySettingsChange}
            />
          )}
          {configView === "devices" && (
            <Suspense fallback={<ViewFallback />}>
              <DevicesView
                lanGateway={lanGateway}
                onLanGatewayChange={handleLanGatewayChange}
                themeSettings={themeSettings}
              />
            </Suspense>
          )}
          {configView === "plugins" && (
            <Suspense fallback={<ViewFallback />}>
              <PluginsView />
            </Suspense>
          )}
          {configView === "themes" && (
            <Suspense fallback={<ViewFallback />}>
              <ThemesView value={themeSettings} onChange={handleThemeSettingsChange} onError={onError} />
            </Suspense>
          )}
          {configView === "settings" && (
            <Suspense fallback={<ViewFallback />}>
              <SettingsView
                startMinimized={startMinimized}
                onStartMinimizedChange={handleStartMinimizedChange}
                autoUpdates={autoUpdates}
                onAutoUpdatesChange={handleAutoUpdatesChange}
                privateContext={privateContext}
                onPrivateContextChange={handlePrivateContextChange}
                controlApi={controlApi}
                onControlApiChange={handleControlApiChange}
              />
            </Suspense>
          )}
        </div>
        </div>
        </SidebarSlotProvider>
        <QuickSwitch open={quickSwitch} onOpenChange={setQuickSwitch} onPage={openPage} onPlugin={openPlugin} />
        {showTour && configView === "decks" && <Onboarding onClose={finishTour} />}
      </div>
      </ConfirmProvider>
    </ConfigStoreProvider>
  );
}
