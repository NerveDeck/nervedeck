//! The window is a process of its own: this same program, started with `--window`. Closed, all its memory
//! is back; when it crashes, the engine goes on. They talk over the pipes made for it here
//! (`nervedeck_api::pipe`), which no other program can connect to.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nervedeck_api::pipe::{self, ToEngine, ToWindow};

use crate::host::Host;
use crate::requests::{self, Answer};

/// Never log while `0` is locked: a log line can be an event for the window.
#[derive(Default)]
pub struct Window(Mutex<Slot>);

#[derive(Default)]
struct Slot {
    open: Option<Open>,
    /// The app ends: no more windows.
    over: bool,
}

struct Open {
    process: Child,
    /// A thread of its own writes these, so a window that hangs never holds up the engine.
    to: Sender<ToWindow>,
    /// The thread that answers it. It ends when everything the window said was heard.
    hears: JoinHandle<()>,
    /// Asked to come forward and hasn't yet. If it was just closing, a new one is started.
    wanted: bool,
}

/// How long a window may take to close before it is ended.
const CLOSING: Duration = Duration::from_secs(2);

impl Window {
    pub fn pid(&self) -> Option<u32> {
        self.0.lock().unwrap().open.as_ref().map(|open| open.process.id())
    }

    /// `false`: no window is open.
    pub fn send(&self, message: ToWindow) -> bool {
        self.0.lock().unwrap().open.as_ref().is_some_and(|open| open.to.send(message).is_ok())
    }

