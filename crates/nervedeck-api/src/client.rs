//! The window's end of the pipe.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, IsTerminal, Read, Write};
use std::sync::{mpsc, Arc, Mutex};

use crate::pipe::{self, ToEngine, ToWindow};
use crate::{Outcome, Request};

type Then = Box<dyn FnOnce(Outcome) + Send>;

pub struct Engine {
    to: Mutex<Box<dyn Write + Send>>,
    /// Who waits for which answer, and the last number given.
    waiting: Mutex<(HashMap<u64, Then>, u64)>,
}

/// Take the pipe over, first thing in the window's process. `None`: no engine started it.
pub fn connect() -> Option<(Arc<Engine>, impl Read + Send)> {
    (!std::io::stdin().is_terminal()).then(|| (Engine::new(take_stdout()), std::io::stdin()))
}

impl Engine {
    fn new(to: impl Write + Send + 'static) -> Arc<Engine> {
        Arc::new(Engine { to: Mutex::new(Box::new(to)), waiting: Default::default() })
    }

    /// Requests reach the engine in the order of these calls. `then` runs on the listening thread.
    pub fn ask(&self, request: Request, then: impl FnOnce(Outcome) + Send + 'static) {
        let number = {
            let (waiting, last) = &mut *self.waiting.lock().unwrap();
            *last += 1;
            waiting.insert(*last, Box::new(then));
            *last
        };
        if let Err(e) = self.tell(&ToEngine::Ask { number, request }) {
            self.answered(number, Err(format!("the engine is gone: {e}")));
        }
    }

    /// Ask and wait. Not on the listening thread, nor on one that draws.
    pub fn answer(&self, request: Request) -> Outcome {
        let (tx, rx) = mpsc::channel();
        self.ask(request, move |outcome| drop(tx.send(outcome)));
        rx.recv().unwrap_or_else(|_| Err("the engine is gone".into()))
    }

    pub fn tell(&self, message: &ToEngine) -> std::io::Result<()> {
        pipe::write(&mut *self.to.lock().unwrap(), message)
    }

    fn answered(&self, number: u64, outcome: Outcome) {
        let then = self.waiting.lock().unwrap().0.remove(&number);
        if let Some(then) = then {
            then(outcome);
        }
    }

    /// Hand each answer to who asked and the rest to `hear`, until the engine is gone.
    pub fn listen(&self, from: impl Read, mut hear: impl FnMut(ToWindow)) {
        let mut from = BufReader::new(from);
        loop {
            match pipe::read(&mut from) {
                Ok(Some(ToWindow::Answer { number, outcome })) => self.answered(number, outcome),
                Ok(Some(message)) => hear(message),
                Ok(None) => break,
                Err(e) => {
                    log::error!("The engine said something the window doesn't understand: {e}");
                    break;
                }
            }
        }
        // Nobody will answer these.
        self.waiting.lock().unwrap().0.clear();
    }
}

/// The window's log lines go to the engine, which writes the one log.
pub struct Logger(pub Arc<Engine>);

impl log::Log for Logger {
    fn enabled(&self, line: &log::Metadata) -> bool {
        line.level() <= log::Level::Warn || line.target().starts_with("nervedeck")
    }

    fn log(&self, line: &log::Record) {
        if self.enabled(line.metadata()) {
            let _ = self.0.tell(&ToEngine::Log { level: line.level(), target: line.target().into(), message: line.args().to_string() });
        }
    }

    fn flush(&self) {}
}

/// The pipe is ours alone: whatever else prints to stdout goes to stderr from now on.
#[cfg(unix)]
fn take_stdout() -> File {
    use std::os::fd::{AsRawFd, FromRawFd};
    let out = std::io::stdout().as_raw_fd();
    // SAFETY: the copy belongs to the returned file only.
    unsafe {
        let own = libc::fcntl(out, libc::F_DUPFD_CLOEXEC, 3);
        libc::dup2(std::io::stderr().as_raw_fd(), out);
        File::from_raw_fd(own)
    }
}

#[cfg(windows)]
fn take_stdout() -> File {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    use windows_sys::Win32::System::Console::{GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    // SAFETY: nothing finds the handle as stdout any more, so it belongs to the returned file only.
    unsafe {
        let own = GetStdHandle(STD_OUTPUT_HANDLE);
        SetStdHandle(STD_OUTPUT_HANDLE, GetStdHandle(STD_ERROR_HANDLE));
        // A web view's process that outlives us would keep the pipe open, and the engine believing in a window.
        SetHandleInformation(own, HANDLE_FLAG_INHERIT, 0);
        File::from_raw_handle(own.cast())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_answer_finds_who_asked() {
        let engine = Engine::new(std::io::sink());
        let got = Arc::new(Mutex::new(Vec::new()));
        for name in ["a", "b", "never"] {
            let got = got.clone();
            engine.ask(Request::GetSettings {}, move |outcome| got.lock().unwrap().push((name, outcome.unwrap())));
        }
        let mut pipe = Vec::new();
        for (number, answer) in [(2, "for b"), (1, "for a"), (9, "for nobody")] {
            pipe::write(&mut pipe, &ToWindow::Answer { number, outcome: Ok(answer.into()) }).unwrap();
        }
        pipe::write(&mut pipe, &ToWindow::Show).unwrap();
        let mut heard = 0;
        engine.listen(pipe.as_slice(), |_| heard += 1);
        assert_eq!(*got.lock().unwrap(), [("b", "for b".into()), ("a", "for a".into())]);
        assert_eq!((heard, engine.waiting.lock().unwrap().0.len()), (1, 0), "the engine is gone, nobody waits on");
    }

    #[test]
    fn a_dead_engine_is_an_answer_too() {
        struct Closed;
        impl Write for Closed {
            fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
                Err(std::io::ErrorKind::BrokenPipe.into())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        assert!(Engine::new(Closed).answer(Request::GetSettings {}).unwrap_err().contains("gone"));
    }
}
