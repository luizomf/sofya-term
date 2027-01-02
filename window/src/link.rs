//! A window's connection to a server.

use std::{
    ffi::OsString,
    io,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
};

use sofya_wire::{Frame, Inbox, Notice, PATHS, Reply, Request, Size, Status, pack};

use crate::{
    Outcome,
    ahead::{Ahead, Move},
    settings,
    writer::Writer,
};

/// The last frame. It outlives the link, so that it still shows until there's a newer one.
pub type Shared = Arc<Mutex<Frame>>;

pub fn look(frame: &Shared) -> MutexGuard<'_, Frame> {
    frame.lock().unwrap_or_else(PoisonError::into_inner)
}

fn lock(ahead: &Mutex<Ahead>) -> MutexGuard<'_, Ahead> {
    ahead.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why there's no output of the last command to copy.
pub const OLDER: &str = "this window is from an older Sofya, until sofya respawn-window";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    NewFrame,
    Status(Box<Status>),
    /// Whether a program has the alternate screen. A server from before version 2 never tells.
    Alternate(bool),
    /// Whether an agent has it itself, and not a tmux where it runs. A server from before version 8 never tells.
    Direct(bool),
    Taken,
    Copied(String),
    /// The output of the last command and whether its beginning is missing, or why there's none.
    Output(Result<(String, bool), String>),
    /// A paste that its user has to agree to.
    Risky(String),
    /// A paste that its user agreed to, on a system where the question doesn't block the app.
    Allowed(String),
    Bell,
    Notice(Notice),
    /// The selected text, to search for it.
    Selected(String),
    /// The link at the place that was asked about.
    Found(Option<sofya_wire::Link>),
    /// A `sofya` at the end of the ssh in front, if there's one, wants this window to show its machine: see
    /// `Reply::Asks`.
    Asks {
        token: String,
        ssh: Option<Vec<OsString>>,
    },
    /// The connection to the server's machine was lost, and the server may go on. Has what ssh said, if anything.
    Cut(String),
    /// The server is gone, or refused this link and said why.
    Over(Result<(), String>),
}

/// A connection to a server. It hears how the shell is, and gets frames while it's attached.
pub struct Link {
    /// Shared by both threads, since each copy would need a file and an app may have a hundred links.
    stream: Arc<UnixStream>,
    writer: Writer,
    /// What the window shows before the server answers. Whoever needs the frame too takes this one first.
    ahead: Arc<Mutex<Ahead>>,
    frame: Shared,
    pub version: u32,
}

impl Link {
    /// `tell` runs on a thread of its own.
    pub fn open(
        stream: UnixStream,
        version: u32,
        frame: &Shared,
        tell: impl Fn(News) + Send + 'static,
    ) -> Outcome<Self> {
        let stream = Arc::new(stream);
        let writer = Writer::new(Arc::clone(&stream))?;
        let link = Self { stream, writer, ahead: Arc::default(), frame: Arc::clone(frame), version };
        link.send(&Request::Hello(version));
        link.send(&Request::Watch);
        let (stream, frame, ahead) = (Arc::clone(&link.stream), Arc::clone(frame), Arc::clone(&link.ahead));
        thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(&stream, version, &frame, &ahead, &tell).map_err(|error| error.to_string());
            tell(News::Over(news));
        })?;
        Ok(link)
    }

    /// Shows the shell here, or tells the server a new theme. This ends a search.
    pub fn attach(&self, size: Size) {
        let colors = Box::new(settings::now().theme.colors.clone());
        self.send(&Request::Attach { size, colors });
    }

    /// Whether the frame already shows what this leads to.
    pub fn send(&self, request: &Request) -> bool {
        let older = match request {
            Request::FindAny(at) if self.version < PATHS => Some(Request::Find(*at)),
            _ => None,
        };
        let mut message = vec![];
        match pack(older.as_ref().unwrap_or(request), &mut message) {
            Ok(()) => self.writer.write(message),
            Err(error) => {
                eprintln!("a request was lost: {error}");
                return false;
            }
        }
        // Whoever sends anything else may have the frame.
        Move::of(request).is_some_and(|to| {
            let mut ahead = lock(&self.ahead);
            ahead.note(to) && ahead.aim(&mut look(&self.frame))
        })
    }
}

