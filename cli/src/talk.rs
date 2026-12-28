//! A word with the server of a window that's awake.

use std::{
    io::{ErrorKind, Write as _},
    os::unix::net::UnixStream,
    time::{Duration, Instant},
};

use sofya_panes::List;
use sofya_wire::{COMMANDS, Details, Inbox, Reply, Request, pack};

use crate::Failure;

/// For what a server answers at once. One that hangs is not worth waiting for.
const PATIENCE: Duration = Duration::from_secs(5);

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
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            if left.is_some_and(|left| left.is_zero()) {
                return Err(Failure::Late);
            }
            match self.stream.set_read_timeout(left) {
                // That's what macOS says when the other side left. What it said before that is still to be read.
                Err(error) if error.kind() != ErrorKind::InvalidInput => return Err(error.into()),
                _ => {}
            }
            match self.inbox.fill(&mut self.stream) {
                Ok(true) => {}
                Ok(false) => return Ok(None),
                Err(error) if [ErrorKind::WouldBlock, ErrorKind::TimedOut].contains(&error.kind()) => {}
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

/// How a window is. None if it's asleep, or its server doesn't know how to say.
pub fn details(list: &List, pane: u32) -> Option<Details> {
    match Talk::to(list, pane).ok()??.answer(Request::Follow).ok()? {
        Reply::Details(details) => Some(*details),
        _ => None,
    }
}
