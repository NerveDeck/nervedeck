//! Plugin commands: install/remove, process control, the NerveDeck registry, the community marketplace.
//!
//! The only plugins are Stream Deck contract plugins (`manifest.json` with `Actions`, a `.sdPlugin`
//! folder, `.streamDeckPlugin` / `.ndplugin` zip). There is no setup flow, query or request channel:
//! a plugin's configuration is its Property Inspector.

use super::*;
use nervedeck_api::Event;

// ── Plugins ─────────────────────────────────────────────────────────────────

/// Return the full plugin catalog (`{ plugins: [...] }`) for the UI.
pub fn get_plugins(app: Host) -> Result<String, String> {
    let mut catalog = app.plugins.catalog_value();
    settle_icons(&mut catalog);
    Ok(catalog.to_string())
}

/// A plugin icon that is neither a file it ships nor a Lucide name shows as the puzzle piece.
fn settle_icons(catalog: &mut serde_json::Value) {
    fn settle(icon: Option<&mut serde_json::Value>) {
        let Some(icon) = icon else { return };
        if icon.as_str().is_some_and(|v| !crate::cmd_icons::is_icon_value(v)) {
            *icon = "puzzle".into();
        }
    }
    for plugin in catalog["plugins"].as_array_mut().into_iter().flatten() {
        settle(plugin.get_mut("manifest").and_then(|m| m.get_mut("icon")));
        for action in plugin.get_mut("actions").and_then(|a| a.get_mut("actions")).and_then(|a| a.as_array_mut()).into_iter().flatten() {
            settle(action.get_mut("icon"));
            settle(action.get_mut("itemIcon"));
            for state in action.get_mut("states").and_then(|s| s.as_array_mut()).into_iter().flatten() {
                settle(state.get_mut("icon"));
            }
        }
    }
}

/// List the registry entries (id / name / dir / unpacked) for the Plugins screen.
pub fn list_plugins() -> Result<String, String> {
    // Entries left by the old plugin system (no Stream Deck manifest) are not plugins any more: hidden, and
    // their folders are left alone on disk.
    let list: Vec<_> = nervedeck_core::plugin::load_registry()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|e| nervedeck_core::plugin::read_manifest(std::path::Path::new(&e.dir)).is_ok())
        .collect();
    serde_json::to_string(&list).map_err(|e| e.to_string())
}

/// Install a plugin package from a path chosen by the user. Reloads the catalog + starts the plugin.
pub fn install_plugin(bundle_path: String, app: Host) -> Result<String, String> {
    crate::blocking(move || {
        let mgr = &app.plugins;
        // Reinstalling over an existing plugin must stop its running process first,
        // else Windows keeps the old exe/dir locked and the replace fails.
        let cat =
            nervedeck_core::plugin::install_plugin_bundle(std::path::Path::new(&bundle_path), |id| {
                mgr.kill_and_remove(id);
            })
            .map_err(|e| e.to_string())?;
        mgr.reload();
        crate::cmd_profiles::apply_carried_tile_settings(&app);
        push_plugin_instances_from_profiles(&app);
        let _ = mgr.ensure_running(&cat.manifest.id);
        app.to_window(Event::PluginCatalogChanged);
        serde_json::to_string(&cat).map_err(|e| e.to_string())
    })
}

/// Register a `.sdPlugin` folder as an "unpacked" plugin (dev mode, used in place). Returns the
/// catalog JSON.
pub fn load_unpacked_plugin(path: std::path::PathBuf, app: Host) -> Result<String, String> {
    crate::blocking(move || {
        let cat = nervedeck_core::plugin::load_unpacked_plugin(&path).map_err(|e| e.to_string())?;
        let mgr = &app.plugins;
        mgr.kill_and_remove(&cat.manifest.id);
        mgr.reload();
        crate::cmd_profiles::apply_carried_tile_settings(&app);
        push_plugin_instances_from_profiles(&app);
        let _ = mgr.ensure_running(&cat.manifest.id);
        app.to_window(Event::PluginCatalogChanged);
        serde_json::to_string(&cat).map_err(|e| e.to_string())
    })
}

/// Remove an installed plugin and reload the catalog.
pub fn remove_plugin(id: String, app: Host) -> Result<(), String> {
    crate::blocking(move || {
        let mgr = &app.plugins;
        nervedeck_core::plugin::remove_plugin(&id, |id| {
            mgr.kill_and_remove(id);
        })
        .map_err(|e| e.to_string())?;
        mgr.reload();
        app.to_window(Event::PluginCatalogChanged);
        Ok(())
    })
}

