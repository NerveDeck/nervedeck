//! What the window asks the engine ([`Request`]) and what the engine tells the window ([`Event`]). The two
//! are separate processes and share nothing else.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod client;
pub mod files;
pub mod pipe;

/// An action in a tile, or a step in one, that is a copy of another.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileCopy {
    /// The action's id, the same in both.
    pub action: String,
    pub from: String,
    pub to: String,
}

/// What a request comes back with: the answer, or an error text for the user.
pub type Outcome = Result<Value, String>;

/// One question or order. As JSON: `{ "name": "get_deck_profile", "args": { "id": "…" } }`, the argument
/// names in camelCase; one that may be missing is an `Option`. The answer is JSON too, or an error text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "name", content = "args", rename_all = "snake_case", rename_all_fields = "camelCase", deny_unknown_fields)]
pub enum Request {
    // ── Settings and notifications ──
    /// The settings file as text.
    GetSettings {},
    SaveSettings { text: String },
    /// Change some of the settings and leave the others as they are: `{ "lanGateway": { "enabled": false } }`. Null
    /// takes one away.
    ChangeSettings { changes: Value },
    LoadNotifications {},
    SaveNotifications { text: String },
    GetAutostart {},
    SetAutostart { enabled: bool },
    GetTermsStatus {},
    /// The terms step has saved the acceptance: start what waited for it.
    StartAfterTerms {},

    // ── Profiles ──
    /// The profile types and the item kinds each supports.
    GetProfileTypes {},
    /// Order, names and the default profile, without what is in them.
    GetDeckIndex {},
    GetDeckProfile { id: String },
    /// Replace or append one profile; a folder inside a folder is refused.
    SaveDeckProfile { profile: Value },
    /// Give new tiles the settings that plugins keep for the ones they are copies of. Comes before the save that
    /// brings the tiles, so that a plugin has the settings when they appear.
    CopyTileSettings { copies: Vec<TileCopy> },
    /// Order and the default profile.
    SaveDeckIndex { index: Value },
    DeleteDeckProfile { id: String },
    /// Add an empty profile of a type. Answers its id.
    NewDeckProfile {
        #[serde(rename = "type")]
        layout: String,
    },
    /// Add a copy of a profile, right after it. Answers the copy's id.
    CopyDeckProfile { id: String },
    /// The file name to suggest for [`Request::ExportProfiles`].
    ExportFileName { profile_id: Option<String> },
    /// Save one profile (Share) or all of them (Backup). Answers the path written.
    ExportProfiles { profile_id: Option<String>, path: PathBuf },
    /// Add a file's profiles. The report's `plugins` are only those not installed here.
    ImportProfiles { path: PathBuf },

    // ── The editor's canvas ──
    /// The canvas `client` shows `profile` (and `container`, a folder or a dial slot of it), its icons
    /// drawn in `ink`. Answers the view; it follows as [`Event::DeckPreview`] whenever it changes.
    DeckPreviewOpen { client: String, profile: String, container: Option<String>, ink: String },
    DeckPreviewClose { client: String },
    /// The canvas of a hardware layout, drawn by the plugin that owns it; null for a layout no plugin draws.
    DeckPreviewArt { profile: Value, container: Option<String> },
    /// `{ instance: { state, error, … } }` as JSON text: what plugins report about placed items.
    GetStates {},
    ClearError { instance_id: String },
    /// An error only the window knows of, shown on the item.
    ReportInstanceError { instance_id: String, message: String },

    // ── Rules and shortcuts ──
    /// The app of the frontmost window that isn't ours.
    ForegroundAppName {},
    /// The apps with a window that is open now and isn't ours, the last used first ([`OpenApp`]).
    ListOpenApps {},
    /// Why a rule's `/regex/` won't compile; null when it's fine.
    CheckMatchPattern { pattern: String },
    /// Every signal a rule can use here, with its value now.
    ListSignals {},
    /// A signal's last value (null: none).
    ReadSignal { id: String },
    /// Record the next keys, buttons or inputs of a device that are pressed together, as the shortcut of a menu:
    /// `{ device, inputs, label }`. Null when nothing was pressed for ten seconds, after a lone Esc, a cancel, or
    /// when another recording begins.
    CaptureBinding {},
    CancelCaptureBinding {},
    /// Whether global input works on this PC.
    GetInputPermissions {},
    /// Show the system's permission prompts; waits for the user.
    RequestInputPermissions {},
    /// The system's settings page for `accessibility` or `input_monitoring` (macOS).
    OpenPermissionSettings { kind: String },

