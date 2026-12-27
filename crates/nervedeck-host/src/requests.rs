//! What the window may ask, and who answers it.

use std::future::Future;

use futures_util::future::BoxFuture;
use nervedeck_api::{Outcome, Request};
use serde::Serialize;

use crate::host::Host;
use crate::{app_log, plugin_runtime, cmd_actions, cmd_config, cmd_icon_packs, cmd_icons, cmd_plugins, cmd_profiles, cmd_system, companion_state, deck_views, icon_assets, menu, signals, terms, updates};

pub enum Answer {
    /// Already done. These run one after the other: a save never overtakes the one before it.
    Now(Outcome),
    /// Waits for something (a download, a plugin, the user) while other requests go on.
    Later(BoxFuture<'static, Outcome>),
}

fn json(answer: impl Serialize) -> Outcome {
    serde_json::to_value(answer).map_err(|e| e.to_string())
}

fn now(answer: Result<impl Serialize, String>) -> Answer {
    Answer::Now(answer.and_then(json))
}

fn later<T: Serialize>(work: impl Future<Output = Result<T, String>> + Send + 'static) -> Answer {
    Answer::Later(Box::pin(async move { work.await.and_then(json) }))
}

/// Answer `request`. Call it from one thread, in the order the window asked.
pub fn answer(host: Host, request: Request) -> Answer {
    use Request::*;
    match request {
        GetSettings {} => now(cmd_config::get_settings()),
        ChangeSettings { changes } => now(cmd_config::change_settings(changes, host)),
        SaveSettings { text } => now(cmd_config::save_settings(text, host)),
        LoadNotifications {} => now(cmd_config::load_notifications()),
        SaveNotifications { text } => now(cmd_config::save_notifications(text)),
        GetAutostart {} => now(Ok(cmd_system::get_autostart())),
        SetAutostart { enabled } => now(cmd_system::set_autostart(enabled)),
        GetTermsStatus {} => now(Ok(terms::get_terms_status())),
        StartAfterTerms {} => now(Ok(terms::start_after_terms(host))),

        GetProfileTypes {} => now(Ok(cmd_config::get_profile_types())),
        GetDeckIndex {} => now(Ok(cmd_config::get_deck_index(host))),
        GetDeckProfile { id } => now(cmd_config::get_deck_profile(id, host)),
        SaveDeckProfile { profile } => now(cmd_config::save_deck_profile(profile, host)),
        CopyTileSettings { copies } => now(Ok(cmd_profiles::copy_tile_settings(&copies, &host))),
        SaveDeckIndex { index } => now(cmd_config::save_deck_index(index, host)),
        DeleteDeckProfile { id } => now(cmd_config::delete_deck_profile(id, host)),
        NewDeckProfile { layout } => now(cmd_profiles::new_deck_profile(layout, host)),
        CopyDeckProfile { id } => now(cmd_profiles::copy_deck_profile(id, host)),
        ExportFileName { profile_id } => now(cmd_profiles::export_file_name(profile_id, host)),
        ExportProfiles { profile_id, path } => later(async move { cmd_profiles::export_profiles(profile_id, path, host) }),
        ImportProfiles { path } => later(async move { cmd_profiles::import_profiles(path, host) }),

        DeckPreviewOpen { client, profile, container, ink } => now(deck_views::deck_preview_open(client, profile, container, ink, host)),
        DeckPreviewClose { client } => now(Ok(deck_views::deck_preview_close(client, host))),
        DeckPreviewArt { profile, container } => later(deck_views::deck_preview_art(profile, container, host)),
        GetStates {} => now(cmd_actions::get_states(host)),
        ClearError { instance_id } => now(cmd_actions::clear_error(instance_id, host)),
        ReportInstanceError { instance_id, message } => now(cmd_actions::report_instance_error(instance_id, message, host)),

        ForegroundAppName {} => now(Ok(cmd_system::foreground_app_name())),
        ListOpenApps {} => later(async move { cmd_system::list_open_apps() }),
        CheckMatchPattern { pattern } => now(Ok(cmd_system::check_match_pattern(pattern))),
        ListSignals {} => now(Ok(signals::list_signals(host))),
        ReadSignal { id } => now(Ok(signals::read_signal(id, host))),
        CaptureBinding {} => {
            // Its turn is taken here, in the order of the requests, so that a cancel never comes too early.
            let turn = menu::next_recording(&host);
            later(async move { cmd_system::capture_binding(host, turn) })
        }
        CancelCaptureBinding {} => {
            menu::next_recording(&host);
            now(Ok(()))
        }
        GetInputPermissions {} => now(Ok(cmd_system::get_input_permissions())),
        RequestInputPermissions {} => later(async move { cmd_system::request_input_permissions(host) }),
        OpenPermissionSettings { kind } => now(Ok(cmd_system::open_permission_settings(kind))),

        GetPlugins {} => now(cmd_plugins::get_plugins(host)),
        ListPlugins {} => now(cmd_plugins::list_plugins()),
        InstallPlugin { bundle_path } => later(async move { cmd_plugins::install_plugin(bundle_path, host) }),
        LoadUnpackedPlugin { path } => later(async move { cmd_plugins::load_unpacked_plugin(path, host) }),
        FetchPluginRegistry {} => later(cmd_plugins::fetch_plugin_registry()),
        FetchRegistryReadme { url } => later(cmd_plugins::fetch_registry_readme(url)),
        GetRegistryIcon { uuid } => later(cmd_plugins::get_registry_icon(uuid)),
        InstallRegistryPlugin { uuid } => later(cmd_plugins::install_registry_plugin(uuid, host)),
        FetchOpenactionCatalogue {} => later(cmd_plugins::fetch_openaction_catalogue()),
        InstallOpenactionPlugin { uuid } => later(cmd_plugins::install_openaction_plugin(uuid, host)),
        RemovePlugin { id } => later(async move { cmd_plugins::remove_plugin(id, host) }),
        GetPluginStatuses {} => now(cmd_plugins::get_plugin_statuses(host)),
        GetPluginCompanions {} => now(Ok(companion_state::snapshot(&host))),
        GetPluginLog { plugin_id } => now(cmd_plugins::get_plugin_log(plugin_id, host)),
        GetPluginReadme { plugin_id } => now(cmd_plugins::get_plugin_readme(plugin_id, host)),
        RestartPluginProcess { id } => later(async move { cmd_plugins::restart_plugin_process(id, host) }),
        StopPluginProcess { id } => later(async move { cmd_plugins::stop_plugin_process(id, host) }),
        PluginOpenSettings { plugin_id, action_id, instance_id } => later(async move { cmd_plugins::plugin_open_settings(plugin_id, action_id, instance_id, host) }),
        PluginSettingsUrl { plugin_id, action_id, instance_id } => later(cmd_plugins::plugin_settings_url(plugin_id, action_id, instance_id, host)),
        OpenPluginForm { plugin_id, action_id, instance_id } => {
            later(async move { plugin_runtime::forms::open_form(&host, &plugin_id, action_id.as_deref(), instance_id.as_deref()) })
        }
        PluginFormSend { id, message } => now(plugin_runtime::forms::send(&id, message)),
        ClosePluginForm { id } => now(Ok(plugin_runtime::forms::close(&id))),

        ResolveIcons { refs, tint, px } => now(Ok(icon_assets::resolve_icons(refs, tint, px))),
        GetIconsForRefs { refs, theme, urls } => now(cmd_icons::get_icons_for_refs(refs, theme, urls)),
        GetIconImage { icon, ink } => later(async move { cmd_icons::get_icon_image(&icon, ink.as_deref()) }),
        GetIconThumbnails { icons, ink } => later(async move { Ok(cmd_icons::get_icon_thumbnails(&icons, &ink)) }),
        ListIcons {} => now(cmd_icons::list_icons()),
        RememberIcon { icon } => now(cmd_icons::remember_icon(icon)),
        ListIconPacks {} => now(Ok(cmd_icon_packs::list_packs())),
        InstallIconPack { path } => later(async move { cmd_icon_packs::install_icon_pack(path).inspect(|_| deck_views::refresh_icons(&host)) }),
        RemoveIconPack { id } => now(cmd_icon_packs::remove_icon_pack(id).inspect(|()| deck_views::refresh_icons(&host))),
        ImportIcon { path } => later(async move { cmd_icons::import_icon(path) }),
        ImportBase64Icon { data } => later(async move { cmd_icons::import_base64_icon(data) }),
        ImportUrlIcon { url } => later(cmd_icons::import_url_icon(url)),
        ExtractAppIcon { exe_path } => later(async move { cmd_icons::extract_app_icon(exe_path) }),
        FetchUrlFavicon { url } => later(cmd_icons::fetch_url_favicon(url)),
        ResolveShortcut { path } => later(cmd_icons::resolve_shortcut(path)),
        ListInstalledApps {} => later(async move { cmd_icons::list_installed_apps() }),

        GetGatewayInfo {} => now(Ok(cmd_system::get_gateway_info(host))),
        ListWebClients {} => now(Ok(cmd_system::list_web_clients(host))),
        ApproveWebClient { client_id } => now(cmd_system::approve_web_client(client_id, host)),
        DenyWebClient { client_id } => now(cmd_system::deny_web_client(client_id, host)),
        RevokeWebClient { client_id } => now(cmd_system::revoke_web_client(client_id, host)),
        RenameWebClient { client_id, label } => now(cmd_system::rename_web_client(client_id, label, host)),
        SetWebClientDeck { client_id, profiles, default_profile } => now(cmd_system::set_web_client_deck(client_id, profiles, default_profile, host)),
        SetDeviceBackground { client_id, data } => now(cmd_system::set_device_background(client_id, data, host)),
        SetDeviceBackgroundFile { client_id, path } => later(async move { crate::blocking(|| cmd_system::set_device_background_file(&client_id, &path, &host)) }),
        GetDeviceBackground { client_id } => now(Ok(cmd_system::get_device_background(client_id))),

        ListPluginDevices {} => now(Ok(cmd_system::list_plugin_devices(host))),
        SetPluginDeviceEnabled { device, enabled } => now(cmd_system::set_plugin_device_enabled(device, enabled, host)),
        RenamePluginDevice { device, name } => now(cmd_system::rename_plugin_device(device, name, host)),
        SetPluginDeviceDeck { device, profiles, default_profile } => now(cmd_system::set_plugin_device_deck(device, profiles, default_profile, host)),
        SetPluginDeviceBackground { device, which, data } => now(cmd_system::set_plugin_device_background(device, which, data, host)),
        SetPluginDeviceBackgroundFile { device, which, path } => later(async move { crate::blocking(|| cmd_system::set_plugin_device_background_file(&device, &which, &path, &host)) }),
        SetPluginDeviceKeybind { device, keybind } => now(cmd_system::set_plugin_device_keybind(&device, keybind, &host)),
        GetPluginDeviceBackground { device, which } => now(Ok(cmd_system::get_plugin_device_background(device, which))),
        ForgetPluginDevice { device } => now(cmd_system::forget_plugin_device(device, host)),

        GetUpdateStatus {} => now(Ok(updates::get_update_status(host))),
        CheckForUpdate {} => later(updates::check_for_update(host)),
        ApplyUpdate {} => later(updates::apply_update(host)),
        MoveToApplications {} => now(updates::move_to_applications(host)),
        GetMcpSetup {} => now(Ok(cmd_system::get_mcp_setup(host))),
        GetDiagnostics {} => now(Ok(cmd_system::get_diagnostics(host))),
        LogUi { level, message } => now(Ok(app_log::log_ui(level, message))),
        ReadAppLog {} => later(async move { app_log::read_app_log() }),
        AppLogFileName {} => now(app_log::app_log_file_name()),
        SaveAppLog { path } => later(async move { app_log::save_app_log(path) }),
        OpenLogsFolder {} => later(async move { cmd_system::open_logs_folder() }),
        OpenExternal { url } => later(async move { cmd_system::open_external(url) }),
    }
}
