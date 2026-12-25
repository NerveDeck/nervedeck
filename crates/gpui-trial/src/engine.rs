//! The engine: always running, owns the tray and starts the window. It never loads GPUI.

use crate::ipc::{self, ToEngine, ToWindow};
use crate::os;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub enum Event {
    /// Show the window. `token`: Linux/Wayland, lets the new window take the focus.
    Open { token: Option<String>, why: &'static str },
    Quit,
    Said(u64, ToEngine),
    /// The window process ended.
    Gone(u64),
}

struct Win {
    run: u64,
    child: Child,
    pipe: ChildStdin,
    asked: Instant,
    painted: Option<Duration>,
    failure: Option<String>,
}

/// Next to the program (macOS: with the other apps' logs, since an app folder is sealed), else in the
/// temporary folder.
pub fn log_path() -> std::path::PathBuf {
    let name = "gpui-trial.log";
    let beside = if cfg!(target_os = "macos") {
        std::env::var_os("HOME").map(|h| std::path::Path::new(&h).join("Library/Logs").join(name))
    } else {
        std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join(name)))
    };
    beside
        .filter(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).is_ok())
        .unwrap_or_else(|| std::env::temp_dir().join(name))
}

pub fn log(line: impl AsRef<str>) {
    static OUT: OnceLock<(Instant, Mutex<Option<std::fs::File>>)> = OnceLock::new();
    let (start, file) = OUT.get_or_init(|| (Instant::now(), Mutex::new(std::fs::File::create(log_path()).ok())));
    let line = format!("{:9.3}  {}", start.elapsed().as_secs_f64(), line.as_ref());
    println!("{line}");
    if let Some(f) = file.lock().unwrap().as_mut() {
        let _ = writeln!(f, "{line}");
    }
}

/// A window that hasn't drawn anything by then counts as failed.
const PAINT_LIMIT: Duration = Duration::from_secs(15);

pub fn run(measure: Option<usize>) {
    let (tx, rx) = channel();
    if !os::claim_single_instance(tx.clone()) {
        println!("already running: asked it to show its window");
        return;
    }
    log(format!("{} on {} {}", crate::NAME, std::env::consts::OS, std::env::consts::ARCH));
    if let Ok(size) = std::env::current_exe().and_then(std::fs::metadata).map(|m| m.len()) {
        log(format!("program size: {:.1} MB, {}", size as f64 / 1e6, if cfg!(debug_assertions) { "debug" } else { "release" }));
    }
    os::describe();
    let engine = Engine { tx: tx.clone(), rx, win: None, runs: 0 };
    let worker = std::thread::spawn(move || {
        engine.work(measure);
        os::quit_loop();
    });
    // The main thread belongs to the system: tray clicks, and on macOS Finder and the Dock.
    os::main_loop(tx, || log("quit: this is where a downloaded update is applied"));
    let _ = worker.join();
}

struct Engine {
    tx: Sender<Event>,
    rx: Receiver<Event>,
    win: Option<Win>,
    runs: u64,
}

impl Engine {
    fn work(mut self, measure: Option<usize>) {
        std::thread::sleep(Duration::from_millis(500));
        log(format!("engine, before any window: {}", os::memory(std::process::id())));
        match measure {
            Some(n) => self.measure(n),
            None => {
                self.open(None, "start");
                while self.step(None) {}
            }
        }
        if let Some(mut w) = self.win.take() {
            let _ = ipc::write(&mut w.pipe, &ToWindow::Close);
            let _ = w.child.wait();
        }
    }

    /// Handle one event. `false`: quit.
    fn step(&mut self, until: Option<Instant>) -> bool {
        let limit = self.win.as_ref().filter(|w| w.painted.is_none() && w.failure.is_none()).map(|w| w.asked + PAINT_LIMIT);
        let next = match until.into_iter().chain(limit).min() {
            Some(t) => self.rx.recv_timeout(t.saturating_duration_since(Instant::now())),
            None => self.rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok(Event::Open { token, why }) => self.open(token, why),
            Ok(Event::Quit) => return false,
            Ok(Event::Said(run, m)) => self.said(run, m),
            Ok(Event::Gone(run)) => self.gone(run),
            Err(RecvTimeoutError::Disconnected) => return false,
            Err(RecvTimeoutError::Timeout) => {
                if limit.is_some_and(|t| t <= Instant::now()) {
                    let w = self.win.as_mut().expect("the limit comes from it");
                    w.failure = Some(format!("nothing was drawn within {} seconds", PAINT_LIMIT.as_secs()));
                    let _ = w.child.kill();
                }
            }
        }
        true
    }