/// Return a map of `{ pluginId: "running" | "stopped" }` for every
/// plugin. Used by the Plugins drawer to show live process status.
pub fn get_plugin_statuses(app: Host) -> Result<serde_json::Value, String> {
    let statuses = app.plugins.plugin_statuses();
    Ok(serde_json::json!(statuses))
}

/// Return the current `log.txt` content for one installed plugin.
/// Missing log files are treated as empty so newly installed plugins can still
/// open their details view before the runtime writes anything.
pub fn get_plugin_log(plugin_id: String, app: Host) -> Result<String, String> {
    if app.plugins.lookup(&plugin_id).is_none() {
        return Err(format!("plugin '{plugin_id}' not found"));
    }
    let path = config::plugin_data_dir(&plugin_id)
        .map_err(|e| e.to_string())?
        .join("log.txt");
    if !path.exists() {
        return Ok(String::new());
    }
    end_of(&path, MAX_LOG_BYTES).map_err(|e| format!("failed to read plugin log '{}': {e}", path.display()))
}

/// How much of a log the window shows.
const MAX_LOG_BYTES: u64 = 128 << 10;

/// The whole lines in the last `most` bytes of a file.
fn end_of(path: &std::path::Path, most: u64) -> std::io::Result<String> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let skipped = file.metadata()?.len().saturating_sub(most);
    file.seek(SeekFrom::Start(skipped))?;
    let mut bytes = Vec::new();
    file.take(most).read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(match text.split_once('\n') {
        Some((_, whole)) if skipped > 0 => whole.to_owned(),
        _ => text.into_owned(),
    })
}

/// Return the plugin's `readme.md` content when present.
/// Missing readmes resolve to an empty string so plugins can add them over time.
pub fn get_plugin_readme(plugin_id: String, app: Host) -> Result<String, String> {
    let mgr = &app.plugins;
    let Some((_, dir)) = mgr.lookup(&plugin_id) else {
        return Err(format!("plugin '{plugin_id}' not found"));
    };
    let path = std::path::Path::new(&dir).join("readme.md");
    if !path.exists() {
        return Ok(String::new());
    }
    std::fs::read_to_string(&path)
        .map_err(|e| format!("failed to read plugin readme '{}': {e}", path.display()))
}

/// Kill and immediately respawn a plugin process.
pub fn restart_plugin_process(id: String, app: Host) -> Result<(), String> {
    crate::blocking(move || {
        app.plugins.restart_plugin(&id)
    })
}

/// Kill a plugin process without restarting it.
pub fn stop_plugin_process(id: String, app: Host) -> Result<(), String> {
    crate::blocking(move || {
        app.plugins.stop_plugin(&id);
        Ok(())
    })
}

const MAX_BUNDLE_BYTES: usize = 200 << 20;

pub(crate) async fn http_get(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let resp = crate::http().get(url).timeout(std::time::Duration::from_secs(120)).send().await.map_err(|e| format!("{url}: {}", e.without_url()))?;
    if !resp.status().is_success() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    if resp.content_length().is_some_and(|n| n > limit as u64) {
        return Err(format!("{url}: response is larger than {} MB", limit >> 20));
    }
    let bytes = resp.bytes().await.map_err(|e| format!("{url}: {}", e.without_url()))?;
    if bytes.len() > limit {
        return Err(format!("{url}: response is larger than {} MB", limit >> 20));
    }
    Ok(bytes.to_vec())
}

/// Open an plugin's settings page in its own window. Without `action_id` / `instance_id` it
/// opens for the plugin as a whole (a stand-in action); with them, for that action or placed tile.
pub fn plugin_open_settings(plugin_id: String, action_id: Option<String>, instance_id: Option<String>, app: Host) -> Result<(), String> {
    crate::plugin_runtime::open_settings(&app, &plugin_id, action_id.as_deref(), instance_id.as_deref())
}

/// The address of an action's settings page, for the editor to show in a frame. Async: starting the
/// plugin must not stall the window.
pub async fn plugin_settings_url(plugin_id: String, action_id: Option<String>, instance_id: Option<String>, app: Host) -> Result<String, String> {
    crate::plugin_runtime::settings_page(&app, &plugin_id, action_id.as_deref(), instance_id.as_deref()).map(|p| p.url)
}

