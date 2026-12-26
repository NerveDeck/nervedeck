//! What goes through the pipes between the engine and its window: a length (u32, little endian), then JSON.
//! Both ends are the same program, so there are no versions to match.

use std::io::{ErrorKind, Read, Result, Write};

use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::{Event, Outcome, Request};

#[derive(Debug, Serialize, Deserialize)]
pub enum ToEngine {
    /// Answered with the same number. Answers may come in another order.
    Ask { number: u64, request: Request },
    /// The window is on the screen, at the start or after [`ToWindow::Show`].
    Shown,
    /// A line for the log, which the engine writes.
    Log { level: log::Level, target: String, message: String },
}

#[derive(Debug, Serialize, Deserialize)]
pub enum ToWindow {
    Answer { number: u64, outcome: Outcome },
    Event(Event),
    /// Come to the front.
    Show,
    /// A plugin's settings page in a window of its own.
    OpenPage { id: String, title: String, url: String },
    Close,
}

pub fn write(to: &mut impl Write, message: &impl Serialize) -> Result<()> {
    // One write, so a line another thread prints can't get between the length and the text.
    let mut bytes = vec![0; 4];
    serde_json::to_writer(&mut bytes, message)?;
    let length = (bytes.len() - 4) as u32;
    bytes[..4].copy_from_slice(&length.to_le_bytes());
    to.write_all(&bytes)?;
    to.flush()
}

/// The next message; `None` when the other side is gone.
pub fn read<T: DeserializeOwned>(from: &mut impl Read) -> Result<Option<T>> {
    let mut length = [0; 4];
    match from.read_exact(&mut length) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(None),
        other => other?,
    }
    let mut text = Vec::new();
    let length = u32::from_le_bytes(length) as u64;
    if from.take(length).read_to_end(&mut text)? as u64 != length {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&text)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_arrive_whole_and_in_order() {
        let mut pipe = Vec::new();
        write(&mut pipe, &ToWindow::Answer { number: 7, outcome: Err("é".repeat(70_000)) }).unwrap();
        write(&mut pipe, &ToWindow::Show).unwrap();
        write(&mut pipe, &ToWindow::Close).unwrap();
        pipe.truncate(pipe.len() - 1);
        let mut pipe = pipe.as_slice();
        assert!(matches!(read(&mut pipe).unwrap(), Some(ToWindow::Answer { number: 7, outcome: Err(e) }) if e.chars().count() == 70_000));
        assert!(matches!(read(&mut pipe).unwrap(), Some(ToWindow::Show)));
        assert!(read::<ToWindow>(&mut pipe).unwrap().is_none(), "the other side died in the middle of a message");
        assert!(read::<ToWindow>(&mut [9, 0, 0, 0].iter().chain(b"not JSON!").copied().collect::<Vec<u8>>().as_slice()).is_err());
    }
}
