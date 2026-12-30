//! A client of the server: a window, or something that hasn't said what it is yet.

use std::{
    collections::{HashSet, VecDeque},
    io::{self, ErrorKind, Write},
    os::unix::net::UnixStream,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use rustix::{event::PollFlags, net::sockopt::set_socket_send_buffer_size, process::Pid};
use sofya_wire::{
    ALTERNATE, COMMANDS, DOING, Details, Doing, Inbox, PAST, Past, REPORTED, Reply, Request, SCROLLED, Screen,
    Scrolled, Status, Typing, UNSEEN, Until, VERSIONS, pack,
};

/// Of a picture, in bytes: a message is moved as it's written, and a small one costs little.
const PIECE: usize = 1 << 16;
/// For a whole screen at once, in bytes. macOS gives a socket 8 KB, and each time that it fills up, this
/// side and the window wake once more.
const ROOM: usize = 1 << 18;

/// What a client asked for that takes its time. What it asks next is heard after that.
#[derive(Debug)]
pub enum Errand {
    /// To type this, since then.
    Type(Box<Typing>, Instant),
    /// It's on its way to the program.
    Typing,
    /// To wait for this, and not to look for it before then.
    Wait(Until, Instant),
}

/// A connection to the server's socket, with what came and what has yet to leave.
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Client {
    /// No other has it, nor had.
    pub id: u64,
    pub stream: UnixStream,
    inbox: Inbox,
    /// Messages on their way, each forgotten as it leaves.
    outbox: VecDeque<Vec<u8>>,
    /// Since when it shows the screen.
    pub attached: Option<Instant>,
    /// It has to be shown every line, and not only those that change.
    pub fresh: bool,
    /// It hears how the shell is.
    pub watches: bool,
    /// The last that it heard of that.
    status: Option<(Status, Option<Pid>)>,
    pub errand: Option<Errand>,
    /// The turn that it waits for.
    pub asked: Option<u64>,
    /// It may have asked for something else during its errand.
    pub is_back: bool,
    /// Heard before there was a shell to do it.
    early: Option<Request>,
    /// It hears the details.
    pub follows: bool,
    /// The last that it heard of those, and whether a program there reports, if it hears that.
    details: Option<(Details, bool)>,
    doing: Option<Doing>,
    past: Option<Past>,
    /// The same, of where the screen is.
    scrolled: Scrolled,
    /// The last that it heard of the alternate screen.
    alternate: Option<bool>,
    /// The version that it speaks, once it said so.
    version: Option<u32>,
    /// The screens on their way to it, if it says when it took one.
    unseen: Option<u32>,
    /// The pictures that it has: those of its last frame.
    pictures: HashSet<u64>,
}

impl Client {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        stream.set_nonblocking(true)?;
        let _ = set_socket_send_buffer_size(&stream, ROOM); // or it's only slower
        Ok(Self {
            id: LAST.fetch_add(1, Ordering::Relaxed),
            stream,
            inbox: Inbox::default(),
            outbox: VecDeque::new(),
            attached: None,
            fresh: true,
            watches: false,
            status: None,
            errand: None,
            asked: None,
            is_back: false,
            early: None,
            follows: false,
            details: None,
            doing: None,
            past: None,
            scrolled: Scrolled::default(),
            alternate: None,
            version: None,
            unseen: None,
            pictures: HashSet::new(),
        })
    }

    pub fn waiting_for(&self) -> PollFlags {
        if self.outbox.is_empty() { PollFlags::IN } else { PollFlags::IN | PollFlags::OUT }
    }

    /// A slow window gets the newest frame next, not each one it missed.
    pub fn ready(&self) -> bool {
        self.attached.is_some() && self.outbox.is_empty() && self.unseen.is_none_or(|unseen| unseen < UNSEEN)
    }

    /// Takes in what it sent. An error when it left.
    pub fn listen(&mut self) -> io::Result<()> {
        match self.inbox.fill(&mut self.stream) {
            Ok(true) => Ok(()),
            Ok(false) => Err(ErrorKind::UnexpectedEof.into()),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// What it asked next, if anything. An error when it makes no sense to this version.
    pub fn request(&mut self) -> io::Result<Option<Request>> {
        if self.errand.is_some() {
            return Ok(None);
        }
        if let Some(request) = self.early.take() {
            return Ok(Some(request));
        }
        loop {
            match self.inbox.take()? {
                Some(Request::Hello(version)) if VERSIONS.contains(&version) => self.version = Some(version),
                Some(Request::Hello(version)) => {
                    let (oldest, newest) = VERSIONS.into_inner();
                    let reason = format!("this server speaks versions {oldest} to {newest}, and the window {version}");
                    self.tell(&Reply::Refused(reason.clone()))?;
                    return Err(io::Error::new(ErrorKind::InvalidData, reason));
                }
                Some(_) if self.version.is_none() => {
                    return Err(io::Error::new(ErrorKind::InvalidData, "it didn't say which version it speaks"));
                }
                Some(Request::Seen) => self.unseen = Some(self.unseen.unwrap_or(0).saturating_sub(1)),
                Some(Request::Watch) => self.watches = true,
                request => return Ok(request),
            }
        }
    }

    /// Whether it may be a window about to show the shell: it has asked for nothing else, nor only to hear of it.
    pub const fn may_attach(&self) -> bool {
        !self.watches && self.early.is_none()
    }

    /// Keeps it for whoever asks next.
    pub fn put_back(&mut self, request: Request) {
        self.early = Some(request);
        self.is_back = true;
    }

    /// Its errand is over, and it hears how it went.
    pub fn answer(&mut self, reply: &Reply) {
        (self.errand, self.is_back) = (None, true);
        let _ = self.tell(reply); // if it's gone, the next `poll` says so
    }

    pub fn has(&self, picture: u64) -> bool {
        self.pictures.contains(&picture)
    }

    /// Sends one that the next frame shows, in pieces: the ones that have left take no memory here.
    pub fn give(&mut self, picture: u64, size: [u32; 2], pixels: &[u8]) -> io::Result<()> {
        for piece in pixels.chunks(PIECE) {
            self.tell(&Reply::Pixels { picture, size, pixels: piece.into() })?;
        }
        self.pictures.insert(picture);
        Ok(())
    }

    pub fn show(&mut self, screen: Screen) -> io::Result<()> {
        self.pictures = screen.placements.iter().map(|placement| placement.picture).collect();
        self.unseen = self.unseen.map(|unseen| unseen + 1);
        self.tell(&Reply::Screen(Box::new(screen)))
    }

    /// How the shell is, unless it knows. One that doesn't listen hears later how it is by then.
    /// It asks the kernel what the process in `front` was given, so it hears of another one too.
    pub fn inform(&mut self, status: &Status, front: Option<Pid>) {
        if self.outbox.is_empty() && self.status.as_ref().is_none_or(|(known, of)| (known, *of) != (status, front)) {
            self.status = Some((status.clone(), front));
            let _ = self.tell(&Reply::Status(Box::new(status.clone()))); // if it's gone, the next `poll` says so
        }
    }

    /// Whether a program has the alternate screen, unless it knows, or comes from a build that knew nothing of this.
    pub fn inform_of_alternate(&mut self, alternate: bool) {
        if self.speaks(ALTERNATE) && self.outbox.is_empty() && self.alternate != Some(alternate) {
            self.alternate = Some(alternate);
            let _ = self.tell(&Reply::Alternate(alternate)); // if it's gone, the next `poll` says so
        }
    }

    pub fn speaks(&self, version: u32) -> bool {
        self.version.is_some_and(|spoken| spoken >= version)
    }

    /// Where the next screen is, unless it knows, or comes from a build that knew nothing of this.
    pub fn inform_of_scroll(&mut self, scrolled: Scrolled) {
        if self.speaks(SCROLLED) && self.scrolled != scrolled {
            self.scrolled = scrolled;
            let _ = self.tell(&Reply::Scrolled(scrolled)); // if it's gone, the next `poll` says so
        }
    }

    /// What goes on, for one that follows, if that changed. What it's about comes right after it.
    pub fn inform_of_doing(&mut self, doing: &Doing) {
        let hears = self.follows && self.speaks(DOING) && self.outbox.is_empty();
        if hears && self.doing.as_ref() != Some(doing) {
            self.doing = Some(doing.clone());
            let _ = self.tell(&Reply::Doing(doing.clone())); // the same as below
        }
    }

    /// What came before, for one that follows, if that changed. What it's about comes right after it.
    pub fn inform_of_past(&mut self, past: Past) {
        if self.follows && self.speaks(PAST) && self.outbox.is_empty() && self.past != Some(past) {
            self.past = Some(past);
            let _ = self.tell(&Reply::Past(past)); // the same as below
        }
    }

    /// More of how it is, and whether a program there `reports`, for one that follows, if that changed. With it goes when
    /// something was last `printed`.
    pub fn inform_of_details(&mut self, details: &Details, reports: bool, printed: u64) {
        if !self.follows || !self.speaks(COMMANDS) || !self.outbox.is_empty() {
            return;
        }
        let hears = self.speaks(REPORTED);
        let news = (details.clone(), reports && hears);
        if self.details.as_ref() != Some(&news) {
            self.details = Some(news);
            let details = Box::new(details.clone());
            let news = if hears { Reply::Reported { details, reports, printed } } else { Reply::Details(details) };
            let _ = self.tell(&news); // if it's gone, the next `poll` says so
        }
    }

    /// Something that isn't worth keeping for one that doesn't listen.
    pub fn mention(&mut self, news: &Reply) {
        if self.outbox.is_empty() {
            let _ = self.tell(news);
        }
    }

    pub fn tell(&mut self, reply: &Reply) -> io::Result<()> {
        let mut message = vec![];
        pack(reply, &mut message)?;
        self.outbox.push_back(message);
        self.flush()
    }

    /// Writes what the socket has room for; `poll` says when there's more.
    pub fn flush(&mut self) -> io::Result<()> {
        while let Some(message) = self.outbox.front_mut() {
            write_some(&mut self.stream, message)?;
            if !message.is_empty() {
                break;
            }
            self.outbox.pop_front();
        }
        Ok(())
    }
}

/// Moves what fits from `bytes` to `stream`, which doesn't block.
pub fn write_some(stream: &mut impl Write, bytes: &mut Vec<u8>) -> io::Result<()> {
    let mut written = 0;
    let result = loop {
        let left = bytes.get(written..).unwrap_or_default();
        if left.is_empty() {
            break Ok(());
        }
        match stream.write(left) {
            Ok(0) => break Err(ErrorKind::WriteZero.into()),
            Ok(more) => written += more,
            Err(error) if error.kind() == ErrorKind::WouldBlock => break Ok(()),
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => break Err(error),
        }
    };
    bytes.drain(..written);
    result
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn a_whole_screen_leaves_at_once() {
        let (stream, _window) = UnixStream::pair().unwrap();
        let mut client = Client::new(stream).unwrap();
        client.attached = Some(Instant::now());
        client.tell(&Reply::Clipboard("x".repeat(200_000))).unwrap(); // as much as a large one with many colors
        assert!(client.ready(), "for the next one, with the window yet to read it");
    }

    /// Whoever hears it asks the kernel what the program was given, such as the host of an `ssh`.
    #[test]
    fn a_program_that_took_the_place_of_one_that_looks_the_same_is_told() {
        let (stream, window) = UnixStream::pair().unwrap();
        window.set_nonblocking(true).unwrap();
        let mut client = Client::new(stream).unwrap();
        let ssh = Status { programs: vec!["ssh".into()], ..Status::default() };
        for (front, is_told) in [(7, true), (7, false), (8, true), (8, false)] {
            client.inform(&ssh, Pid::from_raw(front));
            assert_eq!((&window).read(&mut [0; 4096]).is_ok(), is_told, "{front}");
        }
    }

    #[test]
    fn only_so_many_screens_are_on_their_way() {
        let (stream, mut window) = UnixStream::pair().unwrap();
        let mut client = Client::new(stream).unwrap();
        let mut say = |client: &mut Client, request| {
            let mut bytes = vec![];
            pack(&request, &mut bytes).unwrap();
            window.write_all(&bytes).unwrap();
            client.listen().unwrap();
            assert_eq!(client.request().unwrap(), None);
        };
        say(&mut client, Request::Hello(*VERSIONS.end()));
        client.attached = Some(Instant::now());
        for _ in 0..=UNSEEN {
            assert!(client.ready(), "one that says nothing of it takes them all");
            client.show(Screen::default()).unwrap();
        }
        say(&mut client, Request::Seen);
        for _ in 0..UNSEEN {
            assert!(client.ready());
            client.show(Screen::default()).unwrap();
        }
        assert!(!client.ready(), "though the socket took them all");
        say(&mut client, Request::Seen);
        assert!(client.ready());
    }
}
