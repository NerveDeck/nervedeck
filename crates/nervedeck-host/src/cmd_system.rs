//! System integration: LAN gateway + approved devices, hotkey
//! arming, foreground app, autostart, the gateway allowlist.

use super::*;
use nervedeck_api::OpenApp;

pub fn get_gateway_info(app: Host) -> serde_json::Value {
    let name = hostname();
    let (port, enabled) = app.gateway.status();
    // Every address the phone may use, the default route's first, then any other network this PC
    // is on (a VPN or overlay such as Tailscale, ZeroTier, Hamachi). `url` stays the first, for the
    // address line under the QR; `other_urls` are shown under it.
    let urls = if enabled { crate::reach::http_urls(port) } else { Vec::new() };
    let url = urls.first().cloned();
    let other_urls: Vec<String> = urls.iter().skip(1).cloned().collect();
    let id = crate::control_gateway::gateway_id();
    // The PC's link key: a phone pairing by QR pins it (no pairing code needed).
    let key = crate::noise_link::static_key().public_b64();
    let qr = qr_text(&urls, &name, id, &key);
    serde_json::json!({ "port": port, "enabled": enabled, "url": url, "urls": urls, "other_urls": other_urls, "name": name, "id": id, "key": key, "qr": qr })
}

/// What a phone reads from the QR code. The apps in the stores know these names, so they stay. The phone keys this
/// PC by `id`, so another address later is no second PC, and pins `link_key`, so it needs no pairing code. `urls`
/// are all addresses it may try; older ones read `ws` alone. None without an address.
fn qr_text(urls: &[String], name: &str, id: &str, key: &str) -> Option<String> {
    let ws: Vec<String> = urls.iter().map(|url| format!("{}/ws", url.replacen("http", "ws", 1))).collect();
    let mut all = serde_json::json!({ "http": urls.first()?, "ws": ws[0], "name": if name.is_empty() { "NerveDeck PC" } else { name }, "id": id, "link_key": key });
    if ws.len() > 1 {
        all["urls"] = serde_json::json!(ws);
    }
    Some(all.to_string())
}

/// Devices → a device → Profiles: the profiles it may use (null = all of its type) and its own
/// default. Its open deck follows at once.
pub fn set_web_client_deck(
    client_id: String,
    profiles: Option<Vec<String>>,
    default_profile: Option<String>,
    app: Host,
) -> Result<(), String> {
    if !crate::web_clients::set_deck_scope(&client_id, profiles, default_profile) {
        return Err(format!("no such device '{client_id}'"));
    }
    crate::deck_views::on_profiles(&app, crate::deck_views::DeckChange::Scope);
    app.devices_changed();
    Ok(())
}

// ── Devices a plugin brought (hardware decks) ────────────────────────────────

/// Every known hardware device, plugged in or not: `{ devices: [...] }`.
pub fn list_plugin_devices(app: Host) -> serde_json::Value {
    crate::plugin_devices::list_json(&app)
}

/// Switch a hardware device on or off (new ones are off).
pub fn set_plugin_device_enabled(device: String, enabled: bool, app: Host) -> Result<(), String> {
    if !crate::plugin_devices::set_enabled(&app, &device, enabled) {
        return Err(format!("no such device '{device}'"));
    }
    app.devices_changed();
    Ok(())
}

pub fn rename_plugin_device(device: String, name: String, app: Host) -> Result<(), String> {
    if !crate::plugin_devices::rename(&device, &name) {
        return Err(format!("no such device '{device}'"));
    }
    app.devices_changed();
    Ok(())
}

/// What opens the menu `device`, or nothing.
pub fn set_plugin_device_keybind(device: &str, keybind: Option<serde_json::Value>, app: &Host) -> Result<(), String> {
    if !crate::plugin_devices::set_keybind(device, keybind) {
        return Err(format!("no such device '{device}'"));
    }
    crate::menu::update(app);
    app.devices_changed();
    Ok(())
}

