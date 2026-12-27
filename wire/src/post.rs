//! Messages in a stream of bytes: the length, then the message.

use std::{
    io::{self, ErrorKind, Read},
    mem::size_of,
};

use serde::{Serialize, de::DeserializeOwned};

/// Nothing we send comes near this: it means the other side speaks something else.
const LONGEST: usize = 64 << 20;
const HEADER: usize = size_of::<u32>();
/// What an inbox or an outbox keeps for the next message. Pictures take more, and are rare.
pub const ROOM: usize = 1 << 20;

/// Appends `message` to `out`.
pub fn pack(message: &impl Serialize, out: &mut Vec<u8>) -> io::Result<()> {
    let message = postcard::to_stdvec(message).map_err(invalid)?;
    let length = u32::try_from(message.len()).map_err(invalid)?;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&message);
    Ok(())
}

/// Bytes on their way to being messages.
#[derive(Debug, Default)]
pub struct Inbox(Vec<u8>);

impl Inbox {
    /// Takes in what one `read` gives. False when the other side is gone.
    pub fn fill(&mut self, stream: &mut impl Read) -> io::Result<bool> {
        let mut buffer = [0; 16 * 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(read) => {
                    self.0.extend_from_slice(buffer.get(..read).unwrap_or_default());
                    return Ok(read > 0);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }

    /// None until all of it has come.
    pub fn take<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let Some((header, rest)) = self.0.split_first_chunk() else { return Ok(None) };
        let length = u32::from_le_bytes(*header) as usize;
        if length > LONGEST {
            return Err(invalid("a message of impossible size"));
        }
        let Some(message) = rest.get(..length) else { return Ok(None) };
        let message = postcard::from_bytes(message).map_err(invalid)?;
        self.0.drain(..HEADER + length);
        if self.0.is_empty() {
            self.0.shrink_to(ROOM);
        }
        Ok(Some(message))
    }
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use compact_str::CompactString;

    use super::*;
    use crate::Request;

    /// The server goes on when the window is replaced by a newer one, which has to understand it.
    #[test]
    fn a_cell_is_packed_as_the_first_version_did() {
        for text in ["", "a", "e\u{301}", "👨\u{200d}👩\u{200d}👧\u{200d}👦", "longer than what fits in the cell"]
        {
            let (mut old, mut new) = (vec![], vec![]);
            pack(&String::from(text), &mut old).unwrap();
            pack(&CompactString::from(text), &mut new).unwrap();
            assert_eq!(old, new, "{text}");
        }
    }

    #[test]
    fn messages_come_out_whole_however_the_bytes_arrive() {
        let sent = [Request::Text("Olá 👋".into()), Request::Find([3, 4])];
        let mut bytes = vec![];
        for request in &sent {
            pack(request, &mut bytes).unwrap();
        }
        let mut inbox = Inbox::default();
        let mut came = vec![];
        for byte in bytes {
            assert!(inbox.fill(&mut [byte].as_slice()).unwrap());
            came.extend(inbox.take::<Request>().unwrap());
        }
        assert_eq!(came, sent);
        assert!(!inbox.fill(&mut [].as_slice()).unwrap(), "the other side is gone");
    }

    #[test]
    fn noise_is_an_error_and_not_a_wait() {
        let mut inbox = Inbox::default();
        inbox.fill(&mut b"GET / HTTP/1.1".as_slice()).unwrap();
        assert!(inbox.take::<Request>().is_err());
    }
}
