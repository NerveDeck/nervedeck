//! Update checks against this project's GitHub releases (no NerveDeck server), one route per OS:
//!
//! - **macOS:** in place. The latest release's `NerveDeck_<version>_universal.app.tar.gz` is
//!   downloaded, checked against the release's `SHA256SUMS.txt`, unpacked next to the running bundle
//!   and swapped in on restart (or on quit). Builds are ad-hoc signed, so there is no signature to
//!   check beyond the checksum.
//! - **Windows:** the latest release's `NerveDeck_<version>_x64-setup.exe` (the per-user NSIS
//!   installer) is downloaded, checked against `SHA256SUMS.txt` and run silently once the app has
//!   quit; it relaunches the new version. The installer is unsigned, like every build.
//! - **Linux:** the package manager that owns our binary picks the release's `.deb`, `.rpm` or
//!   `.pkg.tar.zst`; applying downloads it, checks it against `SHA256SUMS.txt` and installs it through
//!   `pkexec` (one polkit prompt), then restarts. Not installed from a package: a link to the release.
//!
//! The release comes from `GET https://api.github.com/repos/<REPO>/releases/latest` (published,
//! not a pre-release). A fork sets `NERVEDECK_RELEASES_REPO=owner/repo` at build time.
//! Checks run 20 s after start and every 6 h. The UI reads `get_update_status` and listens for `update-status`.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// `owner/repo` whose GitHub releases are the updates.
const REPO: &str = match option_env!("NERVEDECK_RELEASES_REPO") {
    Some(r) if !r.is_empty() => r,
    _ => "NerveDeck/nervedeck",
};
const SUMS: &str = "SHA256SUMS.txt";
const FIRST_CHECK: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(6 * 3600);

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // Ready: macOS only
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    /// Found; `action` says what applying it does.
    Available,
    Downloading,
    /// macOS: downloaded and verified, applied on restart or quit.
    Ready,
    Error,
}

#[derive(Serialize, Clone, Default, Debug)]
pub struct Status {
    pub phase: Phase,
    pub current: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    /// `install` (macOS: swap the bundle; Windows: run the installer), `package` (Linux: the
    /// distro package through the package manager), `open` (open `url`, the release page).
    pub action: Option<&'static str>,
    pub url: Option<String>,
    pub error: Option<String>,
    /// macOS: running from the dmg or a translocated copy, where an in-place update can't work.
    pub move_to_applications: bool,
    /// False for dev builds.
    pub supported: bool,
}

#[derive(Default)]
pub struct UpdateState {
    status: Mutex<Status>,
    #[cfg(target_os = "macos")]
    pending: Mutex<Option<mac::Pending>>,
    #[cfg(target_os = "linux")]
    package: Mutex<Option<linux::Package>>,
    #[cfg(target_os = "windows")]
    installer: Mutex<Option<win::Installer>>,
}

fn set<R: Runtime>(app: &AppHandle<R>, f: impl FnOnce(&mut Status)) {
    let st = app.state::<UpdateState>();
    let snapshot = {
        let mut s = st.status.lock().unwrap();
        f(&mut s);
        s.clone()
    };
    let _ = app.emit("update-status", snapshot);
}

/// `1.2.10` > `1.2.9`; pre-release suffixes are ignored.
fn newer(candidate: &str, current: &str) -> bool {
    nervedeck_core::plugin::version_newer(candidate, current)
}

/// Whether the user wants updates downloaded and readied without asking (default on; macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn auto_install() -> bool {
    nervedeck_core::config::settings_json()["updates"]["auto"].as_bool().unwrap_or(true)
}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    app.manage(UpdateState::default());
    #[cfg(target_os = "macos")]
    let move_to_applications = mac::needs_move();
    #[cfg(not(target_os = "macos"))]
    let move_to_applications = false;
    set(app, |s| {
        s.current = app.package_info().version.to_string();
        s.supported = nervedeck_core::config::is_installed_app();
        s.move_to_applications = move_to_applications;
    });
    if !nervedeck_core::config::is_installed_app() {
        return; // dev and test builds never check
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK).await;
        loop {
            check(&app).await;
            tokio::time::sleep(EVERY).await;
        }
    });
}