/// The profiles a hardware device may use (null = all of its type) and its default.
pub fn set_plugin_device_deck(device: String, profiles: Option<Vec<String>>, default_profile: Option<String>, app: Host) -> Result<(), String> {
    if !crate::plugin_devices::set_deck_scope(&device, profiles, default_profile) {
        return Err(format!("no such device '{device}'"));
    }
    crate::deck_views::on_profiles(&app, crate::deck_views::DeckChange::Scope);
    crate::menu::update(&app);
    app.devices_changed();
    Ok(())
}

/// A hardware device's own background: `which` is `full` (its whole display) or `strip` (its display
/// strip alone); `data` the picked image (base64), or None to take it away.
pub fn set_plugin_device_background(device: String, which: String, data: Option<String>, app: Host) -> Result<(), String> {
    let which = crate::device_backgrounds::Which::parse(&which).ok_or("which must be full or strip")?;
    crate::device_backgrounds::set(&app, &device, which, data)
}

pub fn set_plugin_device_background_file(device: &str, which: &str, path: &std::path::Path, app: &Host) -> Result<(), String> {
    let which = crate::device_backgrounds::Which::parse(which).ok_or("which must be full or strip")?;
    crate::device_backgrounds::set_picture(app, device, which, Some(crate::device_backgrounds::read_upright(path)?))
}

/// A hardware device's own background as a `data:` URL, if it has one.
pub fn get_plugin_device_background(device: String, which: String) -> Option<String> {
    crate::device_backgrounds::get(&device, crate::device_backgrounds::Which::parse(&which)?)
}

/// Forget a hardware device and its settings (only while it is unplugged).
pub fn forget_plugin_device(device: String, app: Host) -> Result<(), String> {
    if !crate::plugin_devices::forget(&app, &device) {
        return Err("the device is plugged in, or unknown".into());
    }
    app.devices_changed();
    Ok(())
}

// ── Devices → a phone → Background ──────────────────────────────────────────

/// Largest background accepted (the config window sends a resized JPEG, well under this).
const MAX_PHONE_BACKGROUND: usize = 4 << 20;

fn phone_backgrounds_dir() -> Result<std::path::PathBuf, String> {
    let dir = nervedeck_core::config::config_dir().map_err(|e| e.to_string())?.join("phone_backgrounds");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn valid_hash(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

/// A phone's background image by its hash (`phone_backgrounds/<hash>.jpg`).
pub fn read_phone_background(hash: &str) -> Option<Vec<u8>> {
    if !valid_hash(hash) {
        return None;
    }
    std::fs::read(phone_backgrounds_dir().ok()?.join(format!("{hash}.jpg"))).ok()
}

/// Devices → a phone → Background. `data`: a JPEG (base64; the config window crops and resizes
/// it), or None for no picture. Sent to the phone at once (its `theme` event).
pub fn set_device_background(client_id: String, data: Option<String>, app: Host) -> Result<(), String> {
    use base64::Engine as _;
    let jpeg = data.map(|data| base64::engine::general_purpose::STANDARD.decode(data.trim()).map_err(|e| format!("not an image: {e}"))).transpose()?;
    keep_device_background(&client_id, jpeg, &app)
}

/// The picture in a file, cut to the phone's screen: upright, and as sharp as phones are.
pub fn set_device_background_file(client_id: &str, path: &std::path::Path, app: &Host) -> Result<(), String> {
    let screen = crate::web_clients::load_approved().into_iter().find(|c| c.id == client_id).ok_or_else(|| format!("no such device '{client_id}'"))?.screen;
    let picture = crate::device_backgrounds::read_upright(path)?;
    keep_device_background(client_id, Some(phone_picture(&picture, screen)?), app)
}

fn phone_picture(picture: &image::DynamicImage, screen: Option<crate::web_clients::Screen>) -> Result<Vec<u8>, String> {
    const WIDTH: u32 = 1080;
    // Held upright, whichever way it was when it said its size.
    let height = screen.map_or(2340, |s| (WIDTH * s.width.max(s.height) / s.width.min(s.height).max(1)).clamp(1440, 2560));
    let cut = picture.resize_to_fill(WIDTH, height, image::imageops::FilterType::Triangle).to_rgb8();
    let jpeg = |quality| {
        let mut out = Vec::new();
        cut.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)).map(|()| out).map_err(|e| e.to_string())
    };
    // Only noise is too much at the first.
    let fine = jpeg(85)?;
    if fine.len() <= MAX_PHONE_BACKGROUND { Ok(fine) } else { jpeg(60) }
}

