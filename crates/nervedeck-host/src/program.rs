//! Linux: the engine's process. Nothing in it needs a main loop, so the main thread only waits for the end.

use std::os::unix::process::CommandExt;
use std::sync::mpsc::{channel, Sender};

use crate::host::{Host, Shell};
use crate::{instance, tray};

enum End {
    Quit,
    Restart,
}

/// Start with the window, whatever the settings say: after a restart from the window it comes back.
const SHOW: &str = "--show";

struct Program(Sender<End>);

impl Shell for Program {
    fn quit(&self) {
        let _ = self.0.send(End::Quit);
    }

    fn restart(&self) -> ! {
        let _ = self.0.send(End::Restart);
        loop {
            std::thread::park();
        }
    }
}

/// Be the app, or hand over to the one that runs. Returns the exit code, at the end.
pub fn run(version: &str) -> i32 {
    crate::first();
    let by_login = std::env::args().any(|a| a == "--autostart");
    let token = activation_token();
    // A second login start must not open the window.
    let ask = (!by_login).then(|| format!("show {}", token.as_deref().unwrap_or_default()));
    let mut instance = match instance::claim(ask.as_deref()) {
        Ok(Some(instance)) => instance,
        Ok(None) => return 0,
        Err(e) => {
            eprintln!("{e}");
            return 1;
        }
    };
    crate::init_logging(version);
    crate::install_panic_hook();

    let host = Host::new(version.into());
    let (tell, end) = channel();
    host.set_shell(Program(tell));
    crate::prepare(&host);
    // Hidden, the app is opened from the tray icon, or by starting it again.
    let show = std::env::args().any(|a| a == SHOW);
    let hidden = !show && (by_login || nervedeck_core::config::settings_json()["start_minimized"].as_bool().unwrap_or(false));
    if !hidden {
        host.show_window(token.as_deref());
    }
    tray::start(&host, hidden);
    crate::begin(&host);
    instance.serve(&host);

    let end = end.recv().unwrap_or(End::Quit);
    let open = host.window.pid().is_some();
    host.window.close();
    crate::on_exit(&host);
    if let End::Restart = end {
        host.plugins.stop_all();
        // The same process goes on as the new program: no moment with two apps or none, and to systemd the
        // app never ended. The lock and everything else that is open closes by itself.
        let args = std::env::args_os().skip(1).filter(|a| a != SHOW).chain(open.then(|| SHOW.into()));
        let error = std::process::Command::new(crate::program_file()).args(args).exec();
        log::error!("The app could not start again: {error}");
        return 1;
    }
    0
}

/// What the desktop gave this start so that its window may come to the front. Not for what we start later.
fn activation_token() -> Option<String> {
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|name| std::env::var(name).ok().filter(|t| !t.is_empty()));
    // SAFETY: called first in `run`, before there are other threads.
    unsafe {
        std::env::remove_var("XDG_ACTIVATION_TOKEN");
        std::env::remove_var("DESKTOP_STARTUP_ID");
    }
    token
}