async fn check<R: Runtime>(app: &AppHandle<R>) {
    let busy = matches!(app.state::<UpdateState>().status.lock().unwrap().phase, Phase::Checking | Phase::Downloading | Phase::Ready);
    if busy {
        return;
    }
    set(app, |s| {
        s.phase = Phase::Checking;
        s.error = None;
    });
    let result = check_os(app).await;
    if let Err(e) = result {
        log::warn!("update check failed: {e}");
        set(app, |s| {
            s.phase = Phase::Error;
            s.error = Some(e);
        });
    }
}

#[cfg(target_os = "macos")]
async fn check_os<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    mac::check(app).await
}

#[cfg(target_os = "windows")]
async fn check_os<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    win::check(app).await
}

#[cfg(target_os = "linux")]
async fn check_os<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
    let current = app.package_info().version.to_string();
    let Some(release) = latest_release().await?.filter(|r| newer(&r.version, &current)) else {
        set(app, |s| s.phase = Phase::UpToDate);
        return Ok(());
    };
    let package = match linux::asset_for(&release) {
        Some((kind, name, url)) => {
            let sha256 = release_sha256(&release, &name).await?;
            Some(linux::Package { kind, url, sha256, name })
        }
        None => None,
    };
    let action = if package.is_some() { "package" } else { "open" };
    set(app, |s| {
        s.phase = Phase::Available;
        s.version = Some(release.version.clone());
        s.notes = release.notes.clone();
        s.action = Some(action);
        s.url = Some(release.page.clone());
    });
    *app.state::<UpdateState>().package.lock().unwrap() = package;
    Ok(())
}

// ── GitHub releases ───────────────────────────────────────────────────────────

/// The newest published release: its version (tag without `v`), notes, page and files.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Release {
    pub version: String,
    pub notes: Option<String>,
    pub page: String,
    /// (file name, download URL)
    pub assets: Vec<(String, String)>,
}

impl Release {
    pub fn asset(&self, name: &str) -> Option<&str> {
        self.assets.iter().find(|(n, _)| n == name).map(|(_, u)| u.as_str())
    }

    /// The first file whose name passes `pick`.
    pub fn find(&self, pick: impl Fn(&str) -> bool) -> Option<(String, String)> {
        self.assets.iter().find(|(n, _)| pick(n)).cloned()
    }
}

/// A `releases/latest` answer. None when it has no tag.
fn parse_release(v: &serde_json::Value) -> Option<Release> {
    let tag = v["tag_name"].as_str().filter(|t| !t.is_empty())?;
    let assets = v["assets"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| Some((x["name"].as_str()?.to_owned(), x["browser_download_url"].as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    Some(Release {
        version: tag.trim_start_matches('v').to_owned(),
        notes: v["body"].as_str().filter(|b| !b.trim().is_empty()).map(str::to_owned),
        page: v["html_url"].as_str().map(str::to_owned).unwrap_or_else(|| format!("https://github.com/{REPO}/releases/tag/{tag}")),
        assets,
    })
}

/// `<sha256>  <file>` lines (sha256sum / shasum output; `*` marks binary mode) → the file's digest.
fn sha256_in(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|line| {
        let (hash, name) = line.trim().split_once(char::is_whitespace)?;
        let name = name.trim_start().trim_start_matches('*');
        (name == file && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit())).then(|| hash.to_lowercase())
    })
}

fn user_agent() -> String {
    format!("NerveDeck/{}", env!("CARGO_PKG_VERSION"))
}

/// The newest published release, or None when the repository has none yet.
async fn latest_release() -> Result<Option<Release>, String> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let res = crate::http()
        .get(&url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let text = res.error_for_status().map_err(|e| e.to_string())?.text().await.map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&text).map_err(|e| format!("bad release answer from GitHub: {e}"))?;
    Ok(parse_release(&v))
}

/// The SHA-256 the release's `SHA256SUMS.txt` gives for `file`.
async fn release_sha256(release: &Release, file: &str) -> Result<String, String> {
    let url = release.asset(SUMS).ok_or_else(|| format!("The release has no {SUMS}, so its files can't be checked."))?;
    let sums = download(url, Duration::from_secs(20)).await?;
    sha256_in(&String::from_utf8_lossy(&sums), file).ok_or_else(|| format!("{SUMS} doesn't list {file}."))
}