/// `jpeg`: None for no picture.
fn keep_device_background(client_id: &str, jpeg: Option<Vec<u8>>, app: &Host) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let hash = match jpeg {
        Some(bytes) => {
            if bytes.len() > MAX_PHONE_BACKGROUND || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                return Err("the background must be a JPEG under 4 MB".into());
            }
            let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            std::fs::write(phone_backgrounds_dir()?.join(format!("{hash}.jpg")), &bytes).map_err(|e| e.to_string())?;
            Some(hash)
        }
        None => None,
    };
    let clients = &app.clients;
    let old = clients.set_background(client_id, hash).ok_or_else(|| format!("no such device '{client_id}'"))?;
    // Drop the old image when no other phone uses it.
    if let Some(old) = old.filter(|h| valid_hash(h)) {
        if !crate::web_clients::load_approved().iter().any(|c| c.background.as_deref() == Some(old.as_str())) {
            if let Ok(dir) = phone_backgrounds_dir() {
                let _ = std::fs::remove_file(dir.join(format!("{old}.jpg")));
            }
        }
    }
    crate::phone_push::look(app, client_id);
    app.devices_changed();
    Ok(())
}

/// The background a phone has (a `data:` URL for the Devices preview), if it has one.
pub fn get_device_background(client_id: String) -> Option<String> {
    use base64::Engine as _;
    let hash = crate::web_clients::load_approved().into_iter().find(|c| c.id == client_id)?.background?;
    let bytes = read_phone_background(&hash)?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Devices → a phone → its name.
pub fn rename_web_client(client_id: String, label: String, app: Host) -> Result<(), String> {
    if !app.clients.rename(&client_id, &label) {
        return Err(format!("no such device '{client_id}'"));
    }
    app.devices_changed();
    Ok(())
}

pub fn list_web_clients(app: Host) -> serde_json::Value {
    app.clients.list_json()
}

/// A new phone gets Deck only; its other modes are turned on on its Devices page.
pub fn approve_web_client(client_id: String, app: Host) -> Result<(), String> {
    let clients = &app.clients;
    if clients.resolve_pending(&client_id, ApprovalOutcome::Approve) {
        app.devices_changed();
        Ok(())
    } else {
        Err(format!("no pending client '{client_id}'"))
    }
}

pub fn deny_web_client(client_id: String, app: Host) -> Result<(), String> {
    let clients = &app.clients;
    if clients.resolve_pending(&client_id, ApprovalOutcome::Deny("denied by user".into())) {
        app.devices_changed();
        Ok(())
    } else {
        Err(format!("no pending client '{client_id}'"))
    }
}

pub fn revoke_web_client(client_id: String, app: Host) -> Result<(), String> {
    let clients = &app.clients;
    if clients.revoke(&client_id) {
        crate::deck_views::forget(&app, &client_id);
        app.devices_changed();
        Ok(())
    } else {
        Err(format!("no such web client '{client_id}'"))
    }
}

/// The config window's "detect app" button: the app of the frontmost window that isn't
/// NerveDeck's (exe name, bundle id or window class).
pub fn foreground_app_name() -> Option<String> {
    nervedeck_os::window::target().map(|w| w.app_id).filter(|a| !a.is_empty())
}

/// The apps with an open window that isn't NerveDeck's, the last used first.
pub fn list_open_apps() -> Result<Vec<OpenApp>, String> {
    crate::blocking(|| Ok(apps_of(nervedeck_os::window::list().map_err(|e| e.to_string())?.into_iter().map(|w| (w.app_id, w.app_name)))))
}

/// Each app once, by the id the signal `core.window.app` has for it.
fn apps_of(windows: impl Iterator<Item = (String, Option<String>)>) -> Vec<OpenApp> {
    let mut apps: Vec<OpenApp> = Vec::new();
    for (id, name) in windows {
        if !id.is_empty() && apps.iter().all(|app| app.id != id) {
            apps.push(OpenApp { name: name.filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone()), id });
        }
    }
    apps
}

