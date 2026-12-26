//! The program around the engine, through Tauri: the engine's process with its tray icon, and the window's.

#[cfg(target_os = "linux")]
mod linux_window;
#[cfg(target_os = "macos")]
mod macos_window;
mod engine;
mod window;

pub use engine::run;
pub use window::run as run_window;

fn context() -> tauri::Context {
    // The id names the "already running" check and the web view's folder.
    let mut context = tauri::generate_context!();
    context.config_mut().identifier.push_str(&nervedeck_core::config::instance_suffix());
    context
}
