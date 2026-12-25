//! User overlay themes: `overlay/themes/<id>/` holding `theme.json` + `theme.css` (+ any
//! assets the CSS references). Built-ins ship in the app bundle, not here.
//!
//! Kando themes ship `theme.json5`; importing one converts it to `theme.json`.
//!
//! A theme's card picture is `preview.gif` in its folder: shipped by the theme, or saved from the
//! registry when it is downloaded. The built-ins ship theirs next to their theme.json.

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};


const THEMES_DIR: &str = "themes";
/// The animated card picture inside a theme folder.
pub const PREVIEW_FILE: &str = "preview.gif";
/// Ids of the themes bundled with the app; an import may not shadow them.
pub const BUILTIN_THEMES: [&str; 3] = ["nervedeck-auto", "nervedeck-dark", "nervedeck-light"];

/// Theme ids become folder names: ASCII letters, digits, `-`, `_`.
pub fn is_valid_theme_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// `%APPDATA%\NerveDeck\overlay\themes`, created if missing.
pub fn themes_dir() -> Result<PathBuf> {
    let dir = crate::config::config_dir()?.join("overlay").join(THEMES_DIR);
    std::fs::create_dir_all(&dir).with_context(|| format!("failed to create {dir:?}"))?;
    Ok(dir)
}

/// `{ id, name, author, version, hasPreview }` for every valid user theme, sorted by name.
pub fn list_overlay_themes() -> Result<Vec<Value>> {
    list_in(&themes_dir()?)
}

fn list_in(dir: &Path) -> Result<Vec<Value>> {
    let mut themes = Vec::new();
    for entry in std::fs::read_dir(dir)?.flatten() {
        let id = entry.file_name().to_string_lossy().into_owned();
        if !is_valid_theme_id(&id) || !entry.path().join("theme.css").is_file() {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path().join("theme.json")) else { continue };
        let Ok(desc) = serde_json::from_str::<Value>(&text) else { continue };
        themes.push(json!({
            "id": id,
            "name": desc["name"].as_str().unwrap_or(&id),
            "author": desc["author"].as_str().unwrap_or(""),
            "version": desc["version"].as_str().unwrap_or("1.0.0"),
            "hasPreview": entry.path().join(PREVIEW_FILE).is_file(),
        }));
    }
    themes.sort_by_key(|t| t["name"].as_str().unwrap_or_default().to_lowercase());
    Ok(themes)
}

/// Copy a theme folder (Kando's or ours) into the themes dir, replacing a theme
/// with the same id. Returns the new theme's id.
pub fn import_overlay_theme(src: &Path) -> Result<String> {
    import_in(&themes_dir()?, src)
}

fn import_in(dir: &Path, src: &Path) -> Result<String> {
    let raw = src.file_name().and_then(|n| n.to_str()).context("theme folder has no name")?;
    let id: String = raw
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c.to_ascii_lowercase() } else { '-' })
        .collect();
    anyhow::ensure!(is_valid_theme_id(&id), "unusable theme folder name {raw:?}");
    anyhow::ensure!(!BUILTIN_THEMES.contains(&id.as_str()), "{id:?} is a built-in theme name");

    let mut desc: Value = match std::fs::read_to_string(src.join("theme.json")) {
        Ok(text) => serde_json::from_str(&text).context("theme.json is not valid JSON")?,
        Err(_) => {
            let text = std::fs::read_to_string(src.join("theme.json5"))
                .context("the folder has no theme.json or theme.json5")?;
            json5_to_json(&text)?
        }
    };
    anyhow::ensure!(desc["layers"].is_array(), "the theme description has no layers");
    // Kando's colour presets: `presets/<name>.json`, listed so the UI can offer them.
    if let Ok(entries) = std::fs::read_dir(src.join("presets")) {
        let mut names: Vec<String> = entries
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_owned))
            .collect();
        names.sort();
        desc["presets"] = json!(names);
    }
    anyhow::ensure!(src.join("theme.css").is_file(), "the folder has no theme.css");

    let dest = dir.join(&id);
    if dest.exists() {
        std::fs::remove_dir_all(&dest).with_context(|| format!("failed to replace {dest:?}"))?;
    }
    copy_dir(src, &dest)?;
    let _ = std::fs::remove_file(dest.join("theme.json5"));
    std::fs::write(dest.join("theme.json"), serde_json::to_string_pretty(&desc)?)?;
    Ok(id)
}