/// Why an auto-open condition's `/regex/` won't compile, for the profile editors;
/// `None` when it's fine. Checked by the same engine that matches it.
pub fn check_match_pattern(pattern: String) -> Option<String> {
    nervedeck_core::auto_open::pattern_error(&pattern)
}

/// Whether global input works: Accessibility + Input Monitoring on macOS,
/// always granted on Windows.
pub fn get_input_permissions() -> nervedeck_input::InputPermissions {
    nervedeck_input::input_permissions()
}

/// Show the OS permission prompts (macOS shows each one only once; Linux asks
/// polkit for the password and grants device access). Async: the Linux
/// prompt blocks until the user answers.
pub fn request_input_permissions(app: Host) -> Result<nervedeck_input::InputPermissions, String> {
    crate::blocking(move || {
        nervedeck_input::request_input_permissions()?;
        crate::menu::update(&app); // the shortcuts may work now
        Ok(nervedeck_input::input_permissions())
    })
}

/// Open System Settings at the privacy pane for `kind`
/// (`"accessibility"` / `"input_monitoring"`).
pub fn open_permission_settings(kind: String) {
    nervedeck_input::open_permission_settings(&kind);
}

/// Record the next key / button / HID combo for a menu's shortcut. None on
/// timeout or when it was cancelled. `turn`: from `menu::next_recording`.
pub fn capture_binding(app: Host, turn: u64) -> Result<Option<serde_json::Value>, String> {
    crate::blocking(move || {
        // evdev is read passively: without access to /dev/input the capture
        // would just time out, so say why up front.
        #[cfg(target_os = "linux")]
        if !nervedeck_input::input_permissions().accessibility {
            return Err("NerveDeck can't read input devices yet: allow it under Settings → Permissions".into());
        }
        let captured = crate::menu::record(&app, turn, std::time::Duration::from_secs(10))?.filter(|captured| !captured.inputs.is_empty());
        Ok(captured.map(|captured| {
            serde_json::json!({
                "device": "hid",
                "inputs": captured.inputs,
                "label": captured.labels.join(" + "),
            })
        }))
    })
}

// ── Autostart ───────────────────────────────────────────────────────────────

/// Called once at startup: rewrite the login item (LaunchAgent / XDG
/// autostart entry) so it follows the app if it was moved.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn repair_autostart() {
    // A dev or test build would point the installed app's login item at itself.
    if !nervedeck_core::config::is_installed_app() {
        return;
    }
    if launch_agent::exists() {
        let _ = launch_agent::write();
    }
}

/// Linux start-on-login: an XDG autostart entry
/// (`~/.config/autostart/dev.nervedeck.app.desktop`) that runs the app with
/// `--autostart`. Every desktop session (and `dex`/`systemd-xdg-autostart`
/// for compositors like Hyprland) honours it. Removing the file turns it off.
#[cfg(target_os = "linux")]
mod launch_agent {
    use std::path::PathBuf;

    fn path() -> Option<PathBuf> {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
        Some(config.join("autostart").join("dev.nervedeck.app.desktop"))
    }

    /// Quote an Exec argument per the Desktop Entry spec.
    fn quote(arg: &str) -> String {
        let escaped: String = arg
            .chars()
            .flat_map(|c| match c {
                '"' | '`' | '$' | '\\' => vec!['\\', c],
                '%' => vec!['%', '%'],
                c => vec![c],
            })
            .collect();
        format!("\"{escaped}\"")
    }

    pub fn exists() -> bool {
        path().is_some_and(|p| p.exists())
    }

