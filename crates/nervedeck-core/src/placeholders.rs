//! Placeholders in built-in actions' text: `{selection}`, `{files}`, `{file}`, `{clipboard}`,
//! `{app}`, `{title}`, `{url}`, `{document}`, `{date}`, `{time}` in Open URL, Run Command, Launch (path and arguments) and Reveal.
//!
//! The parser and escaping are `nervedeck_os::placeholders`, shared with plugins (`ctx.expand`).
//! Values are read when the action runs, after the overlay has handed focus back, and only the ones
//! the text uses. `{input:Prompt}` asks with the OS's input box; cancelling it stops the action
//! quietly ([`Cancelled`]). Settings can stop built-in actions from reading the selection, the
//! selected files and the clipboard ([`set_private`]).

use anyhow::Result;
use nervedeck_os::placeholders::{self, Name};
use log::warn;
use std::sync::atomic::{AtomicBool, Ordering};

pub use nervedeck_os::placeholders::Escape;

static PRIVATE: AtomicBool = AtomicBool::new(false);

/// Settings → "Don't let built-in actions read the selection, selected files or clipboard".
pub fn set_private(on: bool) {
    PRIVATE.store(on, Ordering::Relaxed);
}

/// Whether that setting is on (content-matched profiles don't read the selection either).
pub fn is_private() -> bool {
    PRIVATE.load(Ordering::Relaxed)
}

fn value(name: Name) -> nervedeck_os::Result<String> {
    let private = || nervedeck_os::Error::msg(format!("Reading the {} is turned off in Settings → General", name.as_str()));
    Ok(match name {
        Name::Selection if PRIVATE.load(Ordering::Relaxed) => return Err(private()),
        Name::Clipboard | Name::Files | Name::File if PRIVATE.load(Ordering::Relaxed) => return Err(private()),
        // Unlike an empty selection, no files would run a command on nothing: stop with the reason
        // ("Select files in File Explorer … first").
        Name::Files | Name::File => {
            let files = nervedeck_os::files::selected()?;
            if files.is_empty() {
                return Err(nervedeck_os::Error::msg("No files are selected"));
            }
            Some(files.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n"))
        }
        // Nothing selected, or an app that doesn't expose it: empty, as documented.
        Name::Selection => nervedeck_os::selection::text().unwrap_or_else(|e| {
            warn!("{{selection}}: {e}");
            None
        }),
        Name::Clipboard => nervedeck_os::clipboard::text().unwrap_or_else(|e| {
            warn!("{{clipboard}}: {e}");
            None
        }),
        Name::App => nervedeck_os::window::target().map(|w| w.app_name.unwrap_or(w.app_id)),
        Name::Title => nervedeck_os::window::target().and_then(|w| w.title),
        // Not a browser / no document: stop with the reason rather than open an empty address.
        Name::Url => Some(nervedeck_os::browser::tab()?.url.ok_or_else(|| nervedeck_os::Error::msg("This browser doesn't share its address"))?),
        Name::Document => Some(nervedeck_os::document::path()?.ok_or_else(|| nervedeck_os::Error::msg("The window in front has no saved document"))?.to_string_lossy().into_owned()),
        Name::Date | Name::Time | Name::Input => None, // filled in by the parser
    }
    .unwrap_or_default())
}

/// Expand `text`, escaping values for `mode`. Text without placeholders comes back unchanged.
pub fn expand(text: &str, mode: Escape) -> Result<String> {
    if !placeholders::has_any(text) {
        return Ok(text.to_string());
    }
    placeholders::expand(text, mode, value).map_err(err)
}

/// The error a cancelled `{input:…}` box gives: the action stops without being reported.
#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(nervedeck_os::input_box::CANCELLED)
    }
}

impl std::error::Error for Cancelled {}

fn err(e: nervedeck_os::Error) -> anyhow::Error {
    if nervedeck_os::input_box::is_cancelled(&e) {
        anyhow::Error::new(Cancelled)
    } else {
        anyhow::anyhow!("{e}")
    }
}

/// For `cmd.exe`, which has no safe inline quoting: each value goes into an environment
/// variable and the text gets `"!NERVEDECK_SELECTION!"` (delayed expansion, `cmd /V:ON`, expands
/// after the command line is parsed, so `&`, `|`, `"` in a value stay text).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn expand_for_cmd(text: &str) -> Result<(String, Vec<(String, String)>)> {
    if !placeholders::has_any(text) {
        return Ok((text.to_string(), vec![]));
    }
    // Every value, dates and input-box answers included, goes into its own variable.
    let mut env: Vec<(String, String)> = vec![];
    let out = placeholders::expand_mapped(text, Escape::Raw, value, |name, v| {
        let var = format!("NERVEDECK_{}_{}", name.as_str().to_ascii_uppercase(), env.len() + 1);
        env.push((var.clone(), v));
        format!("\"!{var}!\"")
    })
    .map_err(err)?;
    Ok((out, env))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untouched_without_placeholders() {
        assert_eq!(expand("https://example.com/{x}", Escape::Url).unwrap(), "https://example.com/{x}");
        assert_eq!(expand_for_cmd("echo hi").unwrap(), ("echo hi".to_string(), vec![]));
    }

    #[test]
    fn private_mode_refuses_selection_and_clipboard() {
        set_private(true);
        assert!(expand("{selection}", Escape::Raw).unwrap_err().to_string().contains("turned off"));
        assert!(expand_for_cmd("echo {clipboard}").is_err());
        assert!(expand("{files}", Escape::Shell).unwrap_err().to_string().contains("turned off"));
        set_private(false);
    }

    /// Expands against this session (reads the selection and clipboard; changes nothing).
    #[test]
    #[ignore]
    fn live_expand() {
        eprintln!("{}", expand("echo {selection} | {clipboard} | {app} | {title} | {date:%A} {time}", Escape::Shell).unwrap());
        eprintln!("{}", expand("https://www.google.com/search?q={selection}", Escape::Url).unwrap());
    }

    #[test]
    fn cmd_gets_env_references() {
        let (cmd, env) = expand_for_cmd("echo {app} {{x}}").unwrap();
        assert_eq!(cmd, r#"echo "!NERVEDECK_APP_1!" {x}"#);
        assert_eq!(env[0].0, "NERVEDECK_APP_1");
    }
}
