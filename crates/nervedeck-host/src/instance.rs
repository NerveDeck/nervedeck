//! Linux: one app per data folder, and how other starts of it reach the one that runs.
//!
//! The app that runs holds a lock on `app.lock` in its data folder, which ends with the process however that
//! ends, and listens on a private socket. A second start asks it to show its window. `nervedeck-app --overlay`
//! (toggle), `--overlay-down` / `--overlay-up` (hold: press and release) and `--overlay-close`, optionally with
//! `--profile=<id>`, are for a compositor's or desktop's keybinding: they send their command and exit, so a
//! binding reacts at once. The compositor owns the key, so it's swallowed (the evdev backend can't do that) and
//! no `input` group is needed. Hyprland:
//!
//! ```text
//! bind  = SUPER, Space, exec, nervedeck-app --overlay-down
//! bindr = SUPER, Space, exec, nervedeck-app --overlay-up
//! ```

use std::fs::{File, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::host::Host;

/// How long the app that runs may take to answer. It may have started just now itself.
const PATIENCE: Duration = Duration::from_secs(10);
const OK: &str = "ok\n";

/// Being the one app of a data folder, as long as this lives.
pub struct Instance {
    _lock: File,
    listener: Option<UnixListener>,
}

/// Become the one app. When there is one already, send it `ask` (nothing: leave it alone) and return `None`.
pub fn claim(ask: Option<&str>) -> Result<Option<Instance>, String> {
    let folder = nervedeck_core::config::config_dir().map_err(|e| format!("{e:#}"))?;
    claim_in(&folder.join("app.lock"), &socket_path(), ask, PATIENCE)
}

fn socket_path() -> PathBuf {
    nervedeck_core::config::socket_dir().join("app.sock")
}

fn claim_in(lock: &Path, socket: &Path, ask: Option<&str>, patience: Duration) -> Result<Option<Instance>, String> {
    let file = File::options().create(true).truncate(false).write(true).open(lock).map_err(|e| format!("{}: {e}", lock.display()))?;
    let end = Instant::now() + patience;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(Instance { _lock: file, listener: listen(socket) })),
            Err(TryLockError::Error(e)) => return Err(format!("{} can't be locked: {e}", lock.display())),
            Err(TryLockError::WouldBlock) => {}
        }
        let Some(line) = ask else { return Ok(None) };
        // No answer: it is on its way out, and then this start is the one that stays.
        if said(socket, line, patience).is_ok_and(|answer| answer == OK) {
            return Ok(None);
        }
        if Instant::now() > end {
            return Err("NerveDeck is running already, but it doesn't answer".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn listen(path: &Path) -> Option<UnixListener> {
    if let Some(dir) = path.parent() {
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    }
    // Left by a run that crashed: we have the lock.
    let _ = std::fs::remove_file(path);
    UnixListener::bind(path).map_err(|e| eprintln!("NerveDeck can't be reached by other starts of it: {}: {e}", path.display())).ok()
}

fn said(socket: &Path, line: &str, patience: Duration) -> std::io::Result<String> {
    let mut to = UnixStream::connect(socket)?;
    to.set_read_timeout(Some(patience))?;
    writeln!(to, "{line}")?;
    let mut answer = String::new();
    to.read_to_string(&mut answer)?;
    Ok(answer)
}

impl Instance {
    /// Answer other starts, for as long as the process lives. What they said since the claim is still there.
    pub fn serve(&mut self, app: &Host) {
        let Some(listener) = self.listener.take() else { return };
        let app = app.clone();
        log::info!("Overlay commands on {} (nervedeck-app --overlay)", socket_path().display());
        let thread = std::thread::Builder::new().name("nervedeck-instance".into());
        let _ = thread.spawn(move || listener.incoming().flatten().for_each(|conn| hear(&conn, |line| obey(&app, line))));
    }
}

/// One after the other: a release must not overtake its press.
fn hear(conn: &UnixStream, obey: impl FnOnce(&str) -> bool) {
    // One that says nothing must not hold up the next.
    let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
    let mut line = String::new();
    if BufReader::new(conn).read_line(&mut line).is_ok() && obey(line.trim_end()) {
        let _ = { conn }.write_all(OK.as_bytes());
    }
}

/// `false`: not any more.
fn obey(app: &Host, line: &str) -> bool {
    let (verb, about) = line.split_once(' ').unwrap_or((line, ""));
    let about = Some(about).filter(|a| !a.is_empty());
    match verb {
        "show" => return app.show_window(about),
        // For scripts/e2e, which has no update to install.
        #[cfg(debug_assertions)]
        "restart" => app.shell().restart(),
        _ => crate::menu::external(app, verb, about.map(str::to_owned)),
    }
    true
}

/// The command a `--overlay*` invocation asks for: (verb, profile id).
fn parse_args(args: &[String]) -> Option<(&'static str, Option<String>)> {
    let verb = args.iter().find_map(|a| match a.as_str() {
        "--overlay" | "--overlay-toggle" => Some("toggle"),
        "--overlay-down" => Some("down"),
        "--overlay-up" => Some("up"),
        "--overlay-close" => Some("close"),
        _ => None,
    })?;
    let profile = args.iter().find_map(|a| a.strip_prefix("--profile=")).map(str::to_owned).filter(|p| !p.is_empty());
    Some((verb, profile))
}

/// Client side, called first in `main`: `Some(exit code)` when this process
/// was started as an overlay command and should exit now.
pub fn forward_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let (verb, profile) = parse_args(&args)?;
    let line = format!("{verb} {}\n", profile.unwrap_or_default());
    match UnixStream::connect(socket_path()).and_then(|mut s| s.write_all(line.as_bytes())) {
        Ok(()) => Some(0),
        Err(e) => {
            eprintln!("NerveDeck isn't running: {e}");
            Some(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn overlay_flags_parse() {
        assert_eq!(parse_args(&args(&["nervedeck-app"])), None);
        assert_eq!(parse_args(&args(&["nervedeck-app", "--overlay"])), Some(("toggle", None)));
        assert_eq!(
            parse_args(&args(&["nervedeck-app", "--overlay-down", "--profile=quick-actions"])),
            Some(("down", Some("quick-actions".into())))
        );
    }

    #[test]
    fn a_second_start_asks_the_first_or_takes_its_place() {
        let dir = tempfile::tempdir().unwrap();
        let (lock, socket) = (dir.path().join("app.lock"), dir.path().join("run/app.sock"));
        let claim = |ask, ms| claim_in(&lock, &socket, ask, Duration::from_millis(ms));
        let mut first = claim(Some("show"), 1000).unwrap().expect("nobody else is there");
        assert!(claim(None, 1000).unwrap().is_none(), "a second login start has nothing to say");
        assert!(claim(Some("show"), 60).is_err(), "it runs, but doesn't answer yet");

        // It answers once it is ready, also those who asked before.
        let listener = first.listener.take().unwrap();
        std::thread::scope(|s| {
            let second = s.spawn(|| claim(Some("show token"), 5000).unwrap());
            let mut heard = Vec::new();
            while heard.last().is_none_or(|l| l != "show token") {
                hear(&listener.accept().unwrap().0, |line| {
                    heard.push(line.to_owned());
                    true
                });
            }
            assert!(second.join().unwrap().is_none());

            // On its way out it doesn't answer any more, and the next start becomes the app.
            let third = s.spawn(|| claim(Some("show"), 5000).unwrap());
            hear(&listener.accept().unwrap().0, |_| false);
            drop((first, listener));
            assert!(third.join().unwrap().is_some_and(|i| i.listener.is_some()), "with a socket of its own in place of the old one");
        });
    }
}
