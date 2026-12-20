//! # nervedeck-events
//!
//! Signals about the user's context, kept apart from the things that use them. A *signal* is a
//! named value with a declaration: `core.window.app` (the app in front), `files.extension` (the
//! types of the selected files, reported by the Files plugin). Sources report values to the
//! [`Bus`]; the bus keeps the last value of each; whoever decides something (which profile the
//! overlay opens, which deck profile the phone shows) reads the values and tests them with
//! [`matching`].
//!
//! - **Sources.** The OS ones live in [`sources`] (the window watcher). A plugin
//!   is a source for the signals it declares in its manifest; the host's plugin layer calls
//!   [`Bus::declare`] and [`Bus::set`] for it. Nothing here knows about plugins or the app.
//! - **Demand.** A source runs only while some rule uses its signals: the host calls
//!   [`Bus::set_wanted`] with the ids the profiles' rules mention, and sources start and stop.
//! - **Values.** A signal is *unset* (never reported, cleared, out of scope: a rule never holds
//!   on it, negated or not) or has a value. An empty set is a value ("nothing selected").
//! - **Push only.** Nothing reads a signal on demand. A source reports its value when it starts
//!   watching and again on every change; a signal with no event or hook behind it does not exist.
//!
//! The wire side (declarations, `signal` frames) is `nervedeck_protocol::signals`.

pub mod sources;
pub mod matching;

pub use nervedeck_protocol::signals::{SignalDecl, SignalKind, SignalOption};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// What a rule is tested against: signal id → current value. Unset signals are absent.
pub type Snapshot = HashMap<String, Value>;

/// A signal's value changed (`None`: it became unset).
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub signal: String,
    pub value: Option<Value>,
}

/// A declaration and who reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct Declared {
    /// `core`, or the plugin id.
    pub owner: String,
    pub decl: SignalDecl,
}

type ChangeFn = Arc<dyn Fn(&Change) + Send + Sync>;
type DemandFn = Arc<dyn Fn(&HashSet<String>) + Send + Sync>;

#[derive(Default)]
struct State {
    declared: HashMap<String, Declared>,
    values: Snapshot,
    wanted: HashSet<String>,
}

#[derive(Default)]
struct Inner {
    state: Mutex<State>,
    on_change: Mutex<Vec<ChangeFn>>,
    on_demand: Mutex<Vec<DemandFn>>,
}

/// The registry, the last values and the subscribers. Cheap to clone; every clone is the same bus.
#[derive(Clone, Default)]
pub struct Bus(Arc<Inner>);

/// The owner name of the signals this crate's [`sources`] sources report.
pub const CORE: &str = "core";

impl Bus {
    pub fn new() -> Bus {
        Bus::default()
    }

    // ── Registry ────────────────────────────────────────────────────────────

    /// Register a signal for `owner`. Re-declaring one's own signal replaces it; an id another
    /// owner holds is refused, and so is a malformed one.
    pub fn declare(&self, owner: &str, decl: SignalDecl) -> Result<(), String> {
        if !SignalDecl::valid_id(&decl.id) {
            return Err(format!("\"{}\" is not a signal id (<namespace>.<name>, lowercase)", decl.id));
        }
        if decl.id.starts_with("core.") && owner != CORE {
            return Err(format!("\"{}\": the core. namespace is NerveDeck's own", decl.id));
        }
        let mut st = self.0.state.lock().unwrap();
        if let Some(have) = st.declared.get(&decl.id).filter(|d| d.owner != owner) {
            return Err(format!("\"{}\" is already declared by {}", decl.id, have.owner));
        }
        st.declared.insert(decl.id.clone(), Declared { owner: owner.into(), decl });
        Ok(())
    }

    /// Drop everything `owner` declared (its plugin was removed or stopped for good), with the
    /// values; subscribers see them become unset.
    pub fn forget_owner(&self, owner: &str) {
        let gone: Vec<String> = {
            let mut st = self.0.state.lock().unwrap();
            let ids: Vec<String> = st.declared.iter().filter(|(_, d)| d.owner == owner).map(|(id, _)| id.clone()).collect();
            for id in &ids {
                st.declared.remove(id);
            }
            ids.into_iter().filter(|id| st.values.remove(id).is_some()).collect()
        };
        for signal in gone {
            self.notify(&Change { signal, value: None });
        }
    }

    pub fn declaration(&self, id: &str) -> Option<Declared> {
        self.0.state.lock().unwrap().declared.get(id).cloned()
    }

    /// Every declared signal, by id.
    pub fn declarations(&self) -> Vec<Declared> {
        let mut v: Vec<Declared> = self.0.state.lock().unwrap().declared.values().cloned().collect();
        v.sort_by(|a, b| a.decl.id.cmp(&b.decl.id));
        v
    }

    // ── Values ──────────────────────────────────────────────────────────────

    /// `owner` reports `id`'s value. Dropped (with `Err`) when `owner` doesn't hold the
    /// declaration or the value doesn't fit it (an enum value outside its options). `Ok(true)`
    /// when it changed.
    pub fn set(&self, owner: &str, id: &str, value: &Value) -> Result<bool, String> {
        let accepted = {
            let st = self.0.state.lock().unwrap();
            let d = st.declared.get(id).filter(|d| d.owner == owner).ok_or_else(|| format!("{owner} has no signal \"{id}\""))?;
            d.decl.accept(value).ok_or_else(|| format!("\"{id}\": value {value} does not fit its declaration"))?
        };
        let changed = {
            let mut st = self.0.state.lock().unwrap();
            if st.values.get(id) == Some(&accepted) {
                false
            } else {
                st.values.insert(id.into(), accepted.clone());
                true
            }
        };
        if changed {
            self.notify(&Change { signal: id.into(), value: Some(accepted) });
        }
        Ok(changed)
    }

