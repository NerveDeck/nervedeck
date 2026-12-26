//! The window, the tray and the process, through Tauri. The engine knows none of it: it sees a [`Shell`].

use std::path::PathBuf;

use nervedeck_core::config;
use serde_json::Value;
use tauri::{
    http::{header::CONTENT_TYPE, Request, Response, StatusCode},
    ipc::{CommandArg, CommandItem, InvokeError},
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, Runtime,
};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[cfg(target_os = "linux")]
use crate::linux_window;
#[cfg(target_os = "macos")]
use crate::macos_window;
use crate::host::{Host, Shell};
use crate::plugins::safe_join_plugin_path;
use crate::{app_log, cmd_actions, cmd_config, cmd_icon_packs, cmd_icons, cmd_plugins, cmd_profiles, cmd_system, companion_state, deck_views, icon_assets, runtime, signals, terms, updates};

/// A command that takes a [`Host`] gets it from here, not from the page.
impl<'de, R: Runtime> CommandArg<'de, R> for Host {
    fn from_command(command: CommandItem<'de, R>) -> Result<Self, InvokeError> {
        command.message.state_ref().try_get::<Host>().map(|host| host.inner().clone()).ok_or_else(|| InvokeError::from("the engine is not running"))
    }
}

struct TauriShell(AppHandle);

/// Every dialog here gives a path (the others are phones' content addresses).
fn path(picked: Option<FilePath>) -> Option<PathBuf> {
    picked?.into_path().map_err(|e| log::warn!("The chosen file has no path: {e}")).ok()
}

impl Shell for TauriShell {
    fn send(&self, event: &str, payload: Value) {
        let _ = self.0.emit(event, payload);
    }

    fn pick_file(&self, kind: &str, extensions: &[&str]) -> Option<PathBuf> {
        path(self.0.dialog().file().add_filter(kind, extensions).blocking_pick_file())
    }

    fn pick_folder(&self) -> Option<PathBuf> {
        path(self.0.dialog().file().blocking_pick_folder())
    }

    fn save_file(&self, kind: &str, extensions: &[&str], name: &str) -> Option<PathBuf> {
        path(self.0.dialog().file().add_filter(kind, extensions).set_file_name(name).blocking_save_file())
    }

    fn open_page(&self, id: &str, title: &str, url: &str) -> Result<(), String> {
        let url: tauri::Url = url.parse().map_err(|e| format!("{e}"))?;
        tauri::WebviewWindowBuilder::new(&self.0, id, tauri::WebviewUrl::External(url)).title(title).inner_size(640.0, 760.0).build().map_err(|e| e.to_string())?;
        Ok(())
    }

    fn quit(&self) {
        self.0.exit(0);
    }

    fn restart(&self) -> ! {
        self.0.restart()
    }
}

// ── What the page loads by address ──────────────────────────────────────────

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16)? as u8;
                let lo = (bytes[i + 2] as char).to_digit(16)? as u8;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn guess_content_type(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
    {
        Some(ext) => match ext.as_str() {
            "html" | "htm" => "text/html; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "json" => "application/json; charset=utf-8",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "ico" => "image/x-icon",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "ttf" => "font/ttf",
            "otf" => "font/otf",
            "txt" => "text/plain; charset=utf-8",
            _ => "application/octet-stream",
        },
        None => "application/octet-stream",
    }
}

fn text_response(status: StatusCode, body: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(body.as_bytes().to_vec())
        .unwrap()
}

fn handle_plugin_asset_request(app: &Host, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(raw_path) = request.uri().path().strip_prefix('/') else {
        return text_response(StatusCode::BAD_REQUEST, "missing plugin asset path");
    };
    let Some(decoded_path) = percent_decode(raw_path) else {
        return text_response(StatusCode::BAD_REQUEST, "invalid percent-encoding");
    };
    let mut parts = decoded_path.splitn(2, '/');
    let Some(plugin_id) = parts.next().filter(|s| !s.is_empty()) else {
        return text_response(StatusCode::BAD_REQUEST, "missing plugin id");
    };
    let Some(relative_path) = parts.next().filter(|s| !s.is_empty()) else {
        return text_response(StatusCode::BAD_REQUEST, "missing plugin-relative path");
    };

    let Some((_, plugin_dir)) = app.plugins.lookup(plugin_id) else {
        return text_response(StatusCode::NOT_FOUND, "plugin not found");
    };
    let Some(asset_path) = safe_join_plugin_path(&plugin_dir, relative_path) else {
        return text_response(StatusCode::BAD_REQUEST, "invalid plugin asset path");
    };
    file_response(&asset_path)
}

