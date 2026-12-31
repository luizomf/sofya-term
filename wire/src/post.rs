//! Messages in a stream of bytes, each after its length.

use std::io::{self, ErrorKind, Read};

use serde::{Serialize, de::DeserializeOwned};

use crate::Request;

/// The longest message, in bytes. After a longer one the receiver takes the other side for something that isn't Sofya,
/// and hangs up.
const LONGEST: usize = 64 << 20;
/// The longest text that fits in a message beside its tag. Only a paste comes near it.
const LONGEST_TEXT: usize = LONGEST - 16;
const HEADER: usize = size_of::<u32>();

impl Request {
    /// A request to paste this.
    ///
    /// # Errors
    ///
    /// Above 64 MB, with what to tell the user.
    pub fn paste(text: String) -> Result<Self, &'static str> {
        if text.len() > LONGEST_TEXT {
            Err("nothing was pasted: that's more than 64 MB")
        } else {
            Ok(Self::Paste(text))
        }
    }
}

/// Appends `message` to `out`, after its length. If it's too long for the other side it's an error, and `out` stays as
/// it was.
pub fn pack(message: &impl Serialize, out: &mut Vec<u8>) -> io::Result<()> {
    let message = postcard::to_stdvec(message).map_err(invalid)?;
    if message.len() > LONGEST {
        return Err(invalid("it's longer than a message may be"));
    }
    let length = u32::try_from(message.len()).map_err(invalid)?;
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&message);
    Ok(())
}

/// Collects bytes until they are whole messages.
#[derive(Debug, Default)]
pub struct Inbox(Vec<u8>);

impl Inbox {
    /// Adds the bytes of one `read`. False when the other side is gone.
    pub fn fill(&mut self, stream: &mut impl Read) -> io::Result<bool> {
        let mut buffer = [0; 16 * 1024];
        loop {
            match stream.read(&mut buffer) {
                Ok(read) => {
                    self.0.extend_from_slice(buffer.get(..read).unwrap_or_default());
                    return Ok(read > 0);
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                // Linux says this when the other side left with something unread, and only after everything it had sent
                // was read.
                Err(error) if error.kind() == ErrorKind::ConnectionReset => return Ok(false),
                Err(error) => return Err(error),
            }
        }
    }

    /// The next message, or None while it isn't complete.
    pub fn take<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let Some((header, rest)) = self.0.split_first_chunk() else { return Ok(None) };
        let length = u32::from_le_bytes(*header) as usize;
        if length > LONGEST {
            return Err(invalid("a message of impossible size"));
        }
        let Some(message) = rest.get(..length) else { return Ok(None) };
        let message = postcard::from_bytes(message).map_err(invalid)?;
        self.0.drain(..HEADER + length);
        Ok(Some(message))
    }
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use std::{io::Write as _, os::unix::net::UnixStream};

    use compact_str::CompactString;

    use super::*;

    /// A server lives on when the app is updated, and the new window has to understand it.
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

    /// A paste that is too long once made the server hang up, and the window lost its shell.
    #[test]
    fn what_the_other_side_would_refuse_never_leaves() {
        let text = "a".repeat(LONGEST_TEXT);
        assert!(Request::paste(format!("{text}a")).is_err(), "and whoever wanted it hears why");
        for request in [Request::paste(text.clone()).unwrap(), Request::PasteAnyway(text)] {
            let mut bytes = vec![];
            pack(&request, &mut bytes).unwrap();
            let mut inbox = Inbox(bytes);
            assert!(inbox.take::<Request>().unwrap() == Some(request), "the longest there can be");
        }
        let mut bytes = vec![];
        pack(&Request::Copy, &mut bytes).unwrap();
        let before = bytes.clone();
        assert!(pack(&Request::Paste("a".repeat(LONGEST)), &mut bytes).is_err());
        assert_eq!(bytes, before, "and what waits to be sent is as it was");
    }

    #[test]
    fn whoever_leaves_with_something_unread_is_gone_and_no_error() {
        let (mut here, mut there) = UnixStream::pair().unwrap();
        let said = Request::Text("the last".into());
        let mut bytes = vec![];
        pack(&said, &mut bytes).unwrap();
        there.write_all(&bytes).unwrap();
        here.write_all(b"nobody reads this").unwrap();
        drop(there);
        let mut inbox = Inbox::default();
        assert!(inbox.fill(&mut here).unwrap());
        assert_eq!(inbox.take::<Request>().unwrap(), Some(said));
        assert!(!inbox.fill(&mut here).unwrap());
    }

    #[test]
    fn noise_is_an_error_and_not_a_wait() {
        let mut inbox = Inbox::default();
        inbox.fill(&mut b"GET / HTTP/1.1".as_slice()).unwrap();
        assert!(inbox.take::<Request>().is_err());
    }
}
