//! The window's end of the socket.

use std::{
    io::{self, Write},
    mem,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};

use sofya_wire::{Frame, Inbox, Place, Reply, Request, pack};

use crate::{
    Outcome,
    sessions::{Claim, Session, how_to_end, speaks_our_version},
};

/// How often a link that nobody looks at takes what came. The server makes no frame before the last
/// one was taken, so this is all that a busy program costs while it's hidden, and its title, what
/// it copies and its end are never later than this.
const NAP: Duration = Duration::from_secs(1);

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
    pace: Arc<Pace>,
    thread: Option<JoinHandle<()>>,
}

/// Whether the thread that reads may take its time.
#[derive(Default)]
struct Pace {
    slow: Mutex<bool>,
    changed: Condvar,
}

impl Pace {
    fn set(&self, slow: bool) {
        *self.slow.lock().unwrap_or_else(PoisonError::into_inner) = slow;
        self.changed.notify_all();
    }

    /// Returns at once if there's no time for a nap, or as soon as there isn't.
    fn nap(&self) {
        let slow = self.slow.lock().unwrap_or_else(PoisonError::into_inner);
        drop(self.changed.wait_timeout_while(slow, NAP, |slow| *slow));
    }
}

impl Link {
    /// Shows a session. `tell` runs on a thread of its own.
    pub fn open(session: Session, attach: &Request, tell: impl Fn(News) + Send + 'static) -> Outcome<Self> {
        let Session { stream, claim, place, .. } = session;
        let mut link = Self { stream, frame: Arc::default(), pace: Arc::default(), thread: None };
        link.send(attach);
        let (stream, frame, pace) = (link.stream.try_clone()?, Arc::clone(&link.frame), Arc::clone(&link.pace));
        let thread = thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(stream, &claim, &frame, &pace, &tell).map_err(|error| explain(&error, &place));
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

    /// Whether someone looks at what it brings.
    pub fn show(&self, shows: bool) {
        self.pace.set(!shows);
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
        self.pace.set(false);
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
fn follow(
    mut stream: UnixStream,
    claim: &Claim,
    frame: &Mutex<Frame>,
    pace: &Pace,
    tell: &impl Fn(News),
) -> io::Result<()> {
    let mut inbox = Inbox::default();
    let mut fed = false;
    loop {
        match inbox.take()? {
            Some(Reply::Update(update)) => {
                claim.hold(); // ours as soon as the window that had it leaves
                frame.lock().unwrap_or_else(PoisonError::into_inner).apply(update);
                tell(News::NewFrame);
                fed = true;
            }
            Some(Reply::Clipboard(text)) => tell(News::Copied(text)),
            Some(Reply::Link(link)) => tell(News::Found(link)),
            Some(Reply::Refused(reason)) => return Err(io::Error::other(reason)),
            None => {
                // Not in the middle of a frame, which may come in many pieces.
                if mem::take(&mut fed) {
                    pace.nap();
                }
                if !inbox.fill(&mut stream)? {
                    return Ok(());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process, sync::mpsc, time::Instant};

    use sofya_wire::{Update, VERSION};

    use super::*;
    use crate::note::Note;

    #[test]
    fn a_link_that_nobody_looks_at_takes_its_time() {
        const SOON: Duration = Duration::from_millis(300);
        let directory = env::temp_dir().join(format!("sofya-pace-{}", process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        let claim = Claim::new(&place).unwrap();
        let (stream, mut server) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        let session = Session { name: "main".into(), stream, claim, place, note: Note::default() };
        let link = Link::open(session, &Request::Copy, move |news| tell.send(news).unwrap_or_default()).unwrap();
        let mut frame = vec![];
        pack(&Reply::Update(Update::default()), &mut frame).unwrap();
        for _ in 0..3 {
            server.write_all(&frame).unwrap();
            assert_eq!(told.recv_timeout(SOON), Ok(News::NewFrame), "each as it comes");
        }
        link.show(false);
        server.write_all(&frame).unwrap();
        told.recv_timeout(SOON).unwrap_or(News::NewFrame); // it was already waiting for this one, or not
        server.write_all(&frame).unwrap();
        assert!(told.recv_timeout(SOON).is_err(), "that one can wait");
        link.show(true);
        assert_eq!(told.recv_timeout(SOON), Ok(News::NewFrame));
        link.show(false);
        server.write_all(&frame).unwrap();
        told.recv_timeout(SOON).unwrap_or(News::NewFrame);
        let start = Instant::now();
        drop(link);
        assert!(start.elapsed() < SOON, "it doesn't finish its nap first");
        fs::remove_dir_all(&directory).unwrap();
    }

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