async fn download(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    let res = crate::http()
        .get(url)
        .header(reqwest::header::USER_AGENT, user_agent())
        .timeout(timeout)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Download failed: {e}"))?;
    Ok(res.bytes().await.map_err(|e| format!("Download failed: {e}"))?.to_vec())
}

/// `bytes` match the expected lowercase hex SHA-256.
fn sha256_ok(bytes: &[u8], expected: &str) -> bool {
    use sha2::{Digest, Sha256};
    let digest: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    digest == expected
}

/// The command that installs or updates NerveDeck on macOS and Linux.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn install_command() -> String {
    format!("curl -fsSL https://raw.githubusercontent.com/{REPO}/master/install.sh | sh")
}

// ── Commands ──────────────────────────────────────────────────────────────────

#[tauri::command]
pub fn get_update_status(app: AppHandle) -> Status {
    app.state::<UpdateState>().status.lock().unwrap().clone()
}

#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> Result<Status, String> {
    if !app.state::<UpdateState>().status.lock().unwrap().supported {
        return Err("This build doesn't check for updates.".into());
    }
    check(&app).await;
    Ok(get_update_status(app))
}

/// macOS: swap in the update (downloading it first if needed) and restart. Windows: download the
/// installer, run it once the app has quit. Linux: install the package and restart. Otherwise open
/// the download link.
#[tauri::command]
pub async fn apply_update(app: AppHandle) -> Result<(), String> {
    let status = get_update_status(app.clone());
    match status.action {
        #[cfg(target_os = "macos")]
        Some("install") => mac::install_and_restart(&app).await,
        #[cfg(target_os = "linux")]
        Some("package") => {
            let result = linux::install_and_restart(&app).await;
            if result.is_err() {
                set(&app, |s| s.phase = Phase::Available);
            }
            result
        }
        #[cfg(target_os = "windows")]
        Some("install") => {
            let result = win::install_and_restart(&app).await;
            if result.is_err() {
                set(&app, |s| s.phase = Phase::Available);
            }
            result
        }
        Some(_) => {
            let url = status.url.ok_or("No download link for this update.")?;
            nervedeck_core::action::open_target(&url).map_err(|e| e.to_string())
        }
        None => Err("No update is available.".into()),
    }
}

/// macOS: copy the running app into /Applications and relaunch from there.
#[tauri::command]
pub fn move_to_applications(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return mac::move_to_applications(&app);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Only needed on macOS.".into())
    }
}

/// Called on quit: a downloaded macOS update is applied so the next launch is new.
pub fn on_exit<R: Runtime>(app: &AppHandle<R>) {
    #[cfg(target_os = "macos")]
    mac::install_on_exit(app);
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}

#[cfg(target_os = "windows")]
mod win {
    use super::{download, latest_release, newer, release_sha256, set, sha256_ok, Phase, UpdateState};
    use std::os::windows::process::CommandExt;
    use std::time::Duration;
    use tauri::{AppHandle, Manager, Runtime};

    /// A verified-to-be-listed installer: downloaded and checked only when the user applies it.
    #[derive(Clone, Debug)]
    pub struct Installer {
        pub url: String,
        pub sha256: String,
        pub name: String,
    }

    /// The release file for Windows: the x64 NSIS installer.
    pub fn is_setup(name: &str) -> bool {
        name.starts_with("NerveDeck_") && name.ends_with("_x64-setup.exe") && !name.contains(['/', '\\'])
    }

