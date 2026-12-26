//! What the engine's parts share. Everything that acts for the user gets a [`Host`]; what needs a window or
//! ends the process goes through its [`Shell`].

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use serde::Serialize;
use serde_json::Value;

use crate::companion_hub::Hub;
use crate::companion_state::CompanionStates;
use crate::control_api::ControlApi;
use crate::deck_views::DeckViews;
use crate::menu::Menu;
use crate::plugin_devices::PluginDevices;
use crate::plugin_host::{ControlBus, PluginHost, StateCache};
use crate::plugins::PluginManager;
use crate::updates::UpdateState;
use crate::web_clients::WebClients;
use crate::{GatewayState, ProfileDoc};

/// The engine's shared parts. Copied like a pointer.
#[derive(Clone)]
pub struct Host(Arc<Parts>);

impl std::ops::Deref for Host {
    type Target = Parts;
    fn deref(&self) -> &Parts {
        &self.0
    }
}

pub struct Parts {
    /// The version a release gives the app (`tauri.conf.json`), which updates are compared with.
    pub version: String,
    pub profiles: ProfileDoc,
    /// The plugins' processes and their catalog.
    pub plugins: PluginManager,
    /// The connected plugins and what is placed of them.
    pub plugin_host: PluginHost,
    /// What plugins report about placed items. In memory only: they report it again when they connect.
    pub states: StateCache,
    pub companions: CompanionStates,
    /// Events for the connected phones.
    pub bus: ControlBus,
    pub clients: Arc<WebClients>,
    pub views: DeckViews,
    pub devices: PluginDevices,
    pub gateway: GatewayState,
    pub updates: UpdateState,

    // Only there once they were started, and some never are.
    pub signals: OnceLock<nervedeck_events::Bus>,
    pub menu: OnceLock<Arc<Menu>>,
    pub hub: OnceLock<Arc<Hub>>,
    pub control_api: OnceLock<Arc<ControlApi>>,
    shell: OnceLock<Box<dyn Shell>>,
}

/// What the engine needs from whatever shows its window.
pub trait Shell: Send + Sync {
    /// An event for the window; lost when none is open.
    fn send(&self, event: &str, payload: Value);
    /// Ask for a file of a kind (`Log`, `["log", "txt"]`). These three wait for the user; `None`: cancelled.
    fn pick_file(&self, kind: &str, extensions: &[&str]) -> Option<PathBuf>;
    fn pick_folder(&self) -> Option<PathBuf>;
    fn save_file(&self, kind: &str, extensions: &[&str], name: &str) -> Option<PathBuf>;
    /// A plugin's settings page in a window of its own.
    fn open_page(&self, id: &str, title: &str, url: &str) -> Result<(), String>;
    /// Windows and macOS update by quitting, Linux and macOS by a restart.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    fn quit(&self);
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    fn restart(&self) -> !;
}

impl Host {
    pub fn new(version: String) -> Host {
        let (bus, _) = tokio::sync::broadcast::channel::<String>(256);
        Host(Arc::new(Parts {
            version,
            profiles: Default::default(),
            plugins: Default::default(),
            plugin_host: Default::default(),
            states: Default::default(),
            companions: Default::default(),
            bus: Arc::new(bus),
            clients: Default::default(),
            views: Default::default(),
            devices: Default::default(),
            gateway: Default::default(),
            updates: Default::default(),
            signals: OnceLock::new(),
            menu: OnceLock::new(),
            hub: OnceLock::new(),
            control_api: OnceLock::new(),
            shell: OnceLock::new(),
        }))
    }

    /// Called once, before anything else is started.
    pub fn set_shell(&self, shell: impl Shell + 'static) {
        assert!(self.shell.set(Box::new(shell)).is_ok(), "one shell");
    }

    pub fn shell(&self) -> &dyn Shell {
        self.shell.get().expect("set at start").as_ref()
    }

    /// Send an event to our window and to nobody else. What phones may hear too goes through
    /// `plugin_host::bus_emit`, what local programs may hear through `plugin_host::emit_plugin_event`.
    pub fn to_window(&self, event: &str, payload: impl Serialize) {
        match serde_json::to_value(payload) {
            Ok(payload) => self.shell().send(event, payload),
            Err(e) => log::warn!("{event}: {e}"),
        }
    }
}
