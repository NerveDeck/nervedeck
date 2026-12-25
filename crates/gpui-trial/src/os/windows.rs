//! Windows: the tray needs a message loop on the thread that made it.

use crate::engine::{log, Event};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

fn pipe() -> String {
    format!(r"\\.\pipe\nervedeck-gpui-trial-{}", std::env::var("USERNAME").unwrap_or_default())
}

/// `false`: another one runs and was asked to show its window.
pub fn claim_single_instance(tx: Sender<Event>) -> bool {
    use tokio::net::windows::named_pipe::ServerOptions;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
    let first = rt.block_on(async { ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).create(pipe()) });
    let Ok(mut server) = first else {
        // This process was started by the user, so it may hand the right to take the focus on.
        unsafe { wm::AllowSetForegroundWindow(wm::ASFW_ANY) };
        let _ = std::fs::OpenOptions::new().write(true).open(pipe());
        return false;
    };
    std::thread::spawn(move || {
        rt.block_on(async move {
            while server.connect().await.is_ok() {
                let _ = tx.send(Event::Open { token: None, why: "second start" });
                match ServerOptions::new().reject_remote_clients(true).create(pipe()) {
                    Ok(next) => server = next,
                    Err(e) => return log(format!("second starts are no longer seen: {e}")),
                }
            }
        })
    });
    true
}

static MAIN: AtomicU32 = AtomicU32::new(0);

pub fn quit_loop() {
    // The loop may not have started yet: try until its thread has a message queue.
    while unsafe { wm::PostThreadMessageW(MAIN.load(Ordering::SeqCst), wm::WM_QUIT, 0, 0) } == 0 {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub fn main_loop(tx: Sender<Event>, on_quit: impl FnOnce()) {
    let _tray = shown_tray(tx);
    MAIN.store(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }, Ordering::SeqCst);
    unsafe {
        let mut m: wm::MSG = std::mem::zeroed();
        while wm::GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            wm::TranslateMessage(&m);
            wm::DispatchMessageW(&m);
        }
    }
    on_quit();
}

fn shown_tray(tx: Sender<Event>) -> Option<tray_icon::TrayIcon> {
    let tray = tray(tx);
    match &tray {
        Ok(_) => log("tray icon: shown"),
        Err(e) => log(format!("NO TRAY ICON: {e}")),
    }
    tray.ok()
}

fn tray(tx: Sender<Event>) -> anyhow::Result<tray_icon::TrayIcon> {
    include!("tray.rs")
}

pub fn describe() {}

pub fn prepare(_cmd: &mut Command, _token: Option<String>) {}

/// The user clicked on us, so we may let the window's process take the focus.
pub fn allow_focus(pid: u32) {
    unsafe { wm::AllowSetForegroundWindow(pid) };
}

pub fn raise(pid: u32) -> String {
    allow_focus(pid);
    let found = nervedeck_os::window::list().map(|l| l.into_iter().find(|w| w.pid == pid));
    match found {
        Ok(Some(w)) => nervedeck_os::window::focus(&w.id).map(|()| "asked Windows".into()).unwrap_or_else(|e| e.to_string()),
        Ok(None) => "Windows doesn't list it".into(),
        Err(e) => e.to_string(),
    }
}

pub fn memory(pid: u32) -> String {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ};
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, 0, pid);
        if p.is_null() {
            return "gone".into();
        }
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        let ok = GetProcessMemoryInfo(p, (&mut c as *mut PROCESS_MEMORY_COUNTERS_EX).cast::<PROCESS_MEMORY_COUNTERS>(), size);
        CloseHandle(p);
        if ok == 0 {
            return "unknown".into();
        }
        format!("{} MB private, {} MB in memory", c.PrivateUsage >> 20, c.WorkingSetSize >> 20)
    }
}

pub fn message(text: &str) {
    log(format!("MESSAGE to the user: {}", text.replace('\n', " ")));
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let (text, title) = (wide(text), wide(crate::NAME));
    std::thread::spawn(move || unsafe { wm::MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), wm::MB_ICONERROR | wm::MB_SETFOREGROUND) });
}

/// In the window: the pipe to the engine is ours alone. Nothing else can find it as stdout.
pub fn take_stdout() -> std::fs::File {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    unsafe {
        let own = GetStdHandle(STD_OUTPUT_HANDLE);
        SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE));
        std::fs::File::from_raw_handle(own.cast())
    }
}
