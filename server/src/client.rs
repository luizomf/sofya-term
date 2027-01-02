//! A client of the server: a window, or something that hasn't said yet what it is.

use std::{
    collections::{HashSet, VecDeque},
    io::{self, ErrorKind, Write},
    os::unix::net::UnixStream,
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

use rustix::{event::PollFlags, net::sockopt::set_socket_send_buffer_size, process::Pid};
use sofya_wire::{
    ALTERNATE, Act, COMMANDS, DIRECT, DOING, Details, Doing, Inbox, PAST, Past, Pointer, REPORTED, Reply, Request,
    Rows, SCROLLED, Screen, Scrolled, Stand, Status, TOUCHED, Typing, UNSEEN, Until, VERSIONS, pack,
};

/// A picture is sent in messages of this many bytes. A message is moved in memory while it's written, so small ones
/// cost less.
const PIECE: usize = 1 << 16;
/// Room in the socket for a whole screen, in bytes. macOS gives 8 KB, and each time that it's full both sides have to
/// wake up once more.
const ROOM: usize = 1 << 18;

/// Whom a text is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reader {
    /// Whatever has the keyboard.
    Any,
    /// An agent, and never the shell that it leaves behind.
    Agent,
}

/// A request that takes time. The next one is heard after it.
#[derive(Debug)]
pub enum Errand {
    /// To type this, asked at that moment.
    Type(Box<Typing>, Reader, Instant),
    /// The text is on its way to the program.
    Typing(Reader),
    /// To wait for this, and not to check before that moment.
    Wait(Until, Instant),
}

/// A connection to the server's socket, with the messages in both directions.
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Client {
    pub id: u64,
    pub stream: UnixStream,
    inbox: Inbox,
    outbox: VecDeque<Vec<u8>>,
    pub attached: Option<Instant>,
    /// The next frame has to have every line, and not only the changes.
    pub fresh: bool,
    pub watches: bool,
    /// When it first said so.
    watched: Option<Instant>,
    status: Option<(Status, Option<Pid>)>,
    pub errand: Option<Errand>,
    pub asked: Option<u64>,
    /// It may have sent another request during its errand.
    pub is_back: bool,
    /// A request that came before there was a shell to do it.
    early: Option<Request>,
    pub follows: bool,
    /// The last details that it was told, whether a program there reports, and since when it was so, each if it's
    /// told that.
    details: Option<(Details, bool, Option<u64>)>,
    doing: Option<Doing>,
    past: Option<Past>,
    touched: Option<bool>,
    scrolled: Scrolled,
    alternate: Option<bool>,
    direct: bool,
    /// The version that it speaks, once it has said so.
    version: Option<u32>,
    /// How many screens are on their way, if it reports each one that it took.
    unseen: Option<u32>,
    /// The pictures that it has: those of its last frame.
    pictures: HashSet<u64>,
    /// It wants rows ahead of time: see `ahead.rs`.
    ahead: bool,
    /// How many of its requests to scroll were answered.
    pub moves: u64,
    /// What it was last told of where its screen is.
    stand: Option<Stand>,
    /// How many times it has to say `Seen` until that is about the rows that are on their way. None if none are.
    rows: Option<u32>,
}

impl Client {
    pub fn new(stream: UnixStream) -> io::Result<Self> {
        static LAST: AtomicU64 = AtomicU64::new(0);
        stream.set_nonblocking(true)?;
        let _ = set_socket_send_buffer_size(&stream, ROOM); // if it fails, this is only slower
        Ok(Self {
            id: LAST.fetch_add(1, Ordering::Relaxed),
            stream,
            inbox: Inbox::default(),
            outbox: VecDeque::new(),
            attached: None,
            fresh: true,
            watches: false,
            watched: None,
            status: None,
            errand: None,
            asked: None,
            is_back: false,
            early: None,
            follows: false,
            details: None,
            doing: None,
            past: None,
            touched: None,
            scrolled: Scrolled::default(),
            alternate: None,
            direct: false,
            version: None,
            unseen: None,
            pictures: HashSet::new(),
            ahead: false,
            moves: 0,
            stand: None,
            rows: None,
        })
    }

    pub fn waiting_for(&self) -> PollFlags {
        if self.outbox.is_empty() { PollFlags::IN } else { PollFlags::IN | PollFlags::OUT }
    }

    /// Whether it may get another frame. A slow window gets the newest one next, and not each one that it missed.
    pub fn ready(&self) -> bool {
        self.attached.is_some() && self.outbox.is_empty() && self.unseen.is_none_or(|unseen| unseen < UNSEEN)
    }

