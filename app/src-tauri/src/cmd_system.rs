//! System integration: LAN gateway + approved devices, hotkey
//! arming, foreground app, autostart, the gateway allowlist.

use super::*;

#[tauri::command]
pub fn get_gateway_info(app: AppHandle) -> serde_json::Value {
    let name = hostname();
    let (port, enabled) = app.try_state::<GatewayState>().map_or((0, false), |gw| gw.status());
    // Every address the phone may use, the default route's first, then any other network this PC
    // is on (a VPN or overlay such as Tailscale, ZeroTier, Hamachi). `url` stays the first, for the
    // address line under the QR; `other_urls` are shown under it.
    let urls = if enabled { crate::reach::http_urls(port) } else { Vec::new() };
    let url = urls.first().cloned();
    let other_urls: Vec<String> = urls.iter().skip(1).cloned().collect();
    let id = crate::control_gateway::gateway_id();
    // The PC's link key: a phone pairing by QR pins it (no pairing code needed).
    let key = crate::noise_link::static_key().public_b64();
    serde_json::json!({ "port": port, "enabled": enabled, "url": url, "urls": urls, "other_urls": other_urls, "name": name, "id": id, "key": key })
}

/// Devices → a device → Profiles: the profiles it may use (null = all of its type) and its own
/// default. Its open deck follows at once.
#[tauri::command]
pub fn set_web_client_deck(
    client_id: String,
    profiles: Option<Vec<String>>,
    default_profile: Option<String>,
    app: AppHandle,
) -> Result<(), String> {
    if !crate::web_clients::set_deck_scope(&client_id, profiles, default_profile) {
        return Err(format!("no such device '{client_id}'"));
    }
    crate::deck_views::on_profiles(&app, crate::deck_views::DeckChange::Scope);
    Ok(())
}

// ── Devices a plugin brought (hardware decks) ────────────────────────────────

/// Every known hardware device, plugged in or not: `{ devices: [...] }`.
#[tauri::command]
pub fn list_plugin_devices(app: AppHandle) -> serde_json::Value {
    crate::plugin_devices::list_json(&app)
}

/// Switch a hardware device on or off (new ones are off).
#[tauri::command]
pub fn set_plugin_device_enabled(device: String, enabled: bool, app: AppHandle) -> Result<(), String> {
    if crate::plugin_devices::set_enabled(&app, &device, enabled) { Ok(()) } else { Err(format!("no such device '{device}'")) }
}

#[tauri::command]
pub fn rename_plugin_device(device: String, name: String) -> Result<(), String> {
    if crate::plugin_devices::rename(&device, &name) { Ok(()) } else { Err(format!("no such device '{device}'")) }
}

/// The profiles a hardware device may use (null = all of its type) and its default.
#[tauri::command]
pub fn set_plugin_device_deck(device: String, profiles: Option<Vec<String>>, default_profile: Option<String>, app: AppHandle) -> Result<(), String> {
    if !crate::plugin_devices::set_deck_scope(&device, profiles, default_profile) {
        return Err(format!("no such device '{device}'"));
    }
    crate::deck_views::on_profiles(&app, crate::deck_views::DeckChange::Scope);
    Ok(())
}

/// A hardware device's own background: `which` is `full` (its whole display) or `strip` (its display
/// strip alone); `data` the picked image (base64), or None to go back to the theme's / none.
#[tauri::command]
pub fn set_plugin_device_background(device: String, which: String, data: Option<String>, app: AppHandle) -> Result<(), String> {
    let which = crate::device_backgrounds::Which::parse(&which).ok_or("which must be full or strip")?;
    crate::device_backgrounds::set(&app, &device, which, data)
}

/// A hardware device's own background as a `data:` URL, if it has one.
#[tauri::command]
pub fn get_plugin_device_background(device: String, which: String) -> Option<String> {
    crate::device_backgrounds::get(&device, crate::device_backgrounds::Which::parse(&which)?)
}

