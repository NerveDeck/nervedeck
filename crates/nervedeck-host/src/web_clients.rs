use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use tokio::sync::{oneshot, watch, Notify};

use nervedeck_core::config;

/// Approval prompts: at most one pending per IP, this many in total, and an IP
/// that was just denied must wait `DENY_COOLDOWN` before prompting again.
const MAX_PENDING_TOTAL: usize = 3;
const DENY_COOLDOWN: Duration = Duration::from_secs(30);

/// The phone modes one paired phone may use (Devices → the phone): defined with the protocol
/// (`nervedeck-link-protocol`), which also decides what each mode lets through.
pub use nervedeck_link_protocol::Features as Permissions;

/// An approved phone. Since the encrypted link (PHONE_NEXT_PLAN F2) a phone is known by its
/// Noise static key (`public_key`, base64); entries from before that (a bearer `token`, no
/// key) can't connect any more and are dropped when the list is read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovedClient {
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
    pub label: String,
    pub approved_at: String,
    /// The phone's own stable id (sent in its hello since phone app 1.0): one entry per phone,
    /// so pairing the same phone again replaces its old entry instead of adding another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone_id: Option<String>,
    /// None only in files from before permissions: Deck only, like a new phone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Permissions>,
    /// Devices → the phone → Background: the SHA-256 of its own background image
    /// (`phone_backgrounds/<hash>.jpg`), if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// The phone's screen in dp as it last reported it (`set_device_info`), so Devices can draw
    /// it true to shape. Informational; None until the phone has connected with a version that sends it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<Screen>,
    /// The deck profile this phone is locked to (its deck's lock, `deck_views`), or None.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_lock: Option<String>,
    /// The kind of profile this device shows (a plugin's device brings its own). None = `grid`,
    /// what every phone is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_type: Option<String>,
    /// The profiles this device may use (Devices → the device → Profiles). None = every profile
    /// of its type, new ones included.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_profiles: Option<Vec<String>>,
    /// The profile this device's deck starts on (its own default). None = the first it may use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deck_default: Option<String>,
}

/// A device's screen in dp (the shape as held when it reported, portrait or landscape).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub width: u32,
    pub height: u32,
}

impl Screen {
    /// Sizes a real screen can have (dp); anything else is ignored.
    pub fn new(width: f64, height: f64) -> Option<Screen> {
        let ok = |v: f64| v.is_finite() && (100.0..=10_000.0).contains(&v);
        (ok(width) && ok(height)).then(|| Screen { width: width.round() as u32, height: height.round() as u32 })
    }
}

impl ApprovedClient {
    /// A paired phone is a deck (an older file's mouse / keyboard / gamepad / presenter keys are ignored).
    pub fn permissions(&self) -> Permissions {
        Permissions { deck: true }
    }

    pub fn profile_type(&self) -> &str {
        self.profile_type.as_deref().unwrap_or(nervedeck_core::deck::GRID_TYPE)
    }
}

/// What the user decided on a pairing prompt (the link crate's type).
pub use nervedeck_link_host::PairDecision as ApprovalOutcome;

struct PendingEntry {
    tx: oneshot::Sender<ApprovalOutcome>,
    label: String,
    addr: String,
    ip: IpAddr,
    /// The pairing code the phone shows too (LAN-scan pairing), for the approval prompt.
    code: Option<String>,
    /// They are shown in the order they came, so that none moves while the user is about to approve it.
    seq: u64,
}

struct LiveConn {
    client_id: String,
    addr: String,
    cancel: Arc<Notify>,
    /// The link watches this for permission changes and ends the session when it is dropped, so the
    /// connection holds it even though a phone's permissions never change.
    _perms: watch::Sender<Permissions>,
    /// Frames for this connection only (its `theme` event).
    out: tokio::sync::mpsc::UnboundedSender<String>,
    /// Raw frames for this connection (an event with its images; binary mode only).
    out_bytes: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
}


