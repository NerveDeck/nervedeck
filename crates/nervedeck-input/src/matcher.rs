//! Trigger-combo matching shared by every platform backend: which inputs are
//! held, which combos fired, which presses are hidden from other apps, and
//! binding capture. Pure logic — the backend supplies `key_is_down` for
//! stale-key pruning.

use crate::{CapturedBinding, InputEvent, MouseButton};
use crossbeam_channel::Sender;

/// What the hook should do with the event it just reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Pass,
    Hide,
    /// A trigger fired on this press (hidden from other apps if it's a key/button).
    Fired,
}

pub(crate) struct Capture {
    pub tx: Sender<CapturedBinding>,
    pub got: CapturedBinding,
}

/// Tracks every held input id and fires trigger combos. Shared by the hook
/// thread (events) and the backend (set_triggers / capture).
#[derive(Default)]
pub(crate) struct Matcher {
    pub triggers: Vec<(u16, Vec<String>)>,
    pub held: Vec<String>,
    /// Trigger ids currently down (waiting for one of their inputs to lift).
    pub fired: Vec<u16>,
    /// Keys/buttons hidden from other apps until released.
    pub hidden: Vec<String>,
    pub capture: Option<Capture>,
}

/// Keyboard or mouse id: those reach other apps and can be hidden by the hooks.
pub(crate) fn is_kbm(id: &str) -> bool {
    id.starts_with("k:") || id.starts_with("m:")
}

/// While recording, hide keys (so they don't type into the config window) and
/// extra mouse buttons (X1 would navigate it back), but let clicks through.
fn hide_while_recording(id: &str) -> bool {
    id.starts_with("k:") || matches!(id, "m:middle" | "m:x1" | "m:x2")
}

impl Matcher {
    pub fn press(&mut self, id: &str, label: impl FnOnce() -> String, out: &Sender<InputEvent>) -> Verdict {
        let repeat = self.held.iter().any(|h| h == id);
        if !repeat {
            self.held.push(id.to_owned());
        }
        if let Some(cap) = &mut self.capture {
            if !cap.got.inputs.iter().any(|i| i == id) {
                cap.got.inputs.push(id.to_owned());
                cap.got.labels.push(label());
            }
            return if hide_while_recording(id) { Verdict::Hide } else { Verdict::Pass };
        }
        if repeat {
            // Auto-repeat of a trigger key stays hidden; it never re-fires.
            return if self.hidden.iter().any(|h| h == id) { Verdict::Hide } else { Verdict::Pass };
        }
        let held = &self.held;
        let fired = &self.fired;
        let hit = self.triggers.iter().find(|(tid, inputs)| {
            !fired.contains(tid)
                && inputs.iter().any(|i| i == id)
                && inputs.iter().all(|i| held.contains(i))
                // Exact for keys/buttons (Ctrl+Space must not fire on Ctrl+Shift+Space);
                // HID bits may stay latched (mode LEDs, toggles), so they don't block.
                && !held.iter().any(|h| is_kbm(h) && !inputs.contains(h))
        });
        let Some((tid, _)) = hit else { return Verdict::Pass };
        let tid = *tid;
        self.fired.push(tid);
        let _ = out.try_send(InputEvent::TriggerDown(tid));
        if is_kbm(id) {
            self.hidden.push(id.to_owned());
        }
        Verdict::Fired
    }

    pub fn release(&mut self, id: &str, out: &Sender<InputEvent>) -> Verdict {
        self.held.retain(|h| h != id);
        let triggers = &self.triggers;
        self.fired.retain(|tid| {
            let lifted = triggers
                .iter()
                .find(|(t, _)| t == tid)
                .map_or(true, |(_, inputs)| inputs.iter().any(|i| i == id));
            if lifted {
                let _ = out.try_send(InputEvent::TriggerUp(*tid));
            }
            !lifted
        });

        if let Some(cap) = &mut self.capture {
            let recorded = cap.got.inputs.iter().any(|i| i == id);
            if recorded && !cap.got.inputs.iter().any(|i| self.held.contains(i)) {
                let lone_click = matches!(cap.got.inputs.as_slice(), [i] if i == "m:left" || i == "m:right");
                if lone_click {
                    // A bare left/right click can't be a trigger; keep listening.
                    cap.got = CapturedBinding::default();
                } else {
                    // A lone Esc cancels: report an empty binding.
                    if cap.got.inputs == ["k:27"] {
                        cap.got = CapturedBinding::default();
                    }
                    let _ = cap.tx.try_send(std::mem::take(&mut cap.got));
                    self.capture = None;
                }
            }
            return if recorded && hide_while_recording(id) { Verdict::Hide } else { Verdict::Pass };
        }

        if let Some(i) = self.hidden.iter().position(|h| h == id) {
            self.hidden.swap_remove(i);
            return Verdict::Hide;
        }
        Verdict::Pass
    }

    /// Trigger `tid` fired outside the hooks (Windows `RegisterHotKey`, when an
    /// elevated window had focus and the hooks saw nothing). Its inputs count as
    /// held, so a release the hooks do see (the overlay took focus) ends it, and
    /// stale-key pruning ends it otherwise.
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub fn fire_external(&mut self, tid: u16, out: &Sender<InputEvent>) {
        if self.capture.is_some() || self.fired.contains(&tid) {
            return;
        }
        let Some((_, inputs)) = self.triggers.iter().find(|(t, _)| *t == tid) else { return };
        for i in inputs {
            if !self.held.contains(i) {
                self.held.push(i.clone());
            }
        }
        self.fired.push(tid);
        let _ = out.try_send(InputEvent::TriggerDown(tid));
    }

