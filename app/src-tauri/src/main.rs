// Prevents an extra console window on Windows in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `nervedeck-app mcp`: the MCP server an AI assistant starts, no GUI (mcp.rs).
    if let Some(code) = nervedeck_app_lib::mcp_server(env!("CARGO_PKG_VERSION")) {
        std::process::exit(code);
    }
    #[cfg(target_os = "linux")]
    if let Some(code) = nervedeck_app_lib::forward_overlay_command() {
        std::process::exit(code);
    }
    nervedeck_app_lib::run()
}
