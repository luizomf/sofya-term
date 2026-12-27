//! Whoever is connected: a window, or something that hasn't said what it is yet.

use std::{
    collections::HashSet,
    io::{self, ErrorKind, Write},
    os::unix::net::UnixStream,
    time::Instant,
};

use rustix::event::PollFlags;
use sofya_wire::{Extras, Inbox, ROOM, Reply, Request, Update, VERSIONS, pack};

pub struct Guest {
    pub stream: UnixStream,
    inbox: Inbox,
    outbox: Vec<u8>,
    /// Since when it shows the screen.
    pub attached: Option<Instant>,
    /// It has seen nothing yet, so the next update has every line.
    pub fresh: bool,
    /// What it speaks. The oldest there is, until it says so.
    version: u32,
    /// The pictures that it has: those of its last frame.
    pictures: HashSet<u64>,
}

impl Guest {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        stream.set_nonblocking(true)?;
        Ok(Self {
            stream,
            inbox: Inbox::default(),
            outbox: vec![],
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
    pub const fn ready(&self) -> bool {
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

    /// Sends one that the next frame shows, in pieces: neither side has to hold it twice.
    pub fn give(&mut self, picture: u64, size: [u32; 2], pixels: &[u8]) -> io::Result<()> {
        for piece in pixels.chunks(ROOM) {
            self.tell(&Reply::Pixels { picture, size, pixels: piece.into() })?;
        }
        self.pictures.insert(picture);
        Ok(())
    }

    pub fn show(&mut self, update: Update, extras: Extras) -> io::Result<()> {
        self.pictures = extras.placements.iter().map(|placement| placement.picture).collect();
        self.tell(&if self.version < 3 { Reply::Update(update) } else { Reply::Screen(update, extras) })
    }

    /// What it wouldn't understand is left out.
    pub fn tell(&mut self, reply: &Reply) -> io::Result<()> {
        if reply.since() > self.version {
            return Ok(());
        }
        pack(reply, &mut self.outbox)?;
        self.flush()
    }

    /// Writes what the socket has room for; `poll` says when there's more.
    pub fn flush(&mut self) -> io::Result<()> {
        write_some(&mut self.stream, &mut self.outbox)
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
    if bytes.is_empty() {
        bytes.shrink_to(ROOM);
    }
    result
}