    /// Drop keys whose release we never saw (e.g. it happened on the secure
    /// desktop), so a stuck key can't block every exact-match combo. Keys we
    /// swallowed never reach the OS key state, so they're never judged stale.
    /// `key_is_down(vk)` asks the OS whether a key is physically held.
    pub fn prune_stale_keys(&mut self, current: &str, key_is_down: impl Fn(u32) -> bool, out: &Sender<InputEvent>) {
        if self.capture.is_some() {
            return;
        }
        let hidden = &self.hidden;
        let stale: Vec<String> = self
            .held
            .iter()
            .filter(|h| h.as_str() != current && !hidden.contains(h))
            .filter_map(|h| Some((h, h.strip_prefix("k:")?.parse::<u32>().ok()?)))
            .filter(|(_, vk)| !key_is_down(*vk))
            .map(|(h, _)| h.clone())
            .collect();
        for id in stale {
            self.release(&id, out);
        }
    }
}

pub(crate) fn mouse_id(button: MouseButton) -> &'static str {
    match button {
        MouseButton::Left => "m:left",
        MouseButton::Right => "m:right",
        MouseButton::Middle => "m:middle",
        MouseButton::X1 => "m:x1",
        MouseButton::X2 => "m:x2",
    }
}

pub(crate) fn mouse_label(button: MouseButton) -> String {
    match button {
        MouseButton::Left => "Mouse Left",
        MouseButton::Right => "Mouse Right",
        MouseButton::Middle => "Mouse Middle",
        MouseButton::X1 => "Mouse Back",
        MouseButton::X2 => "Mouse Forward",
    }
    .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher(trigger: &[&str]) -> Matcher {
        Matcher {
            triggers: vec![(7, trigger.iter().map(|s| s.to_string()).collect())],
            ..Matcher::default()
        }
    }

    #[test]
    fn combo_fires_once_exactly_and_releases() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut m = matcher(&["k:17", "h:1:2:FF00:1:3:9"]);
        assert_eq!(m.press("k:17", String::new, &tx), Verdict::Pass);
        assert_eq!(m.press("h:1:2:FF00:1:3:9", String::new, &tx), Verdict::Fired);
        assert_eq!(rx.try_recv(), Ok(InputEvent::TriggerDown(7)));
        // Auto-repeat doesn't re-fire.
        m.press("k:17", String::new, &tx);
        assert!(rx.try_recv().is_err());
        m.release("h:1:2:FF00:1:3:9", &tx);
        assert_eq!(rx.try_recv(), Ok(InputEvent::TriggerUp(7)));
        // An extra key held blocks the exact match.
        m.press("k:16", String::new, &tx);
        assert_eq!(m.press("h:1:2:FF00:1:3:9", String::new, &tx), Verdict::Pass);
    }

    #[test]
    fn external_fire_ends_on_release_and_never_doubles() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let mut m = matcher(&["k:17", "k:32"]);
        m.fire_external(7, &tx);
        m.fire_external(7, &tx);
        assert_eq!(rx.try_recv(), Ok(InputEvent::TriggerDown(7)));
        assert!(rx.try_recv().is_err());
        m.release("k:32", &tx);
        assert_eq!(rx.try_recv(), Ok(InputEvent::TriggerUp(7)));
    }

    #[test]
    fn fired_key_is_hidden_until_released() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let mut m = matcher(&["m:x1"]);
        assert_eq!(m.press("m:x1", String::new, &tx), Verdict::Fired);
        assert_eq!(m.release("m:x1", &tx), Verdict::Hide);
        assert_eq!(m.release("m:x1", &tx), Verdict::Pass);
    }

    #[test]
    fn capture_records_combo_and_ignores_lone_click() {
        let (tx, _rx) = crossbeam_channel::unbounded();
        let (ctx, crx) = crossbeam_channel::bounded(1);
        let mut m = matcher(&[]);
        m.capture = Some(Capture { tx: ctx, got: CapturedBinding::default() });
        m.press("m:left", || "L".into(), &tx);
        m.release("m:left", &tx);
        assert!(crx.try_recv().is_err(), "bare click keeps listening");
        assert_eq!(m.press("k:17", || "Ctrl".into(), &tx), Verdict::Hide);
        m.press("m:x2", || "Fwd".into(), &tx);
        m.release("k:17", &tx);
        m.release("m:x2", &tx);
        let got = crx.try_recv().unwrap();
        assert_eq!(got.inputs, ["k:17", "m:x2"]);
        assert_eq!(got.labels, ["Ctrl", "Fwd"]);
        assert!(m.capture.is_none());
    }

    #[test]
    fn swallowed_keys_are_not_pruned_as_stale() {
        // Nothing is physically held here, just like a key the hook swallowed.
        let nothing_down = |_: u32| false;
        let (tx, _rx) = crossbeam_channel::unbounded();
        let (ctx, crx) = crossbeam_channel::bounded(1);
        let mut m = matcher(&[]);
        m.capture = Some(Capture { tx: ctx, got: CapturedBinding::default() });
        m.press("k:17", || "Ctrl".into(), &tx);
        m.prune_stale_keys("k:32", nothing_down, &tx);
        m.press("k:32", || "Space".into(), &tx);
        assert!(crx.try_recv().is_err(), "Ctrl must not be released by pruning");
        m.release("k:32", &tx);
        m.release("k:17", &tx);
        assert_eq!(crx.try_recv().unwrap().inputs, ["k:17", "k:32"]);

        let mut m = matcher(&["k:17", "k:32"]);
        m.press("k:17", String::new, &tx);
        m.press("k:32", String::new, &tx);
        m.prune_stale_keys("k:65", nothing_down, &tx);
        assert!(m.held.contains(&"k:32".to_string()), "fired trigger key stays held");
        assert!(!m.held.contains(&"k:17".to_string()), "unswallowed key that isn't down is pruned");
    }
}