// ── NerveDeck registry ──────────────────────────────────────────────────────
//
// The static catalogue `nervedeck-registry` builds and publishes with GitHub Pages:
// `plugins/index.json`, one entry per plugin with its latest release (a download address and
// sha256 per OS).

const REGISTRY_BASE: &str = "https://nervedeck.github.io/nervedeck-registry/plugins/";
const MAX_REGISTRY_BYTES: usize = 4 << 20;
const MAX_README_BYTES: usize = 1 << 20;
const MAX_ICON_BYTES: usize = 1 << 20;

/// `NERVEDECK_REGISTRY`, for a test setup only: a folder on the web with a registry (`plugins/`) and a community
/// catalogue (`catalogue.json`) of its own. An installed app never looks at it.
fn test_registry() -> Option<String> {
    nervedeck_core::config::is_test_home().then(|| std::env::var("NERVEDECK_REGISTRY").ok()).flatten()
}

fn registry_base() -> String {
    test_registry().map_or(REGISTRY_BASE.into(), |base| format!("{base}plugins/"))
}

/// Whether what the registry points to may be read from there.
fn is_safe_address(url: &str) -> bool {
    url.starts_with("https://") || test_registry().is_some_and(|base| url.starts_with(&base))
}

async fn registry_entries() -> Result<Vec<serde_json::Value>, String> {
    let bytes = http_get(&format!("{}index.json", registry_base()), MAX_REGISTRY_BYTES).await?;
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("the plugin registry returned invalid JSON: {e}"))?;
    match v["plugins"].take() {
        serde_json::Value::Array(l) => Ok(l),
        _ => Err("the plugin registry has an unexpected shape".into()),
    }
}

/// One registry entry as the window reads it. `id` is the plugin's id once installed here.
/// `None` for an entry without a UUID, name or released version.
fn registry_view(e: &serde_json::Value) -> Option<serde_json::Value> {
    let uuid = e["uuid"].as_str()?;
    let latest = &e["latest"];
    Some(serde_json::json!({
        "id": nervedeck_core::sd_manifest::plugin_id(uuid),
        "uuid": uuid,
        "name": e["name"].as_str()?,
        "summary": e["summary"],
        "description": e["description"],
        "author": e["author"],
        "tags": e["tags"].as_array().cloned().unwrap_or_default(),
        "iconUrl": e["iconUrl"],
        "firstParty": e["firstParty"] == true,
        "featured": e["featured"] == true,
        "repositoryUrl": e["repository"],
        "companions": e["companions"].as_array().cloned().unwrap_or_default(),
        "version": latest["version"].as_str()?,
        "released": latest["released"],
        "readmeUrl": latest["readmeUrl"],
        "platforms": latest["platforms"].as_object()?.keys().collect::<Vec<_>>(),
    }))
}

/// This OS's download of a registry entry: `(url, sha256)`.
fn registry_download(e: &serde_json::Value, os: &str) -> Result<(String, String), String> {
    let name = e["name"].as_str().unwrap_or("this plugin");
    let file = &e["latest"]["platforms"][os];
    let url = file["url"].as_str().filter(|u| is_safe_address(u)).ok_or_else(|| format!("{name} has no download for {os}"))?;
    let sha = file["sha256"].as_str().ok_or_else(|| format!("{name} has no checksum in the registry"))?;
    Ok((url.to_string(), sha.to_ascii_lowercase()))
}

/// The registry's plugins as a JSON array (see `registry_view`), in the registry's order.
pub async fn fetch_plugin_registry() -> Result<String, String> {
    let list: Vec<_> = registry_entries().await?.iter().filter_map(registry_view).collect();
    *ICONS.lock().unwrap() = list.iter().filter_map(|e| Some((e["uuid"].as_str()?.to_owned(), e["iconUrl"].as_str()?.to_owned()))).collect();
    serde_json::to_string(&list).map_err(|e| e.to_string())
}

/// Where each registry plugin's icon is (by UUID), as the registry said when it was read last.
static ICONS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, String>>> = std::sync::LazyLock::new(Default::default);
/// Icons in the window are never larger, in real pixels.
const ICON_PX: u32 = 192;

