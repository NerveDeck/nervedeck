//! The pipe between the engine and its window: a length (u32, little endian), then JSON.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::io::{ErrorKind, Read, Result, Write};

#[derive(Debug, Serialize, Deserialize)]
pub enum ToWindow {
    /// Come to the front.
    Raise,
    Close,
    /// Lines for the window to show.
    Note(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToEngine {
    /// The first frame is on the screen.
    Painted { about: String },
    Log(String),
    /// No window: why.
    Failed(String),
}

pub fn write(w: &mut impl Write, m: &impl Serialize) -> Result<()> {
    let body = serde_json::to_vec(m)?;
    w.write_all(&(body.len() as u32).to_le_bytes())?;
    w.write_all(&body)?;
    w.flush()
}

/// The next message; `None` when the other side is gone.
pub fn read<T: DeserializeOwned>(r: &mut impl Read) -> Result<Option<T>> {
    let mut len = [0u8; 4];
    match r.read_exact(&mut len) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    }
    let mut body = vec![0; u32::from_le_bytes(len) as usize];
    r.read_exact(&mut body)?;
    Ok(Some(serde_json::from_slice(&body)?))
}