    pub fn listen(&mut self) -> io::Result<()> {
        match self.inbox.fill(&mut self.stream) {
            Ok(true) => Ok(()),
            Ok(false) => Err(ErrorKind::UnexpectedEof.into()),
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The next request, if there's one. An error when this version can't make sense of it.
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
                Some(Request::Seen) => self.note_seen(),
                Some(Request::Watch) => {
                    self.watches = true;
                    self.watched.get_or_insert_with(Instant::now);
                }
                Some(Request::Ahead) => self.ahead = true,
                request => return Ok(request),
            }
        }
    }

    /// Everything arrives in the order in which it was sent.
    fn note_seen(&mut self) {
        match self.rows {
            Some(0) => self.rows = None,
            rows => {
                self.rows = rows.map(|before| before - 1);
                self.unseen = Some(self.unseen.unwrap_or(0).saturating_sub(1));
            }
        }
    }

    /// Notes what this request is about, before it's done. Whether the window waits to hear that it was.
    pub const fn note_move(&mut self, request: &Request) -> bool {
        let moves = matches!(request, Request::Scroll(_) | Request::Pointer(Pointer { act: Act::Wheel(_), .. }));
        self.moves += moves as u64;
        moves && self.ahead
    }

    /// Whether it may get rows ahead of time now: not while others are on their way, or too many screens.
    pub fn takes_rows(&self) -> bool {
        self.ahead && self.stand.is_some() && self.rows.is_none() && self.ready()
    }

    pub fn give_rows(&mut self, rows: Rows) -> io::Result<()> {
        self.rows = Some(self.unseen.unwrap_or(0));
        self.tell(&Reply::Rows(Box::new(rows)))
    }

    pub const fn wants_rows(&self) -> bool {
        self.ahead
    }

    /// Tells it where the next screen is, unless it knows.
    pub fn inform_of_stand(&mut self, stand: Stand) {
        if self.stand != Some(stand) {
            self.stand = Some(stand);
            let _ = self.tell(&Reply::Stands(stand));
        }
    }

    /// Whether it may become a window that shows the shell: it hasn't asked for anything else, nor only to watch.
    pub const fn may_attach(&self) -> bool {
        !self.watches && self.early.is_none()
    }

    /// Since when it has only watched. A window says that first, and attaches a moment later.
    pub fn only_watches_since(&self) -> Option<Instant> {
        self.watched.filter(|_| self.early.is_none())
    }

    pub fn put_back(&mut self, request: Request) {
        self.early = Some(request);
        self.is_back = true;
    }

    pub fn answer(&mut self, reply: &Reply) {
        (self.errand, self.is_back) = (None, true);
        let _ = self.tell(reply); // if it's gone, the next `poll` says so
    }

    pub fn has(&self, picture: u64) -> bool {
        self.pictures.contains(&picture)
    }

    /// Sends a picture for the next frame, in pieces, which take no memory here once they have left.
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

    /// Tells it how the shell is, unless it knows. If it doesn't read, it gets the latest once it does. Another process
    /// in `front` counts as a change even if it looks the same, since the client asks the kernel for its arguments.
    pub fn inform(&mut self, status: &Status, front: Option<Pid>) {
        if self.outbox.is_empty() && self.status.as_ref().is_none_or(|(known, of)| (known, *of) != (status, front)) {
            self.status = Some((status.clone(), front));
            let _ = self.tell(&Reply::Status(Box::new(status.clone())));
        }
    }

    /// Tells it whether a program has the alternate screen, unless it knows, or is too old for that.
    pub fn inform_of_alternate(&mut self, alternate: bool) {
        if self.speaks(ALTERNATE) && self.outbox.is_empty() && self.alternate != Some(alternate) {
            self.alternate = Some(alternate);
            let _ = self.tell(&Reply::Alternate(alternate));
        }
    }

    /// The same for an agent that is right there, which none is before it hears of one.
    pub fn inform_of_direct(&mut self, direct: bool) {
        if self.speaks(DIRECT) && self.outbox.is_empty() && self.direct != direct {
            self.direct = direct;
            let _ = self.tell(&Reply::Direct(direct));
        }
    }

    pub fn speaks(&self, version: u32) -> bool {
        self.version.is_some_and(|spoken| spoken >= version)
    }

    /// Tells it how far back the next screen is, unless it knows, or is too old for that.
    pub fn inform_of_scroll(&mut self, scrolled: Scrolled) {
        if self.speaks(SCROLLED) && self.scrolled != scrolled {
            self.scrolled = scrolled;
            let _ = self.tell(&Reply::Scrolled(scrolled));
        }
    }

    /// Tells a follower what goes on, if that changed. The details that it's about come right after.
    pub fn inform_of_doing(&mut self, doing: &Doing) {
        let hears = self.follows && self.speaks(DOING) && self.outbox.is_empty();
        if hears && self.doing.as_ref() != Some(doing) {
            self.doing = Some(doing.clone());
            let _ = self.tell(&Reply::Doing(doing.clone()));
        }
    }

    /// Tells a follower about the past of what goes on, if that changed. The details that it's about come right after.
    pub fn inform_of_past(&mut self, past: Past) {
        if self.follows && self.speaks(PAST) && self.outbox.is_empty() && self.past != Some(past) {
            self.past = Some(past);
            let _ = self.tell(&Reply::Past(past));
        }
    }

    /// Tells a follower whether anybody gave the shell anything yet, if that changed.
    pub fn inform_of_touched(&mut self, touched: bool) {
        if self.follows && self.speaks(TOUCHED) && self.outbox.is_empty() && self.touched != Some(touched) {
            self.touched = Some(touched);
            let _ = self.tell(&Reply::Touched(touched));
        }
    }

    /// Tells a follower the details, and whether a program there `reports`, if that changed. It also gets when
    /// something was last `printed`.
    ///
    /// The same details `since` another time are a change too: a program that was done, worked and is done again,
    /// all between two of these. The time goes before, by `inform_of_doing`, and a follower takes it for the time of
    /// the details that come next.
    pub fn inform_of_details(&mut self, details: &Details, reports: bool, printed: u64, since: u64) {
        if !self.follows || !self.speaks(COMMANDS) || !self.outbox.is_empty() {
            return;
        }
        let hears = self.speaks(REPORTED);
        let news = (details.clone(), reports && hears, self.speaks(DOING).then_some(since));
        if self.details.as_ref() != Some(&news) {
            self.details = Some(news);
            let details = Box::new(details.clone());
            let news = if hears { Reply::Reported { details, reports, printed } } else { Reply::Details(details) };
            let _ = self.tell(&news);
        }
    }

    /// Sends something that is dropped if the client doesn't read.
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

    /// Writes what the socket has room for. `poll` says when there's more.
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

    use sofya_wire::{Activity, Stop};

    use super::*;

    #[test]
    fn a_whole_screen_leaves_at_once() {
        let (stream, _window) = UnixStream::pair().unwrap();
        let mut client = Client::new(stream).unwrap();
        client.attached = Some(Instant::now());
        client.tell(&Reply::Clipboard("x".repeat(200_000))).unwrap(); // the size of a large frame with many colors
        assert!(client.ready(), "for the next one, with the window yet to read it");
    }

    /// A turn that began and ended between two tellings leaves the same stop, since another time. Whoever follows
    /// takes the time that comes before the details for theirs, so both are said.
    #[test]
    fn a_stop_that_is_the_same_since_another_time_is_told_again() {
        let (stream, mut window) = UnixStream::pair().unwrap();
        window.set_nonblocking(true).unwrap();
        let mut client = Client::new(stream).unwrap();
        (client.version, client.follows) = (Some(*VERSIONS.end()), true);
        let details = Details { at_prompt: Some(false), activity: Activity::Stopped(Stop::Done(String::new())) };
        let mut told = |client: &mut Client, since| {
            client.inform_of_doing(&Doing { words: String::new(), since });
            client.inform_of_details(&details, true, 0, since);
            let mut inbox = Inbox::default();
            let _ = inbox.fill(&mut window); // nothing to read is an error, and no news
            let mut heard = vec![];
            while let Ok(Some(reply)) = inbox.take::<Reply>() {
                heard.push(matches!(reply, Reply::Reported { .. }));
            }
            heard
        };
        assert_eq!(told(&mut client, 7), [false, true], "since when, and then how it is");
        assert_eq!(told(&mut client, 7), [false; 0], "nothing changed");
        assert_eq!(told(&mut client, 9), [false, true], "the time alone would be of whatever comes next");
    }

    /// The client asks the kernel for the program's arguments, such as the host of an `ssh`.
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

    /// Or what its user types would wait for what they may never look at.
    #[test]
    fn rows_ahead_of_time_take_the_place_of_no_screen() {
        let (stream, mut window) = UnixStream::pair().unwrap();
        let mut client = Client::new(stream).unwrap();
        let mut say = |client: &mut Client, requests: &[Request]| {
            let mut bytes = vec![];
            for request in requests {
                pack(request, &mut bytes).unwrap();
            }
            window.write_all(&bytes).unwrap();
            client.listen().unwrap();
            assert_eq!(client.request().unwrap(), None);
        };
        say(&mut client, &[Request::Hello(*VERSIONS.end()), Request::Seen]);
        client.attached = Some(Instant::now());
        client.inform_of_stand(Stand::default());
        assert!(!client.takes_rows(), "it didn't ask");
        say(&mut client, &[Request::Ahead]);
        client.show(Screen::default()).unwrap();
        assert!(client.takes_rows());
        client.give_rows(Rows::default()).unwrap();
        assert!(!client.takes_rows(), "one at a time");
        assert!(client.ready(), "for the second screen");
        client.show(Screen::default()).unwrap();
        assert!(!client.ready());
        say(&mut client, &[Request::Seen]);
        assert!(client.ready() && !client.takes_rows(), "that was the first screen");
        say(&mut client, &[Request::Seen]);
        assert!(client.takes_rows(), "and that the rows");
        client.show(Screen::default()).unwrap();
        assert!(!client.ready() && !client.takes_rows(), "with two screens on their way there's no room for more");
    }
}