    pub fn write() -> Result<(), String> {
        let path = path().ok_or("no home folder")?;
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=NerveDeck\nComment=Radial launcher and control deck\n\
             Exec={} --autostart\nIcon=nervedeck-app\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
            quote(&crate::program_file().to_string_lossy())
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, entry).map_err(|e| format!("could not write {}: {e}", path.display()))
    }

    pub fn remove() -> Result<(), String> {
        match path() {
            Some(p) if p.exists() => std::fs::remove_file(&p).map_err(|e| e.to_string()),
            _ => Ok(()),
        }
    }
}

/// macOS start-on-login: a per-user LaunchAgent that runs the app with
/// `--autostart` at login. Removing the file turns it off.
#[cfg(target_os = "macos")]
mod launch_agent {
    use std::path::PathBuf;

    const LABEL: &str = "dev.nervedeck.app";

    fn path() -> Option<PathBuf> {
        dirs_home().map(|h| h.join("Library/LaunchAgents").join(format!("{LABEL}.plist")))
    }

    fn dirs_home() -> Option<PathBuf> {
        std::env::var_os("HOME").map(PathBuf::from)
    }

    fn xml_escape(s: &str) -> String {
        s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
    }

    pub fn exists() -> bool {
        path().is_some_and(|p| p.exists())
    }

    pub fn write() -> Result<(), String> {
        let path = path().ok_or("no home folder")?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{LABEL}</string>
    <key>ProgramArguments</key>
    <array>
        <string>{}</string>
        <string>--autostart</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#,
            xml_escape(&exe.to_string_lossy())
        );
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, plist).map_err(|e| format!("could not write {}: {e}", path.display()))
    }

    pub fn remove() -> Result<(), String> {
        match path() {
            Some(p) if p.exists() => std::fs::remove_file(&p).map_err(|e| e.to_string()),
            _ => Ok(()),
        }
    }
}

/// Show the logs folder. Plain `explorer.exe` (still inside the package) so the
/// redirected `%APPDATA%\NerveDeck\logs` path resolves.
pub fn open_logs_folder() -> Result<(), String> {
    let dir = nervedeck_core::config::logs_dir().map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    return std::process::Command::new("explorer.exe").arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string());
    #[cfg(not(target_os = "windows"))]
    blocking(|| nervedeck_core::action::open_target(&dir.to_string_lossy())).map_err(|e| e.to_string())
}

/// Open a web or mail link from the config window in the user's own app for it.
pub fn open_external(url: String) -> Result<(), String> {
    if !["https://", "http://", "mailto:"].iter().any(|scheme| url.starts_with(scheme)) {
        return Err("Only web and mail links can be opened".into());
    }
    blocking(|| nervedeck_core::action::open_target(&url)).map_err(|e| e.to_string())
}

/// Facts for a support email. The UI adds the plugin list.
pub fn get_diagnostics(app: Host) -> serde_json::Value {
    #[cfg(target_os = "windows")]
    let os = {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd.exe")
            .args(["/C", "ver"])
            .creation_flags(0x0800_0000)
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    #[cfg(target_os = "macos")]
    let os = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .map(|o| format!("macOS {}", String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or_default();
    #[cfg(target_os = "linux")]
    let os = {
        let distro = std::fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|t| t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME=").map(|v| v.trim_matches('"').to_owned())))
            .unwrap_or_else(|| "Linux".into());
        let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        format!("{distro} (kernel {}, {session} {desktop})", kernel.trim())
    };
    let log = crate::app_log::read_app_log().map(|log| log.text).unwrap_or_default();
    let lines: Vec<&str> = log.lines().collect();
    serde_json::json!({
        "version": app.version,
        "os": os,
        "log_tail": lines[lines.len().saturating_sub(200)..].join("\n"),
    })
}

/// Return `true` if NerveDeck is registered to start on login.
pub fn get_autostart() -> bool {
    #[cfg(target_os = "windows")]
    return crate::win_startup::startup_enabled();
    #[cfg(not(target_os = "windows"))]
    launch_agent::exists()
}

/// Turn start-on-login on or off.
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    // See repair_autostart: the entry belongs to the installed app.
    if !nervedeck_core::config::is_installed_app() {
        return Err("Start at login is not available in dev and test builds".into());
    }
    #[cfg(target_os = "windows")]
    {
        crate::win_startup::set_startup(enabled)?;
        log::info!("Autostart {}", if enabled { "enabled" } else { "disabled" });
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        if enabled {
            launch_agent::write()?;
        } else {
            launch_agent::remove()?;
        }
        log::info!("Autostart {}", if enabled { "enabled" } else { "disabled" });
        Ok(())
    }
}


// ── Bundled plugins location ────────────────────────────────────────────────

/// Return the control gateway's bound port and whether it is running, plus the
/// LAN URL a browser can open. Used by the config UI to show the address / QR.
pub fn hostname() -> String {
    // GUI apps on macOS don't get $HOSTNAME; use the user-facing computer name.
    #[cfg(target_os = "macos")]
    if let Some(name) = std::process::Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .filter(|n| !n.is_empty())
    {
        return name;
    }
    // Linux GUI sessions rarely export $HOSTNAME either.
    #[cfg(target_os = "linux")]
    if let Some(name) = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
    {
        return name;
    }
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|h| h.trim().to_owned())
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| "NerveDeck PC".to_owned())
}

