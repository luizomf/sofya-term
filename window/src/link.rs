//! The window's end of the socket.

use std::{
    io::{self, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
};

use sofya_wire::{Frame, Inbox, Place, Reply, Request, pack};

use crate::{
    Outcome,
    sessions::{Claim, Session, how_to_end, speaks_our_version},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    NewFrame,
    /// Text for the clipboard.
    Copied(String),
    /// What is where the window asked.
    Found(Option<sofya_wire::Link>),
    /// The shell ended, another window took over, or the server said why not.
    Over(Result<(), String>),
}

pub struct Link {
    stream: UnixStream,
    frame: Arc<Mutex<Frame>>,
    thread: Option<JoinHandle<()>>,
}

impl Link {
    /// Shows a session. `tell` runs on a thread of its own.
    pub fn open(session: Session, attach: &Request, tell: impl Fn(News) + Send + 'static) -> Outcome<Self> {
        let Session { stream, claim, place, .. } = session;
        let mut link = Self { stream, frame: Arc::default(), thread: None };
        link.send(attach);
        let (stream, frame) = (link.stream.try_clone()?, Arc::clone(&link.frame));
        let thread = thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(stream, &claim, &frame, &tell).map_err(|error| explain(&error, &place));
            tell(News::Over(news));
        })?;
        link.thread = Some(thread);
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
    /// The other thread is reading, and holds the claim until it can't. Once this returns, any
    /// window may take the session.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both); // it fails when the server already has
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // it fails if that one panicked, and its claim is gone all the same
        }
    }
}

/// A server of another version goes on, out of reach.
fn explain(error: &io::Error, place: &Place) -> String {
    if speaks_our_version(place) {
        return error.to_string();
    }
    format!("{error}. To end it, and what runs in it: {}", how_to_end(place))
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

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use sofya_wire::VERSION;

    use super::*;

    #[test]
    fn only_a_server_out_of_reach_has_to_be_ended_by_hand() {
        let directory = env::temp_dir().join(format!("sofya-explain-{}", process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        let error = io::Error::other("vim didn't start");
        fs::write(&place.lock, format!("123 {VERSION}")).unwrap();
        assert_eq!(explain(&error, &place), "vim didn't start");
        fs::write(&place.lock, format!("123 {}", VERSION + 1)).unwrap();
        assert!(explain(&error, &place).ends_with("kill 123"));
        fs::remove_dir_all(&directory).unwrap();
    }
}
