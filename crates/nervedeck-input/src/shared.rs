//! State shared by a platform backend's hook thread, the HID readers and the
//! backend handle, plus the platform-neutral bits of event handling.

use crate::matcher::{mouse_id, mouse_label, Capture, Matcher, Verdict};
use crate::{CapturedBinding, InputEvent, MouseButton};
use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// The keys of an open menu: 1 to 8 on the row and the number pad, the arrows, Enter, Backspace, Esc.
fn is_menu_key(vk: u32) -> bool {
    matches!(vk, 0x31..=0x38 | 0x61..=0x68 | 0x25..=0x28 | 0x0D | 0x08 | VK_ESCAPE)
}
const VK_ESCAPE: u32 = 0x1B;
/// Side-agnostic modifier ids, as the matcher holds them.
const MODIFIERS: [&str; 4] = ["k:16", "k:17", "k:18", "k:91"];

pub(crate) struct Shared {
    pub sender: Sender<InputEvent>,
    pub matcher: Mutex<Matcher>,
    /// A menu is open: its keys are forwarded as `InputEvent::Key` (see `forward_key`).
    pub forward_keys: AtomicBool,
    /// Keys whose press was forwarded, so their release is hidden too (even
    /// after forwarding stops). Releases of keys pressed before the menu
    /// opened always reach the OS, so modifiers can't get stuck.
    pub forwarded_down: Mutex<Vec<u32>>,
    /// Modifiers already held when the menu opened (a hold-mode trigger's). They don't
    /// stop the menu's keys from being hidden; only modifiers pressed while it is open do.
    pub open_modifiers: Mutex<Vec<&'static str>>,
}

impl Shared {
    pub fn new(sender: Sender<InputEvent>) -> Self {
        Self {
            sender,
            matcher: Mutex::new(Matcher::default()),
            forward_keys: AtomicBool::new(false),
            forwarded_down: Mutex::new(Vec::new()),
            open_modifiers: Mutex::new(Vec::new()),
        }
    }

    /// A menu opened (forward its keys) or closed. Opening remembers which modifiers are already down.
    pub fn set_forwarding(&self, on: bool) {
        if on {
            let m = self.matcher.lock().unwrap();
            *self.open_modifiers.lock().unwrap() =
                MODIFIERS.iter().copied().filter(|k| m.held.iter().any(|h| h == k)).collect();
        }
        self.forward_keys.store(on, Ordering::SeqCst);
    }

    /// The hooks are gone: no release will be seen any more, so nothing counts as held.
    pub fn stopped(&self) {
        self.set_forwarding(false);
        self.forwarded_down.lock().unwrap().clear();
        self.open_modifiers.lock().unwrap().clear();
        let mut m = self.matcher.lock().unwrap();
        m.held.clear();
        m.fired.clear();
        m.hidden.clear();
    }

    /// Modifiers held right now, as Windows VKs (16 Shift, 17 Ctrl, 18 Alt, 91 Win/Cmd/Super).
    pub fn held_modifiers(&self) -> Vec<u32> {
        let m = self.matcher.lock().unwrap();
        MODIFIERS
            .iter()
            .filter(|k| m.held.iter().any(|h| h == *k))
            .filter_map(|k| k.strip_prefix("k:")?.parse().ok())
            .collect()
    }

    pub fn set_triggers(&self, triggers: Vec<(u16, Vec<String>)>) {
        let mut m = self.matcher.lock().unwrap();
        m.triggers = triggers;
        m.fired.clear();
    }

