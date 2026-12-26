//! Shows the engine's window through Tauri, with the tray icon and the process around it.

#[cfg(target_os = "linux")]
mod linux_window;
#[cfg(target_os = "macos")]
mod macos_window;
mod shell;

pub use shell::run;
