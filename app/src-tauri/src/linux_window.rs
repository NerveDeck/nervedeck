//! Linux window handling.
//!
//! Wayland doesn't let a client place its own windows or read the global
//! pointer, and tiling compositors tile every new toplevel, so an overlay that
//! opens under the cursor can't be a native Wayland window. NerveDeck's
//! webviews therefore run through XWayland (`GDK_BACKEND=x11`, set in
//! [`prepare_environment`] unless the user chose a backend), and the overlay is
//! an **override-redirect** X window: the window manager never manages it, so
//! it appears exactly where it's put, isn't tiled, decorated or listed in a
//! taskbar, and never takes focus — the Linux counterpart of the macOS
//! non-activating panel. Pointer input reaches it normally.
//!
//! With `overlay.stealFocus` a second, invisible window takes the focus instead
//! (see [`take_focus`]): the overlay itself can't, the WM doesn't manage it.

use tauri::Manager;

/// Called first thing in `run()`, before GTK starts.
pub fn prepare_environment() {
    limit_web_process_arenas();
    let native_wayland = std::env::var_os("NERVEDECK_WAYLAND").is_some_and(|v| v == "1");
    if std::env::var_os("GDK_BACKEND").is_none() && !native_wayland && std::env::var_os("DISPLAY").is_some() {
        // SAFETY: single-threaded at this point (before the Tauri runtime).
        unsafe {
            std::env::set_var("GDK_BACKEND", "x11");
            // Children (launched apps, plugins) get the user's own value back.
            std::env::set_var("NERVEDECK_FORCED_GDK_BACKEND", "1");
        }
    }
    // WebKitGTK's DMA-BUF renderer hands frames over in GBM buffers, which
    // fails on NVIDIA under XWayland ("Failed to create GBM buffer": black
    // windows). Turning the renderer off isn't the answer either: the legacy
    // path drops tiles of the transparent overlay while it repaints (rectangles of
    // it flicker out on hover; seen on KDE + NVIDIA). On NVIDIA, keep the
    // renderer and have it share frames through shared memory. Only there: the
    // overlay covers the whole work area, and shared memory copies every frame of
    // it through the CPU (about 33 MB a frame at 4K), where AMD and Intel hand
    // the GPU buffer over as is. A user-set WEBKIT_DISABLE_DMABUF_RENDERER still wins.
    if std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none()
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && nvidia_driver_loaded()
    {
        unsafe {
            std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1");
            std::env::set_var("NERVEDECK_FORCED_WEBKIT_SHM", "1");
        }
    }
}

/// glibc gives every thread that allocates its own malloc arena and keeps what it frees. The
/// overlay's web process gains ~25 threads while the overlay is used and grew by ~4 MB per open,
/// mostly in those arenas (measured on KDE + NVIDIA: 20 opens, +110 MB; with two arenas,
/// +30 MB). The web processes inherit this from the app; launched apps get the user's own
/// environment back (`nervedeck_core::linux::command`).
fn limit_web_process_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: single-threaded at this point (before the Tauri runtime).
        unsafe {
            std::env::set_var("MALLOC_ARENA_MAX", "2");
            std::env::set_var("NERVEDECK_FORCED_MALLOC_ARENA", "1");
        }
    }
}

/// NVIDIA's proprietary driver is loaded (hybrid laptops included: the safe side).
fn nvidia_driver_loaded() -> bool {
    std::path::Path::new("/sys/module/nvidia").exists() || std::path::Path::new("/proc/driver/nvidia/version").exists()
}