/// Find a slice anywhere in a deck profile's tree (folders included).
/// `profile_id: None` searches every deck profile.
pub fn find_deck_slice(app: &Host, profile_id: Option<&str>, slice_id: &str) -> Option<serde_json::Value> {
    let profiles = app.profiles.snapshot();
    profiles["deck_profiles"]
        .as_array()?
        .iter()
        .filter(|p| profile_id.map_or(true, |id| p["id"].as_str() == Some(id)))
        .find_map(|p| nervedeck_core::deck::find_slice(&p["slices"], slice_id))
        .cloned()
}

/// Dispatch a command from the LAN control gateway (the phone app). Only the
/// phone's deck is reachable; everything else is `forbidden`. `params` match the Tauri
/// command's named arguments.
pub async fn dispatch_command(
    cmd: nervedeck_link_protocol::Command,
    p: serde_json::Value,
    client_id: &str,
    app: Host,
) -> Result<serde_json::Value, String> {
    macro_rules! ok_null {
        ($e:expr) => {
            $e.map(|_| serde_json::Value::Null)
        };
    }
    macro_rules! str_param {
        ($key:expr) => {
            p[$key]
                .as_str()
                .ok_or_else(|| format!("missing param '{}'", $key))?
                .to_owned()
        };
    }

    // The link already checked this device's permissions and layers against the protocol's command table
    // (`nervedeck_link_protocol::commands`); this match has no wildcard, so a command added to the
    // table that is not handled here does not compile.
    use nervedeck_link_protocol::Command as C;
    match cmd {
        // The phone's heartbeat: any reply proves the link is alive.
        C::Ping => Ok(serde_json::Value::Null),
        // What the phone is (its screen in dp), for Devices to draw it true to shape.
        C::SetDeviceInfo => {
            if let Some(screen) = crate::web_clients::Screen::new(p["width"].as_f64().unwrap_or(0.0), p["height"].as_f64().unwrap_or(0.0)) {
                if app.clients.set_screen(&client_id, screen) {
                    app.devices_changed();
                }
            }
            Ok(serde_json::Value::Null)
        }
        C::ClearError => ok_null!(clear_error(str_param!("instance_id"), app)),
        C::ReportInstanceError => ok_null!(report_instance_error(
            str_param!("instance_id"),
            str_param!("message"),
            app,
        )),
        // The deck as this PC resolves it (plans/DUMB_TERMINAL_PLAN.md, `deck_views`).
        // Images a text-link device lacks cannot be sent here (it has none: `icon_atlas` needs
        // binary mode); the binary path is `LinkBackend::command_bytes`.
        C::DeckViewOpen => crate::deck_views::open(&app, client_id, &p).map(|(v, _)| v),
        C::DeckViewIntent => crate::deck_views::intent(&app, client_id, &p).await.map(|(v, _)| v),
    }
}
/// The LAN gateway (`control_gateway`): running while `stop` is set. Settings →
/// Automation → "Phone remote" (`lanGateway.enabled`, default on) starts and stops it.
#[derive(Default)]
pub struct GatewayState {
    pub(crate) run: Mutex<GatewayRun>,
}

