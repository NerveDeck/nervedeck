//! Linux: open the overlay from a compositor/desktop keybinding.
//!
//! `nervedeck-app --overlay` (toggle), `--overlay-down` / `--overlay-up` (hold: press
//! and release) and `--overlay-close`, optionally with `--profile=<id>`, send a
//! one-line command to the running app over a Unix socket and exit before
//! any GTK/webview start-up, so a binding reacts at once. The compositor owns
//! the key, so it's swallowed (the evdev backend can't do that) and no
//! `input` group is needed. Hyprland:
//!
//! ```text
//! bind  = SUPER, Space, exec, nervedeck-app --overlay-down
//! bindr = SUPER, Space, exec, nervedeck-app --overlay-up
//! ```

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;

fn socket_path() -> PathBuf {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join(format!("nervedeck-{}", unsafe { libc::getuid() })));
    runtime.join("nervedeck").join("overlay.sock")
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
            eprintln!("NerveDeck isn't running (or hasn't finished starting): {e}");
            Some(1)
        }
    }
}

/// Server side: accept commands for the lifetime of the app.
pub fn start(app: tauri::AppHandle) {
    let path = socket_path();
    if let Some(dir) = path.parent() {
        use std::os::unix::fs::DirBuilderExt;
        let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    }
    // A socket left by a crashed run; single-instance guarantees we're the only app.
    let _ = std::fs::remove_file(&path);
    let listener = match UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            log::warn!("overlay command socket {} unavailable: {e}", path.display());
            return;
        }
    };
    log::info!("Overlay commands on {} (nervedeck-app --overlay)", path.display());
    let _ = std::thread::Builder::new().name("nervedeck-overlay-socket".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut line = String::new();
            if BufReader::new(conn).read_line(&mut line).is_err() {
                continue;
            }
            let mut parts = line.split_whitespace();
            let Some(verb) = parts.next() else { continue };
            let profile = parts.next().map(str::to_owned);
            let (app, verb) = (app.clone(), verb.to_owned());
            // open_overlay waits for the page; keep the socket free for the release.
            std::thread::spawn(move || crate::engine::external_trigger(&app, &verb, profile));
        }
    });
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
}
