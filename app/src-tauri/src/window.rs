//! The window's process (`--window`): shows the page, passes on what it asks and tells it what happened.
//! It owns no data; the engine that started it does.

use std::sync::Arc;

use nervedeck_api::client::{self, Engine};
use nervedeck_api::files::{self, Kind};
use nervedeck_api::pipe::{ToEngine, ToWindow};
use nervedeck_api::{Event, IconImage, Outcome, Request};
use serde_json::{json, Value};
use tauri::{
    http::{self, header, Response, StatusCode},
    ipc::{Invoke, InvokeBody, InvokeError},
    AppHandle, Emitter, Manager,
};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[cfg(target_os = "linux")]
use crate::linux_window;
#[cfg(target_os = "macos")]
use crate::macos_window;

// ── What the page asks ──────────────────────────────────────────────────────

fn engine(app: &AppHandle) -> Arc<Engine> {
    app.state::<Arc<Engine>>().inner().clone()
}

/// Every `invoke` of the page, on the main thread and in the page's order.
fn on_invoke(invoke: Invoke) -> bool {
    let Invoke { message, resolver, .. } = invoke;
    let app = message.webview_ref().app_handle().clone();
    let engine = engine(&app);
    let InvokeBody::Json(args) = message.payload().clone() else {
        resolver.reject("arguments are JSON");
        return true;
    };
    let name = message.command().to_owned();
    if PICKS_A_FILE.contains(&name.as_str()) {
        std::thread::spawn(move || resolver.respond(with_file(&app, &engine, &name, args).map_err(InvokeError::from)));
        return true;
    }
    match serde_json::from_value(json!({ "name": name, "args": args })) {
        Err(e) => resolver.reject(format!("{name}: {e}")),
        Ok(request) => engine.ask(request, move |outcome| resolver.respond(outcome.map_err(InvokeError::from))),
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
fn with_file(app: &AppHandle, engine: &Engine, command: &str, args: Value) -> Outcome {
    // Every dialog here gives a path (the others are phones' content addresses).
    let path = |picked: Option<FilePath>| picked?.into_path().map_err(|e| log::warn!("The chosen file has no path: {e}")).ok();
    let open = |(kind, extensions): Kind| path(app.dialog().file().add_filter(kind, extensions).blocking_pick_file());
    let save = |(kind, extensions): Kind, name: Value| {
        let dialog = app.dialog().file().add_filter(kind, extensions).set_file_name(name.as_str().unwrap_or_default());
        path(dialog.blocking_save_file())
    };
    let request = match command {
        "pick_and_install_plugin" => open(files::PLUGIN).map(|path| Request::InstallPlugin { bundle_path: path.to_string_lossy().into_owned() }),
        "pick_and_load_unpacked" => path(app.dialog().file().blocking_pick_folder()).map(|path| Request::LoadUnpackedPlugin { path }),
        "pick_and_import_icon" => open(files::ICON).map(|path| Request::ImportIcon { path }),
        "pick_shortcut_file" => return Ok(open(files::SHORTCUT).map(|path| path.to_string_lossy().into_owned()).into()),
        "install_icon_pack" => open(files::ICON_PACK).map(|path| Request::InstallIconPack { path }),
        "import_profiles" => open(files::PROFILES).map(|path| Request::ImportProfiles { path }),
        "export_profiles" => {
            let profile_id = args["profileId"].as_str().map(str::to_owned);
            let name = engine.answer(Request::ExportFileName { profile_id: profile_id.clone() })?;
            save(files::PROFILES, name).map(|path| Request::ExportProfiles { profile_id, path })
        }
        "save_app_log" => {
            let name = engine.answer(Request::AppLogFileName {})?;
            save(files::LOG, name).map(|path| Request::SaveAppLog { path })
        }
        _ => return Err(format!("{command} picks no file")),
    };
    match request {
        Some(request) => engine.answer(request),
        None => Ok(Value::Null),
    }
}

// ── What the engine says ────────────────────────────────────────────────────

/// On the listening thread; windows are made on the main one.
fn hear(app: &AppHandle, message: ToWindow) {
    match message {
        ToWindow::Event(event) => emit(app, event),
        ToWindow::Show => on_main(app, show_main_window),
        ToWindow::OpenPage { id, title, url } => on_main(app, move |app| {
            if let Err(e) = open_page(app, &id, &title, &url) {
                log::error!("{title} could not be opened: {e}");
            }
        }),
        ToWindow::Close => app.exit(0),
        ToWindow::Answer { .. } => {}
    }
}

fn on_main(app: &AppHandle, work: impl FnOnce(&AppHandle) + Send + 'static) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || work(&handle));
}

fn emit(app: &AppHandle, event: Event) {
    let event = json!(event);
    let _ = app.emit(event["event"].as_str().unwrap_or_default(), &event["payload"]);
}

/// A plugin's settings page in a window of its own.
fn open_page(app: &AppHandle, id: &str, title: &str, url: &str) -> Result<(), String> {
    let url: tauri::Url = url.parse().map_err(|e| format!("{e}"))?;
    let page = tauri::WebviewWindowBuilder::new(app, id, tauri::WebviewUrl::External(url));
    page.title(title).inner_size(640.0, 760.0).build().map(drop).map_err(|e| e.to_string())
}

// ── What the page loads by address ──────────────────────────────────────────

fn base64_decode(text: &str) -> Result<Vec<u8>, String> {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.decode(text).map_err(|e| e.to_string())
}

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

/// `nervedeck-icon://…/<icon>[?ink=<hex>]`, so the page loads (and keeps) its icons as images instead of text.
fn on_icon(app: &AppHandle, request: &http::Request<Vec<u8>>, respond: impl FnOnce(Response<Vec<u8>>) + Send + 'static) {
    let icon = request.uri().path().strip_prefix('/').and_then(percent_decode).unwrap_or_default();
    let ink = request.uri().query().and_then(|q| q.split('&').find_map(|kv| kv.strip_prefix("ink="))).map(|hex| format!("#{hex}"));
    engine(app).ask(Request::GetIconImage { icon, ink }, move |outcome| {
        let image = outcome.and_then(|v| serde_json::from_value::<IconImage>(v).map_err(|e| e.to_string()));
        // The page reads an icon's border pixels (iconBackdrop.js), so it must be CORS-readable.
        let response = Response::builder().header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*");
        let response = match image.and_then(|i| Ok((base64_decode(&i.base64)?, i))) {
            Ok((bytes, image)) => response
                .header(header::CONTENT_TYPE, image.mime)
                .header(header::CACHE_CONTROL, if image.forever { "public, max-age=31536000, immutable" } else { "no-cache" })
                .body(bytes),
            Err(e) => response.status(StatusCode::NOT_FOUND).header(header::CONTENT_TYPE, "text/plain; charset=utf-8").body(e.into_bytes()),
        };
        respond(response.unwrap_or_default());
    });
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

/// The config window, created on first open. Closing it ends this process, and a plugin's page with it.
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
        tauri::WindowEvent::Destroyed => app_c.exit(0),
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
    let _ = engine(app).tell(&ToEngine::Shown);
}

// ── Start ───────────────────────────────────────────────────────────────────

pub fn run() {
    let Some((engine, from)) = client::connect() else {
        eprintln!("NerveDeck starts its window by itself: run it without --window");
        std::process::exit(2);
    };
    let _ = log::set_boxed_logger(Box::new(client::Logger(engine.clone())));
    log::set_max_level(log::LevelFilter::Debug);
    nervedeck_host::install_panic_hook();
    #[cfg(target_os = "linux")]
    linux_window::prepare_environment();
    // A few threads are enough, instead of one per CPU thread. Before anything touches Tauri's own.
    tauri::async_runtime::set(nervedeck_host::runtime().clone());

    tauri::Builder::default()
        // Windows: tao would ask for raw keyboard and mouse input while its window is focused, for events we
        // never use, and that can keep the engine's keyboard hook from being called.
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .on_window_event(|_window, _event| {
            // Linux: a closed window must also end its WebKit web process.
            #[cfg(target_os = "linux")]
            linux_window::on_window_event(_window, _event);
        })
        .register_asynchronous_uri_scheme_protocol("nervedeck-icon", |ctx, request, responder| {
            on_icon(ctx.app_handle(), &request, move |response| responder.respond(response));
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(engine)
        .invoke_handler(on_invoke)
        .setup(move |app| {
            show_main_window(app.handle());
            log::info!("The window is open");
            let app = app.handle().clone();
            std::thread::Builder::new().name("nervedeck-engine".into()).spawn(move || {
                engine_says(&app, from);
            })?;
            Ok(())
        })
        .build(crate::context())
        .expect("the window could not start")
        .run(|_app, _event| {
            // Opened again from Finder or the Dock: macOS may tell either of our processes.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main_window(_app);
            }
        });
}

/// Listen until the engine is gone, and then go too.
fn engine_says(app: &AppHandle, from: impl std::io::Read) {
    engine(app).listen(from, |message| hear(app, message));
    app.exit(0);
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