fn file_response(path: &std::path::Path) -> Response<Vec<u8>> {
    if !path.is_file() {
        return text_response(StatusCode::NOT_FOUND, "asset not found");
    }
    match std::fs::read(path) {
        Ok(bytes) => Response::builder()
            .status(StatusCode::OK)
            .header(CONTENT_TYPE, guess_content_type(path))
            .body(bytes)
            .unwrap(),
        Err(e) => text_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            &format!("failed to read asset: {e}"),
        ),
    }
}

// ── Config window ───────────────────────────────────────────────────────────

/// The config window's design size, which is also its minimum: sidebar, canvas, item settings and
/// right panel fit it without reflowing (LAYOUT in components/shell.jsx).
const MAIN_W: f64 = 1280.0;
const MAIN_H: f64 = 800.0;
/// A bigger window shows the same content larger, up to this zoom; past it, it shows more.
const MAIN_MAX_ZOOM: f64 = 1.5;

/// The page zoom for a window of `w` × `h` logical px. Below 1 only where the window can't have
/// its design size (a small screen, a tiling window manager).
fn main_zoom(w: f64, h: f64) -> f64 {
    (w / MAIN_W).min(h / MAIN_H).min(MAIN_MAX_ZOOM)
}

/// Zoom the config window's page to the window's size.
fn scale_to_window(win: &tauri::WebviewWindow) {
    let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) else { return };
    if size.width == 0 || size.height == 0 {
        return; // minimised
    }
    let size = size.to_logical::<f64>(scale);
    let _ = win.set_zoom(main_zoom(size.width, size.height));
}

/// The config window, created on first open. Closing it destroys the webview
/// (freeing its memory); only the backend and tray stay resident.
pub(crate) fn ensure_main_window(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(win) = app.get_webview_window("main") {
        return Some(win);
    }
    let win = tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("index.html".into()))
        .title("NerveDeck")
        .inner_size(MAIN_W, MAIN_H)
        .min_inner_size(MAIN_W, MAIN_H)
        .resizable(true)
        .center()
        .visible(false)
        .disable_drag_drop_handler();
    // Window buttons always come from the OS. macOS: the traffic lights sit
    // over a transparent window with the Sidebar material behind the web
    // sidebar, matching tauri.macos.conf.json (which creates the first
    // instance). Windows/Linux: the system title bar.
    #[cfg(target_os = "macos")]
    let win = win
        .decorations(true)
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(20.0, 22.0))
        .transparent(true)
        .effects(
            tauri::window::EffectsBuilder::new()
                .effect(tauri::window::Effect::Sidebar)
                .state(tauri::window::EffectState::FollowsWindowActiveState)
                .build(),
        );
    #[cfg(not(target_os = "macos"))]
    let win = win.decorations(true);
    let win = win
        .build()
        .map_err(|e| log::warn!("Failed to create config window: {e}"))
        .ok()?;
    fit_to_monitor(&win);
    scale_to_window(&win);
    let app_c = app.clone();
    let win_c = win.clone();
    win.on_window_event(move |ev| match ev {
        tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. } => scale_to_window(&win_c),
        tauri::WindowEvent::Destroyed => {
            deck_views::close_editors(&app_c.state::<Host>());
            #[cfg(target_os = "macos")]
            macos_window::set_dock_visible(&app_c, false);
        }
        _ => {}
    });
    Some(win)
}

/// On a screen too small for the design size (its work area), shrink the window and its minimum in
/// proportion, then re-center; the page zooms out to match.
fn fit_to_monitor(win: &tauri::WebviewWindow) {
    let Ok(Some(m)) = win.current_monitor() else { return };
    let area = m.work_area().size.to_logical::<f64>(m.scale_factor());
    if area.width <= 0.0 || area.height <= 0.0 {
        return;
    }
    // 95%: room for the system's title bar and borders.
    let k = main_zoom(area.width * 0.95, area.height * 0.95);
    if k >= 1.0 {
        return;
    }
    let size = tauri::LogicalSize::new(MAIN_W * k, MAIN_H * k);
    let _ = win.set_min_size(Some(size));
    let _ = win.set_size(size);
    let _ = win.center();
}

/// Show and focus the config window (on macOS the Dock icon comes with it).
pub(crate) fn show_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    macos_window::show_main_window(app);
    #[cfg(not(target_os = "macos"))]
    if let Some(win) = ensure_main_window(app) {
        let _ = win.unminimize();
        let _ = win.show();
        // Windows refuses to foreground a window from a background process
        // (the relaunch is handled here, not by the user's click); a brief
        // always-on-top toggle reliably raises it.
        let _ = win.set_always_on_top(true);
        let _ = win.set_always_on_top(false);
        let _ = win.set_focus();
        #[cfg(target_os = "linux")]
        linux_window::raise_main_window(app);
    }
}

