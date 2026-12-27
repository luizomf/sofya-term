//! The window's end of the socket.

use std::{
    io, mem,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};

use sofya_wire::{Frame, Inbox, Notice, Place, Reply, Request, Size, VERSIONS};

use crate::{
    Outcome,
    sessions::{Session, WindowLock, how_to_end, version},
    settings,
    writer::{Queue, Writer},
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
    /// Text that waits for its user to say whether to paste it.
    Risky(String),
    Bell,
    /// What a program has to say.
    Notice(Notice),
    /// What's selected, to look for it.
    Selected(String),
    /// What is where the window asked.
    Found(Option<sofya_wire::Link>),
    /// The shell ended, another window took over, or the server said why not.
    Over(Result<(), String>),
}

pub struct Link {
    stream: UnixStream,
    writer: Writer,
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
    /// Shows a session in a window with so many cells. `tell` runs on a thread of its own.
    pub fn open(session: Session, size: Size, tell: impl Fn(News) + Send + 'static) -> Outcome<Self> {
        let Session { stream, window_lock, place, .. } = session;
        // With none in common, the server says so itself.
        let version = version(&place).unwrap_or(*VERSIONS.end());
        let writer = Writer::new(stream.try_clone()?)?;
        let mut link = Self { stream, writer, frame: Arc::default(), pace: Arc::default(), thread: None };
        link.send(&Request::Hello(version));
        link.attach(size);
        let queue = link.writer.queue().clone();
        let (stream, frame, pace) = (link.stream.try_clone()?, Arc::clone(&link.frame), Arc::clone(&link.pace));
        let thread = thread::Builder::new().name("link".into()).spawn(move || {
            let news =
                follow(stream, &queue, &window_lock, &frame, &pace, &tell).map_err(|error| explain(&error, &place));
            tell(News::Over(news));
        })?;
        link.thread = Some(thread);
        Ok(link)
    }

    /// Shows the shell here, and again when the theme changes. It ends a search.
    pub fn attach(&self, size: Size) {
        let colors = Box::new(settings::now().theme.colors.clone());
        self.send(&Request::Attach { size, colors });
    }

    pub fn send(&self, request: &Request) {
        self.writer.queue().send(request);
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
    /// The other thread is reading, and holds the lock until it can't. Once this returns, any
    /// window may take the session. The server hears that this one left when all that it said has.
    fn drop(&mut self) {
        self.writer.close();
        let _ = self.stream.shutdown(Shutdown::Read); // it fails when the server is gone
        self.pace.set(false);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // it fails if that one panicked, and its lock is gone all the same
        }
    }
}

/// A server of another version goes on, out of reach.
fn explain(error: &io::Error, place: &Place) -> String {
    if version(place).is_some() {
        return error.to_string();
    }
    format!("{error}. To end it, and what runs in it: {}", how_to_end(place))
}

