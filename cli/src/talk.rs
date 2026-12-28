//! A word with the server of a window that's awake.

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

/// For what a server answers at once. One that hangs is not worth waiting for.
const PATIENCE: Duration = Duration::from_secs(5);

/// Until this has something to say. An error when it's late, or when nobody reads what this program prints any more, as
/// when an ssh that ran it is gone: there's nobody left to wait for.
pub fn wait(stream: Option<&UnixStream>, until: Option<Instant>) -> Result<(), Failure> {
    const GONE: PollFlags = PollFlags::HUP.union(PollFlags::ERR);
    let out = io::stdout();
    let mut waiting: Vec<_> = stream.map(|stream| PollFd::new(stream, PollFlags::IN)).into_iter().collect();
    waiting.push(PollFd::new(&out, PollFlags::HUP)); // macOS only says it when asked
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
        if stream.is_some() && heard.next().is_some_and(|heard| !heard.is_empty()) {
            return Ok(());
        }
        let out_says = heard.next().unwrap_or(PollFlags::empty());
        // On macOS a socket says that too when the other side only has nothing to write there, as the output that Bun gives
        // to what it runs. Sending nothing tells one from the other, and fails on what is no socket.
        if out_says.intersects(GONE) && send(&out, &[], SendFlags::empty()).is_err() {
            return Err(Failure::Unheard);
        }
        if !out_says.is_empty() {
            waiting.pop(); // nor does macOS know of /dev/null
        }
    }
}

pub struct Talk {
    stream: UnixStream,
    inbox: Inbox,
}

impl Talk {
    /// None when it's asleep.
    pub fn to(list: &List, pane: u32) -> Result<Option<Self>, Failure> {
        list.knock(pane)?.map(|stream| Self::over(list, pane, stream)).transpose()
    }

    pub fn over(list: &List, pane: u32, stream: UnixStream) -> Result<Self, Failure> {
        let version = list.version(pane).filter(|version| *version >= COMMANDS);
        let version = version.ok_or_else(|| {
            format!("%{pane} was opened by another version of Sofya, which doesn't know this: it will after it sleeps and wakes")
        })?;
        let mut talk = Self { stream, inbox: Inbox::default() };
        talk.ask(&[Request::Hello(version)])?;
        Ok(talk)
    }

    /// All in one go.
    pub fn ask(&mut self, requests: &[Request]) -> Result<(), Failure> {
        let mut bytes = vec![];
        for request in requests {
            pack(request, &mut bytes)?;
        }
        match self.stream.write_all(&bytes) {
            // It may have left with an answer on the way.
            Err(error) if error.kind() != ErrorKind::BrokenPipe => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// What it answers, or None if it left.
    pub fn hear(&mut self, until: Option<Instant>) -> Result<Option<Reply>, Failure> {
        loop {
            if let Some(reply) = self.inbox.take()? {
                return Ok(Some(reply));
            }
            wait(Some(&self.stream), until)?;
            match self.inbox.fill(&mut self.stream) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(error) if error.kind() == ErrorKind::ConnectionReset => return Ok(None),
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The answer to one that needs no waiting.
    pub fn answer(&mut self, request: Request) -> Result<Reply, Failure> {
        self.ask(&[request])?;
        let reply = self.hear(Some(Instant::now() + PATIENCE)).map_err(|failure| match failure {
            Failure::Late => "its server doesn't answer".to_owned().into(),
            other => other,
        })?;
        reply.ok_or_else(|| "it has just ended".to_owned().into())
    }
}
