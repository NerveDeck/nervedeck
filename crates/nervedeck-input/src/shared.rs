//! State shared by a platform backend's hook thread, the HID readers and the
//! backend handle, plus the platform-neutral bits of event handling.

use crate::matcher::{mouse_id, mouse_label, Capture, Matcher, Verdict};
use crate::{CapturedBinding, InputEvent, MouseButton};
use crossbeam_channel::Sender;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

/// Keys the open overlay always consumes: Esc, Enter, arrows. The open profile's item keys
/// (digits, letters…) are added per open with `set_overlay_keys`.
const OVERLAY_KEYS: [u32; 6] = [27, 13, 37, 38, 39, 40];
/// Side-agnostic modifier ids, as the matcher holds them.
const MODIFIERS: [&str; 4] = ["k:16", "k:17", "k:18", "k:91"];

pub(crate) struct Shared {
    pub sender: Sender<InputEvent>,
    pub matcher: Mutex<Matcher>,
    /// The overlay is open: keys are forwarded as `InputEvent::Key` (see `forward_key`).
    pub forward_keys: AtomicBool,
    /// Keys whose press was forwarded, so their release is hidden too (even
    /// after forwarding stops). Releases of keys pressed before the overlay
    /// opened always reach the OS, so modifiers can't get stuck.
    pub forwarded_down: Mutex<Vec<u32>>,
    /// The open overlay's own keys (its items' keys), hidden like `OVERLAY_KEYS`.
    pub overlay_keys: Mutex<Vec<u32>>,
    /// Modifiers already held when the overlay opened (a hold-mode trigger's). They don't
    /// stop the overlay's keys from being hidden; only modifiers pressed while it is open do.
    pub open_modifiers: Mutex<Vec<&'static str>>,
}

impl Shared {
    pub fn new(sender: Sender<InputEvent>) -> Self {
        Self {
            sender,
            matcher: Mutex::new(Matcher::default()),
            forward_keys: AtomicBool::new(false),
            forwarded_down: Mutex::new(Vec::new()),
            overlay_keys: Mutex::new(Vec::new()),
            open_modifiers: Mutex::new(Vec::new()),
        }
    }

    /// The overlay opened (forward keys to it) or closed. Opening remembers which modifiers are
    /// already down; closing forgets the overlay's keys.
    pub fn set_forwarding(&self, on: bool) {
        if on {
            let m = self.matcher.lock().unwrap();
            *self.open_modifiers.lock().unwrap() =
                MODIFIERS.iter().copied().filter(|k| m.held.iter().any(|h| h == k)).collect();
        } else {
            self.overlay_keys.lock().unwrap().clear();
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

    /// Keys the next (or open) overlay uses besides Esc, Enter and the arrows.
    pub fn set_overlay_keys(&self, keys: Vec<u32>) {
        *self.overlay_keys.lock().unwrap() = keys;
    }

    pub fn set_triggers(&self, triggers: Vec<(u16, Vec<String>)>) {
        let mut m = self.matcher.lock().unwrap();
        m.triggers = triggers;
        m.fired.clear();
    }

    /// Record the next combo: every key, button or HID control pressed until
    /// all of them are released again. `None` on timeout; an empty binding
    /// when the user cancelled with a lone Esc.
    pub fn capture_binding(&self, timeout: Duration) -> Option<CapturedBinding> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.matcher.lock().unwrap().capture = Some(Capture { tx, got: CapturedBinding::default() });
        let result = rx.recv_timeout(timeout).ok();
        self.matcher.lock().unwrap().capture = None;
        result
    }

    /// End a running `capture_binding` now, as if cancelled with Esc (an empty binding).
    pub fn cancel_capture(&self) {
        if let Some(cap) = self.matcher.lock().unwrap().capture.take() {
            let _ = cap.tx.try_send(CapturedBinding::default());
        }
    }

    /// Forward a key to the open overlay; true hides it from other apps. Only the
    /// keys the overlay acts on (Esc, Enter, arrows, its item keys) are hidden, and only
    /// with no modifier pressed since it opened; everything else, e.g. Win+Shift+S,
    /// still reaches the OS.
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
            let overlay_key = OVERLAY_KEYS.contains(&vk) || self.overlay_keys.lock().unwrap().contains(&vk);
            let hide = forwarding && overlay_key && !new_modifier;
            if hide && !pressed.contains(&vk) {
                pressed.push(vk);
            }
            hide
        } else {
            let was = pressed.iter().position(|k| *k == vk).map(|i| pressed.swap_remove(i));
            was.is_some()
        };
        if forwarding {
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
        let waiter = std::thread::spawn(move || s2.capture_binding(std::time::Duration::from_secs(5)));
        while s.matcher.lock().unwrap().capture.is_none() {
            std::thread::yield_now();
        }
        s.cancel_capture();
        let got = waiter.join().unwrap().expect("returns at once, not on timeout");
        assert!(got.inputs.is_empty());
    }

    #[test]
    fn forwarded_keys_hide_their_release_but_earlier_presses_reach_the_os() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        assert!(!s.forward_key(17, true), "Ctrl pressed before the overlay opens passes");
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
    fn os_chords_pass_through_the_open_overlay() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.forward_keys.store(true, Ordering::SeqCst);
        assert!(!s.forward_key(65, true), "plain letters reach the OS");
        assert_eq!(rx.try_recv(), Ok(InputEvent::Key { vk: 65, down: true }), "but the overlay still sees them");
        assert!(!s.forward_key(65, false));
        s.matcher.lock().unwrap().held.push("k:91".into()); // Win held
        assert!(!s.forward_key(91, true), "Win reaches the OS");
        assert!(!s.forward_key(39, true), "Win+Right reaches the OS");
        assert!(!s.forward_key(39, false));
        s.matcher.lock().unwrap().held.clear();
        assert!(s.forward_key(39, true), "a bare arrow drives the overlay");
        assert!(s.forward_key(39, false));
    }

    #[test]
    fn item_keys_are_hidden_only_while_their_overlay_is_open() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.set_overlay_keys(vec![0x31, 0x41]);
        s.set_forwarding(true);
        assert!(s.forward_key(0x31, true), "an item key runs the item, not typed into the app");
        assert!(s.forward_key(0x31, false));
        assert!(!s.forward_key(0x42, true), "a key no item uses still reaches the app");
        assert!(!s.forward_key(0x42, false));
        s.set_forwarding(false);
        s.set_forwarding(true);
        assert!(!s.forward_key(0x31, true), "closing forgets the last overlay's keys");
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
    fn a_hold_trigger_modifier_does_not_leak_the_overlay_keys() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let s = Shared::new(tx);
        s.matcher.lock().unwrap().held.push("k:17".into()); // Ctrl of a held Ctrl+Space trigger
        s.set_overlay_keys(vec![0x31]);
        s.set_forwarding(true);
        assert!(s.forward_key(0x31, true), "Ctrl held from before: 1 still picks, Ctrl+1 never reaches the app");
        assert!(s.forward_key(0x31, false));
        assert!(s.forward_key(40, true), "and the arrows work in hold mode");
        assert!(s.forward_key(40, false));
        s.matcher.lock().unwrap().held.push("k:18".into()); // Alt pressed while open
        assert!(!s.forward_key(0x31, true), "a modifier pressed while open makes it a chord for the OS");
    }
}