/// Whether the AppIndicator library the tray needs can be loaded. Tauri
/// loads it on first use and aborts when it's missing, and plenty of desktops
/// (minimal installs, tiling compositors) don't ship it.
pub fn tray_available() -> bool {
    const LIBS: [&std::ffi::CStr; 4] = [
        c"libayatana-appindicator3.so.1",
        c"libappindicator3.so.1",
        c"libayatana-appindicator3.so",
        c"libappindicator3.so",
    ];
    let found = LIBS.iter().any(|lib| {
        let h = unsafe { libc::dlopen(lib.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        if h.is_null() {
            return false;
        }
        unsafe { libc::dlclose(h) };
        true
    });
    if !found {
        log::warn!(
            "No tray icon: libayatana-appindicator3 isn't installed. NerveDeck keeps running without one; \
             launch it again to show the config window"
        );
    }
    found
}

/// Turn the (still hidden) overlay window into an override-redirect popup.
/// GTK applies it when the window is next mapped. Must run on the main thread.
pub fn make_overlay_window(win: &tauri::WebviewWindow) {
    let w = win.clone();
    let _ = win.run_on_main_thread(move || {
        use gtk::prelude::*;
        let Ok(gtk_win) = w.gtk_window() else { return };
        gtk_win.set_type_hint(gtk::gdk::WindowTypeHint::PopupMenu);
        gtk_win.set_accept_focus(false);
        gtk_win.set_focus_on_map(false);
        gtk_win.set_keep_above(true);
        gtk_win.set_skip_taskbar_hint(true);
        gtk_win.set_skip_pager_hint(true);
        // Override-redirect needs the X window to exist but not be mapped yet.
        gtk_win.realize();
        if let Some(gdk_win) = gtk_win.window() {
            if gdk_win.display().type_().name() == "GdkX11Display" {
                gdk_win.set_override_redirect(true);
            } else {
                log::warn!(
                    "overlay window is a native Wayland window: it can't be placed under the pointer \
                     (unset NERVEDECK_WAYLAND / GDK_BACKEND to use XWayland)"
                );
            }
        }
    });
}

/// Show without taking focus. Override-redirect windows aren't raised by the
/// WM, so raise it ourselves.
pub fn show_overlay_window(win: &tauri::WebviewWindow) {
    let _ = win.show();
    let w = win.clone();
    let _ = win.run_on_main_thread(move || {
        use gtk::prelude::*;
        if let Some(gdk_win) = w.gtk_window().ok().and_then(|g| g.window()) {
            gdk_win.raise();
        }
    });
}

// ── Focus catcher (`overlay.stealFocus`) ───────────────────────────────────────

thread_local! {
    /// Main thread only.
    static FOCUS_CATCHER: std::cell::RefCell<Option<gtk::Window>> = const { std::cell::RefCell::new(None) };
}

/// Run `f` on the main thread and wait for it (inline when already there).
fn on_main_thread(app: &tauri::AppHandle, f: impl FnOnce() + Send + 'static) {
    let (tx, rx) = std::sync::mpsc::channel();
    let sent = app.run_on_main_thread(move || {
        f();
        let _ = tx.send(());
    });
    if sent.is_ok() {
        let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
    }
}

/// Take keyboard focus from the app under the overlay, at (x, y) in X pixels.
///
/// A game that captures the mouse (pointer lock, hidden cursor) keeps it for as
/// long as its window is the active one, so the overlay on top never sees the
/// pointer. The override-redirect overlay can't be activated, so a 1x1 transparent
/// managed window is: the game then lets go of the pointer, and it lands on the
/// overlay above. Hiding the window ([`release_focus`]) hands focus back, as the
/// WM activates the window that had it before.
///
/// Dialog type: KWin doesn't activate a lone utility window, and tiling WMs
/// float dialogs and fixed-size windows instead of tiling them.
///
/// Returns false when there is nothing to activate (a native Wayland GDK).
pub fn take_focus(app: &tauri::AppHandle, x: i32, y: i32) -> bool {
    let (tx, rx) = std::sync::mpsc::channel();
    let app2 = app.clone();
    on_main_thread(app, move || {
        use gtk::prelude::*;
        let win = FOCUS_CATCHER.with(|c| {
            c.borrow_mut()
                .get_or_insert_with(|| {
                    let w = gtk::Window::new(gtk::WindowType::Toplevel);
                    w.set_title("NerveDeck");
                    w.set_decorated(false);
                    w.set_resizable(false);
                    w.set_default_size(1, 1);
                    w.set_type_hint(gtk::gdk::WindowTypeHint::Dialog);
                    w.set_skip_taskbar_hint(true);
                    w.set_skip_pager_hint(true);
                    w.set_keep_above(true);
                    // Invisible: an ARGB window that paints nothing. (KWin ignores
                    // the opacity hint, which left a grey square on screen.)
                    if let Some(visual) = WidgetExt::screen(&w).and_then(|s| s.rgba_visual()) {
                        w.set_visual(Some(&visual));
                    }
                    w.set_app_paintable(true);
                    w.connect_draw(|_, _| gtk::glib::Propagation::Stop);
                    w.set_opacity(0.0);
                    // An empty GTK window is 200x200 otherwise.
                    w.set_size_request(1, 1);
                    w.resize(1, 1);
                    w.connect_focus_out_event(move |_, _| {
                        crate::engine::on_focus_lost(&app2);
                        gtk::glib::Propagation::Proceed
                    });
                    w.realize();
                    w
                })
                .clone()
        });
        let Some(x11_win) = win.window().and_then(|w| w.downcast::<gdkx11::X11Window>().ok()) else {
            let _ = tx.send(false);
            return;
        };
        win.move_(x, y);
        request_focus(&win, &x11_win);
        // The app underneath can still win the race: input it receives after
        // our timestamp was read makes the request the older one. Ask again.
        let tries = std::cell::Cell::new(0);
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(40), move || {
            tries.set(tries.get() + 1);
            if !win.is_visible() || win.is_active() || tries.get() > 5 {
                return gtk::glib::ControlFlow::Break;
            }
            request_focus(&win, &x11_win);
            gtk::glib::ControlFlow::Continue
        });
        let _ = tx.send(true);
    });
    rx.try_recv().unwrap_or(false)
}

/// After [`take_focus`]: wait until the catcher is the active window, then a
/// moment longer for the app that lost focus to release the pointer. Gives up
/// quickly, and stops waiting at all on a desktop that keeps refusing the focus.
pub fn wait_for_focus(app: &tauri::AppHandle) {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};
    static REFUSED: AtomicU32 = AtomicU32::new(0);
    if REFUSED.load(Ordering::Relaxed) >= 3 {
        return;
    }
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        let (tx, rx) = std::sync::mpsc::channel();
        on_main_thread(app, move || {
            use gtk::prelude::*;
            let active = FOCUS_CATCHER.with(|c| c.borrow().as_ref().is_some_and(|w| w.is_active()));
            let _ = tx.send(active);
        });
        if rx.try_recv().unwrap_or(false) {
            REFUSED.store(0, Ordering::Relaxed);
            // The app handles its focus-out on its next frame.
            std::thread::sleep(Duration::from_millis(50));
            return;
        }
        if Instant::now() >= deadline {
            REFUSED.fetch_add(1, Ordering::Relaxed);
            log::warn!("The overlay didn't get keyboard focus (refused by the window manager)");
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Show (or re-present) the focus catcher with a current timestamp. Without
/// one the WM's focus-stealing prevention sees a request older than the user's
/// last input in the active app, refuses it and flags the window instead.
/// GTK doesn't stamp a window it is only now mapping, so set it by hand.
fn request_focus(win: &gtk::Window, x11_win: &gdkx11::X11Window) {
    use gtk::prelude::*;
    let now = gdkx11::functions::x11_get_server_time(x11_win);
    x11_win.set_user_time(now);
    win.present_with_time(now);
    gtk::gdk::Display::default().inspect(|d| d.flush());
}

/// Hide the focus catcher; the WM re-activates the window it took focus from.
pub fn release_focus(app: &tauri::AppHandle) {
    on_main_thread(app, || {
        use gtk::prelude::*;
        FOCUS_CATCHER.with(|c| {
            if let Some(w) = c.borrow().as_ref() {
                w.hide();
            }
        });
        gtk::gdk::Display::default().inspect(|d| d.flush());
    });
}

/// (scale, work area (x, y, w, h), cursor (x, y)), all in physical pixels of
/// the X screen. The cursor comes from the compositor when it reports one
/// (Hyprland, accurate over native Wayland windows too), else from X.
pub fn work_area_under_cursor(app: &tauri::AppHandle) -> (f64, (i32, i32, i32, i32), (i32, i32)) {
    let cursor = nervedeck_core::linux::cursor_position()
        .map(|(x, y)| (x.round() as i32, y.round() as i32))
        .or_else(|| app.cursor_position().ok().map(|p| (p.x.round() as i32, p.y.round() as i32)))
        .unwrap_or((0, 0));
    let monitor = app
        .monitor_from_point(cursor.0 as f64, cursor.1 as f64)
        .ok()
        .flatten()
        .or_else(|| app.primary_monitor().ok().flatten())
        .or_else(|| app.available_monitors().ok().and_then(|m| m.into_iter().next()));
    let Some(m) = monitor else {
        return (1.0, (0, 0, 1920, 1080), cursor);
    };
    let scale = m.scale_factor();
    let area = m.work_area();
    let (mut x, mut y, w, h) = (area.position.x, area.position.y, area.size.width as i32, area.size.height as i32);
    // Some setups report an empty work area (no _NET_WORKAREA); use the monitor.
    let (w, h) = if w <= 0 || h <= 0 {
        x = m.position().x;
        y = m.position().y;
        (m.size().width as i32, m.size().height as i32)
    } else {
        (w, h)
    };
    // A cursor outside every monitor (stale XWayland pointer) opens the overlay mid-screen.
    let cursor = if cursor.0 < x || cursor.1 < y || cursor.0 >= x + w || cursor.1 >= y + h {
        (x + w / 2, y + h / 2)
    } else {
        cursor
    };
    (scale, (x, y, w, h), cursor)
}

/// App-wide window events: closing a webview window goes through
/// [`destroy_webview_window`] so its web process ends with it.
pub fn on_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
        if let Some(win) = window.app_handle().get_webview_window(window.label()) {
            api.prevent_close();
            destroy_webview_window(&win);
        }
    }
}

/// Destroy a webview window and end its WebKit web process.
///
/// Destroying the window alone leaves the `WebKitWebView` referenced (wry and
/// tauri keep handles to it), and WebKit only ends a page's process when its
/// view is finalized, so every closed config window left ~150 MB behind.
/// Terminating the process first frees it whatever still holds the view.
pub fn destroy_webview_window(win: &tauri::WebviewWindow) {
    let w = win.clone();
    let queued = win.with_webview(move |webview| {
        use webkit2gtk::WebViewExt;
        webview.inner().terminate_web_process();
        let _ = w.destroy();
    });
    if queued.is_err() {
        let _ = win.destroy();
    }
}

/// Bring the config window forward. Compositors ignore focus requests from
/// apps that don't already have focus, so ask Hyprland directly when it runs.
pub fn raise_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.set_focus();
        if let Ok(title) = win.title() {
            let _ = nervedeck_core::linux::hyprctl(&format!("dispatch focuswindow title:^{}$", regex_escape(&title)));
        }
    }
}

fn regex_escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| if "\\.+*?()|[]{}^$".contains(c) { vec!['\\', c] } else { vec![c] })
        .collect()
}
