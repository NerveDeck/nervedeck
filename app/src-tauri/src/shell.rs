//! The window, the tray and the process, through Tauri. The engine knows none of it: it sees a [`Shell`].

use nervedeck_api::files::{self, Kind};
use nervedeck_api::{Event, Request};
use nervedeck_core::config;
use serde_json::{json, Value};
use tauri::{
    http::{self, header::CONTENT_TYPE, Response, StatusCode},
    ipc::{Invoke, InvokeBody, InvokeError},
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager,
};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[cfg(target_os = "linux")]
use crate::linux_window;
#[cfg(target_os = "macos")]
use crate::macos_window;
use nervedeck_host::{Answer, Host, Outcome, Shell};

// ── What the page asks ──────────────────────────────────────────────────────

/// Every `invoke` of the page, on the main thread and in the page's order.
fn on_invoke(invoke: Invoke) -> bool {
    let Invoke { message, resolver, .. } = invoke;
    let app = message.webview_ref().app_handle().clone();
    let host = app.state::<Host>().inner().clone();
    let InvokeBody::Json(args) = message.payload().clone() else {
        resolver.reject("arguments are JSON");
        return true;
    };
    let name = message.command().to_owned();
    if PICKS_A_FILE.contains(&name.as_str()) {
        resolver.respond_async(async move { with_file(&app, host, &name, args).await.map_err(InvokeError::from) });
        return true;
    }
    match serde_json::from_value(json!({ "name": name, "args": args })) {
        Err(e) => resolver.reject(format!("{name}: {e}")),
        Ok(request) => match nervedeck_host::answer(host, request) {
            Answer::Now(outcome) => resolver.respond(outcome.map_err(InvokeError::from)),
            Answer::Later(work) => resolver.respond_async(async move { work.await.map_err(InvokeError::from) }),
        },
    }
    true
}

/// The page's commands that let the user pick a file first. The window asks for it, the engine gets the path.
const PICKS_A_FILE: [&str; 8] = [
    "pick_and_install_plugin",
    "pick_and_load_unpacked",
    "pick_and_import_icon",
    "pick_shortcut_file",
    "install_icon_pack",
    "import_profiles",
    "export_profiles",
    "save_app_log",
];

/// Null when the user cancels.
async fn with_file(app: &AppHandle, host: Host, command: &str, args: Value) -> Outcome {
    // Every dialog here gives a path (the others are phones' content addresses).
    let path = |picked: Option<FilePath>| picked?.into_path().map_err(|e| log::warn!("The chosen file has no path: {e}")).ok();
    let open = |(kind, extensions): Kind| path(nervedeck_host::blocking(|| app.dialog().file().add_filter(kind, extensions).blocking_pick_file()));
    let save = |(kind, extensions): Kind, name: Value| {
        let dialog = app.dialog().file().add_filter(kind, extensions).set_file_name(name.as_str().unwrap_or_default());
        path(nervedeck_host::blocking(|| dialog.blocking_save_file()))
    };
    let request = match command {
        "pick_and_install_plugin" => open(files::PLUGIN).map(|path| Request::InstallPlugin { bundle_path: path.to_string_lossy().into_owned() }),
        "pick_and_load_unpacked" => path(nervedeck_host::blocking(|| app.dialog().file().blocking_pick_folder())).map(|path| Request::LoadUnpackedPlugin { path }),
        "pick_and_import_icon" => open(files::ICON).map(|path| Request::ImportIcon { path }),
        "pick_shortcut_file" => return Ok(open(files::SHORTCUT).map(|path| path.to_string_lossy().into_owned()).into()),
        "install_icon_pack" => open(files::ICON_PACK).map(|path| Request::InstallIconPack { path }),
        "import_profiles" => open(files::PROFILES).map(|path| Request::ImportProfiles { path }),
        "export_profiles" => {
            let profile_id = args["profileId"].as_str().map(str::to_owned);
            let name = nervedeck_host::ask(host.clone(), Request::ExportFileName { profile_id: profile_id.clone() }).await?;
            save(files::PROFILES, name).map(|path| Request::ExportProfiles { profile_id, path })
        }
        "save_app_log" => {
            let name = nervedeck_host::ask(host.clone(), Request::AppLogFileName {}).await?;
            save(files::LOG, name).map(|path| Request::SaveAppLog { path })
        }
        _ => return Err(format!("{command} picks no file")),
    };
    match request {
        Some(request) => nervedeck_host::ask(host, request).await,
        None => Ok(Value::Null),
    }
}

struct TauriShell(AppHandle);