/// Install a theme from a downloaded zip (the theme folder's contents at the zip root), replacing
/// the installed one. `id` names the folder, so the import derives the same id.
pub fn install_overlay_theme_zip(id: &str, zip_bytes: &[u8]) -> Result<String> {
    let tmp = std::env::temp_dir().join(format!("nervedeck-theme-{}", std::process::id()));
    let src = tmp.join(id);
    let _ = std::fs::remove_dir_all(&tmp);
    let result = (|| {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).context("not a valid zip")?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i)?;
            // enclosed_name rejects absolute paths and `..`.
            let rel = file.enclosed_name().with_context(|| format!("unsafe path {:?} in zip", file.name()))?;
            let to = src.join(rel);
            if file.is_dir() {
                std::fs::create_dir_all(&to)?;
            } else {
                std::fs::create_dir_all(to.parent().unwrap())?;
                std::io::copy(&mut file, &mut std::fs::File::create(&to)?)?;
            }
        }
        import_overlay_theme(&src)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Save a downloaded theme's preview GIF in its folder (the registry's GIF isn't in the zip).
pub fn save_overlay_theme_preview(id: &str, gif: &[u8]) -> Result<()> {
    anyhow::ensure!(is_valid_theme_id(id) && !BUILTIN_THEMES.contains(&id), "invalid theme id {id:?}");
    anyhow::ensure!(gif.starts_with(b"GIF8"), "the preview is not a GIF");
    let dir = themes_dir()?.join(id);
    anyhow::ensure!(dir.is_dir(), "theme {id:?} is not installed");
    std::fs::write(dir.join(PREVIEW_FILE), gif).with_context(|| format!("failed to save {id:?}'s preview"))
}

/// Files and folders only; links are skipped so an import never escapes its source.
fn copy_dir(src: &Path, dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    for entry in std::fs::read_dir(src)?.flatten() {
        let ty = entry.file_type()?;
        let to = dest.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else if ty.is_file() {
            std::fs::copy(entry.path(), &to).with_context(|| format!("failed to copy {:?}", entry.path()))?;
        }
    }
    Ok(())
}

pub fn delete_overlay_theme(id: &str) -> Result<()> {
    if !is_valid_theme_id(id) || BUILTIN_THEMES.contains(&id) {
        bail!("invalid theme id {id:?}");
    }
    let dir = themes_dir()?.join(id);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).with_context(|| format!("failed to delete {dir:?}"))?;
    }
    Ok(())
}

/// The JSON5 a theme description uses, as JSON: comments, unquoted keys,
/// single-quoted strings and trailing commas.
/// shortcut: no hex numbers, Infinity/NaN or multi-line strings; Kando's themes use none.
pub fn json5_to_json(src: &str) -> Result<Value> {
    let c: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());

    // Index of the next character that isn't whitespace or inside a comment.
    let skip_blank = |mut i: usize| -> usize {
        loop {
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            match (c.get(i), c.get(i + 1)) {
                (Some('/'), Some('/')) => {
                    while i < c.len() && c[i] != '\n' {
                        i += 1;
                    }
                }
                (Some('/'), Some('*')) => {
                    i += 2;
                    while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                        i += 1;
                    }
                    i += 2;
                }
                _ => return i,
            }
        }
    };

    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '/' && matches!(c.get(i + 1), Some('/') | Some('*')) {
            i = skip_blank(i);
        } else if ch == '"' || ch == '\'' {
            out.push('"');
            i += 1;
            while i < c.len() && c[i] != ch {
                match c[i] {
                    '\\' if c.get(i + 1) == Some(&'\'') => out.push('\''),
                    '\\' => {
                        out.push('\\');
                        out.extend(c.get(i + 1));
                    }
                    '"' => out.push_str("\\\""),
                    other => out.push(other),
                }
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            out.push('"');
            i += 1;
        } else if ch == ',' {
            if !matches!(c.get(skip_blank(i + 1)), Some('}') | Some(']')) {
                out.push(',');
            }
            i += 1;
        } else if ch.is_ascii_digit() || ch == '-' || ch == '.' {
            while i < c.len() && (c[i].is_ascii_alphanumeric() || matches!(c[i], '.' | '-' | '+')) {
                out.push(c[i]);
                i += 1;
            }
        } else if ch.is_alphabetic() || ch == '_' || ch == '$' {
            let start = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$') {
                i += 1;
            }
            let word: String = c[start..i].iter().collect();
            if matches!(word.as_str(), "true" | "false" | "null") {
                out.push_str(&word);
            } else {
                out.push('"');
                out.push_str(&word);
                out.push('"');
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }
    serde_json::from_str(&out).context("theme.json5 is not valid JSON5")
}