#[derive(Default)]
pub struct WebClients {
    pending: Mutex<HashMap<String, PendingEntry>>,
    live: Mutex<HashMap<u64, LiveConn>>,
    denied_at: Mutex<HashMap<IpAddr, Instant>>,
    seq: AtomicU64,
}

impl WebClients {
    pub fn next_conn_id(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed)
    }

    pub fn register_pending(
        &self,
        client_id: &str,
        label: &str,
        addr: std::net::SocketAddr,
        code: Option<&str>,
    ) -> Result<oneshot::Receiver<ApprovalOutcome>, &'static str> {
        let ip = addr.ip();
        let mut denied = self.denied_at.lock().unwrap();
        denied.retain(|_, at| at.elapsed() < DENY_COOLDOWN);
        if denied.contains_key(&ip) {
            return Err("recently denied; try again later");
        }
        drop(denied);
        let mut pending = self.pending.lock().unwrap();
        if pending.len() >= MAX_PENDING_TOTAL || pending.values().any(|e| e.ip == ip) {
            return Err("too many pending approval requests");
        }
        let (tx, rx) = oneshot::channel();
        pending.insert(
            client_id.to_owned(),
            PendingEntry {
                tx,
                label: label.to_owned(),
                addr: addr.to_string(),
                ip,
                code: code.map(str::to_owned),
                seq: self.next_conn_id(),
            },
        );
        Ok(rx)
    }

    pub fn drop_pending(&self, client_id: &str) {
        self.pending.lock().unwrap().remove(client_id);
    }

    pub fn resolve_pending(&self, client_id: &str, outcome: ApprovalOutcome) -> bool {
        if let Some(entry) = self.pending.lock().unwrap().remove(client_id) {
            if matches!(outcome, ApprovalOutcome::Deny(_)) {
                self.denied_at.lock().unwrap().insert(entry.ip, Instant::now());
            }
            let _ = entry.tx.send(outcome);
            true
        } else {
            false
        }
    }

    pub fn register_live(
        &self,
        conn_id: u64,
        client_id: &str,
        addr: std::net::SocketAddr,
        perms: watch::Sender<Permissions>,
        out: tokio::sync::mpsc::UnboundedSender<String>,
        out_bytes: tokio::sync::mpsc::UnboundedSender<Vec<u8>>,
    ) -> Arc<Notify> {
        let cancel = Arc::new(Notify::new());
        self.live.lock().unwrap().insert(
            conn_id,
            LiveConn {
                client_id: client_id.to_owned(),
                addr: addr.ip().to_string(),
                cancel: Arc::clone(&cancel),
                _perms: perms,
                out,
                out_bytes,
            },
        );
        cancel
    }

    /// Returns the device whose connection it was when no other connection of it is left.
    pub fn unregister_live(&self, conn_id: u64) -> Option<String> {
        let mut live = self.live.lock().unwrap();
        let gone = live.remove(&conn_id)?.client_id;
        (!live.values().any(|c| c.client_id == gone)).then_some(gone)
    }

    /// Send `frame` to every open connection of device `id`.
    pub fn send_to(&self, id: &str, frame: &str) {
        for conn in self.live.lock().unwrap().values() {
            if conn.client_id == id {
                let _ = conn.out.send(frame.to_owned());
            }
        }
    }

    /// Send a raw frame (`nervedeck_link_protocol::binary`) to every open connection of device `id`;
    /// the link drops it where it is not in binary mode.
    pub fn send_bytes_to(&self, id: &str, frame: &[u8]) {
        for conn in self.live.lock().unwrap().values() {
            if conn.client_id == id {
                let _ = conn.out_bytes.send(frame.to_vec());
            }
        }
    }

    /// Connected remote decks.
    pub fn live_count(&self) -> usize {
        self.live.lock().unwrap().len()
    }

    fn cancel_live(&self, client_id: &str) {
        let guard = self.live.lock().unwrap();
        for conn in guard.values() {
            if conn.client_id == client_id {
                conn.cancel.notify_one();
            }
        }
    }

    pub fn list_json(&self) -> serde_json::Value {
        let approved = load_approved();
        let live = self.live.lock().unwrap();
        // client id → the address it is connected from.
        let connected: HashMap<&str, &str> =
            live.values().map(|c| (c.client_id.as_str(), c.addr.as_str())).collect();
        let pending = self.pending.lock().unwrap();

        let approved_json: Vec<serde_json::Value> = approved
            .iter()
            .map(|c| {
                serde_json::json!({
                    "id": c.id,
                    "label": c.label,
                    "approved_at": c.approved_at,
                    "connected": connected.contains_key(c.id.as_str()),
                    "addr": connected.get(c.id.as_str()),
                    "permissions": c.permissions(),
                    "background": c.background,
                    "screen": c.screen,
                    "profile_type": c.profile_type(),
                    "deck_profiles": c.deck_profiles,
                    "deck_default": c.deck_default,
                })
            })
            .collect();

        let mut pending: Vec<_> = pending.iter().collect();
        pending.sort_by_key(|(_, e)| e.seq);
        let pending_json: Vec<serde_json::Value> = pending
            .into_iter()
            .map(|(id, e)| serde_json::json!({ "id": id, "label": e.label, "addr": e.addr, "code": e.code }))
            .collect();

        serde_json::json!({ "approved": approved_json, "pending": pending_json })
    }

    /// The devices connected now, each once.
    pub fn connected(&self) -> std::collections::BTreeSet<String> {
        self.live.lock().unwrap().values().map(|c| c.client_id.clone()).collect()
    }

    /// Devices → phone `id` → Background (`hash` of its image, None for no picture). Returns the
    /// hash it had, so the caller can drop that image when nothing uses it any more.
    pub fn set_background(&self, id: &str, hash: Option<String>) -> Option<Option<String>> {
        let mut list = load_approved();
        let entry = list.iter_mut().find(|c| c.id == id)?;
        let old = std::mem::replace(&mut entry.background, hash);
        save_approved(&list);
        Some(old)
    }

    /// Phone `id` reported its screen size (`set_device_info`). Saved only when it changed, which is the answer.
    pub fn set_screen(&self, id: &str, screen: Screen) -> bool {
        let mut list = load_approved();
        let Some(entry) = list.iter_mut().find(|c| c.id == id && c.screen != Some(screen)) else { return false };
        entry.screen = Some(screen);
        save_approved(&list);
        true
    }

    /// Rename phone `id` (its name in Devices; the phone sends a generic one).
    pub fn rename(&self, id: &str, label: &str) -> bool {
        let label = label.trim();
        if label.is_empty() {
            return false;
        }
        let mut list = load_approved();
        let Some(entry) = list.iter_mut().find(|c| c.id == id) else { return false };
        entry.label = label.chars().take(60).collect();
        save_approved(&list);
        true
    }

    pub fn revoke(&self, id: &str) -> bool {
        let mut list = load_approved();
        let before = list.len();
        list.retain(|c| c.id != id);
        let removed = list.len() != before;
        if removed {
            save_approved(&list);
            self.cancel_live(id);
        }
        if self.resolve_pending(id, ApprovalOutcome::Deny("revoked".into())) {
            return true;
        }
        removed
    }
}

