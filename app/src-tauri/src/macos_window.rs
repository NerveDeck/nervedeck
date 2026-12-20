//! macOS window plumbing for the overlay and the Dock icon.
//!
//! The overlay must never activate NerveDeck: if it did, the app the user was in
//! would lose focus and sendkeys/paste would land nowhere. A plain NSWindow
//! activates its app when clicked, so the overlay window is turned into a
//! **non-activating NSPanel** — the same thing Spotlight-style launchers do.
//! The window's class is swapped for a runtime NSPanel subclass that refuses
//! key/main status, then given the non-activating style, a level above the
//! Dock and full-screen apps, and every-Space collection behaviour.
//!
//! With `overlay.stealFocus` the panel does take key focus and activates NerveDeck
//! for as long as it is open (see [`take_focus`]), for apps that only let go
//! of the mouse when they are deactivated.
//!
//! All AppKit calls run on the main thread.

use objc2::ffi::object_setClass;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
use objc2::{class, msg_send, sel, MainThreadMarker};
use objc2_app_kit::NSScreen;
use objc2_foundation::NSPoint;
use std::sync::OnceLock;
use tauri::{AppHandle, WebviewWindow};

const NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL: usize = 1 << 7;
/// NSPopUpMenuWindowLevel: above the Dock and the menu bar.
const OVERLAY_LEVEL: isize = 101;
const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
const STATIONARY: usize = 1 << 4;
const IGNORES_CYCLE: usize = 1 << 6;
const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
const ANIMATION_BEHAVIOR_NONE: isize = 2;

extern "C-unwind" fn refuse(_this: &AnyObject, _sel: Sel) -> Bool {
    Bool::NO
}

/// Set while a focus-stealing overlay is open.
static PANEL_TAKES_KEY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C-unwind" fn can_become_key(_this: &AnyObject, _sel: Sel) -> Bool {
    Bool::new(PANEL_TAKES_KEY.load(std::sync::atomic::Ordering::SeqCst))
}

/// NSPanel subclass that never becomes main, and key only for [`take_focus`].
fn panel_class() -> &'static AnyClass {
    static CLASS: OnceLock<usize> = OnceLock::new();
    let ptr = *CLASS.get_or_init(|| {
        let mut builder = ClassBuilder::new(c"NerveDeckOverlayPanel", class!(NSPanel))
            .expect("NerveDeckOverlayPanel registered twice");
        unsafe {
            builder.add_method(sel!(canBecomeKeyWindow), can_become_key as extern "C-unwind" fn(_, _) -> _);
            builder.add_method(sel!(canBecomeMainWindow), refuse as extern "C-unwind" fn(_, _) -> _);
        }
        builder.register() as *const AnyClass as usize
    });
    unsafe { &*(ptr as *const AnyClass) }
}

fn ns_window(win: &WebviewWindow) -> Option<usize> {
    win.ns_window().ok().map(|p| p as usize)
}

/// Turn the freshly built overlay window into a non-activating overlay panel.
pub fn make_overlay_panel(win: &WebviewWindow) {
    let Some(ptr) = ns_window(win) else { return };
    let _ = win.run_on_main_thread(move || unsafe {
        let obj = ptr as *mut AnyObject;
        object_setClass(obj, panel_class());
        let mask: usize = msg_send![obj, styleMask];
        let _: () = msg_send![obj, setStyleMask: mask | NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL];
        // The style alone isn't always picked up after creation; this tells
        // the window server not to activate the app on clicks (macOS 13+).
        if msg_send![obj, respondsToSelector: sel!(_setPreventsActivation:)] {
            let _: () = msg_send![obj, _setPreventsActivation: Bool::YES];
        }
        let _: () = msg_send![obj, setFloatingPanel: Bool::YES];
        let _: () = msg_send![obj, setBecomesKeyOnlyIfNeeded: Bool::YES];
        // Panels hide when their app deactivates; NerveDeck is never active.
        let _: () = msg_send![obj, setHidesOnDeactivate: Bool::NO];
        let _: () = msg_send![obj, setWorksWhenModal: Bool::YES];
        let _: () = msg_send![obj, setAcceptsMouseMovedEvents: Bool::YES];
        let _: () = msg_send![obj, setLevel: OVERLAY_LEVEL];
        let behavior = CAN_JOIN_ALL_SPACES | STATIONARY | IGNORES_CYCLE | FULL_SCREEN_AUXILIARY;
        let _: () = msg_send![obj, setCollectionBehavior: behavior];
        let _: () = msg_send![obj, setAnimationBehavior: ANIMATION_BEHAVIOR_NONE];
        let _: () = msg_send![obj, setHasShadow: Bool::NO];
    });
}