    /// `owner`'s signal `id` no longer applies. `true` when it had a value.
    pub fn clear(&self, owner: &str, id: &str) -> bool {
        let had = {
            let mut st = self.0.state.lock().unwrap();
            st.declared.get(id).is_some_and(|d| d.owner == owner) && st.values.remove(id).is_some()
        };
        if had {
            self.notify(&Change { signal: id.into(), value: None });
        }
        had
    }

    pub fn get(&self, id: &str) -> Option<Value> {
        self.0.state.lock().unwrap().values.get(id).cloned()
    }

    /// Every set signal's value now.
    pub fn snapshot(&self) -> Snapshot {
        self.0.state.lock().unwrap().values.clone()
    }

    /// Call `f` after every change (on the reporting thread; keep it short).
    pub fn on_change(&self, f: impl Fn(&Change) + Send + Sync + 'static) {
        self.0.on_change.lock().unwrap().push(Arc::new(f));
    }

    fn notify(&self, change: &Change) {
        let subs: Vec<ChangeFn> = self.0.on_change.lock().unwrap().clone();
        for f in subs {
            f(change);
        }
    }

    // ── Demand ──────────────────────────────────────────────────────────────

    /// The signals some rule uses now. Sources start and stop on [`Bus::on_demand`]. Does nothing
    /// when the set is the same as before.
    pub fn set_wanted(&self, ids: HashSet<String>) {
        {
            let mut st = self.0.state.lock().unwrap();
            if st.wanted == ids {
                return;
            }
            st.wanted = ids.clone();
        }
        let subs: Vec<DemandFn> = self.0.on_demand.lock().unwrap().clone();
        for f in subs {
            f(&ids);
        }
    }

    pub fn wanted(&self) -> HashSet<String> {
        self.0.state.lock().unwrap().wanted.clone()
    }

    pub fn is_wanted(&self, id: &str) -> bool {
        self.0.state.lock().unwrap().wanted.contains(id)
    }

    /// Call `f` with the whole wanted set whenever it changes, and once now.
    pub fn on_demand(&self, f: impl Fn(&HashSet<String>) + Send + Sync + 'static) {
        let f: DemandFn = Arc::new(f);
        self.0.on_demand.lock().unwrap().push(f.clone());
        f(&self.wanted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn files() -> SignalDecl {
        SignalDecl::choice("files.extension", "File type", &[("pdf", "PDF"), ("png", "PNG")]).multi()
    }

    #[test]
    fn declares_validates_and_stores() {
        let bus = Bus::new();
        bus.declare("files-linux", files()).unwrap();
        assert!(bus.declare("other", files()).is_err(), "taken by another plugin");
        assert!(bus.declare("files-linux", files()).is_ok(), "its own, again");
        assert!(bus.declare("evil", SignalDecl::new("core.window.app", "x", SignalKind::Text)).is_err(), "core. is reserved");
        assert!(bus.declare("p", SignalDecl::new("nodot", "x", SignalKind::Text)).is_err());

        assert_eq!(bus.set("files-linux", "files.extension", &json!(["PDF"])), Ok(true));
        assert_eq!(bus.get("files.extension"), Some(json!(["pdf"])));
        assert_eq!(bus.set("files-linux", "files.extension", &json!(["pdf"])), Ok(false), "same value: no change");
        assert!(bus.set("files-linux", "files.extension", &json!(["exe"])).is_err(), "not an option");
        assert_eq!(bus.get("files.extension"), Some(json!(["pdf"])), "a refused value changes nothing");
        assert!(bus.set("someone-else", "files.extension", &json!(["pdf"])).is_err());
        assert!(bus.clear("files-linux", "files.extension"));
        assert_eq!(bus.get("files.extension"), None);
    }

    #[test]
    fn subscribers_hear_changes_and_forgetting_unsets() {
        let bus = Bus::new();
        let seen = Arc::new(Mutex::new(vec![]));
        let s = seen.clone();
        bus.on_change(move |c| s.lock().unwrap().push(c.clone()));
        bus.declare("p", files()).unwrap();
        bus.set("p", "files.extension", &json!([])).unwrap();
        bus.forget_owner("p");
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].value, Some(json!([])));
        assert_eq!(seen[1], Change { signal: "files.extension".into(), value: None });
        assert!(bus.declaration("files.extension").is_none());
    }

    #[test]
    fn demand_calls_back_only_on_a_change() {
        let bus = Bus::new();
        let n = Arc::new(AtomicUsize::new(0));
        let c = n.clone();
        bus.on_demand(move |_| {
            c.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(n.load(Ordering::SeqCst), 1, "once at registration");
        let ids: HashSet<String> = ["a.b".to_string()].into();
        bus.set_wanted(ids.clone());
        bus.set_wanted(ids);
        assert_eq!(n.load(Ordering::SeqCst), 2);
        assert!(bus.is_wanted("a.b"));
    }
}
