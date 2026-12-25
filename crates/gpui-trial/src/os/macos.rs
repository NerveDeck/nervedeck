//! macOS: AppKit's loop on the main thread, for the tray, Finder ("reopen") and quitting. The engine
//! has no Dock icon; the window process brings its own.

use crate::engine::{log, Event};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate};
use objc2_foundation::{NSNotification, NSObject, NSObjectProtocol};
use std::cell::RefCell;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::sync::mpsc::Sender;

fn socket() -> std::path::PathBuf {
    std::env::temp_dir().join("nervedeck-gpui-trial.sock")
}

/// `false`: another one runs and was asked to show its window.
pub fn claim_single_instance(tx: Sender<Event>) -> bool {
    if let Ok(mut s) = UnixStream::connect(socket()) {
        let _ = s.write_all(b"\n");
        return false;
    }
    let _ = std::fs::remove_file(socket());
    let Ok(listener) = UnixListener::bind(socket()) else { return true };
    std::thread::spawn(move || {
        for _ in listener.incoming().flatten() {
            let _ = tx.send(Event::Open { token: None, why: "second start" });
        }
    });
    true
}

struct Ivars {
    tx: Sender<Event>,
    on_quit: RefCell<Option<Box<dyn FnOnce()>>>,
    tray: RefCell<Option<tray_icon::TrayIcon>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _n: &NSNotification) {
            match tray(self.ivars().tx.clone()) {
                Ok(t) => {
                    log("tray icon: shown");
                    *self.ivars().tray.borrow_mut() = Some(t);
                }
                Err(e) => log(format!("NO TRAY ICON: {e}")),
            }
        }

        /// The app was opened again from Finder or the Dock.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            let _ = self.ivars().tx.send(Event::Open { token: None, why: "opened from Finder" });
            false
        }

        #[unsafe(method(applicationWillTerminate:))]
        fn terminating(&self, _n: &NSNotification) {
            if let Some(f) = self.ivars().on_quit.borrow_mut().take() {
                f();
            }
        }
    }
);

pub fn main_loop(tx: Sender<Event>, on_quit: impl FnOnce() + 'static) {
    let mtm = MainThreadMarker::new().expect("the main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let ivars = Ivars { tx, on_quit: RefCell::new(Some(Box::new(on_quit))), tray: RefCell::new(None) };
    let this = Delegate::alloc(mtm).set_ivars(ivars);
    let delegate: Retained<Delegate> = unsafe { msg_send![super(this), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    app.run();
}

/// Ends the process through `applicationWillTerminate`, as logging out does.
pub fn quit_loop() {
    dispatch2::DispatchQueue::main().exec_async(|| {
        let _ = std::fs::remove_file(socket());
        NSApplication::sharedApplication(MainThreadMarker::new().expect("the main queue")).terminate(None);
    });
}

fn tray(tx: Sender<Event>) -> anyhow::Result<tray_icon::TrayIcon> {
    include!("tray.rs")
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

/// Allowed in System Settings, Privacy, Accessibility. Must be the same in both processes.
pub fn accessibility() -> bool {
    unsafe { AXIsProcessTrusted() }
}

pub fn describe() {
    log(format!("Accessibility permission, engine: {}", accessibility()));
}

pub fn prepare(_cmd: &mut Command, _token: Option<String>) {}

pub fn allow_focus(_pid: u32) {}

/// The window comes forward by itself when it is told to (`ToWindow::Raise`).
pub fn raise(_pid: u32) -> String {
    "asked the window".into()
}

pub fn memory(pid: u32) -> String {
    let mut info: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V4, (&mut info as *mut libc::rusage_info_v4).cast()) };
    if rc != 0 {
        return "gone".into();
    }
    format!("{} MB footprint, {} MB in memory", info.ri_phys_footprint >> 20, info.ri_resident_size >> 20)
}

pub fn message(text: &str) {
    log(format!("MESSAGE to the user: {}", text.replace('\n', " ")));
    let script = format!("display alert {:?} message {:?} as critical", crate::NAME, text);
    let _ = Command::new("/usr/bin/osascript").args(["-e", &script]).spawn();
}

/// In the window: the pipe to the engine is ours alone. Whatever else prints to stdout goes to stderr.
pub fn take_stdout() -> std::fs::File {
    let out = std::io::stdout().as_raw_fd();
    unsafe {
        let own = libc::fcntl(out, libc::F_DUPFD_CLOEXEC, 3);
        libc::dup2(std::io::stderr().as_raw_fd(), out);
        std::fs::File::from_raw_fd(own)
    }
}
