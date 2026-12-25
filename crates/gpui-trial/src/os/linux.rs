//! Linux: the tray is a StatusNotifierItem over D-Bus, so there is no main loop to run.

use crate::engine::{log, Event};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::sync::{Condvar, Mutex};

fn socket() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(Into::into).unwrap_or_else(std::env::temp_dir).join("nervedeck-gpui-trial.sock")
}

/// `false`: another one runs and was asked to show its window.
pub fn claim_single_instance(tx: Sender<Event>) -> bool {
    if let Ok(mut s) = UnixStream::connect(socket()) {
        // The desktop gave this start a token; the running engine needs it to come to the front.
        let _ = writeln!(s, "{}", std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default());
        return false;
    }
    let _ = std::fs::remove_file(socket());
    let Ok(listener) = UnixListener::bind(socket()) else { return true };
    std::thread::spawn(move || {
        for s in listener.incoming().flatten() {
            let mut line = String::new();
            let _ = BufReader::new(s).read_line(&mut line);
            let token = Some(line.trim().to_owned()).filter(|t| !t.is_empty());
            let _ = tx.send(Event::Open { token, why: "second start" });
        }
    });
    true
}

struct Tray(Sender<Event>);

impl Tray {
    fn open(&self, why: &'static str) {
        // KDE sends the token next to the click, not before it.
        let token = (0..20).find_map(|i| {
            if i > 0 {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            ksni::current_xdg_activation_token()
        });
        let _ = self.0.send(Event::Open { token, why });
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "nervedeck-gpui-trial".into()
    }
    fn title(&self) -> String {
        crate::NAME.into()
    }
    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        let (mut data, w, h) = crate::icon_rgba();
        data.chunks_exact_mut(4).for_each(|p| p.rotate_right(1)); // RGBA to ARGB
        vec![ksni::Icon { width: w as i32, height: h as i32, data }]
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        self.open("tray click");
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem { label: "Show window".into(), activate: Box::new(|t: &mut Self| t.open("tray menu")), ..Default::default() }.into(),
            StandardItem { label: "Quit".into(), activate: Box::new(|t: &mut Self| drop(t.0.send(Event::Quit))), ..Default::default() }.into(),
        ]
    }
}

static QUIT: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

pub fn quit_loop() {
    *QUIT.0.lock().unwrap() = true;
    QUIT.1.notify_all();
}

pub fn main_loop(tx: Sender<Event>, on_quit: impl FnOnce()) {
    use ksni::blocking::TrayMethods;
    let tray = Tray(tx).spawn();
    match &tray {
        Ok(_) => log("tray icon: shown"),
        Err(e) => log(format!("NO TRAY ICON: {e}")),
    }
    let mut quit = QUIT.0.lock().unwrap();
    while !*quit {
        quit = QUIT.1.wait(quit).unwrap();
    }
    on_quit();
    let _ = std::fs::remove_file(socket());
}

pub fn describe() {
    let v = |k: &str| std::env::var(k).unwrap_or_default();
    log(format!("session: {} {}, WAYLAND_DISPLAY={} DISPLAY={}", v("XDG_SESSION_TYPE"), v("XDG_CURRENT_DESKTOP"), v("WAYLAND_DISPLAY"), v("DISPLAY")));
}

/// Before the window process starts: it takes the token from its environment.
pub fn prepare(cmd: &mut Command, token: Option<String>) {
    match token {
        Some(t) => cmd.env("XDG_ACTIVATION_TOKEN", t),
        None => cmd.env_remove("XDG_ACTIVATION_TOKEN"),
    };
}

pub fn allow_focus(_pid: u32) {}

/// Bring the window of `pid` to the front. Wayland lets no app do that for itself without a recent
/// click in it, so the compositor is asked.
pub fn raise(pid: u32) -> String {
    let found = nervedeck_os::window::list().map(|l| l.into_iter().find(|w| w.pid == pid));
    match found {
        Ok(Some(w)) => nervedeck_os::window::focus(&w.id).map(|()| "asked the compositor".into()).unwrap_or_else(|e| e.to_string()),
        Ok(None) => "the compositor doesn't list it".into(),
        Err(e) => e.to_string(),
    }
}

pub fn memory(pid: u32) -> String {
    let Ok(s) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) else { return "gone".into() };
    let mb = |k: &str| s.lines().filter(|l| l.starts_with(k)).filter_map(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok()).sum::<f64>() / 1024.;
    format!("{:.0} MB private, {:.0} MB with its share of common libraries", mb("Private_"), mb("Pss:"))
}

/// Tell the user something while there is no window.
pub fn message(text: &str) {
    log(format!("MESSAGE to the user: {}", text.replace('\n', " ")));
    let shown = zbus::blocking::Connection::session().and_then(|c| {
        let (actions, hints): (Vec<&str>, std::collections::HashMap<&str, zbus::zvariant::Value>) = Default::default();
        let args = ("NerveDeck", 0u32, "dialog-error", crate::NAME, text, actions, hints, 0i32);
        c.call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify", &args)
    });
    if let Err(e) = shown {
        log(format!("the message could not be shown: {e}"));
    }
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