/// Until either side hangs up.
fn follow(
    mut stream: UnixStream,
    queue: &Queue,
    window_lock: &WindowLock,
    frame: &Mutex<Frame>,
    pace: &Pace,
    tell: &impl Fn(News),
) -> io::Result<()> {
    let mut inbox = Inbox::default();
    let (mut fed, mut held) = (false, false);
    loop {
        match inbox.take()? {
            Some(Reply::Pixels { picture, size, pixels }) => {
                frame.lock().unwrap_or_else(PoisonError::into_inner).collect(picture, size, &pixels);
            }
            Some(Reply::Screen(screen)) => {
                held = held || window_lock.hold(); // ours as soon as the window that had it leaves
                frame.lock().unwrap_or_else(PoisonError::into_inner).apply(*screen);
                tell(News::NewFrame);
                queue.send(&Request::Seen); // last, since nobody waits for it
                fed = true;
            }
            Some(Reply::Taken) => return Ok(()),
            Some(Reply::Status(_)) => {}
            Some(Reply::Clipboard(text)) => tell(News::Copied(text)),
            Some(Reply::Selected(text)) => tell(News::Selected(text)),
            Some(Reply::Risky(text)) => tell(News::Risky(text)),
            Some(Reply::Bell) => tell(News::Bell),
            Some(Reply::Notice(notice)) => tell(News::Notice(notice)),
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
    use std::{fs, io::Write, sync::mpsc, time::Instant};

    use sofya_wire::pack;

    use super::*;
    use crate::{folder::Folder, note::Note};

    const SIZE: Size = Size { cols: 80, rows: 24, cell: [10, 20] };

    /// What a link says to a server that wrote this down.
    fn greets(said: &str) -> Option<Request> {
        let directory = Folder::new();
        let place = Place::inside(&directory, "main").unwrap();
        fs::write(&place.lock, said).unwrap();
        let window_lock = WindowLock::new(&place).unwrap();
        let (stream, mut server) = UnixStream::pair().unwrap();
        let session = Session { name: "main".into(), stream, window_lock, place, note: Note::default() };
        drop(Link::open(session, SIZE, |_| ()).unwrap());
        let mut inbox = Inbox::default();
        while inbox.fill(&mut server).unwrap() {}
        inbox.take().unwrap()
    }

    #[test]
    fn each_server_is_spoken_to_in_its_own_version() {
        assert_eq!(greets("123 1 1"), Some(Request::Hello(1)));
        assert_eq!(greets("123 1 900"), Some(Request::Hello(*VERSIONS.end())), "it still knows us");
    }

    /// A link in a folder of its own, the server's end, and a lot to say.
    fn stuck() -> (Folder, Link, UnixStream, Place, Vec<Request>) {
        let folder = Folder::new();
        let place = Place::inside(&folder, "main").unwrap();
        let window_lock = WindowLock::new(&place).unwrap();
        let (stream, server) = UnixStream::pair().unwrap();
        let session = Session { name: "main".into(), stream, window_lock, place: place.clone(), note: Note::default() };
        let mut said: Vec<_> = (0..5000).map(|number| Request::Text(number.to_string())).collect();
        said.insert(2500, Request::Paste("a large one ".repeat(100_000)));
        (folder, Link::open(session, SIZE, |_| ()).unwrap(), server, place, said)
    }

    /// What came to the server after the link said who it is, until it's so many or the link ends.
    fn heard(server: &mut UnixStream, most: usize) -> Vec<Request> {
        let (mut inbox, mut heard) = (Inbox::default(), vec![]);
        while heard.len() < most + 2 && inbox.fill(server).unwrap() {
            heard.extend(std::iter::from_fn(|| inbox.take::<Request>().unwrap()));
        }
        assert!(matches!(heard.drain(..2).as_slice(), [Request::Hello(_), Request::Attach { .. }]));
        heard
    }

    #[test]
    fn a_busy_server_misses_nothing_though_the_tab_closed() {
        let (_folder, link, mut server, _, said) = stuck();
        for request in &said {
            link.send(request);
        }
        drop(link);
        thread::sleep(Duration::from_millis(400));
        let heard = heard(&mut server, said.len());
        assert!(heard == said, "{} of {}", heard.len(), said.len());
    }

    #[test]
    fn a_server_that_stops_reading_holds_nobody_and_never_does_the_rest() {
        let (_folder, link, mut server, place, said) = stuck();
        let started = Instant::now();
        for request in &said {
            link.send(request);
        }
        drop(link);
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        assert!(WindowLock::new(&place).unwrap().hold(), "another window may have it");
        thread::sleep(Duration::from_secs(3));
        let heard = heard(&mut server, said.len());
        assert!(heard.len() < 2500 && said.starts_with(&heard), "{} of {}", heard.len(), said.len());
    }

    #[test]
    fn a_link_that_nobody_looks_at_takes_its_time() {
        const SOON: Duration = Duration::from_millis(300);
        let directory = Folder::new();
        let place = Place::inside(&directory, "main").unwrap();
        let window_lock = WindowLock::new(&place).unwrap();
        let (stream, mut server) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        let session = Session { name: "main".into(), stream, window_lock, place, note: Note::default() };
        let link = Link::open(session, SIZE, move |news| tell.send(news).unwrap_or_default()).unwrap();
        let mut frame = vec![];
        pack(&Reply::Screen(Box::default()), &mut frame).unwrap();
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
    }

    #[test]
    fn only_a_server_out_of_reach_has_to_be_ended_by_hand() {
        let directory = Folder::new();
        let place = Place::inside(&directory, "main").unwrap();
        let error = io::Error::other("vim didn't start");
        fs::write(&place.lock, "123 1 1").unwrap();
        assert_eq!(explain(&error, &place), "vim didn't start");
        fs::write(&place.lock, format!("123 {}", VERSIONS.end() + 1)).unwrap();
        assert!(explain(&error, &place).ends_with("kill 123"));
    }
}