    /// The app ends: close it for good and wait until its process is gone.
    pub fn close(&self) {
        let open = {
            let mut slot = self.0.lock().unwrap();
            slot.over = true;
            slot.open.take()
        };
        let Some(Open { mut process, to, hears, .. }) = open else { return };
        let _ = to.send(ToWindow::Close);
        let end = Instant::now() + CLOSING;
        while Instant::now() < end {
            // Its last word may be an edit to save.
            if !matches!(process.try_wait(), Ok(None)) && hears.is_finished() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = process.kill();
        let _ = process.wait();
        log::warn!("The window did not close by itself");
    }
}

impl Host {
    /// Open the window, or bring it to the front. `token`: what Linux desktops give a click, so that the
    /// window it opens may come to the front. `false`: the app is about to end.
    pub fn show_window(&self, token: Option<&str>) -> bool {
        let failed = {
            let mut slot = self.window.0.lock().unwrap();
            if slot.over {
                return false;
            }
            match slot.open.as_mut() {
                Some(open) => {
                    open.wanted = true;
                    allow_focus(open.process.id());
                    let _ = open.to.send(ToWindow::Show);
                    None
                }
                None => program(token).and_then(|mut program| start(self, &mut program)).map(|open| slot.open = Some(open)).err(),
            }
        };
        if let Some(e) = failed {
            log::error!("The window could not be started: {e}");
        }
        true
    }
}

/// This program. An update may have replaced its file while it runs; the window must be the same version.
fn program(token: Option<&str>) -> std::io::Result<Command> {
    let path = std::env::current_exe()?;
    let mut program = Command::new(if cfg!(target_os = "linux") && !path.exists() { "/proc/self/exe".into() } else { path });
    program.arg("--window");
    if let Some(token) = token {
        program.env("XDG_ACTIVATION_TOKEN", token).env("DESKTOP_STARTUP_ID", token);
    }
    Ok(program)
}

fn start(host: &Host, program: &mut Command) -> std::io::Result<Open> {
    let mut process = program.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    let id = process.id();
    allow_focus(id);
    // Ours is never "the app in front".
    nervedeck_os::window::exclude_pid(id);
    let (mut pipe, mut from) = (process.stdin.take().expect("piped"), process.stdout.take().expect("piped"));
    let (to, messages) = channel();
    std::thread::Builder::new().name("nervedeck-to-window".into()).spawn(move || {
        for message in messages {
            // The end of the pipe is what closes a window that is slow to hear `Close`.
            if pipe::write(&mut pipe, &message).is_err() || matches!(message, ToWindow::Close) {
                return;
            }
        }
    })?;
    let (host, answers) = (host.clone(), to.clone());
    let hears = std::thread::Builder::new().name("nervedeck-window".into()).spawn(move || {
        let understood = serve(&host, &mut from, &answers);
        gone(&host, id, understood);
    })?;
    Ok(Open { process, to, hears, wanted: false })
}

/// Answer the window until it is gone. `false`: it said something that makes no sense.
fn serve(host: &Host, from: &mut impl Read, to: &Sender<ToWindow>) -> bool {
    loop {
        match pipe::read(from) {
            Ok(Some(ToEngine::Ask { number, request })) => match requests::answer(host.clone(), request) {
                Answer::Now(outcome) => drop(to.send(ToWindow::Answer { number, outcome })),
                Answer::Later(work) => {
                    let to = to.clone();
                    crate::runtime::spawn(async move { to.send(ToWindow::Answer { number, outcome: work.await }) });
                }
            },
            Ok(Some(ToEngine::Shown)) => {
                let raise = host.window.0.lock().unwrap().open.as_mut().and_then(|open| std::mem::take(&mut open.wanted).then(|| open.process.id()));
                if let Some(id) = raise {
                    bring_to_front(id);
                }
            }
            Ok(Some(ToEngine::Log { level, target, message })) => log::log!(target: target.as_str(), level, "{message}"),
            Ok(None) => return true,
            Err(e) => {
                log::error!("The window said something the engine doesn't understand: {e}");
                return false;
            }
        }
    }
}

fn gone(host: &Host, id: u32, understood: bool) {
    let open = {
        let mut slot = host.window.0.lock().unwrap();
        // Not there any more when the engine closed it.
        if slot.open.as_ref().is_some_and(|open| open.process.id() == id) { slot.open.take() } else { None }
    };
    nervedeck_os::window::include_pid(id);
    crate::deck_views::close_editors(host);
    // Nobody waits for a shortcut any more, and the keys belong to the other apps again.
    crate::menu::next_recording(host);
    let Some(mut open) = open else { return };
    if !understood {
        let _ = open.process.kill();
    }
    match open.process.wait() {
        Ok(status) if status.success() => log::debug!("The window was closed"),
        Ok(status) => log::error!("The window ended by itself ({status})"),
        Err(e) => log::error!("The window ended by itself ({e})"),
    }
    if open.wanted {
        host.show_window(None);
    }
}

/// Wayland lets no window bring itself forward: the desktop has to be asked, by a program it trusts.
#[cfg(target_os = "linux")]
fn bring_to_front(id: u32) {
    // On its own: the desktop may take a while to answer, and the window waits for answers of ours.
    std::thread::spawn(move || match nervedeck_os::window::focus_pid(id) {
        Ok(true) => {}
        Ok(false) => log::warn!("The desktop doesn't know our window, so it may stay behind others"),
        Err(e) => log::warn!("The window could not be brought to the front: {e}"),
    });
}

#[cfg(not(target_os = "linux"))]
fn bring_to_front(_id: u32) {}

/// Windows lets a program come to the front only if the one in front allows it.
#[cfg(windows)]
fn allow_focus(id: u32) {
    // SAFETY: takes a number and touches nothing of ours.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(id) };
}

#[cfg(not(windows))]
fn allow_focus(_id: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use nervedeck_api::Request;

    #[test]
    fn the_window_is_answered_until_it_is_gone() {
        let host = Host::new("1.2.3".into());
        let mut said = Vec::new();
        let ask = |number, request| ToEngine::Ask { number, request };
        for message in [
            ask(1, Request::ImportUrlIcon { url: "not an address".into() }),
            ask(2, Request::CheckMatchPattern { pattern: "/(/".into() }),
            ask(3, Request::GetProfileTypes {}),
        ] {
            pipe::write(&mut said, &message).unwrap();
        }
        let (to, answers) = channel();
        assert!(serve(&host, &mut said.as_slice(), &to), "it ended like a closed window does");
        drop(to);
        let mut answers: Vec<_> = answers
            .into_iter()
            .map(|message| match message {
                ToWindow::Answer { number, outcome } => (number, outcome),
                other => panic!("{other:?}"),
            })
            .collect();
        let at = |n: u64, answers: &[(u64, nervedeck_api::Outcome)]| answers.iter().position(|(number, _)| *number == n).unwrap();
        assert!(at(2, &answers) < at(3, &answers), "what needs no waiting is answered in the order it was asked");
        answers.sort_by_key(|(number, _)| *number);
        assert!(answers[0].1.is_err() && answers[1].1.as_ref().unwrap().is_string() && answers[2].1.as_ref().unwrap().is_array());
        assert!(!serve(&host, &mut [3, 0, 0, 0, 1, 2, 3].as_slice(), &channel().0), "no sense in that");
    }

    /// The answers a window reads into types of its own.
    #[test]
    fn the_window_can_read_the_answers() {
        fn answer<T: serde::de::DeserializeOwned>(host: &Host, request: Request) -> T {
            let Answer::Now(outcome) = requests::answer(host.clone(), request) else { panic!("answered later") };
            serde_json::from_value(outcome.unwrap()).unwrap()
        }
        let host = Host::new("1.2.3".into());
        host.profiles.replace(serde_json::json!({ "deck_profiles": [{ "id": "a", "name": "A", "icon": "mic", "tags": ["work"], "slices": [] }, { "id": "b", "type": "radial" }] }));
        let index: nervedeck_api::DeckIndex = answer(&host, Request::GetDeckIndex {});
        let [a, b] = &index.profiles[..] else { panic!("{index:?}") };
        assert_eq!((a.name.as_deref(), a.icon.as_deref(), &*a.layout, &a.tags[..]), (Some("A"), Some("mic"), "grid", &["work".to_owned()][..]));
        assert_eq!((&b.name, &b.icon, &*b.layout), (&None, &None, "radial"));
        let types: Vec<nervedeck_core::profile_types::ProfileType> = answer(&host, Request::GetProfileTypes {});
        assert_eq!(types, nervedeck_core::profile_types::all());
    }

    /// The canvas: a profile, its folder and a dial slot in that folder, with the icons as pictures.
    #[test]
    fn the_window_can_read_a_canvas() {
        use nervedeck_core::canvas_view::CanvasView;
        use nervedeck_core::profile_types::Control;
        let host = Host::new("1.2.3".into());
        let dial = serde_json::json!({ "id": "dial", "label": "Volume", "icon": "volume-2", "kind": { "type": "dial", "min": 0, "max": 100 } });
        let stack = serde_json::json!({ "id": "stack", "label": "", "kind": { "type": "dial_slot", "layout": "stack", "slices": [dial] } });
        let folder = serde_json::json!({ "id": "folder", "label": "More", "icon": "folder", "kind": { "type": "folder", "slices": [{ "id": "back", "kind": { "type": "back" } }, stack] } });
        // A green square.
        let green = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEklEQVR42mNk+M8AB0wMDMRwADLSAQcVOOeVAAAAAElFTkSuQmCC";
        let green = serde_json::json!({ "id": "green", "label": "", "icon": green, "kind": { "type": "key" } });
        host.profiles.replace(serde_json::json!({ "deck_profiles": [{ "id": "a", "type": "radial", "show_labels": true, "slices": [folder, green] }] }));
        let open = |container: Option<&str>| -> CanvasView {
            let request = Request::DeckPreviewOpen { client: "window".into(), profile: "a".into(), container: container.map(Into::into), ink: "#ffffff".into() };
            let Answer::Now(outcome) = requests::answer(host.clone(), request) else { panic!("answered later") };
            serde_json::from_value(outcome.unwrap()).unwrap()
        };
        let all = open(None);
        assert_eq!((all.profile.as_deref(), all.folder.as_deref(), all.matrix.len(), all.tiles.len()), (Some("a"), None, 1, 8));
        let tile = &all.tiles[0];
        assert_eq!((&*tile.id, tile.cell, &*tile.kind, &*tile.title, tile.badge.as_deref()), ("folder", 0, "folder", "More", Some("folder")));
        assert_eq!(all.tiles[1].icon.as_ref().unwrap().colour_around(), Some([0, 255, 0]), "a ring's key takes a picture's colour");
        let picture = tile.icon.as_ref().unwrap();
        assert!(!picture.id.is_empty() && picture.w > 0 && picture.h > 0 && picture.frames == 1 && !picture.image, "{picture:?}");
        assert!(open(Some("folder")).rev > all.rev, "a later view counts higher");
        let slot = open(Some("stack"));
        assert_eq!((slot.folder.as_deref(), slot.slot.as_deref()), (Some("stack"), Some("stack")));
        assert_eq!(slot.matrix, [[Control::Strip; 4], [Control::Dial; 4]]);
        assert_eq!((&*slot.tiles[0].title, slot.tiles.len()), ("Volume", 4));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn closing_waits_for_the_last_word_of_the_window() {
        let host = Host::new("1.2.3".into());
        // The process ends at once; what it wrote is still coming.
        let open = start(&host, Command::new("sh").args(["-c", "cat > /dev/null; sleep 0.3 &"])).unwrap();
        host.window.0.lock().unwrap().open = Some(open);
        let start = Instant::now();
        host.window.close();
        assert!((Duration::from_millis(300)..CLOSING).contains(&start.elapsed()), "{:?}", start.elapsed());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn closing_waits_until_the_process_is_gone() {
        let host = Host::new("1.2.3".into());
        // Hears nothing we say, and ends with the pipe.
        let open = start(&host, Command::new("sh").args(["-c", "cat > /dev/null"])).unwrap();
        let id = open.process.id();
        host.window.0.lock().unwrap().open = Some(open);
        assert!(host.window.send(ToWindow::Show) && host.window.pid() == Some(id));
        let start = Instant::now();
        host.window.close();
        assert!(start.elapsed() < CLOSING, "it had to be ended");
        // SAFETY: signal 0 only asks whether the process is there.
        assert!(host.window.pid().is_none() && unsafe { libc::kill(id as i32, 0) } != 0);
    }

    #[test]
    fn without_a_window_nothing_is_sent_and_nothing_waits() {
        let host = Host::new("1.2.3".into());
        assert!(!host.window.send(ToWindow::Show));
        host.window.close();
        assert!(!host.show_window(None), "none is opened while the app ends");
    }
}