impl Shell for TauriShell {
    fn send(&self, event: Event) {
        let event = json!(event);
        let _ = self.0.emit(event["event"].as_str().unwrap_or_default(), &event["payload"]);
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

fn handle_plugin_asset_request(app: &Host, request: &http::Request<Vec<u8>>) -> Response<Vec<u8>> {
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
    let Some(asset_path) = nervedeck_host::safe_join_plugin_path(&plugin_dir, relative_path) else {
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
            nervedeck_host::close_editors(&app_c.state::<Host>());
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
    nervedeck_host::first();
    // The id names the "already running" check and the web view's folder.
    let mut context = tauri::generate_context!();
    context.config_mut().identifier.push_str(&config::instance_suffix());
    #[cfg(target_os = "linux")]
    linux_window::prepare_environment();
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
                nervedeck_host::png_for(id.trim_end_matches(".png")).map(|png| ((*png).clone(), "image/png")).ok_or(404u16)
            });
            let immutable = processed.is_some();
            let result = processed.unwrap_or_else(|| decoded.as_deref().ok_or(400u16).and_then(|v| nervedeck_host::icon_response(v, request.uri().query())));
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
            nervedeck_host::prepare(&host);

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

            nervedeck_host::begin(&host);

            Ok(())
        })
        .invoke_handler(on_invoke)
        .build(context)
        .expect("error while building tauri application")
        .run(|_app, _event| {
            // Closing the last window must not quit: NerveDeck lives in the tray. Tray "Quit" passes a code.
            if let tauri::RunEvent::ExitRequested { code: None, api, .. } = &_event {
                api.prevent_exit();
            }
            // A downloaded macOS update is applied on quit.
            if let tauri::RunEvent::Exit = _event {
                nervedeck_host::on_exit(&_app.state::<Host>());
            }
            // Dock icon clicked while the config window is hidden.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main_window(_app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `invoke("name", { a, b: … })` in the page's sources: the names, each with its argument names.
    fn calls_of_the_page(dir: &std::path::Path, out: &mut Vec<(String, Vec<String>)>) {
        for path in std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()) {
            if path.is_dir() {
                calls_of_the_page(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "js" || ext == "jsx") {
                let text = std::fs::read_to_string(&path).unwrap();
                for call in text.split("invoke(").skip(1) {
                    let Some((name, rest)) = call.trim_start().strip_prefix('"').and_then(|c| c.split_once('"')) else { continue };
                    out.push((name.to_owned(), argument_names(rest)));
                }
            }
        }
    }

    fn argument_names(after_name: &str) -> Vec<String> {
        let Some(object) = after_name.trim_start().strip_prefix(',').and_then(|r| r.trim_start().strip_prefix('{')) else { return Vec::new() };
        let (mut depth, mut args) = (0, vec![String::new()]);
        for c in object.chars() {
            match c {
                '}' if depth == 0 => break,
                ',' if depth == 0 => args.push(String::new()),
                _ => {
                    depth += i32::from("{([".contains(c)) - i32::from("})]".contains(c));
                    args.last_mut().unwrap().push(c);
                }
            }
        }
        args.iter().map(|a| a.split(':').next().unwrap().trim().to_owned()).filter(|a| !a.is_empty()).collect()
    }

    fn read(name: &str, args: Value) -> Result<Request, String> {
        serde_json::from_value(json!({ "name": name, "args": args })).map_err(|e| e.to_string())
    }

    #[test]
    fn the_engine_knows_every_call_of_the_page() {
        let mut calls = Vec::new();
        calls_of_the_page(std::path::Path::new("../src"), &mut calls);
        assert!(calls.len() > 80, "only {} calls found", calls.len());
        for (name, args) in calls {
            let permission = format!("\"allow-{}\"", name.replace('_', "-"));
            assert!(include_str!("../capabilities/default.json").contains(&permission), "the window may not call {name}");
            assert!(include_str!("../build.rs").contains(&format!("\"{name}\"")), "{name} is not in build.rs");
            if PICKS_A_FILE.contains(&name.as_str()) {
                continue;
            }
            // A value of the type each argument has, found by trying: a wrong type is said before a missing argument.
            let args: serde_json::Map<String, Value> = args
                .into_iter()
                .map(|arg| {
                    let fits = |v: &Value| !read(&name, json!({ arg.as_str(): v })).is_err_and(|e| e.contains("invalid type"));
                    let value = [json!(""), json!(true), json!(1), json!([])].into_iter().find(fits).unwrap_or_default();
                    (arg, value)
                })
                .collect();
            if let Err(e) = read(&name, args.into()) {
                panic!("{name}: {e}");
            }
        }
    }
}
