//! Devices that are only there when they are asked for: a menu on the screen, which a plugin draws
//! (extension `devicesOnDemand`; the messages are in `nervedeck_protocol::device::on_demand`).
//!
//! This is the opening itself, from the shortcut to the last released key, without the app: what it needs
//! of it is [`Side`]. `menu.rs` connects the two.
//!
//! - **The keys are always released.** [`Sessions::end`] is the one way an opening ends, whoever ends it
//!   (the plugin, Esc, the shortcut, a crash, no answer), and letting go of the keys is the first thing
//!   it does.
//! - **An opening has a number**, which the plugin sends back. What it says about one that is over
//!   (a slow open, a close that crossed a new summon) changes nothing.
//! - **A plugin that hangs is restarted**: one that does not open within [`ANSWER`] of a summon, or does
//!   not close within [`ANSWER`] of a dismiss. Its window would otherwise stay on the screen.

use std::sync::Mutex;
use std::time::Duration;

use nervedeck_protocol::device::on_demand as wire;
use serde_json::{json, Value};

/// How long the plugin has to open after a summon, and to close after a dismiss.
pub const ANSWER: Duration = Duration::from_millis(1500);
const VK_ESCAPE: u32 = 0x1B;
/// What a plugin is told that is late.
const OVER: &str = "this opening is over";

/// What an opening needs of the app. All but `restart` are called while the state is locked, so that
/// what is told is in order: they must not wait for anything, nor ask the [`Sessions`] back.
pub trait Side {
    /// What an opening was made over: the window its choice has to run in.
    type Window: Clone;
    /// Pass the menu's keys on and hide them from the app in front; false lets go of them.
    fn keys(&self, on: bool);
    fn held_modifiers(&self) -> Vec<u32>;
    /// Send the plugin of `device` a device event.
    fn send(&self, device: &str, event: &str, payload: Value);
    /// Call [`Sessions::overdue`] with `deadline` after [`ANSWER`].
    fn later(&self, deadline: u64);
    /// The plugin of `device` hangs.
    fn restart(&self, device: &str);
    /// The menu of `device` is on the screen with `profile`, or (None) it no longer is.
    fn shown(&self, device: &str, profile: Option<&str>);
}

/// What opens a menu: a shortcut, or something without a key to release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trigger {
    /// The shortcut's id, for its release and its second press.
    pub id: u16,
    /// Releasing it chooses or closes; else pressing it again closes.
    pub hold: bool,
}

struct Session<W> {
    id: u64,
    device: String,
    trigger: Trigger,
    /// The profile the shortcut names; None picks one as it opens.
    profile: Option<String>,
    over: W,
    /// The plugin has asked for its view.
    open: bool,
    /// It got the view, and [`Side::shown`] was told.
    shown: bool,
    /// The keys are ours.
    keys: bool,
}

struct State<W> {
    /// Counts openings and deadlines.
    last: u64,
    now: Option<Session<W>>,
    /// A dismissed opening the plugin has not closed yet: its session, its deadline and its device.
    leaving: Option<(u64, u64, String)>,
}

impl<W> State<W> {
    fn next(&mut self) -> u64 {
        self.last += 1;
        self.last
    }
}

/// What the plugin gets to open.
#[derive(Debug, PartialEq)]
pub struct Opening<W> {
    /// The first open of this session; a later one (the plugin lost a message) stays where it is.
    pub first: bool,
    pub profile: Option<String>,
    pub over: W,
}

pub struct Sessions<H: Side> {
    pub host: H,
    state: Mutex<State<H::Window>>,
}

impl<H: Side> Sessions<H> {
    pub fn new(host: H) -> Self {
        Sessions { host, state: Mutex::new(State { last: 0, now: None, leaving: None }) }
    }

    /// What the menu that is open, or about to be, was opened over. None: there is none.
    pub fn over(&self) -> Option<H::Window> {
        self.state.lock().unwrap().now.as_ref().map(|s| s.over.clone())
    }

    /// Whether a menu is open or about to be.
    pub fn is_active(&self) -> bool {
        self.state.lock().unwrap().now.is_some()
    }

    /// Whether the plugin has `device` open.
    pub fn is_open(&self, device: &str) -> bool {
        self.state.lock().unwrap().now.as_ref().is_some_and(|s| s.open && s.device == device)
    }

