//! The window's end of the socket.

use std::{
    io, mem,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
    time::Duration,
};

use sofya_wire::{Frame, Inbox, Notice, Place, Reply, Request, Size, VERSIONS, pack};

use crate::{
    Outcome,
    sessions::{Claim, Session, how_to_end, version},
    settings,
    writer::Writer,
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
    /// What the server speaks.
    version: u32,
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
        let Session { stream, claim, place, .. } = session;
        // With none in common, the server says so itself.
        let version = version(&place).unwrap_or(*VERSIONS.end());
        let writer = Writer::new(stream.try_clone()?)?;
        let mut link = Self { stream, writer, version, frame: Arc::default(), pace: Arc::default(), thread: None };
        link.attach(size);
        let (stream, frame, pace) = (link.stream.try_clone()?, Arc::clone(&link.frame), Arc::clone(&link.pace));
        let thread = thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(stream, &claim, &frame, &pace, &tell).map_err(|error| explain(&error, &place));
            tell(News::Over(news));
        })?;
        link.thread = Some(thread);
        Ok(link)
    }

    /// The first request, and again when the theme changes: servers of any version take it for that too.
    /// It ends a search.
    pub fn attach(&self, size: Size) {
        let colors = Box::new(settings::now().theme.colors.clone());
        self.send(&Request::Attach { version: self.version, size, colors });
    }

    /// What an older server doesn't know is left out: it would hang up, and leave its shell with no
    /// window that shows it.
    pub fn send(&self, request: &Request) {
        if request.since() > self.version {
            return;
        }
        let mut message = vec![];
        if let Err(error) = pack(request, &mut message) {
            return eprintln!("a request was lost: {error}");
        }
        self.writer.write(message);
    }

    /// Whether the server can look for something: one from before can't.
    pub const fn searches(&self) -> bool {
        Request::Selected.since() <= self.version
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
    /// window may take the session. The server hears that this one left when all that it said has.
    fn drop(&mut self) {
        // A server that wakes up much later must not do what nobody waits for any more.
        let end = if self.writer.close() { Shutdown::Read } else { Shutdown::Both };
        let _ = self.stream.shutdown(end); // it fails when the server is gone
        self.pace.set(false);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // it fails if that one panicked, and its claim is gone all the same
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
    claim: &Claim,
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
            Some(reply @ (Reply::Update(_) | Reply::Screen(..) | Reply::Searched(..) | Reply::Whole(..))) => {
                held = held || claim.hold(); // ours as soon as the window that had it leaves
                show(reply, &mut frame.lock().unwrap_or_else(PoisonError::into_inner));
                tell(News::NewFrame);
                fed = true;
            }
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

fn show(reply: Reply, frame: &mut Frame) {
    match reply {
        Reply::Update(update) => frame.apply(update),
        Reply::Screen(update, extras) => frame.show(update, extras),
        Reply::Searched(update, extras, matches) => frame.show_matches(update, extras, matches),
        Reply::Whole(update, extras, matches, rest) => frame.show_whole(update, extras, matches, rest),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io::Write, process, sync::mpsc, time::Instant};

    use sofya_wire::{Cursor, Extras, Shape, Update};

    use super::*;
    use crate::note::Note;

    const SIZE: Size = Size { cols: 80, rows: 24, cell: [10, 20] };

    /// How a link attached to a server that wrote this down, and what it sent when it was asked to
    /// clear the screen.
    fn attached_to(said: &str) -> (u32, Option<Request>) {
        let directory = env::temp_dir().join(format!("sofya-speaks-{}-{}", process::id(), said.len()));
        let place = Place::inside(&directory, "main").unwrap();
        fs::write(&place.lock, said).unwrap();
        let claim = Claim::new(&place).unwrap();
        let (stream, mut server) = UnixStream::pair().unwrap();
        let session = Session { name: "main".into(), stream, claim, place, note: Note::default() };
        Link::open(session, SIZE, |_| ()).unwrap().send(&Request::Clear);
        fs::remove_dir_all(&directory).unwrap();
        let mut inbox = Inbox::default();
        while inbox.fill(&mut server).unwrap() {}
        let Some(Request::Attach { version, .. }) = inbox.take().unwrap() else { panic!("it attaches first") };
        (version, inbox.take().unwrap())
    }

    #[test]
    fn each_server_is_spoken_to_in_its_own_version() {
        assert_eq!(attached_to("123 2"), (2, None), "it would hang up on what it doesn't know");
        assert_eq!(attached_to("123 2 3"), (3, Some(Request::Clear)));
        assert_eq!(attached_to("123 2 900"), (*VERSIONS.end(), Some(Request::Clear)), "it still knows us");
    }

    /// A link in a folder of its own, the server's end, and a lot to say.
    fn stuck(name: &str) -> (Link, UnixStream, Place, Vec<Request>) {
        let directory = env::temp_dir().join(format!("sofya-{name}-{}", process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        let claim = Claim::new(&place).unwrap();
        let (stream, server) = UnixStream::pair().unwrap();
        let session = Session { name: "main".into(), stream, claim, place: place.clone(), note: Note::default() };
        let mut said: Vec<_> = (0..5000).map(|number| Request::Text(number.to_string())).collect();
        said.insert(2500, Request::Paste("a large one ".repeat(100_000)));
        (Link::open(session, SIZE, |_| ()).unwrap(), server, place, said)
    }

    /// What came to the server after the first message, until it's so many or the link ends.
    fn heard(server: &mut UnixStream, most: usize) -> Vec<Request> {
        let (mut inbox, mut heard) = (Inbox::default(), vec![]);
        while heard.len() <= most && inbox.fill(server).unwrap() {
            heard.extend(std::iter::from_fn(|| inbox.take::<Request>().unwrap()));
        }
        assert!(matches!(heard.remove(0), Request::Attach { .. }));
        heard
    }

    #[test]
    fn a_slow_server_misses_nothing() {
        let (link, mut server, place, said) = stuck("slow");
        for request in &said {
            link.send(request);
        }
        thread::sleep(Duration::from_millis(200));
        let heard = heard(&mut server, said.len());
        assert!(heard == said, "{} of {}", heard.len(), said.len());
        drop(link);
        fs::remove_dir_all(place.socket.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_server_that_stops_reading_holds_nobody_and_never_does_the_rest() {
        let (link, mut server, place, said) = stuck("stuck");
        let started = Instant::now();
        for request in &said {
            link.send(request);
        }
        drop(link);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        assert!(Claim::new(&place).unwrap().hold(), "another window may have it");
        let heard = heard(&mut server, said.len());
        assert!(heard.len() < 2500 && said.starts_with(&heard), "{} of {}", heard.len(), said.len());
        fs::remove_dir_all(place.socket.parent().unwrap()).unwrap();
    }

    #[test]
    fn without_extras_the_caret_is_where_the_cursor_shows() {
        let cursor = Cursor { col: 3, row: 1, shape: Shape::Block, blinking: false, color: [0; 3] };
        let mut frame = Frame::default();
        show(Reply::Update(Update { cursor: Some(cursor), ..Update::default() }), &mut frame);
        assert_eq!(frame.extras.caret, Some([3, 1]));
        show(Reply::Update(Update::default()), &mut frame);
        assert_eq!(frame.extras.caret, None);
        show(Reply::Screen(Update::default(), Extras { caret: Some([7, 0]), ..Extras::default() }), &mut frame);
        assert_eq!((frame.cursor, frame.extras.caret), (None, Some([7, 0])));
    }

    #[test]
    fn a_link_that_nobody_looks_at_takes_its_time() {
        const SOON: Duration = Duration::from_millis(300);
        let directory = env::temp_dir().join(format!("sofya-pace-{}", process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        let claim = Claim::new(&place).unwrap();
        let (stream, mut server) = UnixStream::pair().unwrap();
        let (tell, told) = mpsc::channel();
        let session = Session { name: "main".into(), stream, claim, place, note: Note::default() };
        let link = Link::open(session, SIZE, move |news| tell.send(news).unwrap_or_default()).unwrap();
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
        fs::write(&place.lock, "123 2").unwrap();
        assert_eq!(explain(&error, &place), "vim didn't start");
        fs::write(&place.lock, format!("123 {}", VERSIONS.end() + 1)).unwrap();
        assert!(explain(&error, &place).ends_with("kill 123"));
        fs::remove_dir_all(&directory).unwrap();
    }
}