/// A registry plugin's icon. The address comes from the registry, never from the window.
pub async fn get_registry_icon(uuid: String) -> Result<nervedeck_api::IconImage, String> {
    let url = ICONS.lock().unwrap().get(&uuid).cloned().filter(|url| is_safe_address(url)).ok_or("the registry has no icon for it")?;
    let bytes = http_get(&url, MAX_ICON_BYTES).await?;
    let png = crate::blocking(|| registry_icon(&bytes, url.ends_with(".svg")))?;
    Ok(nervedeck_api::IconImage { mime: "image/png".into(), base64: crate::cmd_icons::base64_encode(&png), forever: true })
}

/// Read and drawn anew: what comes from the web never reaches the window as it is.
fn registry_icon(bytes: &[u8], svg: bool) -> Result<Vec<u8>, String> {
    let atlas = match svg {
        true => nervedeck_icons::render_svg(std::str::from_utf8(bytes).map_err(|e| e.to_string())?, None, ICON_PX),
        false => nervedeck_icons::decode(bytes),
    };
    Ok(atlas.map_err(|e| e.to_string())?.encode_png())
}

/// A registry plugin's readme, for one that isn't installed.
pub async fn fetch_registry_readme(url: String) -> Result<String, String> {
    if !url.starts_with(&registry_base()) {
        return Err("not a registry readme".into());
    }
    Ok(String::from_utf8_lossy(&http_get(&url, MAX_README_BYTES).await?).into_owned())
}

/// Install or update a plugin from the registry by UUID. The address and checksum come from the
/// registry here, never from the window. Returns the new catalog entry, like `install_plugin`.
pub async fn install_registry_plugin(uuid: String, app: Host) -> Result<String, String> {
    let entries = registry_entries().await?;
    let entry = entries.iter().find(|e| e["uuid"].as_str() == Some(&uuid)).ok_or_else(|| format!("'{uuid}' is not in the plugin registry"))?;
    let (url, sha) = registry_download(entry, std::env::consts::OS)?;
    let bytes = http_get(&url, MAX_BUNDLE_BYTES).await?;
    verify_sha256(&bytes, &sha)?;
    install_downloaded(bytes, app).await
}

fn verify_sha256(bytes: &[u8], expected: &str) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    let actual: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    if actual != expected {
        return Err("the download doesn't match the registry's checksum; nothing was installed".into());
    }
    Ok(())
}

/// Install a downloaded package through a temporary file, in a folder only this user can open: the
/// checksum was checked on the bytes, so nobody else may get to replace the file before it is read.
async fn install_downloaded(bytes: Vec<u8>, app: Host) -> Result<String, String> {
    let dir = tempfile::Builder::new().prefix("nervedeck-download-").tempdir().map_err(|e| format!("failed to save download: {e}"))?;
    let path = dir.path().join("plugin.zip");
    std::fs::write(&path, &bytes).map_err(|e| format!("failed to save download: {e}"))?;
    let bundle = path.to_string_lossy().into_owned();
    crate::runtime::spawn_blocking(move || install_plugin(bundle, app))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r)
    // `dir` and the file in it are removed here.
}

#[cfg(test)]
mod registry_tests {
    use super::*;
    use serde_json::json;

    fn entry() -> serde_json::Value {
        json!({"uuid": "com.nervedeck.obs", "name": "OBS Studio", "latest": {"version": "2.0.0",
            "platforms": {"linux": {"url": "https://x/obs.ndplugin", "sha256": "AB"}}}})
    }

    #[test]
    fn view_carries_the_installed_id_and_platforms() {
        let v = registry_view(&entry()).unwrap();
        assert_eq!(v["id"], "oa-com-nervedeck-obs");
        assert_eq!(v["version"], "2.0.0");
        assert_eq!(v["platforms"], json!(["linux"]));
        assert!(registry_view(&json!({"uuid": "a", "name": "A"})).is_none());
        let read: nervedeck_api::RegistryPlugin = serde_json::from_value(v).unwrap();
        assert_eq!((read.uuid.as_str(), read.platforms), ("com.nervedeck.obs", vec!["linux".to_owned()]));
    }

    #[test]
    fn a_log_is_read_from_its_end_in_whole_lines() {
        let file = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(file.path(), "first\nsecond\nthird\n").unwrap();
        assert_eq!(end_of(file.path(), 100).unwrap(), "first\nsecond\nthird\n");
        assert_eq!(end_of(file.path(), 10).unwrap(), "third\n");
    }