    pub async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let current = app.package_info().version.to_string();
        let Some(release) = latest_release().await?.filter(|r| newer(&r.version, &current)) else {
            set(app, |s| s.phase = Phase::UpToDate);
            return Ok(());
        };
        let installer = match release.find(is_setup).filter(|_| std::env::consts::ARCH == "x86_64") {
            Some((name, url)) => Some(Installer { sha256: release_sha256(&release, &name).await?, url, name }),
            None => None, // a release without a Windows build: point at it
        };
        let action = if installer.is_some() { "install" } else { "open" };
        set(app, |s| {
            s.phase = Phase::Available;
            s.version = Some(release.version.clone());
            s.notes = release.notes.clone();
            s.action = Some(action);
            s.url = Some(release.page.clone());
        });
        *app.state::<UpdateState>().installer.lock().unwrap() = installer;
        Ok(())
    }

    /// Download, verify, then quit and let the installer replace the running files: a detached
    /// `cmd` waits a moment for this process to exit, runs the installer silently (per-user, so no
    /// prompt) and starts the app again from the same folder.
    pub async fn install_and_restart<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        let installer = app.state::<UpdateState>().installer.lock().unwrap().clone().ok_or("No update is available.")?;
        set(app, |s| s.phase = Phase::Downloading);
        let bytes = download(&installer.url, Duration::from_secs(600)).await?;
        if !sha256_ok(&bytes, &installer.sha256) {
            return Err("The download is damaged (checksum mismatch). Try again later.".into());
        }
        let dir = tempfile::Builder::new().prefix("nervedeck-update-").tempdir().map_err(|e| format!("Couldn't save the update: {e}"))?;
        let setup = dir.path().join(&installer.name);
        std::fs::write(&setup, &bytes).map_err(|e| format!("Couldn't save the update: {e}"))?;
        let setup = setup.display().to_string();
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.display().to_string();
        // cmd strips the outer quotes of /C "<line>"; ping is the delay (timeout needs a console).
        let line = format!("\"ping -n 3 127.0.0.1 >nul & \"{setup}\" /S & start \"\" \"{exe}\"\"");
        let shell = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
        std::process::Command::new(shell)
            .raw_arg("/C")
            .raw_arg(line)
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| format!("Couldn't start the installer: {e}"))?;
        // The folder is left for the installer to read; the temp folder is cleaned by the OS.
        let _ = dir.keep();
        app.exit(0);
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{download, set, sha256_ok, Phase, Release, UpdateState};
    use std::process::{Command, Stdio};
    use std::sync::OnceLock;
    use std::time::Duration;
    use tauri::{AppHandle, Manager, Runtime};

    #[derive(Clone, Debug)]
    pub struct Package {
        pub kind: &'static str,
        pub url: String,
        pub sha256: String,
        pub name: String,
    }

    /// Which package manager installed the running binary: `arch`, `deb` or `rpm`. None when it
    /// runs from a build folder or was copied by hand. Asked once.
    pub fn installed_as() -> Option<&'static str> {
        static KIND: OnceLock<Option<&'static str>> = OnceLock::new();
        *KIND.get_or_init(|| {
            let exe = std::env::current_exe().ok()?;
            let owns = |cmd: &str, flag: &str| {
                Command::new(cmd).arg(flag).arg(&exe).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
            };
            [("pacman", "-Qqo", "arch"), ("dpkg", "-S", "deb"), ("rpm", "-qf", "rpm")]
                .into_iter()
                .find(|(cmd, flag, _)| owns(cmd, flag))
                .map(|(_, _, kind)| kind)
        })
    }

    /// The release file for a package kind on x86_64 (the only Linux build): its file name ends
    /// with this.
    pub fn suffix(kind: &str) -> Option<&'static str> {
        match kind {
            "deb" => Some("_amd64.deb"),
            "rpm" => Some(".x86_64.rpm"),
            "arch" => Some("-x86_64.pkg.tar.zst"),
            _ => None,
        }
    }

    /// This install's package among the release's files: (kind, file name, URL).
    pub fn asset_for(release: &Release) -> Option<(&'static str, String, String)> {
        if std::env::consts::ARCH != "x86_64" {
            return None;
        }
        let kind = installed_as()?;
        let suffix = suffix(kind)?;
        // The name becomes a file name in the temp folder.
        let (name, url) = release.find(|n| n.ends_with(suffix) && !n.contains('/') && !n.starts_with('.'))?;
        Some((kind, name, url))
    }

    /// Runs as root under pkexec: `$1` the kind, `$2` the package file.
    const INSTALL_SCRIPT: &str = r#"set -e
