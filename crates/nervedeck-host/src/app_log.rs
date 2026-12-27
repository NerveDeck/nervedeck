//! App logging: env_logger formats every record; this module decides where it goes.
//!
//! - **One file per local day**, `logs/nervedeck-YYYY-MM-DD.log`, switched at midnight while the
//!   app runs; files older than `KEEP_DAYS` are deleted. Dev builds also write to stderr.
//! - **Debug lines only in Developer mode** (Settings → Developer options): off they are neither
//!   printed nor stored, so a normal user's log stays small; on, a reproduction can be shared
//!   with everything in it. `RUST_LOG` overrides this.
//! - **UI console output** comes in through `log_ui` (target `ui`), so one file tells both halves.
//! - In Developer mode our own warnings, and errors of any library (including WebView2 ones such as "access denied"),
//!   are also sent to the window (`Event::AppLog`), which shows them. UI records are not: the window already knows
//!   about them.

use nervedeck_api::Event;
use std::cell::Cell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use crate::host::Host;

/// How many days of log files are kept.
const KEEP_DAYS: usize = 14;
/// The most of today's file the Logs screen loads (the tail; the file itself is never cut).
const READ_TAIL: u64 = 1024 * 1024;
const PREFIX: &str = "nervedeck-";
const SUFFIX: &str = ".log";

static DEBUG: AtomicBool = AtomicBool::new(false);
/// `RUST_LOG` was set: its filter decides, the Developer-mode gate stays out of it.
static ENV_OVERRIDE: AtomicBool = AtomicBool::new(false);
static CEILING: OnceLock<log::LevelFilter> = OnceLock::new();

static APP: OnceLock<Host> = OnceLock::new();
static LAST: Mutex<Option<(String, Instant)>> = Mutex::new(None);

thread_local! { static IN_LOG: Cell<bool> = const { Cell::new(false) }; }

/// Start forwarding once the app exists; earlier records are only in the log file.
pub fn attach(app: Host) {
    let _ = APP.set(app);
}

/// `builder` must already allow debug for our crates; `set_debug` decides whether it is used.
pub fn install(mut builder: env_logger::Builder, env_override: bool) -> Result<(), log::SetLoggerError> {
    let inner = builder.build();
    ENV_OVERRIDE.store(env_override, Ordering::Relaxed);
    let _ = CEILING.set(inner.filter());
    set_debug(DEBUG.load(Ordering::Relaxed));
    log::set_boxed_logger(Box::new(Forward(inner)))
}

/// Developer mode on or off. Cheap: `log` skips the formatting of anything above the max level.
pub fn set_debug(on: bool) {
    DEBUG.store(on, Ordering::Relaxed);
    let ceiling = CEILING.get().copied().unwrap_or(log::LevelFilter::Info);
    let level = if on || ENV_OVERRIDE.load(Ordering::Relaxed) { ceiling } else { ceiling.min(log::LevelFilter::Info) };
    log::set_max_level(level);
}

pub fn debug_on() -> bool {
    DEBUG.load(Ordering::Relaxed)
}

/// Follow `developer_mode` in a settings document.
pub fn apply_settings(v: &serde_json::Value) {
    let on = v["developer_mode"].as_bool() == Some(true);
    if on != debug_on() {
        set_debug(on);
        log::info!("Debug logging {}", if on { "on (Developer mode)" } else { "off" });
    }
}

// ── The daily file ──────────────────────────────────────────────────────────

fn day_file(dir: &Path, day: &str) -> PathBuf {
    dir.join(format!("{PREFIX}{day}{SUFFIX}"))
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Delete day files beyond `KEEP_DAYS` (names sort by date) and the single files older
/// versions wrote (`nervedeck.log`, `nervedeck.old.log`).
fn prune(dir: &Path) {
    let _ = std::fs::remove_file(dir.join("nervedeck.log"));
    let _ = std::fs::remove_file(dir.join("nervedeck.old.log"));
    let mut days: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX))
        .collect();
    days.sort();
    let excess = days.len().saturating_sub(KEEP_DAYS);
    for name in days.into_iter().take(excess) {
        let _ = std::fs::remove_file(dir.join(name));
    }
}

/// The writer env_logger pipes into: opens the day's file on first use and again after midnight.
pub struct DailyFile {
    dir: PathBuf,
    open: Option<(String, std::fs::File)>,
}

impl DailyFile {
    pub fn new(dir: PathBuf) -> Self {
        prune(&dir);
        DailyFile { dir, open: None }
    }

    fn file(&mut self) -> std::io::Result<&mut std::fs::File> {
        let day = today();
        if self.open.as_ref().map(|(d, _)| d != &day).unwrap_or(true) {
            let rolled = self.open.is_some();
            let file = std::fs::OpenOptions::new().create(true).append(true).open(day_file(&self.dir, &day))?;
            if rolled {
                prune(&self.dir);
            }
            self.open = Some((day, file));
        }
        Ok(&mut self.open.as_mut().unwrap().1)
    }
}

impl Write for DailyFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if cfg!(debug_assertions) {
            let _ = std::io::stderr().write_all(buf);
        }
        // A full disk or a vanished folder must not take the app down: drop the line.
        match self.file().and_then(|f| f.write_all(buf)) {
            Ok(()) | Err(_) => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self.open.as_mut() {
            Some((_, f)) => f.flush(),
            None => Ok(()),
        }
    }
}

struct Forward(env_logger::Logger);

impl Forward {
    fn wanted(&self, level: log::Level) -> bool {
        level < log::Level::Debug || debug_on() || ENV_OVERRIDE.load(Ordering::Relaxed)
    }
}