    // ── Plugins ──
    /// The whole catalog as JSON text.
    GetPlugins {},
    /// Id, name and folder of each installed plugin, as JSON text.
    ListPlugins {},
    /// Install a package, like each of the installs below: answers the new catalog entry as JSON text.
    InstallPlugin { bundle_path: String },
    /// Use a plugin's folder in place (developer mode).
    LoadUnpackedPlugin { path: PathBuf },
    /// The registry's plugins.
    FetchPluginRegistry {},
    /// The readme of a registry plugin that isn't installed.
    FetchRegistryReadme { url: String },
    /// The icon of a registry plugin ([`IconImage`]), read from where the registry says it is.
    GetRegistryIcon { uuid: String },
    /// The address and the checksum come from the registry, never from the window.
    InstallRegistryPlugin { uuid: String },
    /// The community catalogue, sorted by name.
    FetchOpenactionCatalogue {},
    InstallOpenactionPlugin { uuid: String },
    RemovePlugin { id: String },
    /// `{ plugin: "running" | "stopped" | "crashed" | "outdated" }`.
    GetPluginStatuses {},
    /// The apps the plugins work with and whether each is connected.
    GetPluginCompanions {},
    /// The end of it.
    GetPluginLog { plugin_id: String },
    GetPluginReadme { plugin_id: String },
    RestartPluginProcess { id: String },
    StopPluginProcess { id: String },
    /// A plugin's settings page in a window of its own, for an action or a placed item if given.
    PluginOpenSettings { plugin_id: String, action_id: Option<String>, instance_id: Option<String> },
    /// The same page's address, for the editor to show.
    PluginSettingsUrl { plugin_id: String, action_id: Option<String>, instance_id: Option<String> },
    /// A plugin's settings page as a form this window draws ([`PluginForm`]), for an action or a placed item if
    /// given. The window then speaks for the page: [`Request::PluginFormSend`], [`Event::PluginForm`].
    OpenPluginForm { plugin_id: String, action_id: Option<String>, instance_id: Option<String> },
    /// What the page would send: `{ "event": "setSettings", "payload": … }` and the rest.
    PluginFormSend { id: String, message: Value },
    ClosePluginForm { id: String },

    // ── Icons and apps ──
    /// `{ ref: descriptor }` as the window draws them; vectors in `tint`.
    ResolveIcons { refs: Vec<String>, tint: Option<String>, px: Option<u32> },
    /// `{ ref: data URI }` for a `theme`, as JSON text.
    GetIconsForRefs { refs: Vec<String>, theme: Option<String>, urls: Option<bool> },
    /// The picture behind an icon ([`IconImage`]): `~/<id>` for one that [`Request::ResolveIcons`] named, else
    /// an icon value. `ink` (`#rrggbb`) recolours it for the screen it is on.
    GetIconImage { icon: String, ink: Option<String> },
    /// Small pictures of icons that are files, to choose from: PNG as base64, in the same order. An animated one is
    /// at rest, and one that can't be drawn is null. `ink`: as in [`Request::GetIconImage`].
    GetIconThumbnails { icons: Vec<String>, ink: String },
    /// Every icon one can pick, as JSON text, and the `recent` ones ([`Request::RememberIcon`]).
    ListIcons {},
    /// The user has picked this icon.
    RememberIcon { icon: String },
    ListIconPacks {},
    /// Answers the pack's id.
    InstallIconPack { path: PathBuf },
    RemoveIconPack { id: String },
    /// Add an image to the custom icons, like each of the four below: answers the new icon.
    ImportIcon { path: PathBuf },
    /// Also a `data:` URI, or the text of an SVG.
    ImportBase64Icon { data: String },
    ImportUrlIcon { url: String },
    /// The icon in a program's file.
    ExtractAppIcon { exe_path: String },
    FetchUrlFavicon { url: String },
    /// Where a `.lnk` or `.url` file leads, and its icon.
    ResolveShortcut { path: String },
    /// `[{ name, path }]` as JSON text.
    ListInstalledApps {},

    // ── Phones ──
    /// Whether and where phones can reach this PC ([`Gateway`]).
    GetGatewayInfo {},
    /// [`Phones`]
    ListWebClients {},
    /// Its answer comes before the phone is among the approved ones.
    ApproveWebClient { client_id: String },
    DenyWebClient { client_id: String },
    RevokeWebClient { client_id: String },
    RenameWebClient { client_id: String, label: String },
    /// The profiles it may use (null: all of its type) and its own default.
    SetWebClientDeck { client_id: String, profiles: Option<Vec<String>>, default_profile: Option<String> },
    /// A JPEG as base64, or null for none.
    SetDeviceBackground { client_id: String, data: Option<String> },
    /// The picture in a file, cut to the phone's screen.
    SetDeviceBackgroundFile { client_id: String, path: PathBuf },
    GetDeviceBackground { client_id: String },

