//! Requests to the server of a window that's awake, and its replies.

use std::{
    io::{self, ErrorKind, Write as _},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
    net::{SendFlags, send},
};
use sofya_panes::List;
use sofya_wire::{COMMANDS, Inbox, Reply, Request, pack};

use crate::Failure;

/// For what a server answers at once. One that takes longer hangs.
const PATIENCE: Duration = Duration::from_secs(5);

/// Waits until this has something to read. Fails when the time is up, or when nobody reads the output of this program
/// any more, as when the ssh that ran it is gone.
pub fn wait(stream: Option<&UnixStream>, until: Option<Instant>) -> Result<(), Failure> {
    wait_for_any(stream.as_slice(), until).map(|_| ())
}

/// The same for several. Returns the place of one that has something.
fn wait_for_any(streams: &[&UnixStream], until: Option<Instant>) -> Result<usize, Failure> {
    const GONE: PollFlags = PollFlags::HUP.union(PollFlags::ERR);
    let out = io::stdout();
    let mut waiting: Vec<_> = streams.iter().map(|stream| PollFd::new(*stream, PollFlags::IN)).collect();
    waiting.push(PollFd::new(&out, PollFlags::HUP)); // macOS only reports it when asked
    loop {
        let left = until.map(|until| until.saturating_duration_since(Instant::now()));
        if left.is_some_and(|left| left.is_zero()) {
            return Err(Failure::Late);
        }
        let left = left.map(|left| Timespec::try_from(left).unwrap_or_default());
        match poll(&mut waiting, left.as_ref()) {
            Err(error) if error != Errno::INTR => return Err(io::Error::from(error).into()),
            _ => {}
        }
        let mut heard = waiting.iter().map(PollFd::revents);
        if let Some(at) = heard.by_ref().take(streams.len()).position(|heard| !heard.is_empty()) {
            return Ok(at);
        }
        let out_says = heard.next().unwrap_or(PollFlags::empty());
        // On macOS a socket also reports this when the other side merely has nothing to write, as with the output that
        // Bun gives to its programs. An empty send tells the two apart, and fails on anything that is no socket.
        if out_says.intersects(GONE) && send(&out, &[], SendFlags::empty()).is_err() {
            return Err(Failure::Unheard);
        }
        if !out_says.is_empty() {
            waiting.pop(); // macOS can't poll /dev/null, for one
        }
    }
}

/// Waits until the server of one of these says something, and returns which.
pub fn first<'a>(talks: impl Iterator<Item = &'a Talk>, until: Option<Instant>) -> Result<usize, Failure> {
    wait_for_any(&talks.map(|talk| &talk.stream).collect::<Vec<_>>(), until)
}

pub struct Talk {
    /// The version of the messages that both speak.
    pub version: u32,
    stream: UnixStream,
    inbox: Inbox,
}

impl Talk {
    pub fn to(list: &List, pane: u32) -> Result<Option<Self>, Failure> {
        list.knock(pane)?.map(|stream| Self::over(list, pane, stream)).transpose()
    }

    pub fn over(list: &List, pane: u32, stream: UnixStream) -> Result<Self, Failure> {
        let version = list.version(pane)?.filter(|version| *version >= COMMANDS);
        let version = version.ok_or_else(|| {
            format!("%{pane} was opened by another version of Sofya, which doesn't know this: it will after it sleeps and wakes")
        })?;
        let mut talk = Self { version, stream, inbox: Inbox::default() };
        talk.ask(&[Request::Hello(version)])?;
        Ok(talk)
    }

    /// Sends them all in one write.
    pub fn ask(&mut self, requests: &[Request]) -> Result<(), Failure> {
        let mut bytes = vec![];
        for request in requests {
            pack(request, &mut bytes)?;
        }
        match self.stream.write_all(&bytes) {
            // The server may have left with its answer already sent.
            Err(error) if error.kind() != ErrorKind::BrokenPipe => Err(error.into()),
            _ => Ok(()),
        }
    }

    pub fn hear(&mut self, until: Option<Instant>) -> Result<Option<Reply>, Failure> {
        loop {
            if let Some(reply) = self.inbox.take()? {
                return Ok(Some(reply));
            }
            wait(Some(&self.stream), until)?;
            match self.inbox.fill(&mut self.stream) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The reply to a request that is answered at once.
    pub fn answer(&mut self, request: Request) -> Result<Reply, Failure> {
        self.ask(&[request])?;
        let reply = self.hear(Some(Instant::now() + PATIENCE)).map_err(|failure| match failure {
            Failure::Late => "its server doesn't answer".to_owned().into(),
            other => other,
        })?;
        reply.ok_or_else(|| "it has just ended".to_owned().into())
    }
}
