//! The files a window lets the user pick: what a kind is called and the extensions it has.

pub type Kind = (&'static str, &'static [&'static str]);

pub const PLUGIN: Kind = ("Plugin package", &["ndplugin", "streamDeckPlugin", "zip"]);
pub const ICON: Kind = ("Icons", &["png", "ico", "svg"]);
pub const ICON_PACK: Kind = ("Icon pack", &["zip", "streamDeckIconPack", "nervedeckIconPack"]);
/// Windows: what "Launch Shortcut" starts.
pub const SHORTCUT: Kind = ("Shortcut", &["lnk", "url"]);
pub const PROFILES: Kind = ("NerveDeck profiles", &["json"]);
pub const LOG: Kind = ("Log", &["log", "txt"]);
