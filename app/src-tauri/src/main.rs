// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `nervedeck-app mcp`: the MCP server an AI assistant starts, no GUI (mcp.rs).
    if let Some(code) = nervedeck_host::mcp_server(env!("CARGO_PKG_VERSION")) {
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = nervedeck_host::forward_overlay_command() {
        std::process::exit(code);
    }
    if std::env::args().nth(1).as_deref() == Some("--window") {
        return nervedeck_app_lib::run_window();
    }
    nervedeck_app_lib::run()
}
