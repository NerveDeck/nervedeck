// No console window on Windows; the log file is next to the program (`log_path`).
#![cfg_attr(windows, windows_subsystem = "windows")]
//! `gpui-trial`: the engine (tray icon, one window process at a time). `--window`: the window, started
//! by the engine. `--measure [n]`: opens and closes the window n times, writes the numbers and quits.

extern crate gpui_kit as gpui;

mod engine;
mod ipc;
#[cfg_attr(target_os = "linux", path = "os/linux.rs")]
#[cfg_attr(target_os = "macos", path = "os/macos.rs")]
#[cfg_attr(windows, path = "os/windows.rs")]
mod os;
mod window;

const NAME: &str = "NerveDeck GPUI trial";
/// The tray picture, as the host has it.
const ICON: &[u8] = include_bytes!("../../../app/src-tauri/icons/32x32.png");

fn icon_rgba() -> (Vec<u8>, u32, u32) {
    let img = image::load_from_memory(ICON).expect("our own icon").into_rgba8();
    let (w, h) = img.dimensions();
    (img.into_raw(), w, h)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--window") {
        window::run();
        return;
    }
    let measure = args.iter().position(|a| a == "--measure").map(|i| args.get(i + 1).and_then(|n| n.parse().ok()).unwrap_or(5));
    engine::run(measure);
}
