//! The window's end of the socket.

use std::{
    ffi::OsString,
    io,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
};

use sofya_wire::{Frame, Inbox, Notice, Reply, Request, Size, Status, pack};

use crate::{Outcome, settings, writer::Writer};

/// What came last, which stays when the link goes: whoever shows it again sees that until there's something new.
pub type Shared = Arc<Mutex<Frame>>;

pub fn look(frame: &Shared) -> MutexGuard<'_, Frame> {
    frame.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why what the last command printed can't be told.
pub const OLDER: &str = "this window is from an older Sofya, until sofya respawn-window";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    NewFrame,
    /// How the shell is by now.
    Status(Box<Status>),
    /// Whether a program has the alternate screen. A server from before version 2 never tells.
    Alternate(bool),
    /// Another window shows it.
    Taken,
    /// Text for the clipboard.
    Copied(String),
    /// What the last command printed, and whether its beginning is lost, or why there's none.
    Output(Result<(String, bool), String>),
    /// Text that waits for its user to say whether to paste it.
    Risky(String),
    /// The same, once they said yes, where the app doesn't stop for the answer.
    Allowed(String),
    Bell,
    /// What a program has to say.
    Notice(Notice),
    /// What's selected, to look for it.
    Selected(String),
    /// What is where the window asked.
    Found(Option<sofya_wire::Link>),
    /// Somebody at the end of the ssh in front, if there's one, wants this window to show their machine: see `Reply::Asks`.
    Asks {
        token: String,
        ssh: Option<Vec<OsString>>,
    },
    /// There's no way any more to the machine of the server, which goes on. What ssh said, if anything.
    Cut(String),
    /// The server is gone, or it said why it wants nothing of this one.
    Over(Result<(), String>),
}

/// A connection to a server that hears how its shell is, and gets frames while it's attached.
pub struct Link {
    /// One file for all of the link: an app may have a hundred of these.
    stream: Arc<UnixStream>,
    writer: Writer,
    /// The one to speak to its server.
    pub version: u32,
}

impl Link {
    /// Speaks `version` to it. `tell` runs on a thread of its own.
    pub fn open(
        stream: UnixStream,
        version: u32,
        frame: &Shared,
        tell: impl Fn(News) + Send + 'static,
    ) -> Outcome<Self> {
        let stream = Arc::new(stream);
        let writer = Writer::new(Arc::clone(&stream))?;
        let link = Self { stream, writer, version };
        link.send(&Request::Hello(version));
        link.send(&Request::Watch);
        let (stream, frame) = (Arc::clone(&link.stream), Arc::clone(frame));
        thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(&stream, &frame, &tell).map_err(|error| error.to_string());
            tell(News::Over(news));
        })?;
        Ok(link)
    }

    /// Shows the shell here, and again when the theme changes. It ends a search.
    pub fn attach(&self, size: Size) {
        let colors = Box::new(settings::now().theme.colors.clone());
        self.send(&Request::Attach { size, colors });
    }

    pub fn send(&self, request: &Request) {
        let mut message = vec![];
        match pack(request, &mut message) {
            Ok(()) => self.writer.write(message),
            Err(error) => eprintln!("a request was lost: {error}"),
        }
    }
}

impl Drop for Link {
    /// The server hears that this one left when all that it said has. Nobody waits for the thread that reads:
    /// about once in two thousand times macOS doesn't wake it, if something comes from the server at that
    /// moment. Then it ends when the server hangs up too, and what it tells until then is of no link.
    fn drop(&mut self) {
        self.writer.close();
        let _ = self.stream.shutdown(Shutdown::Read); // it fails when the server is gone
    }
}

/// Until either side hangs up.
fn follow(stream: &UnixStream, frame: &Shared, tell: &impl Fn(News)) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Pixels { picture, size, pixels }) => look(frame).collect(picture, size, &pixels),
            Some(Reply::Scrolled(scrolled)) => look(frame).scrolled = scrolled,
            Some(Reply::Screen(screen)) => {
                look(frame).apply(*screen);
                tell(News::NewFrame);
            }
            Some(Reply::Taken) => tell(News::Taken),
            Some(Reply::Status(status)) => tell(News::Status(status)),
            Some(Reply::Alternate(alternate)) => tell(News::Alternate(alternate)),
            Some(Reply::Clipboard(text)) => tell(News::Copied(text)),
            Some(Reply::Selected(text)) => tell(News::Selected(text)),
            Some(Reply::Captured { text, is_cut }) => tell(News::Output(Ok((text, is_cut)))),
            Some(Reply::Failed(why)) => tell(News::Output(Err(why))), // this asks for nothing else that does
            Some(Reply::Risky(text)) => tell(News::Risky(text)),
            Some(Reply::Bell) => tell(News::Bell),
            Some(Reply::Notice(notice)) => tell(News::Notice(notice)),
            Some(Reply::Link(link)) => tell(News::Found(link)),
            Some(Reply::Asks { token, ssh }) => tell(News::Asks { token, ssh }),
            Some(Reply::Refused(reason)) => return Err(io::Error::other(reason)),
            None if !inbox.fill(&mut &*stream)? => return Ok(()),
            // Those are for the commands, which ask for them.
            None
            | Some(
                Reply::Typed(_)
                | Reply::Held
                | Reply::Waited { .. }
                | Reply::Details(_)
                | Reply::Reported { .. }
                | Reply::Doing(_)
                | Reply::Past(_),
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

    /// A link, the server's end, and a lot to say.
    fn stuck() -> (Link, UnixStream, Vec<Request>) {
        let (stream, server) = sofya_kernel::pair().unwrap();
        let mut said: Vec<_> = (0..5000).map(|number| Request::Text(number.to_string())).collect();
        said.insert(2500, Request::Paste("a large one ".repeat(100_000)));
        (Link::open(stream, 1, &Shared::default(), |_| ()).unwrap(), server, said)
    }

    /// What came to the server after the link said who it is, until it's so many or the link ends.
    fn heard(server: &mut UnixStream, most: usize) -> Vec<Request> {
        let (mut inbox, mut heard) = (Inbox::default(), vec![]);
        while heard.len() < most + 2 && inbox.fill(server).unwrap() {
            heard.extend(std::iter::from_fn(|| inbox.take::<Request>().unwrap()));
        }
        assert_eq!(heard.drain(..2).as_slice(), [Request::Hello(1), Request::Watch]);
        heard
    }

    /// The app would hang with it, and once in a few thousand it did.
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
