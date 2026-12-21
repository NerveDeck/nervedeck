/// Thin wrappers around the backend commands + events, so components don't
/// import the raw Tauri API everywhere.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { appearanceInk, ICON_PX } from "@/lib/iconImage";

export const api = {
  getSettings:  () => invoke("get_settings"),
  saveSettings: (text) => invoke("save_settings", { text }),
  loadNotifications: () => invoke("load_notifications"),
  saveNotifications: (text) => invoke("save_notifications", { text }),
  foregroundApp:   () => invoke("foreground_app_name"),
  /// Why an auto-open `/regex/` won't compile (null when fine), checked by the matcher's engine.
  checkMatchPattern: (pattern) => invoke("check_match_pattern", { pattern }),
  /// Every signal a rule can test (the OS's and the plugins'): declaration, owner, value now.
  listSignals: () => invoke("list_signals"),
  /// Read one signal now (null when it has no value).
  readSignal: (id) => invoke("read_signal", { id }),
  captureBinding: () => invoke("capture_binding"),
  /// Save the "overlay" or "deck" profile `profileId` (Share), or all of them when null
  /// (Backup), to a file the user picks. The path, or null if cancelled.
  exportProfiles: (kind, profileId = null) => invoke("export_profiles", { kind, profileId }),
  /// Add the profiles of a file the user picks, on the file's own page. `{ imported, kind,
  /// keybinds_dropped, links_cleared, plugins }` (`plugins`: ones to install), or null if cancelled.
  importProfiles: (kind) => invoke("import_profiles", { kind }),
  cancelCaptureBinding: () => invoke("cancel_capture_binding"),
  /// Returns a JSON string of { instanceId: { state, error }, ... } — the
  /// in-memory, plugin-owned runtime cache (nothing is persisted to disk).
  getStates: () => invoke("get_states"),
  /// The editors' canvases are clients of the host's one processed profile set: this one shows
  /// `profile` (and `container`, a folder or dial slot of it) and gets that page back as the
  /// view `{ cols, rows, tiles, matrix, slot, … }`, then again as a `deck-preview` event whenever
  /// the profile or the state of anything in it changes. Tiles are final: nothing is resolved here.
  deckPreviewOpen: (client, profile, container, ink) => invoke("deck_preview_open", { client, profile, container: container ?? null, ink: ink ?? appearanceInk() }),
  deckPreviewClose: (client) => invoke("deck_preview_close", { client }),
  /// The overlay editor's canvas points at overlay profile `profile`: what each of its items shows
  /// (id → { icon, label, error, value? }, icons in `ink`), again as `overlay-views` events.
  overlayViewOpen: (client, profile, ink) => invoke("overlay_view_open", { client, profile, ink: ink ?? appearanceInk() }),
  overlayViewClose: (client) => invoke("overlay_view_close", { client }),
  deckPreviewArt: (profile, container) => invoke("deck_preview_art", { profile, container: container ?? null }),
  /// The processed image for each icon ref: { ref: icon }.
  resolveIcons: (refs, ink) => invoke("resolve_icons", { refs, tint: ink ?? appearanceInk(), px: ICON_PX }),
  /// Clear an instance's error WITHOUT executing (used when a click lands on an
  /// errored slice — the click clears, the next click executes).
  clearError: (instanceId) => invoke("clear_error", { instanceId }),
  /// Report an arbitrary error for an instance from the frontend — used for
  /// frontend-only failures that never go through execute_slice/dispatch_action
  /// (currently just a failed getDynamicWheel), so the failure is visible
  /// (error badge + hub message) instead of silently doing nothing.
  reportInstanceError: (instanceId, message) => invoke("report_instance_error", { instanceId, message }),

  // ── Plugins ────────────────────────────────────────────────────────────────
  /// Full plugin catalog JSON string: `{ plugins: [{ manifest, actions, dir }] }`.
  getPlugins: () => invoke("get_plugins"),
  /// Registry entries JSON string: `[{ id, name, dir, unpacked }]`.
  listPlugins: () => invoke("list_plugins"),
  /// Install a plugin package (`.ndplugin`, `.streamDeckPlugin`) from a filesystem path. Returns the new catalog entry.
  installPlugin: (bundlePath) => invoke("install_plugin", { bundlePath }),
  /// Open a native file picker and install the chosen package. "" if cancelled.
  pickAndInstallPlugin: () => invoke("pick_and_install_plugin"),
  /// Open an OpenAction plugin's settings page in its own window. With `actionId` / `instanceId`, for that
  /// action or placed tile; without, for the plugin as a whole.
  /// The community OpenAction plugin catalogue: JSON text, `[{ uuid, id, name, author, description, repository, icon }]`.
  fetchPluginRegistry: () => invoke("fetch_plugin_registry"),
  fetchRegistryReadme: (url) => invoke("fetch_registry_readme", { url }),
  installRegistryPlugin: (uuid) => invoke("install_registry_plugin", { uuid }),
  fetchOpenactionCatalogue: () => invoke("fetch_openaction_catalogue"),
  /// Install a community plugin by UUID from its latest GitHub release. Returns the new catalog entry.
  installOpenactionPlugin: (uuid) => invoke("install_openaction_plugin", { uuid }),
  openPluginSettings: (pluginId, actionId = null, instanceId = null) => invoke("plugin_open_settings", { pluginId, actionId, instanceId }),
  pluginSettingsUrl: (pluginId, actionId = null, instanceId = null) => invoke("plugin_settings_url", { pluginId, actionId, instanceId }),
  /// Open a native folder picker and register the chosen folder as an unpacked
  /// (dev-mode) plugin. The folder is used in-place — not copied. "" if cancelled.
  pickAndLoadUnpacked: () => invoke("pick_and_load_unpacked"),
  /// Remove an installed plugin by id.
  removePlugin: (id) => invoke("remove_plugin", { id }),
  /// Map of pluginId → "running" | "stopped" | "crashed" | "setup_required" | "outdated".
  getPluginStatuses: () => invoke("get_plugin_statuses"),
  /// Running plugins' companions: `{ pluginId: [{ id, status: "waiting" | "connected" | "missing" | "unknown", detail? }] }`.
  /// Updates arrive as the `plugin-companions` event.
  getPluginCompanions: () => invoke("get_plugin_companions"),
  /// Read the current `log.txt` content for one installed plugin.
  getPluginLog: (pluginId) => invoke("get_plugin_log", { pluginId }),
  /// Read the current `readme.md` content for one installed plugin.
  getPluginReadme: (pluginId) => invoke("get_plugin_readme", { pluginId }),
  /// Open an http(s) link in the default browser.
  openExternal: (url) => invoke("plugin:shell|open", { path: url }),
  /// Kill and immediately respawn the named plugin process.
  restartPlugin: (id) => invoke("restart_plugin_process", { id }),
  /// Kill the named plugin process without restarting.
  stopPlugin: (id) => invoke("stop_plugin_process", { id }),

  // ── Apps ───────────────────────────────────────────────────────────────────
  /// Installed apps for combobox suggestions: JSON array of
  /// `{ label, value, working_dir? }`, sourced from Windows AppsFolder.
  listInstalledApps: () => invoke("list_installed_apps"),

  // ── Icons ──────────────────────────────────────────────────────────────────
  /// Resolve icon values (Lucide names, custom image paths) to theme-tinted
  /// data URIs: `{ value: "data:..." }`. Unknown values are omitted.
  /// `urls`: custom images as `nervedeck-icon:` URLs instead of base64 `data:` URIs.
  getIconsForRefs: (refs, theme, urls = false) => invoke("get_icons_for_refs", { refs, theme, urls }),
  /// Every pickable icon: `{ lucide: [name], custom: [path] }`.
  listIcons: () => invoke("list_icons"),
  listIconPacks: () => invoke("list_icon_packs"),
  installIconPack: () => invoke("install_icon_pack"),
  removeIconPack: (id) => invoke("remove_icon_pack", { id }),
  /// Open a native image picker and add the file to the custom icons.
  /// Returns the new icon value, or "" if cancelled.
  pickAndImportIcon: () => invoke("pick_and_import_icon"),
  /// Decode a pasted base64 image / data URI (PNG, GIF, ICO, SVG) into the
  /// custom icons. Returns the new icon value; throws if invalid or too big.
  importBase64Icon: (data) => invoke("import_base64_icon", { data }),
  /// Download an image URL (PNG, GIF, ICO, SVG) into the custom icons, with
  /// the same limits. Returns the new icon value.
  importUrlIcon: (url) => invoke("import_url_icon", { url }),
  /// Extract an app executable's icon into the custom icons. Returns its icon
  /// value (throws on failure — e.g. path has no icon).
  extractAppIcon: (exePath) => invoke("extract_app_icon", { exePath }),
  /// Fetch a website's favicon into the custom icons. Returns its icon value
  /// (throws on failure).
  fetchUrlFavicon: (url) => invoke("fetch_url_favicon", { url }),
  /// Open a native file picker filtered to shortcut files (.lnk/.url) for the
  /// "Launch Shortcut" action. Returns the picked path, or "" if cancelled.
  pickShortcutFile: () => invoke("pick_shortcut_file"),
  /// Parse a `.lnk`/`.url` shortcut file and adopt an icon for it. Returns a
  /// JSON string `{ kind, target, icon }` — `kind` is "app" or "url",
  /// `target` is the resolved exe path / URL, `icon` may be null. Throws if
  /// the file can't be parsed.
  resolveShortcut: (path) => invoke("resolve_shortcut", { path }),

  // ── App settings ───────────────────────────────────────────────────────────
  /// Returns true if NerveDeck starts at sign-in (Run key on Windows,
  /// LaunchAgent on macOS).
  // ── Terms + first run ─────────────────────────────────────────────────────
  /// `{ terms_version, terms_ok }`.
  getTermsStatus: () => invoke("get_terms_status"),
  /// Starts the services once the terms are accepted.
  startAfterTerms: () => invoke("start_after_terms"),
  openLogsFolder: () => invoke("open_logs_folder"),
  /// Today's app log: `{ path, text, truncated, debug }`.
  readAppLog: () => invoke("read_app_log"),
  /// Copies today's log where the user picks; the path, or null when cancelled.
  saveAppLog: () => invoke("save_app_log"),
  getDiagnostics: () => invoke("get_diagnostics"),
  // ── Updates (updates.rs) ───────────────────────────────────────────────────
  /// `{ phase, current, version, notes, action, url, error, move_to_applications, supported }`.
  /// `phase`: idle | checking | up_to_date | available | downloading | ready | error.
  /// `action`: "install" (macOS: swap the bundle; Windows: run the installer) | "package" (Linux) | "open" (a download link). Changes also
  /// arrive as the `update-status` event.
  getUpdateStatus: () => invoke("get_update_status"),
  /// Check now; resolves with the new status. Rejects in builds without updates.
  checkForUpdate: () => invoke("check_for_update"),
  /// macOS: download if needed, install and restart. Elsewhere: open the Store page or link.
  applyUpdate: () => invoke("apply_update"),
  /// macOS: copy the app to /Applications and relaunch from there.
  moveToApplications: () => invoke("move_to_applications"),
  getAutostart: () => invoke("get_autostart"),
  /// { command, running, config, claude_code }: how an AI assistant starts `nervedeck-app mcp`.
  getMcpSetup: () => invoke("get_mcp_setup"),
  /// Turn start-at-sign-in on (enabled=true) or off.
  setAutostart: (enabled) => invoke("set_autostart", { enabled }),
  /// Returns true if NerveDeck is set to relaunch itself elevated (as
  /// Administrator) on every start, via a Task Scheduler entry.
  /// Add (enabled=true) or remove (enabled=false) the elevated-launch
  /// scheduled task. Takes effect on the next app start — no UAC prompt.
  // ── OS permissions (macOS; always granted on Windows) ──────────────────────
  /// `{ accessibility, input_monitoring }` booleans.
  getInputPermissions: () => invoke("get_input_permissions"),
  /// Show the system prompts (macOS shows each only once); returns the status.
  requestInputPermissions: () => invoke("request_input_permissions"),
  /// Open System Settings at "accessibility" or "input_monitoring".
  openPermissionSettings: (kind) => invoke("open_permission_settings", { kind }),
  // ── Android control gateway ────────────────────────────────────────────────
  getGatewayInfo: () => invoke("get_gateway_info"),
  listWebClients: () => invoke("list_web_clients"),
  approveWebClient: (clientId) => invoke("approve_web_client", { clientId }),
  // Devices → a device → Profiles: the ones it may use (null = all of its type) and its own default.
  setWebClientDeck: (clientId, profiles, defaultProfile) => invoke("set_web_client_deck", { clientId, profiles, defaultProfile }),
  getDeckIndex: () => invoke("get_deck_index"),
  renameWebClient: (clientId, label) => invoke("rename_web_client", { clientId, label }),
  // Devices → a phone → Background: a base64 JPEG, or null for the theme's.
  setDeviceBackground: (clientId, data) => invoke("set_device_background", { clientId, data }),
  getDeviceBackground: (clientId) => invoke("get_device_background", { clientId }),
  denyWebClient: (clientId) => invoke("deny_web_client", { clientId }),
  revokeWebClient: (clientId) => invoke("revoke_web_client", { clientId }),
  // ── Hardware devices a plugin brings (a USB deck): `{ devices: [{ id, plugin, label, name, enabled, connected, profile_type, ... }] }`.
  listPluginDevices: () => invoke("list_plugin_devices"),
  // New ones are off until switched on.
  setPluginDeviceEnabled: (device, enabled) => invoke("set_plugin_device_enabled", { device, enabled }),
  setPluginDeviceBackground: (device, which, data) => invoke("set_plugin_device_background", { device, which, data }),
  getPluginDeviceBackground: (device, which) => invoke("get_plugin_device_background", { device, which }),
  renamePluginDevice: (device, name) => invoke("rename_plugin_device", { device, name }),
  setPluginDeviceDeck: (device, profiles, defaultProfile) => invoke("set_plugin_device_deck", { device, profiles, defaultProfile }),
  // Only while it is unplugged.
  forgetPluginDevice: (device) => invoke("forget_plugin_device", { device }),
};

export { listen };