/// How a record is shown in the window, if it is. Libraries warn of much that is as it should be, zbus of every desktop
/// service that isn't there. To wgpu a graphics driver it can't use is an error, though the window has found another.
fn notice(level: log::Level, target: &str) -> Option<&'static str> {
    match level {
        log::Level::Error if target != "ui" && !target.starts_with("wgpu") => Some("error"),
        log::Level::Warn if target.starts_with("nervedeck") => Some("warning"),
        _ => None,
    }
}

impl log::Log for Forward {
    fn enabled(&self, m: &log::Metadata) -> bool {
        self.0.enabled(m) && self.wanted(m.level())
    }

    fn log(&self, record: &log::Record) {
        if !self.wanted(record.level()) {
            return;
        }
        self.0.log(record);
        // Log lines are for us, not for the user: they reach the notification drawer only while
        // Developer options is on. What the user must know is said by the view that failed.
        let Some(level) = notice(record.level(), record.target()).filter(|_| debug_on() && self.0.matches(record)) else { return };
        let Some(app) = APP.get() else { return };
        // Emitting can itself log; never recurse.
        if IN_LOG.with(|f| f.replace(true)) {
            return;
        }
        let mut message = format!("{}: {}", record.target(), record.args());
        message.truncate(message.floor_char_boundary(500));
        // Repeating errors (WebView2 floods) would bury everything else.
        let repeat = {
            let mut last = LAST.lock().unwrap();
            let repeat = matches!(&*last, Some((m, t)) if *m == message && t.elapsed() < Duration::from_secs(30));
            if !repeat {
                *last = Some((message.clone(), Instant::now()));
            }
            repeat
        };
        if !repeat {
            app.to_window(Event::AppLog { level: level.into(), message });
        }
        IN_LOG.with(|f| f.set(false));
    }

    fn flush(&self) {
        self.0.flush()
    }
}

// ── Commands ────────────────────────────────────────────────────────────────

/// A line from a webview's console (or an uncaught error there), written next to the Rust ones.
pub fn log_ui(level: String, message: String) {
    let level = match level.as_str() {
        "error" => log::Level::Error,
        "warn" => log::Level::Warn,
        "debug" => log::Level::Debug,
        _ => log::Level::Info,
    };
    let mut message = message;
    message.truncate(message.floor_char_boundary(4000));
    log::log!(target: "ui", level, "{message}");
}

#[derive(serde::Serialize)]
pub struct AppLog {
    path: String,
    /// The end of today's file, from a whole line.
    pub text: String,
    /// The file is longer than what `text` holds.
    truncated: bool,
    debug: bool,
}

/// Today's log for the Logs screen.
pub fn read_app_log() -> Result<AppLog, String> {
    use std::io::{Read, Seek, SeekFrom};
    log::logger().flush();
    let path = day_file(&nervedeck_core::config::logs_dir().map_err(|e| e.to_string())?, &today());
    let debug = debug_on();
    let Ok(mut file) = std::fs::File::open(&path) else {
        return Ok(AppLog { path: path.display().to_string(), text: String::new(), truncated: false, debug });
    };
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let start = len.saturating_sub(READ_TAIL);
    file.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if start > 0 {
        if let Some(nl) = text.find('\n') {
            text.drain(..=nl);
        }
    }
    Ok(AppLog { path: path.display().to_string(), text, truncated: start > 0, debug })
}

fn todays_file() -> Result<PathBuf, String> {
    log::logger().flush();
    let file = day_file(&nervedeck_core::config::logs_dir().map_err(|e| e.to_string())?, &today());
    if file.exists() { Ok(file) } else { Err("There is no log for today yet.".into()) }
}

/// The name to suggest for a copy of today's log.
pub fn app_log_file_name() -> Result<String, String> {
    Ok(todays_file()?.file_name().unwrap_or_default().to_string_lossy().into_owned())
}

/// Copy today's log (to send with a bug report). Returns the path written.
pub fn save_app_log(dest: PathBuf) -> Result<String, String> {
    let src = todays_file()?;
    crate::blocking(|| std::fs::copy(src, &dest)).map_err(|e| format!("couldn't write {}: {e}", dest.display()))?;
    Ok(dest.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_library_is_only_heard_when_something_fails() {
        use log::Level::{Error, Info, Warn};
        assert_eq!([notice(Error, "zbus::proxy"), notice(Warn, "zbus::proxy"), notice(Error, "wgpu_hal::vulkan::instance")], [Some("error"), None, None]);
        assert_eq!([notice(Error, "nervedeck_host::plugins"), notice(Warn, "nervedeck_core::plugin"), notice(Info, "nervedeck_host")], [Some("error"), Some("warning"), None]);
        assert_eq!([notice(Error, "ui"), notice(Warn, "ui")], [None, None], "the window has said it already");
    }

    #[test]
    fn prune_keeps_the_newest_days_and_drops_old_single_files() {
        let dir = std::env::temp_dir().join(format!("nervedeck-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for d in 1..=20 {
            std::fs::write(day_file(&dir, &format!("2026-11-{d:02}")), "x").unwrap();
        }
        std::fs::write(dir.join("nervedeck.log"), "old").unwrap();
        std::fs::write(dir.join("notes.txt"), "mine").unwrap();
        prune(&dir);
        assert!(!dir.join("nervedeck.log").exists());
        assert!(dir.join("notes.txt").exists());
        assert!(!day_file(&dir, "2026-11-06").exists());
        assert!(day_file(&dir, "2026-11-07").exists());
        assert!(day_file(&dir, "2026-11-20").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