#[derive(Default)]
pub(crate) struct GatewayRun {
    pub port: u16,
    /// Ends the gateway's runtime (and with it every connection).
    pub stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl GatewayState {
    /// (port, running)
    pub fn status(&self) -> (u16, bool) {
        let run = self.run.lock().unwrap();
        (run.port, run.stop.is_some())
    }
}

pub fn lan_ipv4() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    match sock.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(v4) if !v4.is_loopback() => Some(v4.to_string()),
        _ => None,
    }
}

/// What an AI assistant's MCP config needs to start `nervedeck-app mcp` (`mcp.rs`), and whether the
/// control API it talks to is on.
pub fn get_mcp_setup(app: Host) -> serde_json::Value {
    let command = crate::program_file().display().to_string();
    let running = app.control_api.get().is_some_and(|a| a.enabled());
    let config = serde_json::json!({ "mcpServers": { "nervedeck": { "command": command, "args": ["mcp"] } } });
    let quoted = if command.contains(' ') { format!("\"{command}\"") } else { command.clone() };
    serde_json::json!({
        "command": command,
        "running": running,
        "config": serde_json::to_string_pretty(&config).unwrap(),
        "claude_code": format!("claude mcp add nervedeck -- {quoted} mcp"),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_qr_code_says_what_the_phones_in_the_stores_read() {
        let one = super::qr_text(&["http://192.168.1.5:7878".into()], "Desk", "ab12", "a+b/c=").unwrap();
        let is = serde_json::json!({ "http": "http://192.168.1.5:7878", "ws": "ws://192.168.1.5:7878/ws", "name": "Desk", "id": "ab12", "link_key": "a+b/c=" });
        assert_eq!(serde_json::from_str::<serde_json::Value>(&one).unwrap(), is);
        let two = super::qr_text(&["http://10.0.0.2:1".into(), "http://100.64.0.1:1".into()], "", "x", "y").unwrap();
        let two: serde_json::Value = serde_json::from_str(&two).unwrap();
        assert_eq!((&two["urls"], &two["name"]), (&serde_json::json!(["ws://10.0.0.2:1/ws", "ws://100.64.0.1:1/ws"]), &serde_json::json!("NerveDeck PC")));
        assert_eq!(super::qr_text(&[], "Desk", "x", "y"), None);
    }

    #[test]
    fn a_picture_covers_the_phone_it_is_for() {
        let picture = image::DynamicImage::new_rgb8(400, 300);
        let size = |screen: Option<(f64, f64)>| {
            let jpeg = super::phone_picture(&picture, screen.and_then(|(w, h)| crate::web_clients::Screen::new(w, h))).unwrap();
            let cut = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).unwrap();
            (cut.width(), cut.height())
        };
        assert_eq!(size(None), (1080, 2340));
        assert_eq!((size(Some((400., 800.))), size(Some((800., 400.)))), ((1080, 2160), (1080, 2160)), "however it was held");
        assert_eq!((size(Some((800., 900.))), size(Some((300., 900.)))), ((1080, 1440), (1080, 2560)), "within reason");
    }

    #[test]
    fn an_app_with_several_windows_is_listed_once() {
        let windows = [("org.kde.kate", Some("Kate")), ("code", None), ("", Some("Splash")), ("org.kde.kate", Some("Kate")), ("vlc", Some(""))];
        let apps = super::apps_of(windows.into_iter().map(|(id, name)| (id.to_owned(), name.map(str::to_owned))));
        assert_eq!(apps.into_iter().map(|app| (app.id, app.name)).collect::<Vec<_>>(), [("org.kde.kate", "Kate"), ("code", "code"), ("vlc", "vlc")].map(|(id, name)| (id.to_owned(), name.to_owned())));
    }
}
