//! Linux window handling of the config window. It runs through XWayland (`GDK_BACKEND=x11`, set in
//! [`prepare_environment`] unless the user chose a backend).

use tauri::Manager;

/// Called first thing in `run()`, before GTK starts.
pub fn prepare_environment() {
    limit_web_process_arenas();
    let native_wayland = std::env::var_os("NERVEDECK_WAYLAND").is_some_and(|v| v == "1");
    if std::env::var_os("GDK_BACKEND").is_none() && !native_wayland && std::env::var_os("DISPLAY").is_some() {
        // SAFETY: single-threaded at this point (before the Tauri runtime).
        unsafe {
            std::env::set_var("GDK_BACKEND", "x11");
        }
    }
    // WebKitGTK's DMA-BUF renderer hands frames over in GBM buffers, which
    // fails on NVIDIA under XWayland ("Failed to create GBM buffer": black
    // windows). Turning the renderer off isn't the answer either: the legacy
    // path drops tiles while it repaints (seen on KDE + NVIDIA). On NVIDIA, keep the
    // renderer and have it share frames through shared memory. Only there: that copies
    // every frame through the CPU, where AMD and Intel hand the GPU buffer over as is. A user-set WEBKIT_DISABLE_DMABUF_RENDERER still wins.
    if std::env::var_os("WEBKIT_DMABUF_RENDERER_FORCE_SHM").is_none()
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
        && nvidia_driver_loaded()
    {
        unsafe { std::env::set_var("WEBKIT_DMABUF_RENDERER_FORCE_SHM", "1") };
    }
}

/// glibc gives every thread that allocates its own malloc arena and keeps what it frees; a web
/// process has ~25 threads. The web processes inherit this.
fn limit_web_process_arenas() {
    if std::env::var_os("MALLOC_ARENA_MAX").is_none() {
        // SAFETY: single-threaded at this point (before the Tauri runtime).
        unsafe { std::env::set_var("MALLOC_ARENA_MAX", "2") };
    }
}

/// NVIDIA's proprietary driver is loaded (hybrid laptops included: the safe side).
fn nvidia_driver_loaded() -> bool {
    std::path::Path::new("/sys/module/nvidia").exists() || std::path::Path::new("/proc/driver/nvidia/version").exists()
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