fn now_unix_secs() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
        .to_string()
}

/// The paired phones: `approved-clients.json`, read once and kept (see `file_cache`). Every write
/// goes through [`save_approved`], so the list here is what the file holds.
static APPROVED: crate::file_cache::ListCache<ApprovedClient> = crate::file_cache::ListCache::new();

fn read_approved_file() -> Vec<ApprovedClient> {
    let text = config::read_approved_clients().unwrap_or_else(|_| "[]".to_owned());
    let list: Vec<ApprovedClient> = serde_json::from_str(&text).unwrap_or_default();
    list.into_iter().filter(|c| c.public_key.is_some()).collect()
}

pub fn load_approved() -> Vec<ApprovedClient> {
    APPROVED.get(read_approved_file)
}

fn save_approved(list: &[ApprovedClient]) {
    if let Ok(text) = serde_json::to_string_pretty(list) {
        if let Err(e) = config::write_approved_clients(&text) {
            log::warn!("approved-clients.json could not be written: {e:#}");
        }
        // What the next start would read: a phone with no key is not kept.
        APPROVED.set(list.iter().filter(|c| c.public_key.is_some()).cloned().collect());
    }
}

/// Lock phone `id`'s deck to `profile` (None: unlocked). Saved only when it changed.
pub fn set_deck_lock(id: &str, profile: Option<String>) {
    let mut list = load_approved();
    let Some(entry) = list.iter_mut().find(|c| c.id == id) else { return };
    if entry.deck_lock == profile {
        return;
    }
    entry.deck_lock = profile;
    save_approved(&list);
}