    /// Record the next combo: every key, button or HID control pressed until
    /// all of them are released again. `None` on timeout; an empty binding
    /// when the user cancelled with a lone Esc, or another one began.
    /// `wanted` is asked once it listens: false when it was cancelled before that.
    pub fn capture_binding(&self, timeout: Duration, wanted: impl FnOnce() -> bool) -> Option<CapturedBinding> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        let before = self.matcher.lock().unwrap().capture.replace(Capture { tx: tx.clone(), got: CapturedBinding::default() });
        if let Some(before) = before {
            let _ = before.tx.try_send(CapturedBinding::default());
        }
        let result = if wanted() { rx.recv_timeout(timeout).ok() } else { Some(CapturedBinding::default()) };
        // The one that listens now may be another.
        let mut m = self.matcher.lock().unwrap();
        if m.capture.as_ref().is_some_and(|cap| cap.tx.same_channel(&tx)) {
            m.capture = None;
        }
        result
    }

    /// End a running `capture_binding` now, as if cancelled with Esc (an empty binding).
    pub fn cancel_capture(&self) {
        if let Some(cap) = self.matcher.lock().unwrap().capture.take() {
            let _ = cap.tx.try_send(CapturedBinding::default());
        }
    }

    /// Forward a key to the open menu; true hides it from other apps. Only the menu's own keys
    /// are, and only with no modifier pressed since it opened; everything else, e.g. Win+Shift+S,
    /// reaches the OS and is reported to no one. Esc is always reported: it closes a menu that hangs.
    pub fn forward_key(&self, vk: u32, down: bool) -> bool {
        let forwarding = self.forward_keys.load(Ordering::Relaxed);
        let mut pressed = self.forwarded_down.lock().unwrap();
        let hide = if down {
            let held: Vec<&str> = {
                let m = self.matcher.lock().unwrap();
                MODIFIERS.iter().copied().filter(|k| m.held.iter().any(|h| h == k)).collect()
            };
            let new_modifier = {
                let at_open = self.open_modifiers.lock().unwrap();
                held.iter().any(|k| !at_open.contains(k))
            };
            let hide = forwarding && is_menu_key(vk) && !new_modifier;
            if hide && !pressed.contains(&vk) {
                pressed.push(vk);
            }
            hide
        } else {
            let was = pressed.iter().position(|k| *k == vk).map(|i| pressed.swap_remove(i));
            was.is_some()
        };
        if forwarding && (hide || vk == VK_ESCAPE || matches!(vk, 0x10..=0x12 | 0x5B)) {
            let _ = self.sender.try_send(InputEvent::Key { vk, down });
        }
        hide
    }

    /// Feed one key press/release into the trigger matcher. `vk` is the
    /// side-agnostic Windows virtual-key code every platform reports.
    pub fn match_key(&self, vk: u32, down: bool, label: impl FnOnce() -> String) -> Verdict {
        self.match_key_with(vk, down, label, crate::platform::key_is_down)
    }

    /// `match_key` with a caller-supplied "is this key physically down"
    /// check for stale-key pruning (macOS adds the event's modifier flags).
    pub fn match_key_with(
        &self,
        vk: u32,
        down: bool,
        label: impl FnOnce() -> String,
        key_is_down: impl Fn(u32) -> bool,
    ) -> Verdict {
        let id = format!("k:{vk}");
        let mut m = self.matcher.lock().unwrap();
        let verdict = if down {
            m.prune_stale_keys(&id, key_is_down, &self.sender);
            m.press(&id, label, &self.sender)
        } else {
            m.release(&id, &self.sender)
        };
        if verdict == Verdict::Fired {
            crate::platform::after_fire(&m);
        }
        verdict
    }

    /// Feed one mouse button press/release into the trigger matcher.
    pub fn match_mouse_button(&self, button: MouseButton, down: bool) -> Verdict {
        let mut m = self.matcher.lock().unwrap();
        let verdict = if down {
            m.press(mouse_id(button), || mouse_label(button), &self.sender)
        } else {
            m.release(mouse_id(button), &self.sender)
        };
        if verdict == Verdict::Fired {
            crate::platform::after_fire(&m);
        }
        verdict
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_capture_ends_a_running_capture_as_cancelled() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let s = std::sync::Arc::new(Shared::new(tx));
        let s2 = std::sync::Arc::clone(&s);
        let waiter = std::thread::spawn(move || s2.capture_binding(std::time::Duration::from_secs(5), || true));
        while s.matcher.lock().unwrap().capture.is_none() {
            std::thread::yield_now();
        }
        s.cancel_capture();
        let got = waiter.join().unwrap().expect("returns at once, not on timeout");
        assert!(got.inputs.is_empty());
        let got = s.capture_binding(Duration::from_secs(5), || false).expect("this one was cancelled before it began");
        assert!(got.inputs.is_empty() && s.matcher.lock().unwrap().capture.is_none());
    }

    #[test]
    fn a_new_capture_ends_the_one_before_and_is_not_ended_by_it() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let s = std::sync::Arc::new(Shared::new(tx));
        let start = || {
            let (listens, begun) = crossbeam_channel::bounded(1);
            let s = std::sync::Arc::clone(&s);
            let waiter = std::thread::spawn(move || s.capture_binding(Duration::from_secs(5), || listens.send(()).is_ok()));
            begun.recv().unwrap();
            waiter
        };
        let first = start();
        let second = start();
        assert!(first.join().unwrap().expect("ended at once").inputs.is_empty());
        for down in [true, false] {
            s.match_key(0x70, down, || "F1".into());
        }
        assert_eq!(second.join().unwrap().expect("it still listened").inputs, ["k:112"]);
    }

    #[test]
    fn forwarded_keys_hide_their_release_but_earlier_presses_reach_the_os() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        assert!(!s.forward_key(17, true), "Ctrl pressed before the menu opens passes");
        s.forward_keys.store(true, Ordering::SeqCst);
        assert!(s.forward_key(27, true));
        assert_eq!(rx.try_recv(), Ok(InputEvent::Key { vk: 27, down: true }));
        assert!(!s.forward_key(17, false), "Ctrl release must reach the OS");
        assert_eq!(rx.try_recv(), Ok(InputEvent::Key { vk: 17, down: false }));
        s.forward_keys.store(false, Ordering::SeqCst);
        assert!(s.forward_key(27, false), "Esc release stays hidden after close");
        assert!(rx.try_recv().is_err(), "nothing forwarded once closed");
        assert!(!s.forward_key(27, false));
    }

    #[test]
    fn only_the_menus_keys_are_reported_and_hidden() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.set_forwarding(true);
        for vk in [0x31, 0x38, 0x61, 0x68, 0x25, 0x28, 0x0D, 0x08, 0x1B] {
            for down in [true, false] {
                assert!(s.forward_key(vk, down), "{vk:#x}");
                assert_eq!(rx.try_recv(), Ok(InputEvent::Key { vk, down }));
            }
        }
        // Letters, 9, 0, space, Tab, F1: typed in the app in front as ever, and nobody is told.
        for vk in [0x41, 0x39, 0x30, 0x69, 0x60, 0x20, 0x09, 0x70] {
            for down in [true, false] {
                assert!(!s.forward_key(vk, down), "{vk:#x}");
            }
        }
        assert!(rx.try_recv().is_err());
        assert!(!s.forward_key(0x10, true), "a modifier reaches the OS");
        assert_eq!(rx.try_recv(), Ok(InputEvent::Key { vk: 0x10, down: true }), "and the menu");
    }

    #[test]
    fn os_chords_pass_through_the_open_menu() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.set_forwarding(true);
        s.matcher.lock().unwrap().held.push("k:91".into()); // Win held
        assert!(!s.forward_key(39, true), "Win+Right reaches the OS");
        assert!(!s.forward_key(39, false));
        assert!(rx.try_recv().is_err(), "and is no key of the menu");
        assert!(!s.forward_key(27, true));
        assert_eq!(rx.try_recv(), Ok(InputEvent::Key { vk: 27, down: true }), "Esc closes whatever is held");
        s.matcher.lock().unwrap().held.clear();
        assert!(s.forward_key(39, true), "a bare arrow drives the menu");
        assert!(s.forward_key(39, false));
    }

    #[test]
    fn stopping_forgets_what_is_held_but_not_the_triggers() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.set_triggers(vec![(1, vec!["k:17".into(), "k:32".into()])]);
        let press = |s: &Shared| {
            s.match_key_with(17, true, String::new, |_| true);
            s.match_key_with(32, true, String::new, |_| true)
        };
        assert_eq!(press(&s), Verdict::Fired);
        s.set_forwarding(true);
        s.forward_key(27, true);
        s.stopped();
        assert!(s.held_modifiers().is_empty());
        assert!(!s.forward_key(27, false), "a release seen after a new start is not hidden");
        rx.try_iter().count();
        assert_eq!(press(&s), Verdict::Fired, "the shortcut works again");
        assert_eq!(rx.try_recv(), Ok(InputEvent::TriggerDown(1)));
    }

    #[test]
    fn a_hold_trigger_modifier_does_not_leak_the_menus_keys() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.matcher.lock().unwrap().held.push("k:17".into()); // Ctrl of a held Ctrl+Space trigger
        s.set_forwarding(true);
        assert!(s.forward_key(0x31, true), "Ctrl held from before: 1 still picks, Ctrl+1 never reaches the app");
        assert!(s.forward_key(0x31, false));
        assert!(s.forward_key(40, true), "and the arrows work in hold mode");
        assert!(s.forward_key(40, false));
        s.matcher.lock().unwrap().held.push("k:18".into()); // Alt pressed while open
        assert!(!s.forward_key(0x31, true), "a modifier pressed while open makes it a chord for the OS");
    }
}