    // ── Devices of plugins ──
    /// Every device ever seen, plugged in or not ([`PluginDevices`]).
    ListPluginDevices {},
    SetPluginDeviceEnabled { device: String, enabled: bool },
    RenamePluginDevice { device: String, name: String },
    /// The profiles it may use (null: all of its type) and its default.
    SetPluginDeviceDeck { device: String, profiles: Option<Vec<String>>, default_profile: Option<String> },
    /// `which`: `full` (the whole display) or `strip`; `data` an image as base64, or null for none.
    SetPluginDeviceBackground { device: String, which: String, data: Option<String> },
    /// The picture in a file, cut to the display.
    SetPluginDeviceBackgroundFile { device: String, which: String, path: PathBuf },
    /// What opens a menu ([`Request::CaptureBinding`]), with its `mode`: `toggle` or `hold`. Null for nothing.
    SetPluginDeviceKeybind { device: String, keybind: Option<Value> },
    GetPluginDeviceBackground { device: String, which: String },
    /// Only while it is unplugged.
    ForgetPluginDevice { device: String },

    // ── The app itself ──
    GetUpdateStatus {},
    CheckForUpdate {},
    ApplyUpdate {},
    /// macOS: move the app into /Applications and start it from there.
    MoveToApplications {},
    /// What an AI assistant needs to start `nervedeck-app mcp`.
    GetMcpSetup {},
    /// Version, system and the log's last lines, for a bug report.
    GetDiagnostics {},
    /// A line of the window for the log.
    LogUi { level: String, message: String },
    /// Today's log.
    ReadAppLog {},
    /// The file name to suggest for [`Request::SaveAppLog`].
    AppLogFileName {},
    /// Copy today's log. Answers the path written.
    SaveAppLog { path: PathBuf },
    OpenLogsFolder {},
    /// A web or mail address in the user's own app for it.
    OpenExternal { url: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IconImage {
    pub mime: String,
    pub base64: String,
    /// It never changes, so it may be kept.
    pub forever: bool,
}

/// [`Request::GetDeckIndex`]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckIndex {
    pub profiles: Vec<ProfileEntry>,
}

/// A profile in the list, without what is in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProfileEntry {
    pub id: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    /// The id of its layout ([`Request::GetProfileTypes`]).
    #[serde(rename = "type")]
    pub layout: String,
    pub tags: Vec<String>,
    /// The shortcut that opens a menu with it.
    pub keybind: Option<Value>,
}

/// An app with an open window: what rules know it by, and its name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenApp {
    pub id: String,
    pub name: String,
}

/// [`Request::OpenPluginForm`]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginForm {
    /// What its messages go by.
    pub id: String,
    /// The settings of the action or placed item it is for, as the page gets them when it opens.
    pub settings: Value,
    /// None: the page can't be drawn here, for the reason in `why`, and opens in the browser.
    pub form: Option<nervedeck_pi::Form>,
    pub why: Option<String>,
}

/// [`Request::GetGatewayInfo`]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Gateway {
    pub enabled: bool,
    /// This PC's name.
    pub name: String,
    /// The addresses phones can use, the best first. None when this PC is on no network.
    pub urls: Vec<String>,
    /// What the phone app scans, as text. Null when there is no address.
    pub qr: Option<String>,
}

/// [`Request::ListWebClients`]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Phones {
    pub approved: Vec<Phone>,
    /// Those that ask to be paired, the first to ask first.
    pub pending: Vec<Asking>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Phone {
    pub id: String,
    pub label: String,
    /// When it was paired, in seconds since 1970.
    pub approved_at: String,
    pub connected: bool,
    /// Where it is connected from.
    pub addr: Option<String>,
    /// The picture behind its keys, by the hash of what is in it.
    pub background: Option<String>,
    /// Its screen in dp, as it was held when it said so.
    pub screen: Option<Size>,
    /// The layout of the profiles it shows.
    pub profile_type: String,
    /// The profiles it may use; None: all of its layout.
    pub deck_profiles: Option<Vec<String>>,
    /// The one it starts with; None: the first.
    pub deck_default: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Size {
    #[serde(alias = "w")]
    pub width: u32,
    #[serde(alias = "h")]
    pub height: u32,
}

/// A phone that asks to be paired.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asking {
    pub id: String,
    pub label: String,
    pub addr: String,
    /// The six digits it shows, unless it scanned the QR code.
    pub code: Option<String>,
}

