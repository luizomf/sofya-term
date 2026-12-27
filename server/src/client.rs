//! A client of the server: a window, or something that hasn't said what it is yet.

use std::{
    collections::{HashSet, VecDeque},
    io::{self, ErrorKind, Write},
    os::unix::net::UnixStream,
    time::Instant,
};

use rustix::{event::PollFlags, net::sockopt::set_socket_send_buffer_size};
use sofya_wire::{Extras, Inbox, Matches, Reply, Request, Rest, Update, VERSIONS, pack};

/// Of a picture, in bytes: a message is moved as it's written, and a small one costs little.
const PIECE: usize = 1 << 16;
/// For a whole screen at once, in bytes. macOS gives a socket 8 KB, and each time that it fills up, this
/// side and the window wake once more.
const ROOM: usize = 1 << 18;

/// A connection to the server's socket, with what came and what has yet to leave.
pub struct Client {
    pub stream: UnixStream,
    inbox: Inbox,
    /// Messages on their way, each forgotten as it leaves.
    outbox: VecDeque<Vec<u8>>,
    /// Since when it shows the screen.
    pub attached: Option<Instant>,
    /// It has seen nothing yet, so the next update has every line.
    pub fresh: bool,
    /// What it speaks. The oldest there is, until it says so.
    version: u32,
    /// The pictures that it has: those of its last frame.
    pictures: HashSet<u64>,
}

impl Client {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        let _ = set_socket_send_buffer_size(&stream, ROOM); // or it's only slower
        Ok(Self {
            stream,
            inbox: Inbox::default(),
            outbox: VecDeque::new(),
            attached: None,
            fresh: true,
            version: *VERSIONS.start(),
            pictures: HashSet::new(),
        })
    }

    pub fn waiting_for(&self) -> PollFlags {
        if self.outbox.is_empty() { PollFlags::IN } else { PollFlags::IN | PollFlags::OUT }
    }

    /// It took the last frame. A slow window gets the newest one next, not each one it missed.
    pub fn ready(&self) -> bool {
        self.attached.is_some() && self.outbox.is_empty()
    }

    /// Takes in what it sent. An error when it left.
    pub fn listen(&mut self) -> io::Result<()> {
        match self.inbox.fill(&mut self.stream) {
            Ok(true) => Ok(()),
            Ok(false) => Err(ErrorKind::UnexpectedEof.into()),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// What it asked next, if anything. An error when it makes no sense to this version.
    pub fn request(&mut self) -> io::Result<Option<Request>> {
        let request = self.inbox.take()?;
        if let Some(Request::Attach { version, .. }) = request {
            if !VERSIONS.contains(&version) {
                let (oldest, newest) = VERSIONS.into_inner();
                let reason = format!("this server speaks versions {oldest} to {newest}, and the window {version}");
                self.tell(&Reply::Refused(reason.clone()))?;
                return Err(io::Error::new(ErrorKind::InvalidData, reason));
            }
            self.version = version;
        }
        Ok(request)
    }

    /// Whether it can ask its user about a paste, or has to be taken at its word.
    pub const fn can_ask(&self) -> bool {
        self.version >= 3
    }

    /// Whether it has this picture, or wouldn't know what to do with one.
    pub fn has(&self, picture: u64) -> bool {
        self.version < 3 || self.pictures.contains(&picture)
    }

    /// Sends one that the next frame shows, in pieces: the ones that have left take no memory here.
    pub fn give(&mut self, picture: u64, size: [u32; 2], pixels: &[u8]) -> io::Result<()> {
        for piece in pixels.chunks(PIECE) {
            self.tell(&Reply::Pixels { picture, size, pixels: piece.into() })?;
        }
        self.pictures.insert(picture);
        Ok(())
    }

    /// With what was found, if it knows what that is.
    pub fn show(&mut self, update: Update, extras: Extras, matches: Option<Matches>, rest: Rest) -> io::Result<()> {
        self.pictures = extras.placements.iter().map(|placement| placement.picture).collect();
        self.tell(&match matches {
            _ if self.version < 3 => Reply::Update(update),
            matches if self.version >= 5 => Reply::Whole(update, extras, matches, rest),
            Some(matches) if self.version >= 4 => Reply::Searched(update, extras, matches),
            _ => Reply::Screen(update, extras),
        })
    }

    /// What it wouldn't understand is left out.
    pub fn tell(&mut self, reply: &Reply) -> io::Result<()> {
        if reply.since() > self.version {
            return Ok(());
        }
        let mut message = vec![];
        pack(reply, &mut message)?;
        self.outbox.push_back(message);
        self.flush()
    }

    /// Writes what the socket has room for; `poll` says when there's more.
    pub fn flush(&mut self) -> io::Result<()> {
        while let Some(message) = self.outbox.front_mut() {
            write_some(&mut self.stream, message)?;
            if !message.is_empty() {
                break;
            }
            self.outbox.pop_front();
        }
        Ok(())
    }
}

/// Moves what fits from `bytes` to `stream`, which doesn't block.
pub fn write_some(stream: &mut impl Write, bytes: &mut Vec<u8>) -> io::Result<()> {
    let mut written = 0;
    let result = loop {
        let left = bytes.get(written..).unwrap_or_default();
        if left.is_empty() {
            break Ok(());
        }
        match stream.write(left) {
            Ok(0) => break Err(ErrorKind::WriteZero.into()),
            Ok(more) => written += more,
            Err(error) if error.kind() == ErrorKind::WouldBlock => break Ok(()),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => break Err(error),
        }
    };
    bytes.drain(..written);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_screen_leaves_at_once() {
        let (stream, _window) = UnixStream::pair().unwrap();
        let mut client = Client::new(stream).unwrap();
        client.attached = Some(Instant::now());
        client.tell(&Reply::Clipboard("x".repeat(200_000))).unwrap(); // as much as a large one with many colors
        assert!(client.ready(), "for the next one, with the window yet to read it");
    }
}