    fn open(&mut self, token: Option<String>, why: &str) {
        if let Some(w) = self.win.as_mut() {
            let t = Instant::now();
            let how = os::raise(w.child.id());
            let _ = ipc::write(&mut w.pipe, &ToWindow::Raise);
            log(format!("{why}: window raised ({how}) in {} ms", t.elapsed().as_millis()));
            return;
        }
        log(format!("{why}: starting the window, activation token: {}", if token.is_some() { "yes" } else { "no" }));
        self.runs += 1;
        let (run, asked) = (self.runs, Instant::now());
        let mut cmd = Command::new(std::env::current_exe().expect("our own path"));
        cmd.arg("--window").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        os::prepare(&mut cmd, token);
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return os::message(&format!("The window could not be started: {e}")),
        };
        os::allow_focus(child.id());
        let (pipe, mut out, err) = (child.stdin.take().unwrap(), child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            loop {
                match ipc::read(&mut out) {
                    Ok(Some(m)) => drop(tx.send(Event::Said(run, m))),
                    Ok(None) => break,
                    Err(e) => {
                        log(format!("BROKEN PIPE FORMAT from the window: {e}"));
                        break;
                    }
                }
            }
            let _ = tx.send(Event::Gone(run));
        });
        std::thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                log(format!("  window: {line}"));
            }
        });
        self.win = Some(Win { run, child, pipe, asked, painted: None, failure: None });
    }

    fn said(&mut self, run: u64, m: ToEngine) {
        let Some(w) = self.win.as_mut().filter(|w| w.run == run) else { return };
        match m {
            ToEngine::Painted { about } => {
                let took = w.asked.elapsed();
                w.painted = Some(took);
                let note = format!("first frame after {} ms. {about}", took.as_millis());
                log(&note);
                let _ = ipc::write(&mut w.pipe, &ToWindow::Note(format!("Opened in {} ms. {about}\nLog: {}", took.as_millis(), log_path().display())));
            }
            ToEngine::Log(line) => log(format!("  window: {line}")),
            ToEngine::Failed(why) => w.failure = Some(why),
        }
    }

    fn gone(&mut self, run: u64) {
        if self.win.as_ref().is_none_or(|w| w.run != run) {
            return;
        }
        let mut w = self.win.take().unwrap();
        let status = w.child.wait().map(|s| s.to_string()).unwrap_or_else(|e| e.to_string());
        log(format!("window process ended ({status}). engine: {}", os::memory(std::process::id())));
        if w.painted.is_none() {
            let why = w.failure.unwrap_or_else(|| "the window process ended".into());
            log(format!("NO WINDOW: {why}"));
            os::message(&format!(
                "NerveDeck keeps running, but its window can't open.\n\nThis usually means the graphics driver is missing or too old.\n\nDetails: {why}"
            ));
        } else if let Some(why) = w.failure {
            log(format!("the window crashed: {why}. The tray icon opens a new one."));
        }
    }

    /// Runs until `done`, or `limit` has passed.
    fn wait(&mut self, limit: Duration, done: impl Fn(&Self) -> bool) -> bool {
        let end = Instant::now() + limit;
        while !done(self) {
            if Instant::now() >= end || !self.step(Some(end)) {
                return done(self);
            }
        }
        true
    }

    fn measure(&mut self, n: usize) {
        let (mut open, mut gone) = (vec![], vec![]);
        for _ in 0..n {
            self.open(None, "measure");
            if !self.wait(PAINT_LIMIT * 2, |e| e.win.as_ref().is_none_or(|w| w.painted.is_some())) || self.win.is_none() {
                log("measuring stopped: no window");
                return;
            }
            self.wait(Duration::from_millis(1500), |_| false);
            let w = self.win.as_mut().unwrap();
            open.push(w.painted.unwrap().as_millis());
            log(format!("window open: {}", os::memory(w.child.id())));
            let t = Instant::now();
            let _ = ipc::write(&mut w.pipe, &ToWindow::Close);
            self.wait(Duration::from_secs(10), |e| e.win.is_none());
            gone.push(t.elapsed().as_millis());
        }
        log(format!("RESULT open to first frame, ms: {open:?}"));
        log(format!("RESULT closing to process gone, ms: {gone:?}"));
        log(format!("RESULT engine after: {}", os::memory(std::process::id())));
    }
}
