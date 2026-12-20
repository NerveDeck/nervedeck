//! This PC's link key. The encrypted link itself (Noise XX/IK, framing, pairing code) lives in
//! `nervedeck-link-noise`; here is only where the PC keeps its static key: the config dir
//! (`link-key`, hex), made on first use. A new key (deleted file, reinstall) makes every phone
//! show "this PC's identity changed".

use std::sync::OnceLock;

pub use nervedeck_link_noise::StaticKey;

const KEY_FILE: &str = "link-key";

/// This PC's static key: loaded from the config dir, or made and saved on first use.
pub fn static_key() -> &'static StaticKey {
    static KEY: OnceLock<StaticKey> = OnceLock::new();
    KEY.get_or_init(|| match load_or_create_key() {
        Ok(key) => key,
        Err(e) => {
            // Still serve this run (phones will have to pair again after a restart).
            log::error!("Phone link: could not keep the PC key ({e}); using a temporary one");
            StaticKey::generate()
        }
    })
}

fn load_or_create_key() -> anyhow::Result<StaticKey> {
    let path = nervedeck_core::config::config_dir()?.join(KEY_FILE);
    if let Ok(text) = std::fs::read_to_string(&path) {
        return StaticKey::from_hex(&text).ok_or_else(|| anyhow::anyhow!("{path:?} is not a key"));
    }
    let key = StaticKey::generate();
    write_private(&path, &key.private_hex())?;
    log::info!("Phone link: made this PC's key");
    Ok(key)
}

fn write_private(path: &std::path::Path, text: &str) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt as _;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
        f.write_all(text.as_bytes())?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        // The per-user config dir (AppData) is already private to the user on Windows.
        std::fs::write(path, text)?;
        Ok(())
    }
}
