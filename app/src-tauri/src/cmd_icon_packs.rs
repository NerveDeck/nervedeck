//! Icon packs: a ZIP holding one folder with `manifest.json`, `icons.json` and an `icons/` folder
//! of images (Stream Deck's `.streamDeckIconPack` layout; the file's name and extension do not
//! matter, only the structure does).
//!
//! ```text
//! <any folder>/
//!   manifest.json   { Name, Author, Version, Icon, License, Description, URL }   (Name required)
//!   icons.json      [{ name, path (inside icons/), tags }]
//!   icons/…         the images
//!   <Icon>, <License>   optional: the pack's thumbnail and licence text
//! ```
//!
//! An installed pack lives in `icons/packs/<id>/` (`<id>` = the ZIP's file name without its
//! extension), so two packs never collide. Only the files named by `icons.json` are extracted,
//! and an icon's value is `packs/<id>/icons/<path>`. `pack.json` is the normalized index the
//! picker lists. Nothing is processed at install: a master is made the first time an icon is used.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tauri::AppHandle;

use crate::cmd_icons::{image_ext, sniff_icon_ext};

/// Largest icon file taken from a pack (the same bound as any icon's master).
const MAX_ICON_BYTES: u64 = 1024 * 1024;
const MAX_ICONS: usize = 20_000;
const MAX_TOTAL_BYTES: u64 = 512 * 1024 * 1024;
const MAX_META_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ID_LEN: usize = 64;

