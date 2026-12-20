//! Follow the system output volume, so volume sliders (the phone deck's above all) show a change
//! made anywhere else: the keyboard's volume keys, the OS mixer, another app.
//!
//! Linux listens for the sound server's sink events (`linux::audio_events`, event-driven: no
//! process per second). Windows and macOS read the level once a second through the same OS
//! call `get_system_volume` makes, which is cheap there. Anywhere the event source isn't
//! available, Linux falls back to the same poll.
//!
//! `on_change` gets the level (0–100, whole percent) only when it differs from the last one
//! seen; the level at start is taken as known (the caller read it already for the first draw).

use crate::action::get_system_volume;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const POLL: Duration = Duration::from_secs(1);

/// Stops the watch when dropped.
pub struct VolumeWatch {
    stop: Arc<AtomicBool>,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    child: Arc<Mutex<Option<std::process::Child>>>,
}

impl Drop for VolumeWatch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Ends the event reader's blocking read (Linux); the poll loop sees `stop` within a second.
        if let Some(mut child) = self.child.lock().unwrap().take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub fn watch(on_change: impl Fn(f64) + Send + 'static) -> VolumeWatch {
    let stop = Arc::new(AtomicBool::new(false));
    let child = Arc::new(Mutex::new(None));
    let (stop2, child2) = (Arc::clone(&stop), Arc::clone(&child));
    std::thread::Builder::new()
        .name("volume-watch".into())
        .spawn(move || {
            let mut last = get_system_volume().ok().map(|v| v.round() as i64);
            let mut check = || {
                let Ok(v) = get_system_volume() else { return };
                let now = v.round() as i64;
                if last != Some(now) {
                    last = Some(now);
                    on_change(now as f64);
                }
            };
            #[cfg(target_os = "linux")]
            if crate::linux::audio_events(&child2, &stop2, &mut check) {
                return;
            }
            let _ = &child2;
            while !stop2.load(Ordering::SeqCst) {
                std::thread::sleep(POLL);
                if !stop2.load(Ordering::SeqCst) {
                    check();
                }
            }
        })
        .expect("spawn volume-watch thread");
    VolumeWatch { stop, child }
}

#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod tests {
    use super::*;
    use std::sync::mpsc;

    /// Changes the real system volume (and puts it back): run by hand,
    /// `cargo test -p nervedeck-core -- --ignored volume_watch --nocapture`.
    #[test]
    #[ignore]
    fn volume_watch_sees_an_outside_change() {
        let before = get_system_volume().expect("read the volume");
        let (tx, rx) = mpsc::channel();
        let watch = watch(move |pct| {
            let _ = tx.send(pct);
        });
        std::thread::sleep(Duration::from_millis(500));
        let target = if before > 50.0 { before - 7.0 } else { before + 7.0 }.round();
        set(target);
        let seen = rx.recv_timeout(Duration::from_secs(3));
        set(before);
        let seen = seen.expect("no change reported within 3 s");
        println!("volume {before:.0} → {target:.0}: watch reported {seen:.0}");
        assert_eq!(seen, target);
        // Restoring the level may be reported too; drain it.
        while rx.recv_timeout(Duration::from_millis(1500)).is_ok() {}

        // Dropped: the thread ends (it owned the sender, so the channel disconnects) and a
        // change after that is not reported.
        drop(watch);
        set(target);
        let after = rx.recv_timeout(Duration::from_secs(3));
        set(before);
        assert_eq!(after, Err(mpsc::RecvTimeoutError::Disconnected), "the watch kept running after drop");
    }

    fn set(pct: f64) {
        #[cfg(target_os = "linux")]
        crate::linux::set_system_volume(pct).unwrap();
        #[cfg(target_os = "macos")]
        crate::macos::set_system_volume(pct).unwrap();
    }
}