// ── App entry point ───────────────────────────────────────────────────────────

pub fn run() {
    crate::first();
    // The id names the "already running" check and the web view's folder.
    let mut context = tauri::generate_context!();
    context.config_mut().identifier.push_str(&config::instance_suffix());
    #[cfg(target_os = "linux")]
    linux_window::prepare_environment();
    crate::init_logging();
    crate::install_panic_hook();
    // Tauri uses the engine's threads instead of one more per CPU thread. Before anything touches its own.
    tauri::async_runtime::set(runtime::handle().clone());
    let host = Host::new(context.package_info().version.to_string());

    tauri::Builder::default()
        // tao's own Raw Input keyboard/mouse registration (for device events
        // we never use) stops our low-level keyboard hook from being called
        // while one of our windows is focused.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .on_window_event(|_window, _event| {
            // Linux: a closed window must also end its WebKit web process.
            #[cfg(target_os = "linux")]
            linux_window::on_window_event(_window, _event);
        })
        .register_uri_scheme_protocol("nervedeck-plugin", |ctx, request| {
            handle_plugin_asset_request(&ctx.app_handle().state::<Host>(), &request)
        })
        // Custom icons by URL, so the webviews load (and cache) them instead of base64 text.
        .register_uri_scheme_protocol("nervedeck-icon", |_ctx, request| {
            let decoded = request.uri().path().strip_prefix('/').and_then(percent_decode);
            // `/~/<id>.png`: a processed icon (icon_assets), content-addressed so it never changes.
            let processed = decoded.as_deref().and_then(|v| v.strip_prefix("~/")).map(|id| {
                icon_assets::png_for(id.trim_end_matches(".png")).map(|png| ((*png).clone(), "image/png")).ok_or(404u16)
            });
            let immutable = processed.is_some();
            let result = processed.unwrap_or_else(|| decoded.as_deref().ok_or(400u16).and_then(|v| cmd_icons::icon_response(v, request.uri().query())));
            let mut response = match result {
                Ok((bytes, mime)) => Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, mime)
                    // A processed icon's id is its content; a file icon can be replaced in place
                    // (an app icon re-extracted): revalidate.
                    .header(tauri::http::header::CACHE_CONTROL, if immutable { "public, max-age=31536000, immutable" } else { "no-cache" })
                    .body(bytes)
                    .unwrap_or_else(|_| text_response(StatusCode::INTERNAL_SERVER_ERROR, "response")),
                Err(code) => text_response(StatusCode::from_u16(code).unwrap_or(StatusCode::NOT_FOUND), "icon not found"),
            };
            // The page reads an icon's border pixels (iconBackdrop.js), so it must be CORS-readable.
            response
                .headers_mut()
                .insert(tauri::http::header::ACCESS_CONTROL_ALLOW_ORIGIN, tauri::http::HeaderValue::from_static("*"));
            response
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            // A second instance tried to launch — bring the existing config window
            // to the front instead of opening a duplicate. A second login entry
            // (--autostart) must not pop the window.
            if args.iter().any(|a| a == "--autostart" || a.starts_with("--overlay")) {
                return;
            }
            show_main_window(app);
        }))
        .manage(host)
        .setup(move |app| {
            let host = app.state::<Host>().inner().clone();
            host.set_shell(TauriShell(app.handle().clone()));
            crate::prepare(&host);

            // When launched with --autostart (Windows login startup entry), or
            // when the user has enabled "Start minimized" in Settings, start in
            // tray-only mode — don't show the config window until the user
            // explicitly opens it from the tray.
            let settings = config::settings_json();
            let start_minimized = settings["start_minimized"].as_bool().unwrap_or(false);
            let started_by_login = std::env::args().any(|a| a == "--autostart");
            // Linux: without the AppIndicator library there's no tray to come back
            // from, so never start hidden (a relaunch shows the window too).
            #[cfg(target_os = "linux")]
            let has_tray = linux_window::tray_available();
            #[cfg(not(target_os = "linux"))]
            let has_tray = true;
            let start_hidden = has_tray && (started_by_login || start_minimized);
            // Hidden start: the config window isn't created until it's opened.
            if start_hidden {
                #[cfg(target_os = "macos")]
                macos_window::set_dock_visible(app.handle(), false);
            } else {
                show_main_window(app.handle());
            }

            // System-tray menu: Show Config | Quit
            let show_item = MenuItem::with_id(app, "show", "Show Config", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            if has_tray {
                TrayIconBuilder::new()
                    .icon(app.default_window_icon().unwrap().clone())
                    .menu(&menu)
                    // Left-click opens the config window; the menu is on right-click.
                    .show_menu_on_left_click(false)
                    .tooltip("NerveDeck")
                    .on_tray_icon_event(|tray, ev| {
                        // Left-click on tray icon → show config window
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = ev
                        {
                            show_main_window(tray.app_handle());
                        }
                    })
                    .on_menu_event(|app, ev| match ev.id.as_ref() {
                        "show" => show_main_window(app),
                        "quit" => app.exit(0),
                        _ => {}
                    })
                    .build(app)?;
            }

            crate::begin(&host);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            cmd_config::get_settings,
            cmd_config::get_profiles,
            cmd_config::save_settings,
            cmd_config::save_profiles,
            cmd_config::get_profile_types,
            cmd_config::get_deck_index,
            cmd_config::get_deck_profile,
            cmd_config::save_deck_profile,
            cmd_config::save_deck_index,
            cmd_config::delete_deck_profile,
            cmd_config::load_notifications,
            cmd_profiles::export_profiles,
            cmd_profiles::import_profiles,
            cmd_config::save_notifications,
            cmd_actions::report_instance_error,
            cmd_actions::clear_error,
            cmd_actions::get_states,
            deck_views::deck_preview_open,
            deck_views::deck_preview_close,
            deck_views::deck_preview_art,
            icon_assets::resolve_icons,
            cmd_system::foreground_app_name,
            cmd_system::check_match_pattern,
            cmd_system::capture_binding,
            cmd_system::cancel_capture_binding,
            cmd_system::get_platform,
            cmd_system::get_input_permissions,
            cmd_system::request_input_permissions,
            cmd_system::open_permission_settings,
            cmd_plugins::get_plugins,
            cmd_plugins::list_plugins,
            cmd_plugins::install_plugin,
            cmd_plugins::pick_and_install_plugin,
            cmd_plugins::pick_and_load_unpacked,
            cmd_plugins::plugin_open_settings,
            cmd_plugins::plugin_settings_url,
            cmd_plugins::fetch_plugin_registry,
            cmd_plugins::fetch_registry_readme,
            cmd_plugins::install_registry_plugin,
            cmd_plugins::fetch_openaction_catalogue,
            cmd_plugins::install_openaction_plugin,
            cmd_plugins::remove_plugin,
            cmd_plugins::get_plugin_statuses,
            companion_state::get_plugin_companions,
            cmd_plugins::get_plugin_log,
            cmd_plugins::get_plugin_readme,
            cmd_plugins::restart_plugin_process,
            cmd_plugins::stop_plugin_process,
            signals::list_signals,
            signals::read_signal,
            cmd_icons::list_installed_apps,
            cmd_icons::get_icons_for_refs,
            cmd_icons::list_icons,
            cmd_icon_packs::list_icon_packs,
            cmd_icon_packs::install_icon_pack,
            cmd_icon_packs::remove_icon_pack,
            cmd_icons::pick_and_import_icon,
            cmd_icons::import_base64_icon,
            cmd_icons::import_url_icon,
            cmd_icons::pick_shortcut_file,
            cmd_icons::extract_app_icon,
            cmd_icons::fetch_url_favicon,
            cmd_icons::resolve_shortcut,
            cmd_system::get_autostart,
            cmd_system::get_mcp_setup,
            cmd_system::set_autostart,
            terms::get_terms_status,
            terms::start_after_terms,
            cmd_system::open_logs_folder,
            cmd_system::open_external,
            app_log::log_ui,
            app_log::read_app_log,
            app_log::save_app_log,
            cmd_system::get_diagnostics,
            cmd_system::get_gateway_info,
            cmd_system::list_web_clients,
            cmd_system::approve_web_client,
            cmd_system::deny_web_client,
            cmd_system::revoke_web_client,
            cmd_system::set_web_client_deck,
            cmd_system::list_plugin_devices,
            cmd_system::set_plugin_device_enabled,
            cmd_system::set_plugin_device_background,
            cmd_system::get_plugin_device_background,
            cmd_system::rename_plugin_device,
            cmd_system::set_plugin_device_deck,
            cmd_system::forget_plugin_device,
            cmd_system::rename_web_client,
            cmd_system::set_device_background,
            cmd_system::get_device_background,
            updates::get_update_status,
            updates::check_for_update,
            updates::apply_update,
            updates::move_to_applications,
        ])
        .build(context)
        .expect("error while building tauri application")
        .run(|_app, _event| {
            // Closing the last window must not quit: NerveDeck lives in the tray. Tray "Quit" passes a code.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = &_event {
                api.prevent_exit();
            }
            // A downloaded macOS update is applied on quit.
            if let tauri::RunEvent::Exit = _event {
                updates::on_exit(&_app.state::<Host>());
            }
            // Dock icon clicked while the config window is hidden.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main_window(_app);
            }
        });
}