    /// `trigger` was pressed: open `device` on `profile`, or close it when this is what opened it.
    pub fn press(&self, trigger: Trigger, device: &str, profile: Option<String>, over: H::Window) {
        let mut state = self.state.lock().unwrap();
        if state.now.as_ref().is_some_and(|s| s.trigger.id == trigger.id) {
            // A held one is pressed already.
            if !trigger.hold {
                self.end(state, true);
            }
            return;
        }
        if state.now.is_some() {
            // Another shortcut while a menu is open: its profile instead.
            self.end(state, true);
            state = self.state.lock().unwrap();
        }
        let id = state.next();
        state.now = Some(Session { id, device: device.to_owned(), trigger, profile, over, open: false, shown: false, keys: true });
        // The keys first: the release of every modifier the plugin is told about then reaches it.
        self.host.keys(true);
        let summon = wire::Summon { session: id, hold: trigger.hold, held_modifiers: self.host.held_modifiers() };
        self.host.send(device, wire::SUMMON, serde_json::to_value(summon).unwrap_or_default());
        self.host.later(id);
    }

    /// The shortcut `id` was released, maybe before the plugin has opened.
    pub fn release(&self, id: u16) {
        let state = self.state.lock().unwrap();
        if let Some(s) = state.now.as_ref().filter(|s| s.trigger.id == id && s.trigger.hold) {
            self.host.send(&s.device, wire::TRIGGER_UP, json!({ "session": s.id }));
        }
    }

    /// One of the menu's keys. Esc closes it from here, so it also works when the plugin hangs.
    pub fn key(&self, key: u32, down: bool) {
        let state = self.state.lock().unwrap();
        let Some(s) = state.now.as_ref().filter(|s| s.keys) else { return };
        if key == VK_ESCAPE {
            if down {
                self.end(state, true);
            }
            return;
        }
        self.host.send(&s.device, wire::KEY, serde_json::to_value(wire::Key { session: s.id, key, down }).unwrap_or_default());
    }

    /// The plugin opens the view of `session`. An error when that one is over: it must not show itself.
    /// [`Sessions::opened`] follows once the view is made.
    pub fn open(&self, device: &str, session: u64) -> Result<Opening<H::Window>, String> {
        let mut state = self.state.lock().unwrap();
        let s = state.now.as_mut().filter(|s| s.id == session && s.device == device).ok_or(OVER)?;
        Ok(Opening { first: !std::mem::replace(&mut s.open, true), profile: s.profile.clone(), over: s.over.clone() })
    }

    /// The view of `session` is made and shows `profile`. An error when the opening ended meanwhile: the
    /// view goes again, and the plugin must not show itself.
    pub fn opened(&self, device: &str, session: u64, profile: &str) -> Result<(), String> {
        let mut state = self.state.lock().unwrap();
        let s = state.now.as_mut().filter(|s| s.id == session && s.device == device).ok_or(OVER)?;
        if !std::mem::replace(&mut s.shown, true) {
            self.host.shown(device, Some(profile));
        }
        Ok(())
    }

    /// The plugin has closed `session`.
    pub fn closed(&self, device: &str, session: u64) {
        let mut state = self.state.lock().unwrap();
        if state.leaving.as_ref().is_some_and(|(id, _, d)| *id == session && d == device) {
            state.leaving = None;
        }
        if state.now.as_ref().is_some_and(|s| s.id == session && s.device == device) {
            self.end(state, false);
        }
    }

    /// Close whatever is open.
    pub fn dismiss(&self) {
        self.end(self.state.lock().unwrap(), true);
    }

    /// Close what a trigger `whose` holds for has opened. Its id is about to mean another shortcut.
    pub fn dismiss_opened_by(&self, whose: impl Fn(u16) -> bool) {
        let state = self.state.lock().unwrap();
        if state.now.as_ref().is_some_and(|s| whose(s.trigger.id)) {
            self.end(state, true);
        }
    }

    /// Close what is open on `device`: it was switched off.
    pub fn dismiss_device(&self, device: &str) {
        let state = self.state.lock().unwrap();
        if state.now.as_ref().is_some_and(|s| s.device == device) {
            self.end(state, true);
        }
    }

    /// `device` is gone (detached, its plugin ended): nobody is there to close it.
    pub fn gone(&self, device: &str) {
        let mut state = self.state.lock().unwrap();
        if state.leaving.as_ref().is_some_and(|(_, _, d)| d == device) {
            state.leaving = None;
        }
        if state.now.as_ref().is_some_and(|s| s.device == device) {
            self.end(state, false);
        }
    }