/// Devices → a device → Profiles: the profiles it may use (None = all of its type) and its own
/// default. False when there is no such device.
pub fn set_deck_scope(id: &str, profiles: Option<Vec<String>>, default: Option<String>) -> bool {
    let mut list = load_approved();
    let Some(entry) = list.iter_mut().find(|c| c.id == id) else { return false };
    entry.deck_profiles = profiles;
    entry.deck_default = default;
    save_approved(&list);
    true
}

/// The approved phone with this Noise static key (base64).
pub fn approved_by_key(public_key: &str) -> Option<ApprovedClient> {
    load_approved().into_iter().find(|c| c.public_key.as_deref() == Some(public_key))
}

/// `list` with `entry` added: replaces an entry with the same client id, phone id or key.
fn with_approved(mut list: Vec<ApprovedClient>, entry: ApprovedClient) -> Vec<ApprovedClient> {
    list.retain(|c| {
        c.id != entry.id
            && !same_phone(c, entry.phone_id.as_deref())
            && (entry.public_key.is_none() || c.public_key != entry.public_key)
    });
    list.push(entry);
    list
}

fn same_phone(c: &ApprovedClient, phone_id: Option<&str>) -> bool {
    phone_id.is_some() && c.phone_id.as_deref() == phone_id
}

/// The phone `id` connected reporting `phone_id`: record it there and drop any other entry
/// of the same phone (an older pairing). None = unchanged.
fn with_phone_id(list: &[ApprovedClient], id: &str, phone_id: &str) -> Option<Vec<ApprovedClient>> {
    let own = list.iter().find(|c| c.id == id)?;
    let stale = list.iter().any(|c| c.id != id && c.phone_id.as_deref() == Some(phone_id));
    if own.phone_id.as_deref() == Some(phone_id) && !stale {
        return None;
    }
    Some(
        list.iter()
            .filter(|c| c.id == id || c.phone_id.as_deref() != Some(phone_id))
            .map(|c| {
                let mut c = c.clone();
                if c.id == id {
                    c.phone_id = Some(phone_id.to_owned());
                }
                c
            })
            .collect(),
    )
}

pub fn add_approved(id: &str, label: &str, phone_id: Option<&str>, public_key: &str) -> Permissions {
    let entry = ApprovedClient {
        id: id.to_owned(),
        token: String::new(),
        public_key: Some(public_key.to_owned()),
        label: label.to_owned(),
        approved_at: now_unix_secs(),
        phone_id: phone_id.map(str::to_owned),
        permissions: Some(Permissions::default()),
        background: None,
        screen: None,
        deck_lock: None,
        profile_type: None,
        deck_profiles: None,
        deck_default: None,
    };
    save_approved(&with_approved(load_approved(), entry));
    Permissions::default()
}