impl Drop for Link {
    /// Hangs up once all has been sent. Nobody waits for the thread that reads: about once in two thousand times macOS
    /// doesn't wake it, if something arrives at that moment. It then ends when the server hangs up, and what it tells
    /// until then is ignored.
    fn drop(&mut self) {
        self.writer.close();
        let _ = self.stream.shutdown(Shutdown::Read); // it fails when the server is gone
    }
}

/// Reads until either side hangs up.
/// What a server of this version answers about the mouse, without the files of one from before `PATHS`. That one gives
/// what a program wrote as it is: the file may be of another machine.
pub fn trusted(link: Option<sofya_wire::Link>, version: u32) -> Option<sofya_wire::Link> {
    link.filter(|link| version >= PATHS || !link.address.starts_with("file:"))
}

fn follow(
    stream: &UnixStream,
    version: u32,
    frame: &Shared,
    ahead: &Mutex<Ahead>,
    tell: &impl Fn(News),
) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Pixels { picture, size, pixels }) => look(frame).collect(picture, size, &pixels),
            Some(Reply::Scrolled(scrolled)) => lock(ahead).expect_scrolled(scrolled),
            Some(Reply::Stands(stand)) => lock(ahead).expect(stand),
            Some(Reply::Screen(screen)) => {
                let mut ahead = lock(ahead);
                ahead.take_screen(*screen, &mut look(frame));
                drop(ahead);
                tell(News::NewFrame);
            }
            Some(Reply::Rows(rows)) => {
                let mut ahead = lock(ahead);
                let shows_more = ahead.take_rows(*rows, &mut look(frame));
                drop(ahead);
                if shows_more {
                    tell(News::NewFrame);
                }
            }
            Some(Reply::Taken) => tell(News::Taken),
            Some(Reply::Status(status)) => tell(News::Status(status)),
            Some(Reply::Alternate(alternate)) => tell(News::Alternate(alternate)),
            Some(Reply::Direct(direct)) => tell(News::Direct(direct)),
            Some(Reply::Clipboard(text)) => tell(News::Copied(text)),
            Some(Reply::Selected(text)) => tell(News::Selected(text)),
            Some(Reply::Captured { text, is_cut }) => tell(News::Output(Ok((text, is_cut)))),
            Some(Reply::Failed(why)) => tell(News::Output(Err(why))), // nothing else that a link asks for can fail
            Some(Reply::Risky(text)) => tell(News::Risky(text)),
            Some(Reply::Bell) => tell(News::Bell),
            Some(Reply::Notice(notice)) => tell(News::Notice(notice)),
            Some(Reply::Link(link)) => tell(News::Found(trusted(link, version))),
            Some(Reply::Asks { token, ssh }) => tell(News::Asks { token, ssh }),
            Some(Reply::Refused(reason)) => return Err(io::Error::other(reason)),
            None if !inbox.fill(&mut &*stream)? => return Ok(()),
            // The answers to requests that only commands make.
            None
            | Some(
                Reply::Typed(_)
                | Reply::Held
                | Reply::Waited { .. }
                | Reply::Details(_)
                | Reply::Reported { .. }
                | Reply::Doing(_)
                | Reply::Past(_)
                | Reply::Touched(_),
            ) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io::{Read, Write},
        sync::mpsc,
        time::{Duration, Instant},
    };

    use super::*;

    /// A link, the server's end of it, and a lot to say.
    fn stuck() -> (Link, UnixStream, Vec<Request>) {
        let (stream, server) = sofya_kernel::pair().unwrap();
        let mut said: Vec<_> = (0..5000).map(|number| Request::Text(number.to_string())).collect();
        said.insert(2500, Request::Paste("a large one ".repeat(100_000)));
        (Link::open(stream, 1, &Shared::default(), |_| ()).unwrap(), server, said)
    }

    /// What the server gets after the link's first message, up to `most` requests.
    fn heard(server: &mut UnixStream, most: usize) -> Vec<Request> {
        let (mut inbox, mut heard) = (Inbox::default(), vec![]);
        while heard.len() < most + 2 && inbox.fill(server).unwrap() {
            heard.extend(std::iter::from_fn(|| inbox.take::<Request>().unwrap()));
        }
        assert_eq!(heard.drain(..2).as_slice(), [Request::Hello(1), Request::Watch]);
        heard
    }

    #[test]
    fn a_server_from_before_is_asked_for_a_site_where_it_knows_no_paths() {
        for (version, asked) in [(PATHS - 1, Request::Find([1, 2])), (PATHS, Request::FindAny([1, 2]))] {
            let (stream, mut server) = sofya_kernel::pair().unwrap();
            let link = Link::open(stream, version, &Shared::default(), |_| ()).unwrap();
            link.send(&Request::FindAny([1, 2]));
            let (mut inbox, mut heard) = (Inbox::default(), vec![]);
            while heard.len() < 3 && inbox.fill(&mut server).unwrap() {
                heard.extend(std::iter::from_fn(|| inbox.take::<Request>().unwrap()));
            }
            assert_eq!(heard[2], asked, "version {version}");
        }
    }

    #[test]
    fn a_file_counts_only_from_a_server_that_looked_for_it() {
        let link = |address: &str| sofya_wire::Link { address: address.into(), start: [0, 0], cells: 1 };
        for (version, address, is_link) in
            [(PATHS - 1, "file://other-machine/a", false), (PATHS - 1, "https://a.b", true), (PATHS, "file:///a", true)]
        {
            let (stream, server) = sofya_kernel::pair().unwrap();
            let (tell, told) = mpsc::channel();
            let _link = Link::open(stream, version, &Shared::default(), move |news| _ = tell.send(news)).unwrap();
            let mut answer = vec![];
            pack(&Reply::Link(Some(link(address))), &mut answer).unwrap();
            (&server).write_all(&answer).unwrap();
            // The window counts the answers, so one comes in any case.
            let Ok(News::Found(found)) = told.recv_timeout(Duration::from_secs(10)) else { panic!("no answer") };
            assert_eq!(found, is_link.then(|| link(address)), "version {version}");
        }
    }

    /// The app would hang too, which happened once in a few thousand times.
    #[test]
    fn a_link_that_goes_while_the_server_speaks_holds_nobody() {
        const LINKS: usize = 5000;
        let (tell, told) = mpsc::channel();
        let opens = move || {
            for _ in 0..LINKS {
                let (stream, mut server) = sofya_kernel::pair().unwrap();
                let tell = tell.clone();
                let link = Link::open(stream, 1, &Shared::default(), move |news| drop(tell.send(news))).unwrap();
                let answers = thread::spawn(move || {
                    let mut bell = vec![];
                    pack(&Reply::Bell, &mut bell).unwrap();
                    while server.read(&mut [0; 64]).is_ok_and(|read| read > 0) {
                        let _ = server.write_all(&bell);
                    }
                });
                drop(link);
                answers.join().unwrap();
            }
        };
        thread::spawn(opens);
        let mut over = 0;
        while over < LINKS {
            let news = told.recv_timeout(Duration::from_secs(5));
            over += usize::from(matches!(news.unwrap_or_else(|_| panic!("it hangs after {over}")), News::Over(_)));
        }
    }

    #[test]
    fn a_busy_server_misses_nothing_though_the_tab_closed() {
        let (link, mut server, said) = stuck();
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
        let (link, mut server, said) = stuck();
        let started = Instant::now();
        for request in &said {
            link.send(request);
        }
        drop(link);
        assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
        thread::sleep(Duration::from_secs(3));
        let heard = heard(&mut server, said.len());
        assert!(heard.len() < 2500 && said.starts_with(&heard), "{} of {}", heard.len(), said.len());
    }
}
