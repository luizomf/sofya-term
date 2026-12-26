//! The window's end of the socket.

use std::{
    io::{self, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
};

use sofya_wire::{Frame, Inbox, Reply, Request, pack};

use crate::{
    Outcome,
    sessions::{Claim, Session, how_to_end},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    NewFrame,
    /// Text for the clipboard.
    Copied(String),
    /// The user dragged this into the window.
    Dropped(String),
    /// What is where the window asked.
    Found(Option<sofya_wire::Link>),
    /// The shell ended, another window took over, or the server said why not.
    Over(Result<(), String>),
}

pub struct Link {
    stream: UnixStream,
    frame: Arc<Mutex<Frame>>,
}

impl Link {
    /// Shows a session. `tell` runs on a thread of its own.
    pub fn open(session: Session, attach: &Request, tell: impl Fn(News) + Send + 'static) -> Outcome<Self> {
        let Session { stream, claim, place, .. } = session;
        let link = Self { stream, frame: Arc::default() };
        link.send(attach);
        let (stream, frame) = (link.stream.try_clone()?, Arc::clone(&link.frame));
        thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(stream, &claim, &frame, &tell)
                .map_err(|error| format!("{error}. To end it, and what runs in it: {}", how_to_end(&place)));
            tell(News::Over(news));
        })?;
        Ok(link)
    }

    pub fn send(&self, request: &Request) {
        let mut bytes = vec![];
        // It fails when the server is gone, and the other thread is already saying so.
        let _ = pack(request, &mut bytes).and_then(|()| (&self.stream).write_all(&bytes));
    }

    pub fn frame(&self) -> MutexGuard<'_, Frame> {
        self.frame.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Link {
    /// The other thread is reading, and holds the claim until it can't.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both); // it fails when the server already has
    }
}

/// Until either side hangs up.
fn follow(mut stream: UnixStream, claim: &Claim, frame: &Mutex<Frame>, tell: &impl Fn(News)) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Update(update)) => {
                claim.hold(); // ours as soon as the window that had it leaves
                frame.lock().unwrap_or_else(PoisonError::into_inner).apply(update);
                tell(News::NewFrame);
            }
            Some(Reply::Clipboard(text)) => tell(News::Copied(text)),
            Some(Reply::Link(link)) => tell(News::Found(link)),
            Some(Reply::Refused(reason)) => return Err(io::Error::other(reason)),
            None if inbox.fill(&mut stream)? => {}
            None => return Ok(()),
        }
    }
}