/// Forget a hardware device and its settings (only while it is unplugged).
#[tauri::command]
pub fn forget_plugin_device(device: String, app: AppHandle) -> Result<(), String> {
    if crate::plugin_devices::forget(&app, &device) { Ok(()) } else { Err("the device is plugged in, or unknown".into()) }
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
/// it), or None for the theme's background. Sent to the phone at once (its `theme` event).
#[tauri::command]
pub fn set_device_background(client_id: String, data: Option<String>, app: AppHandle) -> Result<(), String> {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let hash = match data {
        Some(b64) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(b64.trim())
                .map_err(|e| format!("not an image: {e}"))?;
            if bytes.len() > MAX_PHONE_BACKGROUND || !bytes.starts_with(&[0xff, 0xd8, 0xff]) {
                return Err("the background must be a JPEG under 4 MB".into());
            }
            let hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            std::fs::write(phone_backgrounds_dir()?.join(format!("{hash}.jpg")), &bytes).map_err(|e| e.to_string())?;
            Some(hash)
        }
        None => None,
    };
    let clients = app.state::<Arc<WebClients>>();
    let old = clients.set_background(&client_id, hash).ok_or_else(|| format!("no such device '{client_id}'"))?;
    // Drop the old image when no other phone uses it.
    if let Some(old) = old.filter(|h| valid_hash(h)) {
        if !crate::web_clients::load_approved().iter().any(|c| c.background.as_deref() == Some(old.as_str())) {
            if let Ok(dir) = phone_backgrounds_dir() {
                let _ = std::fs::remove_file(dir.join(format!("{old}.jpg")));
            }
        }
    }
    crate::cmd_overlay::push_phone_theme(&app, &nervedeck_core::config::settings_json());
    Ok(())
}

