//! Parse `.lnk` (Windows shortcut) and `.url` (Internet Shortcut) files into a
//! generic launch target the executor already understands — either an app to
//! spawn or a URL to open.
//!
//! Used by the "Launch Shortcut" built-in action (`builtin:launch-shortcut`):
//! the user points a slice at an actual shortcut file instead of retyping its
//! target, and this module resolves it fresh every time the action runs (so a
//! shortcut edited later — e.g. re-pinned to a different exe — stays correct
//! without needing to re-save the slice).
//!
//!   - `.lnk` → parsed with the `lnk` crate; resolves to the target EXE path
//!     (+ any command-line arguments), i.e. exactly a `builtin:launch`.
//!   - `.url` → parsed with `configparser` (plain INI format); resolves to the
//!     `URL=` entry under `[InternetShortcut]`, i.e. exactly a `builtin:open-url`.

use anyhow::{bail, Context, Result};
use configparser::ini::Ini;
use std::path::Path;

/// What a shortcut file resolves to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShortcutTarget {
    /// A `.lnk` pointing at an application (or file/folder) — launched like a
    /// normal `builtin:launch`. `working_dir` is the shortcut's "Start in"
    /// field (if set) — many apps (e.g. OBS) rely on their own install/bin
    /// folder as the process's current directory to find relative resources,
    /// so this MUST be passed through as the spawned process's cwd rather
    /// than silently dropped.
    App {
        path: String,
        args: Vec<String>,
        working_dir: Option<String>,
    },
    /// A `.url` (Internet Shortcut) pointing at a URL — opened like a normal
    /// `builtin:open-url`. `icon_hint` is the raw `IconFile=` value (if any) —
    /// a local `.ico`/exe path or, occasionally, an http(s) URL. This module
    /// only parses; resolving it into an actual icon is the caller's job
    /// (see `resolve_shortcut` in the Tauri app, which needs network + the
    /// exe-icon extractor).
    Url {
        url: String,
        icon_hint: Option<String>,
    },
}

/// Parse `path` (a `.lnk` or `.url` file) into its [`ShortcutTarget`].
pub fn resolve(path: &str) -> Result<ShortcutTarget> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "lnk" => resolve_lnk(path),
        "url" => resolve_url(path),
        other => bail!("unsupported shortcut file extension {other:?} (expected .lnk or .url)"),
    }
}

fn resolve_lnk(path: &str) -> Result<ShortcutTarget> {
    let link = lnk::ShellLink::open(path, lnk::encoding::WINDOWS_1252)
        .map_err(|e| anyhow::anyhow!("failed to parse {path:?} as a .lnk file: {e}"))?;

    // `link_target()` resolves the full path from the LinkInfo structure (the
    // common case for shortcuts created by Windows). Fall back to the
    // (usually relative) RelativePath string data if LinkInfo is absent.
    let target = link
        .link_target()
        .or_else(|| link.string_data().relative_path().clone())
        .with_context(|| format!("{path:?} has no resolvable target path"))?;

    // Naive whitespace split — matches the same simplicity as the "Launch App"
    // action's own multi-line args field (no shell-quote parsing there either).
    let args = link
        .string_data()
        .command_line_arguments()
        .clone()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();

    let working_dir = link
        .string_data()
        .working_dir()
        .clone()
        .filter(|s| !s.is_empty());

    Ok(ShortcutTarget::App {
        path: target,
        args,
        working_dir,
    })
}

fn resolve_url(path: &str) -> Result<ShortcutTarget> {
    let mut ini = Ini::new();
    ini.load(path)
        .map_err(|e| anyhow::anyhow!("failed to parse {path:?} as a .url file: {e}"))?;

    let url = ini
        .get("InternetShortcut", "URL")
        .filter(|s| !s.is_empty())
        .with_context(|| format!("{path:?} has no [InternetShortcut] URL= entry"))?;
    let icon_hint = ini
        .get("InternetShortcut", "IconFile")
        .filter(|s| !s.is_empty());

    Ok(ShortcutTarget::Url { url, icon_hint })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn resolve_url_file_reads_url_and_icon() {
        let mut f = tempfile::Builder::new().suffix(".url").tempfile().unwrap();
        writeln!(
            f,
            "[InternetShortcut]\r\nURL=https://example.com/page\r\nIconFile=C:\\icons\\example.ico\r\nIconIndex=0\r\n"
        )
        .unwrap();
        let path = f.path().to_str().unwrap().to_owned();

        match resolve(&path).unwrap() {
            ShortcutTarget::Url { url, icon_hint } => {
                assert_eq!(url, "https://example.com/page");
                assert_eq!(icon_hint.as_deref(), Some("C:\\icons\\example.ico"));
            }
            other => panic!("expected Url target, got {other:?}"),
        }
    }

    #[test]
    fn resolve_url_file_without_url_errors() {
        let mut f = tempfile::Builder::new().suffix(".url").tempfile().unwrap();
        writeln!(
            f,
            "[InternetShortcut]\r\nIconFile=C:\\icons\\example.ico\r\n"
        )
        .unwrap();
        let path = f.path().to_str().unwrap().to_owned();
        assert!(resolve(&path).is_err());
    }

    #[test]
    fn resolve_rejects_unsupported_extension() {
        let mut f = tempfile::Builder::new().suffix(".txt").tempfile().unwrap();
        writeln!(f, "hello").unwrap();
        let path = f.path().to_str().unwrap().to_owned();
        assert!(resolve(&path).is_err());
    }
}