#[cfg(test)]
mod tests {
    use super::*;

    const KANDO_LIKE: &str = r#"
// header
/* block */
{
  name: 'Neon Lights', // trailing comment
  author: "Simon \"S\" Schneegans",
  quote: 'it\'s',
  url: 'https://example.com/a//b',
  engineVersion: 1,
  maxMenuRadius: -1.5e2,
  drawChildrenBelow: true,
  colors: {
    'glow-color': 'rgba(255, 140, 210, 0.75)',
  },
  layers: [
    { class: 'icon-layer', content: 'icon' },
	{ class: 'quick-key', content: 'quick-select-key'},
  ],
}
"#;

    #[test]
    fn json5_theme_description_converts() {
        let v = json5_to_json(KANDO_LIKE).unwrap();
        assert_eq!(v["name"], "Neon Lights");
        assert_eq!(v["author"], "Simon \"S\" Schneegans");
        assert_eq!(v["quote"], "it's");
        assert_eq!(v["url"], "https://example.com/a//b");
        assert_eq!(v["maxMenuRadius"], -150.0);
        assert_eq!(v["drawChildrenBelow"], true);
        assert_eq!(v["colors"]["glow-color"], "rgba(255, 140, 210, 0.75)");
        assert_eq!(v["layers"][1]["content"], "quick-select-key");
    }

    #[test]
    fn import_converts_copies_and_lists() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("Glow Theme");
        std::fs::create_dir_all(src.join("assets")).unwrap();
        std::fs::write(src.join("theme.json5"), KANDO_LIKE).unwrap();
        std::fs::write(src.join("theme.css"), ".menu-node {}").unwrap();
        std::fs::write(src.join("assets/arrow.svg"), "<svg/>").unwrap();
        std::fs::create_dir_all(src.join("presets")).unwrap();
        std::fs::write(src.join("presets/Blue Glow.json"), r#"{"colors":{}}"#).unwrap();
        let themes = tmp.path().join("themes");
        std::fs::create_dir_all(&themes).unwrap();

        let id = import_in(&themes, &src).unwrap();
        assert_eq!(id, "glow-theme");
        assert!(themes.join("glow-theme/assets/arrow.svg").is_file());
        assert!(!themes.join("glow-theme/theme.json5").exists());
        let desc: Value = serde_json::from_str(&std::fs::read_to_string(themes.join("glow-theme/theme.json")).unwrap()).unwrap();
        assert_eq!(desc["presets"], json!(["Blue Glow"]));
        let listed = list_in(&themes).unwrap();
        assert_eq!(listed, vec![json!({"id": "glow-theme", "name": "Neon Lights", "author": "Simon \"S\" Schneegans", "version": "1.0.0", "hasPreview": false})]);

        // Re-import replaces; a folder without css or description is refused.
        assert_eq!(import_in(&themes, &src).unwrap(), "glow-theme");
        std::fs::remove_file(src.join("theme.css")).unwrap();
        assert!(import_in(&themes, &src).is_err());
        let builtin = tmp.path().join("nervedeck-dark");
        std::fs::create_dir_all(&builtin).unwrap();
        assert!(import_in(&themes, &builtin).is_err());
    }

    #[test]
    fn zip_install_extracts_and_rejects_escapes() {
        use std::io::Write;
        let build = |name: &str| {
            let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("theme.json", opts).unwrap();
            w.write_all(br#"{"name":"Z","version":"2.0.0","layers":[]}"#).unwrap();
            w.start_file("theme.css", opts).unwrap();
            w.write_all(b".menu-node {}").unwrap();
            w.start_file(name, opts).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap().into_inner()
        };
        assert!(install_overlay_theme_zip("zip-test", &build("../escape.txt")).is_err());
        let id = install_overlay_theme_zip("zip-test", &build("assets/a.svg")).unwrap();
        assert_eq!(id, "zip-test");
        let listed = list_overlay_themes().unwrap();
        assert!(listed.iter().any(|t| t["id"] == "zip-test" && t["version"] == "2.0.0" && t["hasPreview"] == false));
        assert!(save_overlay_theme_preview("zip-test", b"<html>").is_err());
        save_overlay_theme_preview("zip-test", b"GIF89a...").unwrap();
        let listed = list_overlay_themes().unwrap();
        assert!(listed.iter().any(|t| t["id"] == "zip-test" && t["hasPreview"] == true));
        delete_overlay_theme("zip-test").unwrap();
    }
}