fn packs_root() -> Result<PathBuf, String> {
    let dir = nervedeck_core::config::icons_dir().map_err(|e| e.to_string())?.join(nervedeck_core::config::PACKS_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

/// The pack id a ZIP gets: its file name without the last extension, reduced to
/// `[A-Za-z0-9._-]`.
fn pack_id_for(zip: &Path) -> Result<String, String> {
    let stem = zip.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let id: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' })
        .collect();
    let id = id.trim_matches('.').chars().take(MAX_ID_LEN).collect::<String>();
    if id.is_empty() { Err("the file has no usable name".into()) } else { Ok(id) }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_ID_LEN && !id.starts_with('.') && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A path from a JSON file, as a safe relative path of normal components (`/` separated), or None.
fn safe_rel(p: &str) -> Option<String> {
    let p = p.replace('\\', "/");
    let parts: Vec<&str> = p.split('/').collect();
    if parts.is_empty() || parts.iter().any(|c| c.is_empty() || *c == "." || *c == ".." || c.contains(':')) {
        return None;
    }
    Some(parts.join("/"))
}

/// Do the bytes look like the image their extension says? (Not a full decode: a master is made
/// and checked the first time the icon is used.)
fn looks_like_image(ext: &str, b: &[u8]) -> bool {
    match ext {
        "png" | "gif" | "ico" => sniff_icon_ext(b) == Some(if ext == "ico" { "ico" } else if ext == "png" { "png" } else { "gif" }),
        "svg" => sniff_icon_ext(b) == Some("svg"),
        "jpg" | "jpeg" => b.starts_with(&[0xFF, 0xD8, 0xFF]),
        "webp" => b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP",
        _ => false,
    }
}

fn read_limited<R: Read>(r: &mut R, limit: u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    r.take(limit + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 > limit {
        return Err("a file in the pack is too large".into());
    }
    Ok(out)
}

fn text_field(m: &Value, key: &str) -> Option<String> {
    m.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

/// Check the ZIP's structure and extract what a pack is made of into `dest` (which must not
/// exist yet). Returns the number of icons.
fn extract_pack(zip_path: &Path, dest: &Path) -> Result<usize, String> {
    let file = std::fs::File::open(zip_path).map_err(|e| format!("could not open the file: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| "not a ZIP file".to_string())?;
    if zip.len() > MAX_ICONS * 2 {
        return Err("the pack has too many files".into());
    }

    // Entry paths (`/` separated, safe), by index; junk some tools add is ignored.
    let mut names: Vec<Option<String>> = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.enclosed_name().map(|p| p.to_string_lossy().replace('\\', "/"));
        let Some(name) = name else { return Err("the ZIP has an unsafe path".into()) };
        let junk = name.starts_with("__MACOSX/") || name.ends_with(".DS_Store") || name.ends_with("Thumbs.db");
        names.push((!junk).then_some(name.trim_end_matches('/').to_owned()));
    }
    let mut tops = std::collections::BTreeSet::new();
    for n in names.iter().flatten() {
        match n.split_once('/') {
            Some((top, _)) => tops.insert(top.to_owned()),
            None => return Err("the pack must be one folder inside the ZIP (found a loose file at the top)".into()),
        };
    }
    let root = match tops.len() {
        1 => tops.into_iter().next().unwrap(),
        0 => return Err("the ZIP is empty".into()),
        _ => return Err("the pack must be one folder inside the ZIP (found several)".into()),
    };
    let index_of = |rel: &str| names.iter().position(|n| n.as_deref() == Some(&format!("{root}/{rel}")));

    let mut read_json = |rel: &str| -> Result<Value, String> {
        let i = index_of(rel).ok_or_else(|| format!("the pack has no {rel}"))?;
        let bytes = read_limited(&mut zip.by_index(i).map_err(|e| e.to_string())?, MAX_META_BYTES)?;
        serde_json::from_slice(&bytes).map_err(|_| format!("{rel} is not valid JSON"))
    };
    let manifest = read_json("manifest.json")?;
    let icons_json = read_json("icons.json")?;
    let name = text_field(&manifest, "Name").ok_or("manifest.json has no Name")?;
    let entries = icons_json.as_array().ok_or("icons.json must be a list")?;

    std::fs::create_dir_all(dest.join("icons")).map_err(|e| e.to_string())?;
    let mut total = 0u64;
    let mut index = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for e in entries {
        if index.len() >= MAX_ICONS {
            break;
        }
        let Some(rel) = e.get("path").and_then(Value::as_str).and_then(safe_rel) else { continue };
        let Some(ext) = image_ext(&rel) else { continue };
        if !seen.insert(rel.clone()) {
            continue;
        }
        let Some(i) = index_of(&format!("icons/{rel}")) else { continue };
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() || entry.size() > MAX_ICON_BYTES {
            continue;
        }
        let Ok(bytes) = read_limited(&mut entry, MAX_ICON_BYTES) else { continue };
        if !looks_like_image(&ext, &bytes) {
            continue;
        }
        total += bytes.len() as u64;
        if total > MAX_TOTAL_BYTES {
            return Err("the pack is too large".into());
        }
        let out = dest.join("icons").join(&rel);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&out, &bytes).map_err(|e| e.to_string())?;
        let label = text_field(e, "name").unwrap_or_else(|| rel.rsplit('/').next().unwrap_or(&rel).to_owned());
        let tags: Vec<String> = e.get("tags").and_then(Value::as_array).map(|t| t.iter().filter_map(|t| t.as_str().map(str::to_owned)).collect()).unwrap_or_default();
        index.push(json!({ "path": rel, "name": label, "tags": tags, "animated": ext == "gif" }));
    }
    if index.is_empty() {
        return Err("the pack has no usable icons (icons.json lists none that are in the ZIP)".into());
    }

    // The thumbnail and the licence text, when the manifest names a file for them.
    let mut thumbnail = None;
    if let Some(rel) = text_field(&manifest, "Icon").and_then(|r| safe_rel(&r)) {
        if let (Some(ext), Some(i)) = (image_ext(&rel), index_of(&rel)) {
            if let Ok(bytes) = read_limited(&mut zip.by_index(i).map_err(|e| e.to_string())?, MAX_ICON_BYTES) {
                if looks_like_image(&ext, &bytes) {
                    std::fs::write(dest.join(format!("thumbnail.{ext}")), bytes).map_err(|e| e.to_string())?;
                    thumbnail = Some(format!("thumbnail.{ext}"));
                }
            }
        }
    }
    let mut license = false;
    if let Some(i) = text_field(&manifest, "License").and_then(|r| safe_rel(&r)).and_then(|r| index_of(&r)) {
        if let Ok(bytes) = read_limited(&mut zip.by_index(i).map_err(|e| e.to_string())?, 256 * 1024) {
            if let Ok(text) = String::from_utf8(bytes) {
                std::fs::write(dest.join("license.txt"), text).map_err(|e| e.to_string())?;
                license = true;
            }
        }
    }
    let count = index.len();
    let pack = json!({
        "name": name,
        "author": text_field(&manifest, "Author"),
        "version": text_field(&manifest, "Version"),
        "description": text_field(&manifest, "Description"),
        "url": text_field(&manifest, "URL"),
        "thumbnail": thumbnail,
        "license": license,
        "icons": index,
    });
    std::fs::write(dest.join("pack.json"), pack.to_string()).map_err(|e| e.to_string())?;
    Ok(count)
}

/// Install `zip` into `root` (`icons/packs`): extract beside it, then swap into `<root>/<id>`
/// (an existing pack of that id is replaced). Returns the id. The caller forgets the old pack's
/// processed icons first when it replaces one.
fn install_into(zip: &Path, root: &Path, before_replace: impl FnOnce(&str)) -> Result<String, String> {
    let id = pack_id_for(zip)?;
    let staging = root.join(format!(".installing-{id}"));
    let _ = std::fs::remove_dir_all(&staging);
    if let Err(e) = extract_pack(zip, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let dest = root.join(&id);
    if dest.exists() {
        before_replace(&id);
        std::fs::remove_dir_all(&dest).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&staging, &dest).map_err(|e| e.to_string())?;
    Ok(id)
}

/// Every installed pack, for the picker and the Icons page:
/// `{ id, name, author, version, description, url, license, thumbnail, count, icons: [{ value, name, tags, animated }] }`.
pub fn list_packs() -> Vec<Value> {
    let Ok(root) = packs_root() else { return Vec::new() };
    list_in(&root)
}

fn list_in(root: &Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let id = e.file_name().to_string_lossy().into_owned();
        if !valid_id(&id) || !e.path().is_dir() {
            continue;
        }
        let Ok(bytes) = std::fs::read(e.path().join("pack.json")) else { continue };
        let Ok(mut pack) = serde_json::from_slice::<Value>(&bytes) else { continue };
        let icons: Vec<Value> = pack["icons"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|i| {
                        let path = i["path"].as_str()?;
                        Some(json!({ "value": format!("packs/{id}/icons/{path}"), "name": i["name"], "tags": i["tags"], "animated": i["animated"] }))
                    })
                    .collect()
            })
            .unwrap_or_default();
        pack["thumbnail"] = pack["thumbnail"].as_str().map_or(Value::Null, |t| format!("packs/{id}/{t}").into());
        pack["count"] = icons.len().into();
        pack["icons"] = icons.into();
        pack["id"] = id.into();
        out.push(pack);
    }
    out.sort_by_key(|p| p["name"].as_str().unwrap_or_default().to_lowercase());
    out
}

#[tauri::command]
pub fn list_icon_packs() -> Vec<Value> {
    list_packs()
}

/// Open a file picker for an icon pack ZIP and install it. Returns the pack's id, or "" if the
/// user cancels.
#[tauri::command(async)]
pub fn install_icon_pack(app: AppHandle) -> Result<String, String> {
    crate::blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let picked = app.dialog().file().add_filter("Icon pack", &["zip", "streamDeckIconPack", "nervedeckIconPack"]).blocking_pick_file();
        let Some(path) = picked else { return Ok(String::new()) };
        let src = path.into_path().map_err(|e| e.to_string())?;
        install_into(&src, &packs_root()?, |id| crate::icon_assets::forget_prefix(&format!("packs/{id}/")))
    })
}

/// Delete an installed pack and every processed icon (master, map entry) made from it.
#[tauri::command]
pub fn remove_icon_pack(id: String) -> Result<(), String> {
    if !valid_id(&id) {
        return Err("invalid pack id".into());
    }
    let dir = packs_root()?.join(&id);
    if !dir.is_dir() {
        return Ok(());
    }
    crate::icon_assets::forget_prefix(&format!("packs/{id}/"));
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nervedeck-packs-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x10\0\0\0\x10";

    fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for (name, data) in files {
            zip.start_file(*name, opts).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    fn good(root: &str) -> Vec<(String, Vec<u8>)> {
        let icons = br#"[{"name":"Gift / Original","path":"gift.png","tags":["gift","present"]},
                         {"name":"Spin","path":"sub/spin.gif","tags":["spin"]},
                         {"name":"Missing","path":"nope.png"},
                         {"name":"Escape","path":"../x.png"},
                         {"name":"Wrong type","path":"fake.png"}]"#;
        vec![
            (format!("{root}/manifest.json"), br#"{"Name":"Lava","Author":"A","Version":"1.0.0","Icon":"icon.png","License":"license.txt"}"#.to_vec()),
            (format!("{root}/icons.json"), icons.to_vec()),
            (format!("{root}/icon.png"), PNG.to_vec()),
            (format!("{root}/license.txt"), b"MIT".to_vec()),
            (format!("{root}/icons/gift.png"), PNG.to_vec()),
            (format!("{root}/icons/sub/spin.gif"), b"GIF89a\x10\0\x10\0".to_vec()),
            (format!("{root}/icons/fake.png"), b"not an image".to_vec()),
            (format!("{root}/icons/unlisted.png"), PNG.to_vec()),
        ]
    }

    fn zip_of(path: &Path, files: &[(String, Vec<u8>)]) {
        let refs: Vec<(&str, &[u8])> = files.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
        make_zip(path, &refs);
    }

    #[test]
    fn installs_lists_and_replaces_a_pack_whatever_its_names() {
        let dir = scratch("install");
        let root = dir.join("packs");
        std::fs::create_dir_all(&root).unwrap();
        let zip = dir.join("My Pack (1).whatever");
        zip_of(&zip, &good("com.any.name.sdIconPack"));
        let id = install_into(&zip, &root, |_| panic!("nothing to replace")).unwrap();
        assert_eq!(id, "My_Pack__1_");
        let packs = list_in(&root);
        assert_eq!(packs.len(), 1);
        let p = &packs[0];
        assert_eq!((p["name"].as_str(), p["author"].as_str(), p["count"].as_u64()), (Some("Lava"), Some("A"), Some(2)));
        assert_eq!(p["thumbnail"], "packs/My_Pack__1_/thumbnail.png");
        assert_eq!(p["icons"][0]["value"], "packs/My_Pack__1_/icons/gift.png");
        assert_eq!(p["icons"][1]["animated"], true);
        assert_eq!(p["icons"][0]["tags"][1], "present");
        assert!(root.join(&id).join("icons/sub/spin.gif").is_file());
        assert!(!root.join(&id).join("icons/unlisted.png").exists(), "only listed icons are extracted");
        assert!(root.join(&id).join("license.txt").is_file());
        // Installing the same id again replaces it.
        let mut replaced = false;
        install_into(&zip, &root, |old| replaced = old == "My_Pack__1_").unwrap();
        assert!(replaced);
        assert_eq!(list_in(&root).len(), 1);
        assert!(!root.join(".installing-My_Pack__1_").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_zips_that_do_not_match_the_structure() {
        let dir = scratch("reject");
        let root = dir.join("packs");
        std::fs::create_dir_all(&root).unwrap();
        let try_zip = |name: &str, files: Vec<(String, Vec<u8>)>| {
            let zip = dir.join(name);
            zip_of(&zip, &files);
            install_into(&zip, &root, |_| {})
        };
        assert!(try_zip("flat.zip", vec![("manifest.json".into(), b"{}".to_vec())]).unwrap_err().contains("one folder"));
        let mut two = good("a");
        two.extend(good("b"));
        assert!(try_zip("two.zip", two).unwrap_err().contains("several"));
        let no_icons: Vec<_> = good("a").into_iter().filter(|(n, _)| !n.ends_with("icons.json")).collect();
        assert!(try_zip("noicons.zip", no_icons).unwrap_err().contains("icons.json"));
        let mut nameless = good("a");
        nameless[0].1 = b"{\"Author\":\"x\"}".to_vec();
        assert!(try_zip("nameless.zip", nameless).unwrap_err().contains("Name"));
        let mut empty = good("a");
        empty[1].1 = b"[]".to_vec();
        assert!(try_zip("empty.zip", empty).unwrap_err().contains("no usable icons"));
        assert!(try_zip("junk.zip", vec![]).is_err());
        std::fs::write(dir.join("text.zip"), "hello").unwrap();
        assert!(install_into(&dir.join("text.zip"), &root, |_| {}).is_err());
        assert!(list_in(&root).is_empty(), "a failed install leaves nothing behind");
        assert!(std::fs::read_dir(&root).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A real 1×1 PNG (it must decode: a master is made from it).
    fn tiny_png() -> Vec<u8> {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==").unwrap()
    }

    /// The whole life of a pack against a scratch config dir: install, use (master + map entry
    /// appear only then), remove (they go, unless a file outside the pack shares the master).
    #[test]
    // The scratch config dir comes from XDG_CONFIG_HOME, which dirs::config_dir only follows on Linux.
    #[cfg_attr(not(target_os = "linux"), ignore = "needs XDG_CONFIG_HOME, which only Linux follows")]
    fn a_used_pack_icon_gets_a_master_and_removing_the_pack_takes_it_away() {
        static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = ENV.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = scratch("lifecycle");
        // SAFETY: the only test that changes the environment; the guard serialises it.
        unsafe { std::env::set_var("XDG_CONFIG_HOME", &cfg) };

        let png = tiny_png();
        let mut files = good("any.sdIconPack");
        for f in files.iter_mut().filter(|(n, _)| n.ends_with(".png")) {
            f.1 = png.clone();
        }
        let zip = cfg.join("Lava Pack.zip");
        zip_of(&zip, &files);
        let id = install_into(&zip, &packs_root().unwrap(), |_| {}).unwrap();
        assert_eq!(id, "Lava_Pack");

        let assets = cfg.join("NerveDeck/icon-assets");
        let map = || std::fs::read(assets.join("map.json")).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()).unwrap_or(json!({}));
        let masters = || std::fs::read_dir(&assets).map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "png")).count()).unwrap_or(0);
        assert_eq!((masters(), map().as_object().map_or(0, |m| m.len())), (0, 0), "installing processes nothing");

        let value = format!("packs/{id}/icons/gift.png");
        assert!(crate::icon_assets::describe(&value, "#ffffff", 64).is_some());
        assert!(map().get(&value).is_some(), "a used icon is mapped");
        assert_eq!(masters(), 1);

        // The same bytes also live outside the pack: the master is shared, so it survives.
        let shared = crate::cmd_icons::save_custom_icon("same.png", &png, true).unwrap();
        assert_eq!(shared, "imports/same.png");
        crate::icon_assets::forget_prefix(&format!("packs/{id}/"));
        assert!(map().get(&value).is_none() && map().get(&shared).is_some());
        assert_eq!(masters(), 1, "a master another file uses stays");

        // Used again, then with no other file using it: gone with the pack.
        assert!(crate::icon_assets::describe(&value, "#ffffff", 64).is_some());
        let _ = std::fs::remove_file(cfg.join("NerveDeck/icons").join(&shared));
        crate::icon_assets::forget_prefix(&shared);
        crate::icon_assets::forget_prefix(&format!("packs/{id}/"));
        assert_eq!(masters(), 0);
        assert!(map().get(&value).is_none());
        let _ = std::fs::remove_dir_all(cfg);
    }

    #[test]
    fn ids_and_paths_are_safe() {
        assert_eq!(pack_id_for(Path::new("/x/lava-light-sampler-1.streamDeckIconPack")).unwrap(), "lava-light-sampler-1");
        assert!(pack_id_for(Path::new("/x/..")).is_err());
        assert!(valid_id("a.b-c_d") && !valid_id("../x") && !valid_id(".hidden") && !valid_id("a/b"));
        assert_eq!(safe_rel("a\\b.png").as_deref(), Some("a/b.png"));
        assert!(safe_rel("../a.png").is_none() && safe_rel("/a.png").is_none() && safe_rel("a//b.png").is_none() && safe_rel("C:/a.png").is_none());
    }
}