case "$1" in
  deb) if command -v apt-get >/dev/null; then apt-get install -y --allow-downgrades "$2"; else dpkg -i "$2"; fi ;;
  rpm) if command -v dnf >/dev/null; then dnf install -y "$2"
       elif command -v zypper >/dev/null; then zypper --non-interactive install --allow-unsigned-rpm "$2"
       else rpm -U --force "$2"; fi ;;
  arch) pacman -U --noconfirm "$2" ;;
  *) exit 2 ;;
esac
"#;

    fn manual_command(kind: &str, file: &str) -> String {
        match kind {
            "deb" => format!("sudo apt install {file}"),
            "rpm" => format!("sudo dnf install {file}"),
            _ => format!("sudo pacman -U {file}"),
        }
    }

    /// Download, verify, install through the package manager (one polkit prompt), restart.
    pub async fn install_and_restart<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let pkg = app.state::<UpdateState>().package.lock().unwrap().clone().ok_or("No update is available.")?;
        set(app, |s| s.phase = Phase::Downloading);
        let bytes = download(&pkg.url, Duration::from_secs(600)).await?;
        if !sha256_ok(&bytes, &pkg.sha256) {
            return Err("The download is damaged (checksum mismatch). Try again later.".into());
        }
        // A folder only this user can open (0700, random name): pkexec installs the file as root,
        // so it must not sit at a name in the shared temp folder that another user could create
        // or swap first.
        let dir = tempfile::Builder::new().prefix("nervedeck-update-").tempdir().map_err(|e| format!("Couldn't save the update: {e}"))?;
        let file = dir.path().join(&pkg.name);
        std::fs::write(&file, &bytes).map_err(|e| format!("Couldn't save the update: {e}"))?;
        let path = file.to_string_lossy().into_owned();
        let kind = pkg.kind;
        let status = tauri::async_runtime::spawn_blocking({
            let path = path.clone();
            move || Command::new("pkexec").args(["/bin/sh", "-c", INSTALL_SCRIPT, "nervedeck-update", kind, &path]).status()
        })
        .await
        .map_err(|e| e.to_string())?;
        // A message that names the file for a manual install keeps the folder.
        let manual = |dir: tempfile::TempDir, why: String| -> Result<(), String> {
            let _ = dir.keep();
            Err(format!("{why} Install it yourself: {}", manual_command(kind, &path)))
        };
        let status = match status {
            Ok(s) => s,
            Err(e) => return manual(dir, format!("Can't run pkexec ({e}).")),
        };
        match status.code() {
            Some(0) => {
                drop(dir);
                app.restart();
            }
            // pkexec: 126 dismissed / not authorized, 127 no polkit agent.
            Some(126) => Err("cancelled".into()),
            Some(127) => manual(dir, "No polkit authentication agent is running.".into()),
            _ => manual(dir, format!("The package manager failed ({status}).")),
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{auto_install, download, install_command, latest_release, newer, release_sha256, set, sha256_ok, Phase, UpdateState};
    use std::path::{Path, PathBuf};
    use std::time::Duration;
    use tauri::{AppHandle, Manager, Runtime};

    pub struct Pending {
        pub url: String,
        pub sha256: String,
        /// The new `NerveDeck.app`, unpacked next to the running bundle and ready to swap in.
        pub staged: Option<PathBuf>,
    }

    /// The running `.app` bundle.
    fn bundle() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        exe.ancestors().find(|p| p.extension().is_some_and(|e| e == "app")).map(PathBuf::from)
    }

    /// Running from the disk image, or from a translocated copy (opened straight from Downloads):
    /// the bundle can't be replaced there.
    pub fn needs_move() -> bool {
        bundle().is_some_and(|b| {
            let s = b.to_string_lossy();
            s.contains("/AppTranslocation/") || s.starts_with("/Volumes/")
        })
    }

    /// The release file for macOS: one universal (Apple silicon + Intel) bundle.
    pub fn is_app_archive(name: &str) -> bool {
        name.starts_with("NerveDeck_") && name.ends_with("_universal.app.tar.gz")
    }

    pub async fn check<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let current = app.package_info().version.to_string();
        let Some(release) = latest_release().await?.filter(|r| newer(&r.version, &current)) else {
            set(app, |s| s.phase = Phase::UpToDate);
            return Ok(());
        };
        let Some((name, url)) = release.find(is_app_archive) else {
            // A release without a macOS build: point at it.
            set(app, |s| {
                s.phase = Phase::Available;
                s.version = Some(release.version.clone());
                s.notes = release.notes.clone();
                s.action = Some("open");
                s.url = Some(release.page.clone());
            });
            return Ok(());
        };
        let sha256 = release_sha256(&release, &name).await?;
        set(app, |s| {
            s.phase = Phase::Available;
            s.version = Some(release.version.clone());
            s.notes = release.notes.clone();
            s.action = Some("install");
            s.url = Some(release.page.clone());
        });
        let auto = auto_install() && !needs_move();
        *app.state::<UpdateState>().pending.lock().unwrap() = Some(Pending { url, sha256, staged: None });
        if auto {
            stage(app).await?;
        }
        Ok(())
    }

    /// Where a new bundle is unpacked: next to the running one, so the swap is a rename on the
    /// same volume.
    fn staging_dir(bundle: &Path) -> Option<PathBuf> {
        Some(bundle.parent()?.join(".NerveDeck-update"))
    }

    /// Download, check the checksum and unpack next to the running bundle.
    async fn stage<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let (url, sha256) = {
            let p = app.state::<UpdateState>();
            let guard = p.pending.lock().unwrap();
            match guard.as_ref() {
                Some(Pending { staged: Some(_), .. }) => return Ok(()),
                Some(p) => (p.url.clone(), p.sha256.clone()),
                None => return Err("No update is available.".into()),
            }
        };
        set(app, |s| s.phase = Phase::Downloading);
        let bytes = download(&url, Duration::from_secs(600)).await?;
        if !sha256_ok(&bytes, &sha256) {
            set(app, |s| s.phase = Phase::Available);
            return Err("The download is damaged (checksum mismatch). Try again later.".into());
        }
        let staged = tauri::async_runtime::spawn_blocking(move || unpack(&bytes)).await.map_err(|e| e.to_string())?;
        let staged = match staged {
            Ok(s) => s,
            Err(e) => {
                set(app, |s| s.phase = Phase::Available);
                return Err(e);
            }
        };
        if let Some(p) = app.state::<UpdateState>().pending.lock().unwrap().as_mut() {
            p.staged = Some(staged);
        }
        set(app, |s| s.phase = Phase::Ready);
        Ok(())
    }

    /// Unpacks the `.app.tar.gz` into the staging folder; answers the new `.app`. Blocking.
    fn unpack(archive: &[u8]) -> Result<PathBuf, String> {
        let bundle = bundle().ok_or("Couldn't find the running app.")?;
        let dir = staging_dir(&bundle).ok_or("bad bundle path")?;
        let cant = |e: std::io::Error| format!("Can't update NerveDeck in place ({e}). Run the install command again: {}", install_command());
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(cant)?;
        let file = dir.join("NerveDeck.app.tar.gz");
        std::fs::write(&file, archive).map_err(cant)?;
        // The system tar keeps the bundle's symlinks, modes and code signature as they were packed.
        let ok = std::process::Command::new("/usr/bin/tar").arg("-xzf").arg(&file).arg("-C").arg(&dir).status().map_err(cant)?.success();
        let _ = std::fs::remove_file(&file);
        if !ok {
            return Err("Unpacking the update failed.".into());
        }
        let app = std::fs::read_dir(&dir)
            .map_err(cant)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|e| e == "app"))
            .ok_or("The update has no app in it.")?;
        Ok(app)
    }

    /// Replace the running bundle with the staged one (the running process keeps its open files).
    fn swap(staged: &Path) -> Result<(), String> {
        let bundle = bundle().ok_or("Couldn't find the running app.")?;
        let old = bundle.with_extension("app.old");
        let _ = std::fs::remove_dir_all(&old);
        std::fs::rename(&bundle, &old).map_err(|e| format!("Couldn't replace {} ({e}). Run the install command again: {}", bundle.display(), install_command()))?;
        if let Err(e) = std::fs::rename(staged, &bundle) {
            let _ = std::fs::rename(&old, &bundle);
            return Err(format!("Couldn't put the new version in place ({e})."));
        }
        let _ = std::fs::remove_dir_all(&old);
        if let Some(dir) = staged.parent() {
            let _ = std::fs::remove_dir_all(dir);
        }
        Ok(())
    }

    pub async fn install_and_restart<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        if needs_move() {
            return Err("Move NerveDeck to the Applications folder first, then update.".into());
        }
        stage(app).await?;
        let pending = app.state::<UpdateState>().pending.lock().unwrap().take();
        let Some(Pending { staged: Some(staged), .. }) = pending else {
            return Err("The update wasn't downloaded.".into());
        };
        swap(&staged)?;
        app.restart();
    }

    pub fn install_on_exit<R: Runtime>(app: &AppHandle<R>) {
        let Some(state) = app.try_state::<UpdateState>() else { return };
        let pending = state.pending.lock().unwrap().take();
        if let Some(Pending { staged: Some(staged), .. }) = pending {
            if let Err(e) = swap(&staged) {
                log::warn!("installing the update on quit failed: {e}");
            }
        }
    }

    /// Copy the bundle to /Applications (replacing an older copy) and relaunch from there.
    pub fn move_to_applications<R: Runtime>(app: &AppHandle<R>) -> Result<(), String> {
        let src = bundle().ok_or("Couldn't find the running app.")?;
        let dest = PathBuf::from("/Applications").join(src.file_name().ok_or("bad bundle path")?);
        if dest == src {
            return Ok(());
        }
        if dest.exists() {
            std::fs::remove_dir_all(&dest).map_err(|e| format!("Couldn't replace {}: {e}", dest.display()))?;
        }
        // ditto keeps the code signature, extended attributes and symlinks intact.
        let ok = std::process::Command::new("/usr/bin/ditto").arg(&src).arg(&dest).status().map_err(|e| e.to_string())?.success();
        if !ok {
            return Err(format!("Copying to {} failed.", dest.display()));
        }
        std::process::Command::new("/usr/bin/open").arg("-n").arg(&dest).spawn().map_err(|e| e.to_string())?;
        app.exit(0);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{newer, parse_release, sha256_in, sha256_ok};
    use serde_json::json;

    #[test]
    fn version_order() {
        assert!(newer("1.0.1", "1.0.0"));
        assert!(newer("1.10.0", "1.9.9"));
        assert!(newer("v2.0.0", "1.99.99"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9.0", "1.0.0"));
        assert!(!newer("1.0.0-beta", "1.0.0"));
    }

    #[test]
    fn reads_a_github_release() {
        let r = parse_release(&json!({
            "tag_name": "v0.6.0",
            "html_url": "https://github.com/NerveDeck/nervedeck/releases/tag/v0.6.0",
            "body": "Notes",
            "assets": [
                {"name": "NerveDeck_0.6.0_amd64.deb", "browser_download_url": "https://example.test/a.deb"},
                {"name": "SHA256SUMS.txt", "browser_download_url": "https://example.test/sums"}
            ]
        }))
        .unwrap();
        assert_eq!(r.version, "0.6.0");
        assert_eq!(r.notes.as_deref(), Some("Notes"));
        assert_eq!(r.asset("SHA256SUMS.txt"), Some("https://example.test/sums"));
        assert_eq!(r.find(|n| n.ends_with("_amd64.deb")).unwrap().0, "NerveDeck_0.6.0_amd64.deb");
        assert!(parse_release(&json!({"message": "Not Found"})).is_none());
    }

    #[test]
    fn reads_sha256sums() {
        let h = "a".repeat(64);
        let sums = format!("{h}  NerveDeck_0.6.0_amd64.deb\n{}  *NerveDeck_0.6.0_universal.app.tar.gz\n", "B".repeat(64));
        assert_eq!(sha256_in(&sums, "NerveDeck_0.6.0_amd64.deb"), Some(h));
        assert_eq!(sha256_in(&sums, "NerveDeck_0.6.0_universal.app.tar.gz"), Some("b".repeat(64)));
        assert_eq!(sha256_in(&sums, "other"), None);
        assert_eq!(sha256_in("short  x", "x"), None);
    }

    #[test]
    fn checks_sha256() {
        // sha256("abc")
        assert!(sha256_ok(b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
        assert!(!sha256_ok(b"abd", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"));
    }
}