    #[test]
    fn an_icon_is_drawn_anew() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 8 8"><rect width="8" height="8" fill="#f00"/></svg>"##;
        let png = registry_icon(svg, true).unwrap();
        assert!(png.starts_with(b"\x89PNG"));
        assert_eq!(registry_icon(&png, false).unwrap()[..8], png[..8]);
        assert!(registry_icon(b"<html>", false).is_err());
        assert!(is_safe_address("https://a") && !is_safe_address("http://a") && !is_safe_address("file:///a"));
    }

    #[test]
    fn download_is_per_os_and_checked() {
        assert_eq!(registry_download(&entry(), "linux").unwrap(), ("https://x/obs.ndplugin".into(), "ab".into()));
        assert!(registry_download(&entry(), "windows").is_err());
        assert!(verify_sha256(b"abc", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").is_ok());
        assert!(verify_sha256(b"abd", "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").is_err());
    }
}

// ── OpenAction marketplace ─────────────────────────────────────────────────────
//
// The community catalogue of open-source plugins (the one OpenDeck and the OpenAction
// Marketplace use): `catalogue.json` maps a plugin UUID to its name, author, description and
// GitHub repository. A plugin installs from its repository's latest release (a `.zip` or
// `.streamDeckPlugin` asset). Unlike the NerveDeck registry these are not reviewed or checksummed, so the
// window asks before it installs one.

const OA_CATALOGUE: &str = "https://openactionapi.github.io/plugins/catalogue.json";
const OA_ICONS: &str = "https://openactionapi.github.io/plugins/icons/";
const MAX_OA_CATALOGUE_BYTES: usize = 8 << 20;

async fn openaction_catalogue() -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let address = test_registry().map_or(OA_CATALOGUE.into(), |base| format!("{base}catalogue.json"));
    let v: serde_json::Value = serde_json::from_slice(&http_get(&address, MAX_OA_CATALOGUE_BYTES).await?)
        .map_err(|e| format!("the OpenAction catalogue returned invalid JSON: {e}"))?;
    match v {
        serde_json::Value::Object(m) => Ok(m),
        _ => Err("the OpenAction catalogue has an unexpected shape".into()),
    }
}

/// The community catalogue as a JSON array of `{ uuid, id, name, author, description, repository, icon }`,
/// where `id` is the plugin's id once installed here. Sorted by name.
pub async fn fetch_openaction_catalogue() -> Result<String, String> {
    let mut list: Vec<serde_json::Value> = openaction_catalogue()
        .await?
        .into_iter()
        .filter(|(_, e)| e["repository"].as_str().is_some_and(|r| r.starts_with("https://")) || e["download_url"].as_str().is_some())
        .map(|(uuid, e)| {
            serde_json::json!({
                "uuid": uuid,
                "id": nervedeck_core::sd_manifest::plugin_id(&uuid),
                "name": e["name"].as_str().unwrap_or(&uuid),
                "author": e["author"].as_str().unwrap_or(""),
                "description": e["description"].as_str().unwrap_or(""),
                "repository": e["repository"].as_str().unwrap_or(""),
                "icon": format!("{OA_ICONS}{uuid}.png"),
            })
        })
        .collect();
    list.sort_by_key(|p| p["name"].as_str().unwrap_or("").to_lowercase());
    serde_json::to_string(&list).map_err(|e| e.to_string())
}

/// `owner/repo` of a `https://github.com/owner/repo` address.
fn github_repo(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let (owner, repo) = (parts.next()?, parts.next()?);
    let ok = |s: &str| !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    (ok(owner) && ok(repo)).then(|| (owner.to_string(), repo.trim_end_matches(".git").to_string()))
}

/// The release asset to install: named after the plugin's UUID if there is one, else the only
/// `.zip` / `.streamDeckPlugin` there is.
fn pick_asset(assets: &[serde_json::Value], uuid: &str) -> Result<String, String> {
    let wanted: Vec<&serde_json::Value> = assets
        .iter()
        .filter(|a| {
            let n = a["name"].as_str().unwrap_or("").to_lowercase();
            n.ends_with(".zip") || n.ends_with(".streamdeckplugin")
        })
        .collect();
    let chosen = if wanted.len() == 1 {
        Some(wanted[0])
    } else {
        wanted.iter().find(|a| a["name"].as_str().unwrap_or("").to_lowercase().starts_with(&uuid.to_lowercase())).copied()
    };
    chosen
        .and_then(|a| a["browser_download_url"].as_str())
        .filter(|u| u.starts_with("https://"))
        .map(str::to_owned)
        .ok_or_else(|| "the latest release has no single plugin package to install".to_string())
}

