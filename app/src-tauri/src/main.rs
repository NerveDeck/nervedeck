// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// The release's, from tauri.conf.json (build.rs).
const VERSION: &str = env!("NERVEDECK_VERSION");

fn main() {
    // `nervedeck-app mcp`: the MCP server an AI assistant starts, no GUI (mcp.rs).
    if let Some(code) = nervedeck_host::mcp_server(VERSION) {
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = nervedeck_host::forward_overlay_command() {
        std::process::exit(code);
    }
    if std::env::args().nth(1).as_deref() == Some("--window") {
        // The window GPUI draws. The old page opens with NERVEDECK_WINDOW=web while it is still there.
        #[cfg(target_os = "linux")]
        if !std::env::var("NERVEDECK_WINDOW").is_ok_and(|w| w == "web") {
            return nervedeck_ui::run(nervedeck_host::install_panic_hook);
        }
        return nervedeck_app_lib::run_window();
    }
    #[cfg(target_os = "linux")]
    std::process::exit(nervedeck_host::run(VERSION));
    #[cfg(not(target_os = "linux"))]
    nervedeck_app_lib::run(VERSION);
}
