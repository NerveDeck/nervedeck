// Every app command gets an `allow-<command>` permission; windows may only call
// the commands their capability lists (capabilities/*.json). A test in src/window.rs
// compares both with what the page calls.
const COMMANDS: &[&str] = &[
    "get_settings",
    "save_settings",
    "get_profile_types",
    "get_deck_index",
    "get_deck_profile",
    "save_deck_profile",
    "save_deck_index",
    "delete_deck_profile",
    "load_notifications",
    "save_notifications",
    "execute_slice",
    "execute_dynamic_slice",
    "report_instance_error",
    "cancel_wheel",
    "clear_error",
    "get_states",
    "deck_preview_open",
    "deck_preview_close",
    "deck_preview_art",
    "resolve_icons",
    "foreground_app_name",
    "export_profiles",
    "import_profiles",
    "check_match_pattern",
    "get_update_status",
    "check_for_update",
    "apply_update",
    "move_to_applications",
    "capture_binding",
    "cancel_capture_binding",
    "get_input_permissions",
    "request_input_permissions",
    "open_permission_settings",
    "get_plugins",
    "list_plugins",
    "install_plugin",
    "pick_and_install_plugin",
    "pick_and_load_unpacked",
    "plugin_open_settings",
    "plugin_settings_url",
    "fetch_plugin_registry",
    "fetch_registry_readme",
    "install_registry_plugin",
    "fetch_openaction_catalogue",
    "install_openaction_plugin",
    "remove_plugin",
    "get_plugin_statuses",
    "get_plugin_log",
    "get_plugin_readme",
    "get_plugin_companions",
    "restart_plugin_process",
    "stop_plugin_process",
    "list_signals",
    "read_signal",
    "list_installed_apps",
    "get_icons_for_refs",
    "list_icons",
    "list_icon_packs",
    "install_icon_pack",
    "remove_icon_pack",
    "pick_and_import_icon",
    "import_base64_icon",
    "import_url_icon",
    "pick_shortcut_file",
    "extract_app_icon",
    "fetch_url_favicon",
    "resolve_shortcut",
    "get_autostart",
    "set_autostart",
    "get_terms_status",
    "start_after_terms",
    "open_logs_folder",
    "open_external",
    "log_ui",
    "read_app_log",
    "save_app_log",
    "get_diagnostics",
    "get_gateway_info",
    "list_web_clients",
    "approve_web_client",
    "deny_web_client",
    "revoke_web_client",
    "set_web_client_permissions",
    "set_web_client_deck",
    "list_plugin_devices",
    "set_plugin_device_enabled",
    "set_plugin_device_background",
    "get_plugin_device_background",
    "rename_plugin_device",
    "set_plugin_device_deck",
    "forget_plugin_device",
    "rename_web_client",
    "set_device_background",
    "get_device_background",
    "get_mcp_setup",
];

/// Windows: link the application manifest (Common Controls v6, the same one tauri-build adds by default) into
/// every binary, test binaries included. tauri-build only links it into the app's own exe, and a test exe
/// without it can't start (`STATUS_ENTRYPOINT_NOT_FOUND`: comctl32 v5 has no `TaskDialogIndirect`).
fn embed_windows_manifest() {
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let manifest = std::env::current_dir().unwrap().join("windows-app-manifest.xml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!("cargo:rustc-link-arg=/MANIFESTINPUT:{}", manifest.display());
}

/// A release changes the version in tauri.conf.json (Windows and macOS packages) and in Cargo.toml (Linux packages),
/// and the two must agree.
fn tell_version() {
    println!("cargo:rerun-if-changed=tauri.conf.json");
    let conf: serde_json::Value = serde_json::from_str(&std::fs::read_to_string("tauri.conf.json").unwrap()).unwrap();
    let version = conf["version"].as_str().unwrap();
    let cargo = std::env::var("CARGO_PKG_VERSION").unwrap();
    assert_eq!(version, cargo, "the version in tauri.conf.json and in app/src-tauri/Cargo.toml must be the same");
    println!("cargo:rustc-env=NERVEDECK_VERSION={version}");
}

fn main() {
    embed_windows_manifest();
    tell_version();
    // Linux has nothing of Tauri.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        return;
    }
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest())
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