    /// A choice on `device` is about to run: what it has to run in. `closes`: the menu closes with it, so
    /// the keys are let go of now and not when the plugin gets round to closing, for the action may type.
    pub fn choose(&self, device: &str, closes: bool) -> Result<H::Window, String> {
        let mut state = self.state.lock().unwrap();
        let s = state.now.as_mut().filter(|s| s.device == device).ok_or(OVER)?;
        if closes && std::mem::replace(&mut s.keys, false) {
            self.host.keys(false);
        }
        Ok(s.over.clone())
    }

    /// The time for `deadline` is up.
    pub fn overdue(&self, deadline: u64) {
        let mut state = self.state.lock().unwrap();
        let hangs = if state.leaving.as_ref().is_some_and(|(_, d, _)| *d == deadline) {
            state.leaving.take().map(|(_, _, device)| device)
        } else {
            state.now.as_ref().filter(|s| s.id == deadline && !s.open).map(|s| s.device.clone())
        };
        let Some(device) = hangs else { return };
        if state.now.as_ref().is_some_and(|s| s.device == device) {
            self.end(state, false);
        } else {
            drop(state);
        }
        self.host.restart(&device);
    }

    /// The one end of an opening. `tell`: the plugin has to close, and gets [`ANSWER`] for it.
    fn end(&self, mut state: std::sync::MutexGuard<'_, State<H::Window>>, tell: bool) {
        let Some(s) = state.now.take() else { return };
        if s.keys {
            self.host.keys(false);
        }
        if s.shown {
            self.host.shown(&s.device, None);
        }
        if tell {
            let deadline = state.next();
            self.host.send(&s.device, wire::DISMISS, json!({ "session": s.id }));
            self.host.later(deadline);
            state.leaving = Some((s.id, deadline, s.device));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// The app and a plugin that does nothing by itself.
    #[derive(Default)]
    struct Fake {
        keys: Cell<bool>,
        shown: RefCell<Option<String>>,
        sent: RefCell<Vec<(String, Value)>>,
        deadlines: RefCell<Vec<u64>>,
        restarted: RefCell<Vec<String>>,
    }

    impl Side for Fake {
        type Window = &'static str;
        fn keys(&self, on: bool) {
            assert_ne!(self.keys.replace(on), on, "taken or let go twice");
        }
        fn held_modifiers(&self) -> Vec<u32> {
            assert!(self.keys.get(), "read once the keys are watched");
            vec![17]
        }
        fn send(&self, device: &str, event: &str, payload: Value) {
            assert_eq!(device, "menu");
            if event == wire::DISMISS {
                assert!(!self.keys.get(), "the keys are let go of before anything else");
            }
            self.sent.borrow_mut().push((event.to_owned(), payload));
        }
        fn later(&self, deadline: u64) {
            self.deadlines.borrow_mut().push(deadline);
        }
        fn restart(&self, device: &str) {
            assert!(!self.keys.get(), "the keys are let go of before the plugin is stopped");
            self.restarted.borrow_mut().push(device.to_owned());
        }
        fn shown(&self, device: &str, profile: Option<&str>) {
            assert_eq!(device, "menu");
            assert_ne!(self.shown.replace(profile.map(str::to_owned)).as_deref(), profile, "said twice");
        }
    }

    const TOGGLE: Trigger = Trigger { id: 1, hold: false };
    const HOLD: Trigger = Trigger { id: 2, hold: true };

    fn sessions() -> Sessions<Fake> {
        Sessions::new(Fake::default())
    }

    impl Sessions<Fake> {
        fn summon(&self, t: Trigger) -> u64 {
            self.press(t, "menu", None, "editor");
            let (event, payload) = self.host.sent.borrow().last().cloned().unwrap();
            assert_eq!(event, "summon");
            payload["session"].as_u64().unwrap()
        }
        /// Summoned, and opened by the plugin.
        fn summon_open(&self, t: Trigger) -> u64 {
            let id = self.summon(t);
            assert!(self.open("menu", id).unwrap().first);
            self.opened("menu", id, "tools").unwrap();
            id
        }
        /// What was sent since the last call.
        fn events(&self) -> Vec<String> {
            self.host.sent.borrow_mut().drain(..).map(|(e, _)| e).collect()
        }
        fn is_over(&self) {
            assert!(!self.host.keys.get(), "a key is still held back");
            assert!(self.host.shown.borrow().is_none() && !self.is_active());
        }
    }

    #[test]
    fn an_opening_gets_the_keys_and_lets_go_of_them_when_the_plugin_closes() {
        let s = sessions();
        s.press(HOLD, "menu", Some("code".into()), "editor");
        assert_eq!(s.host.sent.borrow()[0], ("summon".into(), json!({ "session": 1, "hold": true, "held_modifiers": [17] })));
        assert_eq!(s.open("menu", 1), Ok(Opening { first: true, profile: Some("code".into()), over: "editor" }));
        assert!(s.is_open("menu") && s.host.shown.borrow().is_none(), "nothing to say until the view is made");
        s.opened("menu", 1, "code").unwrap();
        assert!(s.host.keys.get() && s.host.shown.borrow().as_deref() == Some("code"));
        s.events();
        s.key(0x31, true);
        s.key(0x31, false);
        s.release(HOLD.id);
        assert_eq!(*s.host.sent.borrow(), [
            ("key".to_owned(), json!({ "session": 1, "key": 0x31, "down": true })),
            ("key".to_owned(), json!({ "session": 1, "key": 0x31, "down": false })),
            ("trigger-up".to_owned(), json!({ "session": 1 })),
        ]);
        s.events();
        s.closed("menu", 1);
        s.is_over();
        s.key(0x31, true);
        s.closed("menu", 1);
        s.dismiss();
        assert_eq!(s.events(), [""; 0], "nothing is sent once it is over");
        s.overdue(1);
        assert!(s.host.restarted.borrow().is_empty());
    }

    #[test]
    fn the_shortcut_closes_what_it_opened_and_another_one_opens_its_own() {
        let s = sessions();
        let first = s.summon_open(TOGGLE);
        s.press(TOGGLE, "menu", None, "the menu");
        s.is_over();
        assert_eq!(s.events(), ["summon", "dismiss"]);
        s.closed("menu", first);

        s.summon_open(TOGGLE);
        s.press(HOLD, "menu", Some("other".into()), s.over().unwrap());
        assert_eq!(s.events(), ["summon", "dismiss", "summon"]);
        assert!(s.host.keys.get());
        // Its key repeating, or pressed again before the release was seen.
        s.press(HOLD, "menu", None, "the menu");
        assert_eq!(s.events(), [""; 0]);
        assert_eq!(s.over(), Some("editor"), "still the window the first one was opened over");
        s.release(TOGGLE.id);
        assert_eq!(s.events(), [""; 0], "the release of a shortcut that didn't open it");
    }

    #[test]
    fn a_release_before_the_plugin_has_opened_is_not_lost() {
        let s = sessions();
        s.summon(HOLD);
        s.release(HOLD.id);
        assert_eq!(s.events(), ["summon", "trigger-up"]);
    }

    #[test]
    fn escape_closes_without_the_plugins_help_and_one_that_stays_open_is_restarted() {
        let s = sessions();
        let id = s.summon_open(TOGGLE);
        s.key(27, true);
        s.is_over();
        assert_eq!(s.events(), ["summon", "dismiss"], "the plugin is not asked, it is told");
        let deadline = *s.host.deadlines.borrow().last().unwrap();

        // It closes: all is well.
        s.closed("menu", id);
        s.overdue(deadline);
        assert!(s.host.restarted.borrow().is_empty());

        // It hangs.
        s.summon_open(TOGGLE);
        s.key(27, true);
        let deadline = *s.host.deadlines.borrow().last().unwrap();
        s.overdue(deadline);
        s.overdue(deadline);
        assert_eq!(*s.host.restarted.borrow(), ["menu"]);
        s.is_over();
    }

    #[test]
    fn a_plugin_that_does_not_answer_a_summon_is_restarted() {
        let s = sessions();
        let id = s.summon(TOGGLE);
        s.overdue(id);
        s.is_over();
        assert_eq!(*s.host.restarted.borrow(), ["menu"]);
        assert!(s.open("menu", id).is_err(), "too late: it must not show itself");

        // One that did answer may stay open for as long as it likes.
        let id = s.summon_open(TOGGLE);
        s.overdue(id);
        assert!(s.is_active());
        assert_eq!(s.host.restarted.borrow().len(), 1);
    }

    /// Dismissed just before the summon's own time is up: the plugin still has its full time to close.
    #[test]
    fn the_summons_deadline_does_not_count_for_the_dismiss() {
        let s = sessions();
        let id = s.summon(TOGGLE);
        s.dismiss();
        s.overdue(id);
        assert!(s.host.restarted.borrow().is_empty());
        s.overdue(*s.host.deadlines.borrow().last().unwrap());
        assert_eq!(s.host.restarted.borrow().len(), 1);
    }

    #[test]
    fn a_crash_lets_go_of_the_keys() {
        for open in [false, true] {
            let s = sessions();
            if open {
                s.summon_open(HOLD);
            } else {
                s.summon(HOLD);
            }
            s.gone("another device");
            assert!(s.is_active());
            s.gone("menu");
            s.is_over();
            for d in s.host.deadlines.borrow().iter() {
                s.overdue(*d);
            }
            assert!(s.host.restarted.borrow().is_empty(), "it is gone already");
        }
    }

    /// The plugin's messages about the last opening arrive while the next one is under way.
    #[test]
    fn late_messages_do_not_reach_the_next_opening() {
        let s = sessions();
        let first = s.summon(TOGGLE);
        s.dismiss();
        let second = s.summon(TOGGLE);
        assert!(s.open("menu", first).is_err());
        s.closed("menu", first);
        assert!(s.is_active() && s.host.keys.get(), "closing the first one does not end the second");
        assert!(s.open("another device", second).is_err());
        assert!(s.open("menu", second).unwrap().first);
        assert!(!s.open("menu", second).unwrap().first, "it asks for its view again");
    }

    #[test]
    fn a_choice_lets_go_of_the_keys_before_its_action_runs() {
        let s = sessions();
        let id = s.summon_open(TOGGLE);
        assert!(s.choose("another device", true).is_err());
        assert_eq!(s.choose("menu", false), Ok("editor"));
        assert!(s.host.keys.get(), "a dial is turned with the menu open");
        assert_eq!(s.choose("menu", true), Ok("editor"));
        assert!(!s.host.keys.get() && s.is_active());
        s.events();
        s.key(0x31, true);
        assert_eq!(s.events(), [""; 0], "what the action types is not for the menu");
        assert_eq!(s.choose("menu", true), Ok("editor"), "its key up, a moment later");
        s.closed("menu", id);
        s.is_over();
        assert!(s.choose("menu", true).is_err());
    }

    /// The view takes a moment to make: Esc, or another shortcut, can come first.
    #[test]
    fn an_opening_that_ends_while_its_view_is_made_is_never_shown() {
        let s = sessions();
        let id = s.summon(TOGGLE);
        assert!(s.open("menu", id).is_ok());
        s.key(27, true);
        assert!(s.opened("menu", id, "tools").is_err());
        s.is_over();
        let next = s.summon(TOGGLE);
        assert!(s.opened("menu", id, "tools").is_err() && !s.is_open("menu"), "nor does it count for the next one");
        s.open("menu", next).unwrap();
        s.opened("menu", next, "tools").unwrap();
        s.opened("menu", next, "tools").unwrap();
    }

    #[test]
    fn new_shortcuts_close_only_what_a_shortcut_opened() {
        let s = sessions();
        let id = s.summon_open(TOGGLE);
        s.dismiss_opened_by(|id| id != TOGGLE.id);
        assert!(s.is_active());
        s.dismiss_opened_by(|id| id == TOGGLE.id);
        s.is_over();
        assert_eq!(s.events(), ["summon", "dismiss"]);
        s.closed("menu", id);
        // Summoned, and not open yet: the plugin that has just attached.
        let id = s.summon(HOLD);
        s.dismiss_opened_by(|id| id != HOLD.id);
        assert!(s.open("menu", id).unwrap().first);
    }

    #[test]
    fn a_device_switched_off_is_told_to_close_and_others_stay() {
        let s = sessions();
        let id = s.summon_open(TOGGLE);
        s.dismiss_device("another device");
        assert!(s.is_active());
        s.dismiss_device("menu");
        s.is_over();
        assert_eq!(s.events(), ["summon", "dismiss"]);
        s.closed("menu", id);
        s.overdue(*s.host.deadlines.borrow().last().unwrap());
        assert!(s.host.restarted.borrow().is_empty());
    }
}