/// See [`with_phone_id`].
pub fn note_phone_id(id: &str, phone_id: &str) {
    if let Some(list) = with_phone_id(&load_approved(), id, phone_id) {
        save_approved(&list);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(id: &str, key: &str, phone: Option<&str>) -> ApprovedClient {
        ApprovedClient {
            id: id.into(),
            token: String::new(),
            public_key: Some(key.into()),
            label: "NerveDeck on Android".into(),
            approved_at: "0".into(),
            phone_id: phone.map(Into::into),
            permissions: None,
            background: None,
            screen: None,
            deck_lock: None,
            profile_type: None,
            deck_profiles: None,
            deck_default: None,
        }
    }

    #[test]
    fn the_first_to_ask_stays_the_first() {
        let clients = WebClients::default();
        let asks: Vec<_> = (1..=3).map(|n| clients.register_pending(&format!("p{n}"), "Phone", format!("10.0.0.{n}:5000").parse().unwrap(), (n == 2).then_some("123456")).unwrap()).collect();
        let waiting = |clients: &WebClients| {
            let phones: nervedeck_api::Phones = serde_json::from_value(clients.list_json()).unwrap();
            phones.pending.into_iter().map(|p| (p.id, p.code)).collect::<Vec<_>>()
        };
        let is = |ids: &[(&str, Option<&str>)]| ids.iter().map(|(id, code)| ((*id).to_owned(), code.map(str::to_owned))).collect::<Vec<_>>();
        assert_eq!(waiting(&clients), is(&[("p1", None), ("p2", Some("123456")), ("p3", None)]));
        assert!(clients.resolve_pending("p1", ApprovalOutcome::Deny("no".into())));
        assert_eq!(waiting(&clients), is(&[("p2", Some("123456")), ("p3", None)]));
        drop(asks);
    }

    #[test]
    fn a_new_phone_gets_the_deck_only() {
        assert!(client("a", "k1", None).permissions().deck, "no permissions saved = a new phone");
        assert_eq!(client("a", "k1", None).permissions(), Permissions::default());
    }

    #[test]
    fn pairing_the_same_phone_again_replaces_its_entry() {
        let list = vec![client("a", "t1", Some("p1")), client("b", "t2", Some("p2"))];
        let out = with_approved(list, client("c", "t3", Some("p1")));
        let ids: Vec<_> = out.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["b", "c"]);
    }

    #[test]
    fn pairings_without_a_phone_id_merge_only_by_key() {
        let list = vec![client("a", "k1", None)];
        assert_eq!(with_approved(list.clone(), client("b", "k2", None)).len(), 2);
        let out = with_approved(list, client("b", "k1", None));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "b");
    }

    #[test]
    fn a_reported_phone_id_is_recorded_and_older_duplicates_dropped() {
        let list = vec![client("a", "t1", None), client("b", "t2", Some("p1")), client("c", "t3", Some("p2"))];
        let out = with_phone_id(&list, "a", "p1").expect("changed");
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].phone_id.as_deref(), Some("p1"));
        assert_eq!(out[0].id, "a");
        assert_eq!(out[1].id, "c");
        assert!(with_phone_id(&out, "a", "p1").is_none(), "nothing left to change");
        assert!(with_phone_id(&out, "unknown", "p1").is_none());
    }

    /// A device saved before profile types loads as a grid device with every grid profile and no
    /// default of its own; the new fields are not written while unset.
    #[test]
    fn an_old_device_file_is_a_grid_device_with_all_profiles() {
        let old = r#"{ "id": "a", "label": "Phone", "approved_at": "1", "public_key": "k" }"#;
        let c: ApprovedClient = serde_json::from_str(old).unwrap();
        assert_eq!(c.profile_type(), "grid");
        assert!(c.deck_profiles.is_none() && c.deck_default.is_none());
        let text = serde_json::to_string(&c).unwrap();
        assert!(!text.contains("deck_profiles") && !text.contains("deck_default") && !text.contains("profile_type"));
        let mut set = c.clone();
        set.deck_profiles = Some(vec!["p1".into()]);
        set.deck_default = Some("p1".into());
        let back: ApprovedClient = serde_json::from_str(&serde_json::to_string(&set).unwrap()).unwrap();
        assert_eq!((back.deck_profiles, back.deck_default), (Some(vec!["p1".to_owned()]), Some("p1".to_owned())));
    }
}