/// The background a phone has (a `data:` URL for the Devices preview), or None for the theme's.
#[tauri::command]
pub fn get_device_background(client_id: String) -> Option<String> {
    use base64::Engine as _;
    let hash = crate::web_clients::load_approved().into_iter().find(|c| c.id == client_id)?.background?;
    let bytes = read_phone_background(&hash)?;
    Some(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// Devices → a phone → its name.
#[tauri::command]
pub fn rename_web_client(client_id: String, label: String, app: AppHandle) -> Result<(), String> {
    if app.state::<Arc<WebClients>>().rename(&client_id, &label) {
        Ok(())
    } else {
        Err(format!("no such device '{client_id}'"))
    }
}

#[tauri::command]
pub fn list_web_clients(app: AppHandle) -> serde_json::Value {
    app.state::<Arc<WebClients>>().list_json()
}

/// A new phone gets Deck only; its other modes are turned on on its Devices page.
#[tauri::command]
pub fn approve_web_client(client_id: String, app: AppHandle) -> Result<(), String> {
    let clients = app.state::<Arc<WebClients>>();
    if clients.resolve_pending(&client_id, ApprovalOutcome::Approve) {
        Ok(())
    } else {
        Err(format!("no pending client '{client_id}'"))
    }
}

#[tauri::command]
pub fn deny_web_client(client_id: String, app: AppHandle) -> Result<(), String> {
    let clients = app.state::<Arc<WebClients>>();
    if clients.resolve_pending(&client_id, ApprovalOutcome::Deny("denied by user".into())) {
        Ok(())
    } else {
        Err(format!("no pending client '{client_id}'"))
    }
}

#[tauri::command]
pub fn revoke_web_client(client_id: String, app: AppHandle) -> Result<(), String> {
    let clients = app.state::<Arc<WebClients>>();
    if clients.revoke(&client_id) {
        crate::deck_views::forget(&app, &client_id);
        Ok(())
    } else {
        Err(format!("no such web client '{client_id}'"))
    }
}

/// The config window's "detect app" button: the app of the frontmost window that isn't
/// NerveDeck's (exe name, bundle id or window class).
#[tauri::command]
pub fn foreground_app_name() -> Option<String> {
    nervedeck_os::window::target().map(|w| w.app_id).filter(|a| !a.is_empty())
}

/// Why an auto-open condition's `/regex/` won't compile, for the profile editors;
/// `None` when it's fine. Checked by the same engine that matches it.
#[tauri::command]
pub fn check_match_pattern(pattern: String) -> Option<String> {
    nervedeck_core::auto_open::pattern_error(&pattern)
}

/// `"windows"`, `"macos"` or `"linux"`: the UI hides actions and settings that don't
/// apply to this OS.
#[tauri::command]
pub fn get_platform() -> &'static str {
    std::env::consts::OS
}

/// Whether global input works: Accessibility + Input Monitoring on macOS,
/// always granted on Windows.
#[tauri::command]
pub fn get_input_permissions() -> nervedeck_input::InputPermissions {
    nervedeck_input::input_permissions()
}

/// Show the OS permission prompts (macOS shows each one only once; Linux asks
/// polkit for the password and grants device access). Async: the Linux
/// prompt blocks until the user answers.
#[tauri::command(async)]
pub fn request_input_permissions() -> Result<nervedeck_input::InputPermissions, String> {
    crate::blocking(move || {
        nervedeck_input::request_input_permissions()?;
        Ok(nervedeck_input::input_permissions())
    })
}

/// Open System Settings at the privacy pane for `kind`
/// (`"accessibility"` / `"input_monitoring"`).
#[tauri::command]
pub fn open_permission_settings(kind: String) {
    nervedeck_input::open_permission_settings(&kind);
}

/// Record the next key / button / HID combo for an overlay trigger. Returns
/// the `spawn_binding` JSON; errors on timeout or a lone-Esc cancel.
#[tauri::command(async)]
pub fn capture_binding(app: AppHandle) -> Result<String, String> {
    crate::blocking(move || {
        {
            let backend = app
                .try_state::<Arc<PlatformInputBackend>>()
                .ok_or_else(|| "input backend not available".to_string())?;
            // evdev is read passively: without access to /dev/input the capture
            // would just time out, so say why up front.
            #[cfg(target_os = "linux")]
            if !nervedeck_input::input_permissions().accessibility {
                return Err("NerveDeck can't read input devices yet: allow it under Settings → Permissions".into());
            }
            let captured = backend
                .capture_binding(std::time::Duration::from_secs(10))
                .ok_or_else(|| "timed out waiting for input".to_string())?;
            if captured.inputs.is_empty() {
                return Err("cancelled".into());
            }
            serde_json::to_string(&serde_json::json!({
                "device": "hid",
                "inputs": captured.inputs,
                "label": captured.labels.join(" + "),
            }))
            .map_err(|e| e.to_string())
        }
    })
}

/// Stop a running `capture_binding` (the config window's Clear button); it then reports "cancelled".
#[tauri::command]
pub fn cancel_capture_binding(app: AppHandle) {
    if let Some(backend) = app.try_state::<Arc<PlatformInputBackend>>() {
        backend.cancel_capture();
    }
}

// ── Autostart ───────────────────────────────────────────────────────────────

/// Called once at startup: rewrite the login item (LaunchAgent / XDG
/// autostart entry) so it follows the app if it was moved.
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub fn repair_autostart() {
    // A dev build would point the installed app's login item at itself, and it
    // loads its UI from the Vite dev server, so at login it opens a blank window.
    if cfg!(debug_assertions) {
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

    /// The program to start: the AppImage itself when running from one
    /// (`current_exe` is inside its temporary mount).
    fn program() -> Result<String, String> {
        if let Some(appimage) = std::env::var_os("APPIMAGE") {
            return Ok(appimage.to_string_lossy().into_owned());
        }
        std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).map_err(|e| e.to_string())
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
            quote(&program()?)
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
#[tauri::command]
pub fn open_logs_folder() -> Result<(), String> {
    let dir = nervedeck_core::config::logs_dir().map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    let opener = "explorer.exe";
    #[cfg(target_os = "macos")]
    let opener = "/usr/bin/open";
    #[cfg(target_os = "linux")]
    return nervedeck_core::linux::open(&dir.to_string_lossy()).map_err(|e| e.to_string());
    #[cfg(not(target_os = "linux"))]
    std::process::Command::new(opener).arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// Facts for a support email. The UI adds the plugin list.
#[tauri::command]
pub fn get_diagnostics() -> serde_json::Value {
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
    let log_tail = nervedeck_core::config::logs_dir()
        .ok()
        .and_then(|d| std::fs::read_to_string(d.join("nervedeck.log")).ok())
        .map(|t| {
            let lines: Vec<&str> = t.lines().collect();
            lines[lines.len().saturating_sub(200)..].join("\n")
        })
        .unwrap_or_default();
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "os": os,
        "packaged": crate::packaging::is_packaged(),
        "log_tail": log_tail,
    })
}

/// Return `true` if NerveDeck is registered to start on login.
#[tauri::command]
pub async fn get_autostart() -> bool {
    // Async command + blocking thread: the WinRT calls block on a callback that a
    // sync command's main (STA) thread can never receive.
    #[cfg(target_os = "windows")]
    return tauri::async_runtime::spawn_blocking(crate::packaging::startup_enabled).await.unwrap_or(false);
    #[cfg(not(target_os = "windows"))]
    launch_agent::exists()
}

/// Turn start-on-login on or off.
#[tauri::command]
pub async fn set_autostart(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        tauri::async_runtime::spawn_blocking(move || crate::packaging::set_startup(enabled))
            .await
            .map_err(|e| e.to_string())??;
        log::info!("Autostart {}", if enabled { "enabled" } else { "disabled" });
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        if enabled {
            // See repair_autostart: a dev build must not own the login item.
            if cfg!(debug_assertions) {
                return Err("Start at login is not available in dev builds (they need the dev server)".into());
            }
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
/// `profile_id: None` searches every deck profile. LAN clients may only touch
/// deck slices, never overlay ones.
pub fn find_deck_slice(app: &AppHandle, profile_id: Option<&str>, slice_id: &str) -> Option<serde_json::Value> {
    let profiles = app.state::<ProfileStore>().snapshot();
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
    app: AppHandle,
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
                app.state::<Arc<WebClients>>().set_screen(&client_id, screen);
            }
            Ok(serde_json::Value::Null)
        }
        // Commands of the control modes the phone no longer has (the link's table still names them).
        C::ControlRecheck | C::RemoteOverlay => Err("not supported: a phone is a deck".to_owned()),
        C::ClearError => ok_null!(clear_error(str_param!("instance_id"), app)),
        C::ReportInstanceError => ok_null!(report_instance_error(
            str_param!("instance_id"),
            str_param!("message"),
            app,
        )),
        // The deck as this PC resolves it (plans/DUMB_TERMINAL_PLAN.md, `deck_views`).
        C::DeckViewOpen => {
            let dim = |k: &str| nervedeck_core::deck_view::clamp_dim(p[k].as_u64().unwrap_or(4));
            // Images a text-link device lacks cannot be sent here (it has none: `icon_atlas` needs
            // binary mode); the binary path is `LinkBackend::command_bytes`.
            crate::deck_views::open(&app, client_id, dim("cols"), dim("rows"), (p["tint"].as_str(), p["card_tint"].as_str())).map(|(v, _)| v)
        }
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
#[tauri::command]
pub fn get_mcp_setup(app: AppHandle) -> serde_json::Value {
    let command = mcp_command();
    let running = app.try_state::<Arc<crate::control_api::ControlApi>>().is_some_and(|a| a.enabled());
    let config = serde_json::json!({ "mcpServers": { "nervedeck": { "command": command, "args": ["mcp"] } } });
    let quoted = if command.contains(' ') { format!("\"{command}\"") } else { command.clone() };
    serde_json::json!({
        "command": command,
        "running": running,
        "config": serde_json::to_string_pretty(&config).unwrap(),
        "claude_code": format!("claude mcp add nervedeck -- {quoted} mcp"),
    })
}

/// A path that keeps working after updates: the MSIX execution alias on Windows (the package
/// folder changes with every version), the AppImage file rather than its temporary mount on Linux.
fn mcp_command() -> String {
    #[cfg(target_os = "windows")]
    if crate::packaging::is_packaged() {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return std::path::Path::new(&local).join("Microsoft").join("WindowsApps").join("nervedeck.exe").display().to_string();
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(image) = std::env::var_os("APPIMAGE") {
        return std::path::PathBuf::from(image).display().to_string();
    }
    std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "nervedeck-app".into())
}
