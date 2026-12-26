//! The engine's process: the tray icon, one engine at a time, and how it starts and ends. Through Tauri for
//! now; it opens no window of its own (`window.rs` does, in another process).

use nervedeck_core::config;
use nervedeck_host::{Host, Shell};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager,
};

struct TauriShell(AppHandle);

impl Shell for TauriShell {
    fn quit(&self) {
        self.0.exit(0);
    }

    fn restart(&self) -> ! {
        self.0.state::<Host>().window.close();
        self.0.restart()
    }
}

fn show_window(app: &AppHandle) {
    app.state::<Host>().show_window();
}

pub fn run() {
    nervedeck_host::first();
    let context = crate::context();
    #[cfg(target_os = "linux")]
    crate::linux_window::prepare_environment();
    let version = context.package_info().version.to_string();
    nervedeck_host::init_logging(&version);
    nervedeck_host::install_panic_hook();
    // Tauri uses the engine's threads instead of one more per CPU thread. Before anything touches its own.
    tauri::async_runtime::set(nervedeck_host::runtime().clone());
    let host = Host::new(version);

    tauri::Builder::default()
        // tao's own Raw Input keyboard/mouse registration (for device events
        // we never use) stops our low-level keyboard hook from being called
        // while one of our windows is focused.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A second instance tried to launch: show the window of this one
            // instead of opening a duplicate. A second login entry
            // (--autostart) must not pop the window.
            if args.iter().any(|a| a == "--autostart" || a.starts_with("--overlay")) {
                return;
            }
            show_window(app);
        }))
        .manage(host)
        .setup(move |app| {
            // The Dock icon comes and goes with the window's process.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let host = app.state::<Host>().inner().clone();
            host.set_shell(TauriShell(app.handle().clone()));
            nervedeck_host::prepare(&host);

            // When launched with --autostart (Windows login startup entry), or
            // when the user has enabled "Start minimized" in Settings, start in
            // tray-only mode — don't show the config window until the user
            // explicitly opens it from the tray.
            let start_minimized = config::settings_json()["start_minimized"].as_bool().unwrap_or(false);
            let started_by_login = std::env::args().any(|a| a == "--autostart");
            // Linux: without the AppIndicator library there's no tray to come back
            // from, so never start hidden (a relaunch shows the window too).
            #[cfg(target_os = "linux")]
            let has_tray = crate::linux_window::tray_available();
            #[cfg(not(target_os = "linux"))]
            let has_tray = true;
            if !(has_tray && (started_by_login || start_minimized)) {
                host.show_window();
            }

            if has_tray {
                tray(app)?;
            }
            nervedeck_host::begin(&host);
            Ok(())
        })
        .build(context)
        .expect("error while building tauri application")
        .run(|app, event| match event {
            // NerveDeck lives in the tray without a window. Tray "Quit" passes a code.
            tauri::RunEvent::ExitRequested { code: None, api, .. } => api.prevent_exit(),
            tauri::RunEvent::Exit => {
                let host = app.state::<Host>();
                // An update replaces files that the window's process has open.
                host.window.close();
                // A downloaded macOS update is applied on quit.
                nervedeck_host::on_exit(&host);
            }
            // The app was opened again from Finder or the Dock.
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen { .. } => show_window(app),
            _ => {}
        });
}

/// The tray icon and its menu: Show Config | Quit
fn tray(app: &tauri::App) -> tauri::Result<()> {
    let show_item = MenuItem::with_id(app, "show", "Show Config", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().unwrap().clone())
        .menu(&menu)
        // Left-click opens the config window; the menu is on right-click.
        .show_menu_on_left_click(false)
        .tooltip("NerveDeck")
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_window(tray.app_handle());
            }
        })
        .on_menu_event(|app, ev| match ev.id.as_ref() {
            "show" => show_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}