/// Show the panel without activating NerveDeck or taking key focus.
pub fn show_overlay_panel(win: &WebviewWindow) {
    let Some(ptr) = ns_window(win) else {
        let _ = win.show();
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let ok = win.run_on_main_thread(move || unsafe {
        let _: () = msg_send![ptr as *mut AnyObject, orderFrontRegardless];
        let _ = tx.send(());
    });
    if ok.is_ok() {
        // Wait so the window is on screen before the page is told to draw.
        let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
    }
}

/// `overlay.stealFocus`: activate NerveDeck and make the panel key, so the app
/// underneath is deactivated and gives up a captured mouse.
pub fn take_focus(win: &WebviewWindow) {
    let Some(ptr) = ns_window(win) else { return };
    PANEL_TAKES_KEY.store(true, std::sync::atomic::Ordering::SeqCst);
    let _ = win.run_on_main_thread(move || unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, activateIgnoringOtherApps: Bool::YES];
        let _: () = msg_send![ptr as *mut AnyObject, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
    });
}

/// The panel lost key focus to another app: it goes back to refusing it.
pub fn stop_taking_key() {
    PANEL_TAKES_KEY.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Give activation back to the app with `pid`, which [`take_focus`] took it from.
pub fn release_focus(win: &WebviewWindow, pid: i32) {
    PANEL_TAKES_KEY.store(false, std::sync::atomic::Ordering::SeqCst);
    let (tx, rx) = std::sync::mpsc::channel();
    let sent = win.run_on_main_thread(move || unsafe {
        let prev: *mut AnyObject =
            msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
        if !prev.is_null() {
            let _: Bool = msg_send![prev, activateWithOptions: 0usize];
        }
        let _ = tx.send(());
    });
    if sent.is_ok() {
        let _ = rx.recv_timeout(std::time::Duration::from_millis(500));
    }
}

/// `(backing scale, work area (x, y, w, h), cursor (x, y))` for the screen
/// under the cursor, in points with a top-left origin at the primary screen
/// (Tauri's logical coordinates on macOS). The work area excludes the menu
/// bar and the Dock.
pub fn work_area_under_cursor(app: &AppHandle) -> (f64, (f64, f64, f64, f64), (f64, f64)) {
    let fallback = (1.0, (0.0, 0.0, 1440.0, 900.0), (720.0, 450.0));
    let (tx, rx) = std::sync::mpsc::channel();
    let sent = app.run_on_main_thread(move || {
        let _ = tx.send(work_area_on_main());
    });
    if sent.is_err() {
        return fallback;
    }
    rx.recv_timeout(std::time::Duration::from_millis(500))
        .ok()
        .flatten()
        .unwrap_or(fallback)
}

fn work_area_on_main() -> Option<(f64, (f64, f64, f64, f64), (f64, f64))> {
    let mtm = MainThreadMarker::new()?;
    let mouse: NSPoint = objc2_app_kit::NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let primary_h = screens.iter().next()?.frame().size.height;
    let contains = |s: &Retained<NSScreen>| {
        let f = s.frame();
        mouse.x >= f.origin.x
            && mouse.x < f.origin.x + f.size.width
            && mouse.y >= f.origin.y
            && mouse.y <= f.origin.y + f.size.height
    };
    let screen = screens.iter().find(contains).or_else(|| NSScreen::mainScreen(mtm))?;
    let v = screen.visibleFrame();
    // AppKit is bottom-left origin; flip against the primary screen.
    let top = primary_h - (v.origin.y + v.size.height);
    Some((
        screen.backingScaleFactor(),
        (v.origin.x, top, v.size.width, v.size.height),
        (mouse.x, primary_h - mouse.y),
    ))
}

/// Dock icon only while the config window is open; tray + overlay otherwise.
pub fn set_dock_visible(app: &AppHandle, visible: bool) {
    let policy = if visible {
        tauri::ActivationPolicy::Regular
    } else {
        tauri::ActivationPolicy::Accessory
    };
    let _ = app.set_activation_policy(policy);
}

/// Show and focus the config window (and the Dock icon with it).
pub fn show_main_window(app: &AppHandle) {
    set_dock_visible(app, true);
    if let Some(win) = crate::ensure_main_window(app) {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}