/// A GitHub API address's JSON. GitHub refuses requests without a `User-Agent`, and allows 60 an
/// hour without a token, so callers keep a fallback.
async fn github_api(url: &str) -> Result<Vec<u8>, String> {
    let resp = crate::http()
        .get(url)
        .header("User-Agent", "NerveDeck")
        .header("Accept", "application/vnd.github+json")
        .timeout(std::time::Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| format!("{url}: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    Ok(resp.bytes().await.map_err(|e| format!("{url}: {e}"))?.to_vec())
}

/// The download address of a repository's latest release package. The release list names the
/// assets; when GitHub's API can't be used, a plugin published the usual way
/// (`<uuid>.zip` or `<uuid>.streamDeckPlugin` on its latest release) is found by that name.
async fn latest_release_asset(owner: &str, repo: &str, uuid: &str) -> Result<String, String> {
    let listed = async {
        let bytes = github_api(&format!("https://api.github.com/repos/{owner}/{repo}/releases")).await?;
        let releases: serde_json::Value = serde_json::from_slice(&bytes).map_err(|e| format!("GitHub returned invalid JSON: {e}"))?;
        let release = releases
            .as_array()
            .and_then(|l| l.iter().find(|r| r["prerelease"] == false && r["draft"] == false).or_else(|| l.first()))
            .ok_or_else(|| "no releases".to_string())?;
        pick_asset(release["assets"].as_array().map(Vec::as_slice).unwrap_or(&[]), uuid)
    }
    .await;
    match listed {
        Ok(url) => Ok(url),
        Err(first) => {
            log::warn!("OpenAction install: release list not used ({first}); trying the usual asset names");
            for ext in ["zip", "streamDeckPlugin"] {
                let url = format!("https://github.com/{owner}/{repo}/releases/latest/download/{uuid}.{ext}");
                let ok = crate::http().head(&url).header("User-Agent", "NerveDeck").timeout(std::time::Duration::from_secs(20)).send().await;
                if ok.is_ok_and(|r| r.status().is_success()) {
                    return Ok(url);
                }
            }
            Err(format!("couldn't find a package for '{uuid}' ({first})"))
        }
    }
}

/// Install a community plugin by UUID. The address comes from the catalogue here, never
/// from the window. Returns the new catalog entry, like `install_plugin`.
pub async fn install_openaction_plugin(uuid: String, app: Host) -> Result<String, String> {
    let catalogue = openaction_catalogue().await?;
    let entry = catalogue.get(&uuid).ok_or_else(|| format!("'{uuid}' is not in the OpenAction catalogue"))?;
    let url = match entry["download_url"].as_str().filter(|u| is_safe_address(u)) {
        Some(u) => u.to_string(),
        None => {
            let (owner, repo) = github_repo(entry["repository"].as_str().unwrap_or(""))
                .ok_or_else(|| format!("'{uuid}' has no GitHub repository to install from"))?;
            latest_release_asset(&owner, &repo, &uuid).await?
        }
    };
    install_downloaded(http_get(&url, MAX_BUNDLE_BYTES).await?, app).await
}

#[cfg(test)]
mod openaction_marketplace_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn github_addresses() {
        assert_eq!(github_repo("https://github.com/OpenActionPlugins/counter"), Some(("OpenActionPlugins".into(), "counter".into())));
        assert_eq!(github_repo("https://github.com/a/b.git/"), Some(("a".into(), "b".into())));
        assert_eq!(github_repo("https://evil.example/a/b"), None);
        assert_eq!(github_repo("https://github.com/a/../b"), None);
    }

    #[test]
    fn asset_choice() {
        let a = |n: &str| json!({"name": n, "browser_download_url": format!("https://x/{n}")});
        assert_eq!(pick_asset(&[a("p.zip"), a("notes.txt")], "x.y").unwrap(), "https://x/p.zip");
        assert_eq!(pick_asset(&[a("x.y.zip"), a("other.zip")], "x.y").unwrap(), "https://x/x.y.zip");
        assert!(pick_asset(&[a("a.zip"), a("b.zip")], "x.y").is_err());
        assert!(pick_asset(&[a("readme.md")], "x.y").is_err());
    }
}
