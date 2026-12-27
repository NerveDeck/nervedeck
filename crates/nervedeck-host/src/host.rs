//! What the engine's parts share. Everything that acts for the user gets a [`Host`]; what needs a window or
//! ends the process goes through its [`Shell`].

use std::sync::{Arc, OnceLock};

use nervedeck_api::pipe::ToWindow;
use nervedeck_api::Event;

use crate::companion_hub::Hub;
use crate::companion_state::CompanionStates;
use crate::control_api::ControlApi;
use crate::deck_views::DeckViews;
use crate::menu::Menu;
use crate::plugin_devices::PluginDevices;
use crate::plugin_host::{PluginHost, StateCache};
use crate::plugins::PluginManager;
use crate::updates::UpdateState;
use crate::web_clients::WebClients;
use crate::window::Window;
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
    pub clients: Arc<WebClients>,
    pub views: DeckViews,
    pub devices: PluginDevices,
    pub gateway: GatewayState,
    pub updates: UpdateState,
    pub window: Window,

    // Only there once they were started, and some never are.
    pub signals: OnceLock<nervedeck_events::Bus>,
    pub menu: OnceLock<Arc<Menu>>,
    pub hub: OnceLock<Arc<Hub>>,
    pub control_api: OnceLock<Arc<ControlApi>>,
    shell: OnceLock<Box<dyn Shell>>,
}

/// The program around the engine.
pub trait Shell: Send + Sync {
    /// Close the window and end the app.
    fn quit(&self);
    #[cfg_attr(target_os = "windows", allow(dead_code))]
    fn restart(&self) -> !;
}

impl Host {
    pub fn new(version: String) -> Host {
        Host(Arc::new(Parts {
            version,
            profiles: Default::default(),
            plugins: Default::default(),
            plugin_host: Default::default(),
            states: Default::default(),
            companions: Default::default(),
            clients: Default::default(),
            views: Default::default(),
            devices: Default::default(),
            gateway: Default::default(),
            updates: Default::default(),
            window: Default::default(),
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

    /// Tell our window and nobody else; lost when none is open. What local programs may hear goes through
    /// `plugin_host::emit_plugin_event`.
    pub fn to_window(&self, event: Event) {
        self.window.send(ToWindow::Event(event));
    }

    /// Something about the phones or the plugins' devices is different now.
    pub fn devices_changed(&self) {
        self.to_window(Event::DevicesChanged);
    }
}