/// [`Request::ListPluginDevices`]
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginDevices {
    pub devices: Vec<PluginDevice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PluginDevice {
    pub id: String,
    /// The id of the plugin that brings it, and the plugin's name.
    pub plugin: String,
    pub plugin_name: String,
    /// What the plugin calls it, and what the user does.
    pub label: String,
    pub name: Option<String>,
    pub enabled: bool,
    pub connected: bool,
    /// It is a menu: only there when it is opened.
    pub on_demand: bool,
    pub profile_type: String,
    pub profile_type_label: Option<String>,
    pub deck_profiles: Option<Vec<String>>,
    pub deck_default: Option<String>,
    pub keybind: Option<Value>,
    pub background: Option<String>,
    pub strip_background: Option<String>,
    /// Its display and the strip of it that belongs to the dials, if it has them.
    pub screen: Option<Size>,
    pub strip: Option<Size>,
}

/// A plugin of the registry, one of [`Request::FetchPluginRegistry`].
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RegistryPlugin {
    /// The one it has when it is installed.
    pub id: String,
    pub uuid: String,
    pub name: String,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub featured: bool,
    pub repository_url: Option<String>,
    pub version: String,
    pub released: Option<String>,
    pub readme_url: Option<String>,
    /// The systems it can be installed on.
    #[serde(default)]
    pub platforms: Vec<String>,
}

/// A plugin nobody at NerveDeck has looked at, one of [`Request::FetchOpenactionCatalogue`].
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct CommunityPlugin {
    /// The one it has when it is installed.
    pub id: String,
    pub uuid: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub repository: String,
}

/// What happened, for a window that is open. As JSON: `{ "event": "plugin-connected", "payload": … }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", content = "payload", rename_all = "kebab-case")]
pub enum Event {
    /// Something went wrong that the user should know of.
    AppLog { level: String, message: String },
    /// The canvas `client` looks like this now ([`Request::DeckPreviewOpen`]).
    DeckPreview { client: String, view: Value },
    /// Something about the phones or the plugins' devices changed: which there are, which is connected or asks to
    /// be, or how one is set up.
    DevicesChanged,
    /// Plugins were added, removed or changed.
    PluginCatalogChanged,
    /// [`Request::GetPluginCompanions`] would answer this now.
    PluginCompanions(Value),
    PluginConnected { plugin: String },
    /// [`Request::GetPluginStatuses`] would answer this now.
    PluginStatuses(Value),
    /// A plugin has something to say. `action`: a button to offer.
    PluginNotice { level: String, plugin: String, message: String, action: Option<String> },
    /// Something about the profiles changed: what is in one, which there are, or their order.
    ProfilesChanged,
    SettingsChanged(Value),
    /// The list of signals changed, not their values.
    SignalsChanged,
    UpdateStatus(Value),
    /// What the plugin tells its settings page `id` ([`Request::OpenPluginForm`]): `{ "event": "didReceiveSettings",
    /// … }`, `sendToPropertyInspector` and the rest, as a page would hear them.
    PluginForm { id: String, message: Value },
    /// The page `id` was ended by the engine: its plugin stopped. Open it again to go on.
    PluginFormClosed { id: String },
    /// A phone wants to pair. `code`: the six digits it shows, unless it scanned the QR code.
    WebClientPending {
        client_id: String,
        label: String,
        addr: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        code: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn read(name: &str, args: Value) -> Result<Request, String> {
        serde_json::from_value(json!({ "name": name, "args": args })).map_err(|e| e.to_string())
    }

    #[test]
    fn a_request_names_its_arguments_like_the_page_does() {
        assert_eq!(read("get_settings", json!({})), Ok(Request::GetSettings {}));
        assert_eq!(
            read("set_web_client_deck", json!({ "clientId": "a", "profiles": null })),
            Ok(Request::SetWebClientDeck { client_id: "a".into(), profiles: None, default_profile: None })
        );
        assert!(read("get_deck_profile", json!({})).unwrap_err().contains("missing field `id`"));
        assert!(read("get_deck_profile", json!({ "id": "a", "idd": 1 })).unwrap_err().contains("unknown field `idd`"));
        assert!(read("format_disk", json!({})).unwrap_err().contains("unknown variant `format_disk`"));
    }

    #[test]
    fn events_are_a_name_and_what_they_carry() {
        assert_eq!(serde_json::to_value(Event::PluginConnected { plugin: "a".into() }).unwrap(), json!({ "event": "plugin-connected", "payload": { "plugin": "a" } }));
        assert_eq!(serde_json::to_value(Event::SignalsChanged).unwrap(), json!({ "event": "signals-changed" }));
    }
}
