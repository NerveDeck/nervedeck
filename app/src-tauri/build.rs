// Every app command gets an `allow-<command>` permission; windows may only call
// the commands their capability lists (capabilities/*.json). Keep in sync with
// `generate_handler!` in src/lib.rs.
const COMMANDS: &[&str] = &[
    "get_settings",
    "get_profiles",
    "get_overlay_bootstrap",
    "save_settings",
    "save_profiles",
    "get_profile_types",
    "get_deck_index",
    "get_deck_profile",
    "save_deck_profile",
    "save_deck_index",
    "delete_deck_profile",
    "load_notifications",
    "save_notifications",
    "get_overlay_index",
    "get_overlay_profile",
    "save_overlay_profile",
    "save_overlay_index",
    "delete_overlay_profile",
    "overlay_ready",
    "overlay_close",
    "overlay_warp_pointer",
    "reload_overlay_window",
    "open_overlay_devtools",
    "execute_overlay_item",
    "list_overlay_themes",
    "import_overlay_theme",
    "delete_overlay_theme",
    "fetch_overlay_theme_registry",
    "install_overlay_theme",
    "execute_slice",
    "execute_dynamic_slice",
    "report_instance_error",
    "cancel_wheel",
    "clear_error",
    "get_states",
    "overlay_view_open",
    "overlay_view_close",
    "deck_preview_open",
    "deck_preview_close",
    "deck_preview_art",
    "resolve_icons",
    "set_overlay_ink",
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
    "get_platform",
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

/// Embed every Lucide SVG (from the `lucide-static` npm package, pinned to the
/// same version as `lucide-react`) as a sorted `LUCIDE: &[(name, svg)]` table, with the icons
/// Lucide 1.0 removed (`icons/lucide-removed`), so keys that use them keep their icon.
fn embed_lucide() {
    let read = |dir: &str| -> Vec<(String, String)> {
        println!("cargo:rerun-if-changed={dir}");
        std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{dir}: {e} (run npm install in app/)"))
            .filter_map(|e| {
                let path = e.ok()?.path();
                let name = path.file_stem()?.to_str()?.to_owned();
                if path.extension()? != "svg" {
                    return None;
                }
                let text = std::fs::read_to_string(&path).ok()?;
                let svg = &text[text.find("<svg")?..];
                Some((name, svg.split_whitespace().collect::<Vec<_>>().join(" ")))
            })
            .collect()
    };
    let mut icons = read("../node_modules/lucide-static/icons");
    for (name, svg) in read("icons/lucide-removed") {
        if !icons.iter().any(|(n, _)| *n == name) {
            icons.push((name, svg));
        }
    }
    icons.sort();
    let mut out = String::from(
        "pub static LUCIDE: &[(&str, &str)] = &[
",
    );
    for (name, svg) in icons {
        out.push_str(&format!(
            "    ({name:?}, {svg:?}),
"
        ));
    }
    out.push_str(
        "];
",
    );
    let dest = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("lucide_icons.rs");
    std::fs::write(dest, out).unwrap();
}


/// Every command in `generate_handler!` must be in COMMANDS and allowed by a capability, or the
/// window gets "not allowed by ACL" at run time (it happened to set_device_background).
fn check_command_acl() {
    println!("cargo:rerun-if-changed=src/lib.rs");
    println!("cargo:rerun-if-changed=capabilities");
    let lib = std::fs::read_to_string("src/lib.rs").unwrap();
    let Some(start) = lib.find("generate_handler![") else { return };
    let body = &lib[start + "generate_handler![".len()..];
    let body = &body[..body.find(']').unwrap()];
    let mut caps = String::new();
    for entry in std::fs::read_dir("capabilities").unwrap().flatten() {
        caps.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
    }
    let mut missing = Vec::new();
    for item in body.split(',') {
        let line = item.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<String>();
        let Some(name) = line.trim().rsplit("::").next().filter(|n| !n.is_empty()) else { continue };
        if !COMMANDS.contains(&name) {
            missing.push(format!("{name} (not in build.rs COMMANDS)"));
        } else if !caps.contains(&format!("\"allow-{}\"", name.replace('_', "-"))) {
            missing.push(format!("{name} (no allow-… entry in capabilities/)"));
        }
    }
    assert!(missing.is_empty(), "commands without an ACL entry: {}", missing.join(", "));
}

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

fn main() {
    check_command_acl();
    embed_lucide();
    embed_windows_manifest();
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .windows_attributes(tauri_build::WindowsAttributes::new_without_app_manifest())
            .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS)),
    )
    .expect("failed to run tauri-build");
}
