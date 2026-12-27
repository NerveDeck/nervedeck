//! The program around the engine on Windows and macOS: the engine's process and the window's, through Tauri. Linux has
//! none of it: there the engine is nervedeck-host's and the window nervedeck-ui's.
#![cfg(not(target_os = "linux"))]

mod engine;
#[cfg(target_os = "macos")]
mod macos_window;
mod window;

pub use engine::run;
pub use window::run as run_window;

fn context() -> tauri::Context {
    // The id names the "already running" check and the web view's folder.
    let mut context = tauri::generate_context!();
    context.config_mut().identifier.push_str(&nervedeck_core::config::instance_suffix());
    context
}
