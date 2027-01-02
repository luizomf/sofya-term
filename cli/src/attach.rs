//! `sofya attach`: a window shown in whatever terminal this runs in, such as a phone's at the end of an ssh.
//!
//! To the server it's a window like those of the app. It gets frames, which `draw.rs` turns into what changes on that
//! terminal's screen, and sends what `input.rs` makes of the keys and the mouse. `terminal.rs` sets the terminal up and
//! gives it back as it was.
//!
//! Everything runs in one thread that sleeps in `poll`, and nothing in it waits for a slow link: a new frame replaces
//! the one that is still waiting.

mod candle;
mod draw;
mod input;
pub mod terminal;

use std::{
    collections::VecDeque,
    env,
    io::{self, ErrorKind, Write as _},
    mem,
    os::unix::net::UnixStream,
    panic::{self, AssertUnwindSafe},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
};
use sofya_kernel::{Signal, Signals};
use sofya_panes::{List, Pane, Shape, Side, Spot, Window, Windows, back, readable, without_damaged};
use sofya_wire::{
    Act, Activity, Button, Frame, Inbox, Key, Pointer, Reply, Request, SCROLLED, Scroll, Scrolled, Size, Stop, pack,
};

use crate::{
    Failure, NAMING, check_read,
    come::receive,
    drive::start,
    in_sight, is_inside,
    orders::{Beginning, begin, split},
};
pub use candle::light;
use draw::Painter;
use input::{Answer, Input, Mouse};
use terminal::Terminal;

/// After this many bytes, the terminal is asked to answer once it has read them. What a slow link still holds is what
/// Control C would have to wait for, so it stays small.
const HANDFUL: usize = 2048;
/// With this many answers missing, the next frame waits.
const UNANSWERED: usize = 2;
/// A terminal that never answers isn't waited for any longer than this.
const LOST: Duration = Duration::from_secs(5);
const BEAT: Duration = Duration::from_secs(30);
/// A size often comes in several steps, as when a phone is turned, and a program draws all of its screen for each.
const SETTLED: Duration = Duration::from_millis(40);
/// After how long the user is told that the server isn't answering.
const SILENCE: Duration = Duration::from_millis(1500);
const PACE: Duration = Duration::from_secs(1);
const DOUBLE: Duration = Duration::from_millis(500);
/// In bytes. Terminals ignore a copy that is longer, and some ignore much shorter ones.
const LONGEST_COPY: usize = 1 << 20;
/// Lines that one step of the wheel scrolls back. A program that has the screen hears of each step instead.
const LINES: i32 = 3;
/// How long a window whose shell ended may take to have another, as after `sofya respawn-window`.
const BACK: Duration = Duration::from_secs(1);
const MOMENT: Duration = Duration::from_millis(20);

const KEYS: &str = "\
c a new window
n p l next, before, last
1 to 9 to that window
w s windows, sessions
L the session before
< > move the window
% \" a split beside, below
o arrows to those
! take it out of there
x & sleep, end
PageUp look back
d X leave, and close it too";

enum End {
    /// The user left, and the window goes on.
    Left,
    /// The same, and the window ends if nobody can miss it, as when its tab is closed in the app.
    Closed,
    /// The shell ended, and there's no other window to go to.
    Over,
    Asleep,
    /// A signal ended this program, or its terminal is gone.
    Killed,
}

/// What the agent in that window does or wants, as the app shows with a sign. Empty when nobody can tell.
fn how_it_is(list: &List, pane: u32) -> &'static str {
    // An answer that somebody has read is no news.
    let is_unseen = || list.status_within(pane, NAMING).is_ok_and(|status| status.is_some_and(|it| it.printed));
    match list.told_within(pane, NAMING) {
        Ok(Some(Activity::Working)) => WORKS,
        Ok(Some(Activity::Stopped(Stop::Blocked { .. }))) => NEEDS_YOU,
        Ok(Some(Activity::Stopped(Stop::Done(_) | Stop::Error(_)))) if is_unseen() => ANSWERED,
        _ => "",
    }
}

/// How long a server may take to notice that this has left.
const TO_LEAVE: Duration = Duration::from_secs(1);
const WORKS: &str = " works";
const ANSWERED: &str = " answered";
const NEEDS_YOU: &str = " needs you";

/// For a key that does something in tmux or in the app, and not here.
fn hint(letter: &str) -> Option<&'static str> {
    Some(match letter {
        "," => "sofya rename-window NAME",
        "$" => "sofya rename-session NAME",
        "[" => "Control B PageUp looks back, and so does the wheel",
        _ => return None,
    })
}

/// Which of these a window with several says.
fn weight(how: &str) -> Option<usize> {
    [WORKS, ANSWERED, NEEDS_YOU].iter().position(|one| *one == how)
}

/// Shows this window until its user leaves it, and says how that ended.
///
/// `said` is what came from the terminal before this began.
pub fn show(list: &List, pane: u32, said: &[u8]) -> Result<(), Failure> {
    if env::var("TERM").is_ok_and(|term| term == "dumb") {
        return Err("this terminal can only print, and has no screen to show a window in".to_owned().into());
    }
    if is_around(list, pane) {
        return Err(format!("this terminal is in %{pane} already, and would show itself").into());
    }
    // Before the terminal changes to its other screen, so that an error stays where it can be read.
    let link = Link::to(list, pane, true)?;
    let signals = Signals::hear()?;
    let (terminal, typed) = Terminal::new(said)?;
    let painter = Painter::new(terminal.abilities, terminal.colors.clone());
    let mut client = Client {
        list,
        size: terminal.size(),
        terminal,
        painter,
        signals,
        link,
        frame: Frame::default(),
        place: Place::Shown,
        focused: true,
        stale: false,
        unseen: 0,
        on_the_way: 0,
        asked: VecDeque::new(),
        heard: Instant::now(),
        resized: None,
        owed: None,
        waits: false,
        sends_to_sleep: false,
        question: None,
        pasted: false,
        said: None,
        copied: None,
        arrived: None,
        scrolled: Scrolled::default(),
        looks_back: false,
        pointer: None,
        pressed: None,
        rang: None,
        kept: vec![],
    };
    client.note_kept();
    client.attach();
    let end = {
        // A panic would print on the other screen, which goes away. So it's kept, and printed at the end.
        let hook = panic::take_hook();
        let (tell, told) = mpsc::channel();
        panic::set_hook(Box::new(move |info| drop(tell.send(info.to_string()))));
        let end = panic::catch_unwind(AssertUnwindSafe(|| client.go_on(typed)));
        panic::set_hook(hook);
        end.unwrap_or_else(|_| Err(format!("it broke: {}", told.try_recv().unwrap_or_default()).into()))
    };
    let (number, name, kept) = (client.link.pane.number, client.name(), mem::take(&mut client.kept));
    drop(client); // the terminal is as it was
    let said = match end? {
        End::Closed if close(list, number, &kept)? => format!("{name} ended"),
        End::Left | End::Closed => format!("{name} goes on. sofya attach -t %{number} brings it back"),
        End::Over => format!("{name} ended"),
        End::Asleep => format!("{name} sleeps. sofya attach -t %{number} wakes it"),
        End::Killed => return Err(Failure::Unheard),
    };
    println!("[{said}]");
    Ok(())
}

/// Closes a window that this showed, as the app does with one whose tab is closed. Nobody else wants it if it's `kept`
/// only because this was there. True if it ended.
fn close(list: &List, pane: u32, kept: &[u32]) -> io::Result<bool> {
    let beside = list.shells_beside(pane)?;
    let own = || kept.iter().filter(|pane| beside.contains(pane));
    own().try_for_each(|pane| list.stop_keeping(*pane).map(drop))?;
    let began = Instant::now();
    // This one has left by now, so whoever shows them after that is somebody else, who may stay for hours.
    let is_elsewhere = || began.elapsed() > TO_LEAVE && beside.iter().any(|pane| list.may_be_shown(*pane));
    let has_ended = list.close_window(pane, true, is_elsewhere);
    if !matches!(has_ended, Ok(true)) {
        // Its user may come back to what goes on.
        for pane in list.read()?.iter().filter(|pane| own().any(|own| *own == pane.number)) {
            list.keep(pane)?;
        }
    }
    has_ended
}

/// Whether this terminal is a tmux inside that same window: each frame would change the window, which would bring
/// another frame.
fn is_around(list: &List, pane: u32) -> bool {
    is_inside(list) && env::var("SOFYA_PANE").is_ok_and(|own| own == format!("%{pane}"))
}

/// The connection to the server of a window.
struct Link {
    pane: Pane,
    /// The name of the window when this went to it.
    name: String,
    stream: UnixStream,
    inbox: Inbox,
    out: Vec<u8>,
    is_shown: bool,
    is_whole: bool,
    /// Its server says how far back the window is scrolled, which older ones don't.
    tells_scroll: bool,
}

impl Link {
    /// `wakes` is for a window that somebody asked for: any other that sleeps goes on sleeping.
    fn to(list: &List, number: u32, wakes: bool) -> Result<Self, Failure> {
        let gone = || Failure::Other(format!("%{number} has just ended"));
        let (panes, splits) = list.read_windows()?;
        let pane = panes.iter().find(|pane| pane.number == number).ok_or_else(gone)?.clone();
        let name = readable(&Windows::of(&panes, &splits).address_of(&pane).unwrap_or_default());
        check_read(&pane)?;
        let stream = match list.knock(number)? {
            Some(stream) => stream,
            None if wakes => start(list, &pane, None)?,
            None => return Err(format!("%{number} sleeps").into()),
        };
        let version = list.version(number)?;
        let version = version.ok_or_else(|| format!("%{number} was opened by a Sofya that this one can't talk to"))?;
        stream.set_nonblocking(true)?;
        let mut link = Self {
            pane,
            name,
            stream,
            inbox: Inbox::default(),
            out: vec![],
            is_shown: false,
            is_whole: false,
            tells_scroll: version >= SCROLLED,
        };
        // `Seen` tells the server that this will say when it has drawn each screen, and has to come before the first
        // one.
        for request in [Request::Hello(version), Request::Watch, Request::Seen] {
            link.ask(&request);
        }
        // Its user is here now, so a tab that closes elsewhere may not end it.
        list.keep(&link.pane)?;
        list.visit(number)?;
        Ok(link)
    }

    fn ask(&mut self, request: &Request) {
        // Only a request larger than any message fails, and nothing of it is sent.
        if let Err(error) = pack(request, &mut self.out) {
            eprintln!("a request was lost: {error}");
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        while !self.out.is_empty() {
            match self.stream.write(&self.out) {
                Ok(written) => drop(self.out.drain(..written)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// The next reply, if there's one. An error when the server is gone.
    fn hear(&mut self) -> io::Result<Option<Reply>> {
        loop {
            if let Some(reply) = self.inbox.take()? {
                return Ok(Some(reply));
            }
            match self.inbox.fill(&mut self.stream) {
                Ok(true) => {}
                Ok(false) => return Err(ErrorKind::UnexpectedEof.into()),
                Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(None),
                Err(error) => return Err(error),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Shown,
    /// Another window has it.
    Taken,
    /// This shows it, but the terminal stopped answering. Until it does, the server counts the window as one that
    /// nobody sees.
    Away,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Client<'a> {
    list: &'a List,
    terminal: Terminal,
    painter: Painter,
    signals: Signals,
    link: Link,
    frame: Frame,
    size: Size,
    place: Place,
    focused: bool,
    /// The screen has to be painted again.
    stale: bool,
    /// Screens that were taken, and that the server wasn't told of yet.
    unseen: usize,
    on_the_way: usize,
    /// When each question that has no answer yet was asked.
    asked: VecDeque<Instant>,
    heard: Instant,
    /// When the terminal last changed its size, until the server is told.
    resized: Option<Instant>,
    /// Since when the server owes a frame.
    owed: Option<Instant>,
    /// Control B was pressed, and the next key is a command.
    waits: bool,
    /// The user put this window to sleep from here, so no other shell is coming.
    sends_to_sleep: bool,
    question: Option<Question>,
    /// Nobody pressed a key since the last paste.
    pasted: bool,
    /// A message over the window, until the next key. That key still goes to the window.
    said: Option<String>,
    /// Text for the clipboard, once the terminal has taken what went before. Only the last one is kept: a program may
    /// copy all the time.
    copied: Option<String>,
    /// Which pane of its window this is, in the corner until the next key, after one that went to it.
    arrived: Option<String>,
    scrolled: Scrolled,
    /// The user began to look back with a key, for a server that doesn't say how far.
    looks_back: bool,
    pointer: Option<[u16; 2]>,
    pressed: Option<Press>,
    rang: Option<Instant>,
    /// The panes that nobody had asked to keep before this went to them.
    kept: Vec<u32>,
}

/// What waits over the window for a key. A `y` does it, and any other key drops it.
enum Question {
    /// A list that somebody asked for. There's nothing to do, and any key takes it away.
    List(String),
    /// Text that would run as it's pasted.
    Paste(String),
    Sleep(u32),
    /// All of a window.
    End(Vec<u32>),
}

#[derive(Clone, Copy)]
struct Press {
    at: [u16; 2],
    when: Instant,
    is_down: bool,
    /// It selects text: the mouse left that cell since, or this isn't the first click there.
    selects: bool,
}

impl Client<'_> {
    fn go_on(&mut self, typed: Vec<Input>) -> Result<End, Failure> {
        for input in typed {
            if let Some(end) = self.take(input)? {
                return Ok(end);
            }
        }
        loop {
            if self.show_what_fits().is_err() {
                return Ok(End::Killed);
            }
            let _ = self.link.flush(); // an error comes again when it's read below
            let [terminal, server] = self.sleep()?;
            for signal in self.signals.take()? {
                match signal {
                    Signal::Resized => self.resized = Some(Instant::now()),
                    Signal::Continued => {
                        self.terminal.begin_again()?;
                        self.painter.forget();
                        (self.stale, self.resized) = (true, Some(Instant::now()));
                    }
                    Signal::End(_) => return Ok(End::Killed),
                }
            }
            let mut came = self.terminal.parser.expire(Instant::now());
            if terminal {
                let Ok(more) = self.terminal.read() else { return Ok(End::Killed) };
                came.extend(more);
                self.hear_from_terminal();
            }
            for input in came {
                if let Some(end) = self.take(input)? {
                    return Ok(end);
                }
            }
            self.look_at_the_clock();
            if server && let Some(end) = self.hear()? {
                return Ok(end);
            }
        }
    }

    /// Sleeps until the terminal or the server says something, or a time is up.
    fn sleep(&self) -> io::Result<[bool; 2]> {
        let flags = |is_empty| if is_empty { PollFlags::IN } else { PollFlags::IN | PollFlags::OUT };
        let mut waiting = [
            PollFd::new(&self.terminal, flags(self.terminal.is_ready())),
            PollFd::new(&self.link.stream, flags(self.link.out.is_empty())),
            PollFd::new(&self.signals, PollFlags::IN),
        ];
        let now = Instant::now();
        let due = [
            self.terminal.parser.due(),
            self.resized.map(|since| since + SETTLED),
            self.owed.filter(|_| !self.is_late()).map(|since| since + SILENCE),
            self.asked.front().filter(|_| self.has_news()).map(|since| *since + LOST),
            (self.terminal.answers && self.place != Place::Away).then(|| self.beat()),
        ];
        let left = due.into_iter().flatten().min().map(|due| due.saturating_duration_since(now));
        let left = left.map(|left| Timespec::try_from(left).unwrap_or_default());
        match poll(&mut waiting, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        let comes = PollFlags::IN | PollFlags::HUP | PollFlags::ERR;
        Ok([waiting[0].revents().intersects(comes), waiting[1].revents().intersects(comes)])
    }

    /// When to ask whether anybody is there, or to stop counting on them.
    fn beat(&self) -> Instant {
        self.asked.front().map_or(self.heard, |asked| *asked.max(&self.heard)) + BEAT
    }

    fn look_at_the_clock(&mut self) {
        let now = Instant::now();
        if self.resized.is_some_and(|since| now >= since + SETTLED) {
            self.resized = None;
            let size = self.terminal.size();
            if size != mem::replace(&mut self.size, size) && self.place == Place::Shown {
                self.link.ask(&Request::Resize(size));
            }
            self.stale = true;
        }
        self.stale |= self.owed.is_some_and(|_| self.is_late());
        if self.has_news() && self.asked.front().is_some_and(|asked| now >= *asked + LOST) {
            self.asked.clear();
        }
        if self.terminal.answers && self.place != Place::Away && now >= self.beat() {
            // A terminal that said something since it was asked only lost the question.
            if self.asked.front().is_none_or(|asked| self.heard > *asked) {
                self.asked.clear();
                self.question();
            } else if self.place == Place::Shown {
                self.link.ask(&Request::Detach);
                self.place = Place::Away;
            } else {
                self.heard = now;
            }
        }
    }

    const fn has_news(&self) -> bool {
        self.stale || self.copied.is_some()
    }

    fn is_late(&self) -> bool {
        self.owed.is_some_and(|since| since.elapsed() >= SILENCE)
    }

    /// Has the terminal answer once it has read everything up to here.
    fn question(&mut self) {
        self.terminal.write(b"\x1b[5n");
        self.asked.push_back(Instant::now());
        self.on_the_way = 0;
    }

    fn hear_from_terminal(&mut self) {
        self.heard = Instant::now();
        if self.place == Place::Away {
            // Another window took it while nobody answered here. The app does so by itself for one of several shells.
            if self.link.is_shown {
                self.place = Place::Taken;
                self.stale = true;
            } else {
                self.attach();
            }
        }
    }

    fn attach(&mut self) {
        self.link.ask(&Request::Attach { size: self.size, colors: Box::new(self.painter.colors.clone()) });
        if self.focused {
            self.link.ask(&Request::Focus(true));
        }
        (self.place, self.owed) = (Place::Shown, Some(Instant::now()));
    }

    fn name(&self) -> String {
        let (panes, splits) = self.list.read_windows().unwrap_or_default();
        let name = Windows::of(&panes, &splits).address_of(&self.link.pane);
        name.map_or_else(|| self.link.name.clone(), |name| readable(&name))
    }

    fn notice(&self) -> Option<String> {
        match &self.question {
            Some(Question::Paste(text)) => {
                let lines = text.trim_end().lines().count();
                let what = if lines == 1 { "this line" } else { &format!("these {lines} lines") };
                return Some(format!("the program there would run {what}\ny pastes, any other key doesn't"));
            }
            Some(Question::List(list)) => return Some(list.clone()),
            Some(Question::Sleep(_)) => return Some("its shell ends, and the window stays\ny puts it to sleep".into()),
            Some(Question::End(panes)) if panes.len() > 1 => {
                let runs = |pane: &u32| format!("%{pane} {}", self.program(*pane).unwrap_or_else(|| "asleep".into()));
                let all: Vec<_> = panes.iter().map(runs).collect();
                return Some(format!(
                    "all {} shells end, and the window goes for good\n{}\ny ends them",
                    panes.len(),
                    readable(&all.join(", "))
                ));
            }
            Some(Question::End(_)) => return Some("its shell ends, and the window goes for good\ny ends it".into()),
            None => {}
        }
        let taken = || (self.place == Place::Taken).then(|| "open in another window, Enter brings it back".into());
        let late = || self.is_late().then(|| "not answering, Control B d leaves".into());
        self.said.clone().or_else(taken).or_else(late)
    }

    /// What runs in a pane, if its server says so in time.
    fn program(&self, pane: u32) -> Option<String> {
        self.list.status_within(pane, NAMING).ok().flatten()?.programs.first().cloned()
    }

    /// Paints the last frame once the terminal has taken what went before. Until then `poll` wakes this when there's
    /// room. A frame may wait only for that or for an answer: nothing would wake it for anything else.
    fn show_what_fits(&mut self) -> io::Result<()> {
        self.terminal.flush()?;
        if self.terminal.is_ready() && self.has_news() && self.asked.len() < UNANSWERED {
            self.copy();
            if mem::take(&mut self.stale) {
                self.paint();
            }
            if self.on_the_way > HANDFUL && self.terminal.answers {
                self.question();
            }
            self.terminal.flush()?;
        }
        Ok(())
    }

    fn paint(&mut self) {
        let notice = self.notice();
        // A frame of another size is from before the terminal changed, and the server sends one that fits next.
        let fits =
            [self.frame.cols, u16::try_from(self.frame.rows().len()).unwrap_or(0)] == [self.size.cols, self.size.rows];
        let Scrolled { above, below } = self.scrolled;
        let mark = (below > 0).then(|| format!("[{below}/{}]", above.saturating_add(below)));
        let mark = mark.or_else(|| self.arrived.clone());
        let mut bytes = if fits {
            self.painter.paint(&self.frame, notice.as_deref(), mark.as_deref())
        } else if notice.is_some() {
            let blank = blank(self.size, &self.painter);
            self.painter.paint(&blank, notice.as_deref(), None)
        } else {
            vec![]
        };
        let title = if self.frame.title.is_empty() { &self.link.name } else { &self.frame.title };
        self.painter.show_title(title, &mut bytes);
        self.on_the_way += bytes.len();
        self.terminal.write(&bytes);
        self.terminal.has_cursor_color |= self.painter.has_colored_cursor();
        for _ in 0..mem::take(&mut self.unseen) {
            self.link.ask(&Request::Seen);
        }
    }

    fn hear(&mut self) -> Result<Option<End>, Failure> {
        loop {
            let reply = match self.link.hear() {
                Ok(Some(reply)) => reply,
                Ok(None) => return Ok(None),
                Err(error) if error.kind() == ErrorKind::InvalidData => return Err(error.into()),
                Err(_) => return self.go_elsewhere(),
            };
            match reply {
                Reply::Screen(screen) => {
                    self.frame.apply(*screen);
                    self.frame.pictures.clear();
                    (self.owed, self.stale) = (None, true);
                    self.unseen += 1;
                    if self.painter.show_link(None) {
                        self.find();
                    }
                }
                Reply::Taken => (self.place, self.stale, self.owed) = (Place::Taken, true, None),
                Reply::Status(status) => self.link.is_shown = status.shown,
                Reply::Alternate(is_whole) => self.link.is_whole = is_whole,
                Reply::Clipboard(text) if text.len() <= LONGEST_COPY => self.copied = Some(text),
                Reply::Risky(text) if self.pasted => (self.question, self.stale) = (Some(Question::Paste(text)), true),
                // The keys that they typed next would answer the question.
                Reply::Risky(_) => self.say("nothing was pasted: each line would have run, and you went on typing"),
                Reply::Scrolled(scrolled) => self.scrolled = scrolled,
                Reply::Link(link) => self.stale |= self.painter.show_link(link.as_ref()),
                Reply::Bell | Reply::Notice(_) => self.ring(),
                // Somebody typed `sofya attach` in the window that this shows. When they typed it at the end of an ssh
                // in there, only a window that can go to other machines has a use for it.
                Reply::Asks { token, .. } => match receive(self.list, &token, false) {
                    Ok(Some(pane)) => self.go_to(pane),
                    Ok(None) => {}
                    Err(_) => {
                        self.say(
                            "only the app goes on to another machine. Control C, and ssh there from your terminal",
                        );
                    }
                },
                Reply::Refused(why) => return Err(why.into()),
                _ => {} // pictures, and answers to the commands
            }
        }
    }

    /// A bell stands for a notification too, since this terminal can show no other.
    fn ring(&mut self) {
        if self.rang.is_none_or(|rang| rang.elapsed() >= PACE) {
            self.rang = Some(Instant::now());
            self.terminal.write(b"\x07");
        }
    }

    /// Puts the text in the clipboard of whoever looks at this terminal.
    fn copy(&mut self) {
        if let Some(text) = self.copied.take().filter(|text| !text.is_empty()) {
            let text = in_base64(text.as_bytes());
            self.on_the_way += text.len();
            self.terminal.write(format!("\x1b]52;c;{text}\x1b\\").as_bytes());
        }
    }

    /// The shell ended, or sleeps: this goes to the window where its user was last, if it's awake and shown nowhere,
    /// since they may be typing. With no such window it's over, and also when the ended one was no longer shown here:
    /// then its user is elsewhere.
    fn go_elsewhere(&mut self) -> Result<Option<End>, Failure> {
        let (own, place) = (self.link.pane.clone(), self.place);
        let late = Instant::now() + BACK;
        // Another shell may be about to take its place, started by whoever ended this one. So nothing here starts one,
        // which could come first: `is_awake` is also true while nobody can tell.
        while !self.sends_to_sleep && !self.list.is_gone(own.number) && Instant::now() < late {
            if self.list.is_awake(own.number) && self.follow(own.number, false).is_ok() {
                if place == Place::Shown {
                    self.attach();
                }
                return Ok(None);
            }
            thread::sleep(MOMENT);
        }
        let (panes, splits) = if place == Place::Shown { self.list.read_windows()? } else { Default::default() };
        let mut panes = in_sight(without_damaged(panes));
        let is_free = |pane| self.list.status_within(pane, BACK).is_ok_and(|status| status.is_some_and(|it| !it.shown));
        // First the others of its window, which is still there.
        let beside = splits.shapes().find(|shape| shape.has(own.number)).map_or_default(Shape::panes);
        let next = |panes: &[Pane]| {
            let is_beside = |pane: &Pane| beside.contains(&pane.number) && pane.number != own.number;
            let beside = back::last_awake(panes, is_beside, is_free).map(|pane| pane.number);
            beside.or_else(|| back::after(panes, &own, |_| true, is_free))
        };
        while let Some(next) = next(&panes) {
            if self.follow(next, false).is_ok() {
                self.attach();
                self.drop_typed()?;
                return Ok(None);
            }
            panes.retain(|pane| pane.number != next);
        }
        Ok(Some(if self.list.is_gone(own.number) { End::Over } else { End::Asleep }))
    }

    /// Keys typed for the window that is gone must not reach the next one, where an Enter may be a yes.
    fn drop_typed(&mut self) -> Result<(), Failure> {
        for input in self.terminal.read()? {
            if let Input::Answer(answer) = input {
                self.learn(&answer);
            }
        }
        Ok(())
    }

    fn note_kept(&mut self) {
        let pane = &self.link.pane; // as it was before this came
        if !pane.kept && !self.kept.contains(&pane.number) {
            self.kept.push(pane.number);
        }
    }

    /// Connects to another window, without showing it yet.
    fn follow(&mut self, pane: u32, wakes: bool) -> Result<(), Failure> {
        self.link = Link::to(self.list, pane, wakes)?;
        self.note_kept();
        (self.frame, self.unseen, self.scrolled) = (Frame::default(), 0, Scrolled::default());
        (self.question, self.said, self.sends_to_sleep, self.stale) = (None, None, false, true);
        self.looks_back = false;
        self.painter.show_link(None);
        Ok(())
    }

    /// If that fails, this stays where it is and says why.
    fn go_to(&mut self, pane: u32) {
        if pane == self.link.pane.number && self.place == Place::Shown {
            return;
        }
        let gone = if is_around(self.list, pane) {
            Err("this terminal is in that window".to_owned().into())
        } else {
            self.follow(pane, true)
        };
        match gone {
            Ok(()) => self.attach(),
            Err(failure) => self.say_why(failure),
        }
    }

    fn say(&mut self, what: impl Into<String>) {
        (self.said, self.stale) = (Some(what.into()), true);
    }

    fn say_why(&mut self, failure: Failure) {
        self.say(if let Failure::Other(why) = failure { readable(&why) } else { "that can't be done now".into() });
    }

    fn take(&mut self, input: Input) -> Result<Option<End>, Failure> {
        match input {
            Input::Answer(answer) => self.learn(&answer),
            Input::Key(key, command) => return self.press(key, command),
            // Text that came in one piece is no command after Control B.
            Input::Text(text) => {
                if !mem::take(&mut self.waits) && !self.is_answered(None)? && self.place == Place::Shown {
                    self.pasted = false;
                    self.link.ask(&Request::Text(text));
                }
            }
            Input::Paste(text) => {
                self.waits = false;
                if !self.is_answered(None)? && self.place == Place::Shown && !text.is_empty() {
                    match Request::paste(text) {
                        Ok(paste) => {
                            self.pasted = true;
                            self.link.ask(&paste);
                        }
                        Err(why) => self.say(why),
                    }
                }
            }
            Input::Mouse(mouse) => self.point(mouse),
            Input::Focus(focused) => {
                self.focused = focused;
                if self.place == Place::Shown {
                    self.link.ask(&Request::Focus(focused));
                }
            }
        }
        Ok(None)
    }

    fn learn(&mut self, answer: &Answer) {
        self.terminal.learn(answer);
        match answer {
            Answer::Here => {
                self.asked.pop_front();
            }
            Answer::Scheme => self.terminal.ask_again(),
            // The terminal has answered everything, so its colors are known by now.
            Answer::Attributes if self.terminal.colors != self.painter.colors => {
                self.painter.colors = self.terminal.colors.clone();
                self.painter.forget();
                self.stale = true;
                if self.place == Place::Shown {
                    self.attach();
                }
            }
            _ => {}
        }
    }

    /// Whether something was typed for a question over the window, and so not for the window.
    fn is_answered(&mut self, letter: Option<&str>) -> io::Result<bool> {
        self.stale |= self.said.take().is_some();
        let Some(question) = self.question.take() else { return Ok(false) };
        self.stale = true;
        match question {
            Question::Paste(text) if letter == Some("y") => self.link.ask(&Request::PasteAnyway(text)),
            Question::Sleep(pane) if letter == Some("y") => self.sends_to_sleep = self.list.sleep(pane)?,
            Question::End(panes) if letter == Some("y") => {
                // The one that this shows comes last, or it would go on to one that is about to end.
                let own = self.link.pane.number;
                for pane in panes.iter().filter(|pane| **pane != own).chain(panes.iter().filter(|pane| **pane == own)) {
                    self.list.kill(*pane)?;
                }
            }
            _ => {}
        }
        Ok(true)
    }

    fn press(&mut self, key: Key, command: bool) -> Result<Option<End>, Failure> {
        let is_prefix = key.ctrl && !key.alt && !key.shift && !command && key.plain == Some('b');
        self.stale |= self.arrived.take().is_some();
        if !mem::take(&mut self.waits) {
            if is_prefix {
                self.waits = true;
                return Ok(None);
            }
        } else if !is_prefix {
            return self.command(&key).or_else(|failure| {
                self.say_why(failure);
                Ok(None)
            });
        }
        let letter = key.text.as_deref().filter(|_| !key.ctrl && !key.alt);
        match self.is_answered(letter) {
            Ok(false) => {}
            Ok(true) => return Ok(None),
            Err(error) => {
                self.say_why(error.into());
                return Ok(None);
            }
        }
        if self.place == Place::Taken {
            if key.code == "Enter" {
                self.attach();
            }
            return Ok(None);
        }
        // Looking back goes on until one of these keys ends it, as in tmux.
        if self.scrolled.below > 0 || self.looks_back {
            let scroll = match (key.code.as_str(), letter) {
                ("PageUp", _) => Some(Scroll::PageUp),
                ("PageDown", _) => Some(Scroll::PageDown),
                ("Escape", _) | (_, Some("q")) => Some(Scroll::Bottom),
                _ => None,
            };
            self.looks_back &= matches!(scroll, Some(Scroll::PageUp | Scroll::PageDown));
            if let Some(scroll) = scroll {
                self.link.ask(&Request::Scroll(scroll));
                return Ok(None);
            }
        }
        self.pasted = false;
        self.link.ask(&if command { Request::Command(key) } else { Request::Key(key) });
        Ok(None)
    }

    /// Opens a shell at this side. This terminal shows one at a time, and an app shows both.
    fn split(&self, side: Side) -> io::Result<u32> {
        split(self.list, Spot { of: self.link.pane.number, whole: false, with: None, side, share: 0.5 }, None)
    }

    fn break_off(&mut self) -> io::Result<Option<u32>> {
        let wrong = self.list.break_off(self.link.pane.number)?.err();
        self.said = Some(wrong.unwrap_or_else(|| "it's a window of its own now".into()));
        Ok(None)
    }

    /// The key after Control B. These are the keys of the app, without those that need more than one screen.
    fn command(&mut self, key: &Key) -> Result<Option<End>, Failure> {
        (self.question, self.said, self.stale) = (None, None, true);
        if key.code == "PageUp" {
            self.looks_back = !self.link.tells_scroll;
            self.link.ask(&Request::Scroll(Scroll::PageUp));
            return Ok(None);
        }
        let letter = key.text.as_deref().filter(|_| !key.ctrl && !key.alt).unwrap_or_default();
        if letter == "d" {
            return Ok(Some(End::Left));
        }
        if letter == "X" {
            return Ok(Some(End::Closed));
        }
        if letter == "?" {
            self.question = Some(Question::List(KEYS.into()));
            return Ok(None);
        }
        self.said = hint(letter).map(Into::into);
        if self.said.is_some() {
            return Ok(None);
        }
        let (panes, splits) = self.list.read_windows()?;
        let panes = in_sight(without_damaged(panes));
        let windows = Windows::of(&panes, &splits);
        let number = self.link.pane.number;
        // It may have been renamed since.
        let own = panes.iter().find(|pane| pane.number == number).unwrap_or(&self.link.pane);
        let all: Vec<_> = windows.session(&own.session).collect();
        let here = all.iter().position(|window| window.has(number));
        let to = |window: &&Window<'_>| window.current().number;
        let beside = |by: usize| here.and_then(|here| all.get((here + by) % all.len())).map(to);
        // The panes of this window, of which this shows one at a time.
        let parts: Vec<_> = here.and_then(|here| all.get(here)).map_or_default(|window| window.panes().collect());
        let part = |by: usize| {
            let at = parts.iter().position(|pane| pane.number == number)?;
            parts.get((at + by) % parts.len()).map(|pane| pane.number)
        };
        let is_awake = |pane: u32| self.list.is_awake(pane);
        let next = match letter {
            "c" => Some(begin(self.list, &Beginning { like: Some(number), beside: true, ..Beginning::default() })?),
            "%" => Some(self.split(Side::Right)?),
            "\"" => Some(self.split(Side::Down)?),
            "!" => self.break_off()?,
            "n" => beside(1),
            "p" => beside(all.len().saturating_sub(1)),
            "o" => part(1),
            _ if ["ArrowRight", "ArrowDown"].contains(&key.code.as_str()) => part(1),
            _ if ["ArrowLeft", "ArrowUp"].contains(&key.code.as_str()) => part(parts.len().saturating_sub(1)),
            "l" => {
                let is_beside =
                    |pane: &Pane| pane.session == own.session && parts.iter().all(|part| part.number != pane.number);
                let last = back::last_awake(&panes, is_beside, is_awake).map(|pane| pane.number);
                self.said = last.is_none().then(|| back::NO_WINDOW.into());
                last
            }
            "L" => {
                let last = back::before(&panes, &own.session, is_awake);
                self.said = last.is_none().then(|| back::NO_SESSION.into());
                last
            }
            "<" | ">" => {
                let to = here.and_then(|here| if letter == "<" { here.checked_sub(1) } else { Some(here + 1) });
                if let Some(other) = to.and_then(|to| all.get(to)) {
                    self.list.swap(number, other.first().number)?;
                }
                None
            }
            "x" | "&" => {
                self.question = Some(if letter == "x" {
                    Question::Sleep(number)
                } else {
                    let all: Vec<_> = parts.iter().map(|pane| pane.number).collect();
                    Question::End(if all.is_empty() { vec![number] } else { all })
                });
                None
            }
            "w" => {
                let line = |(at, window): (usize, &&Window<'_>)| format!("{}{}", at + 1, self.line(window));
                let lines: Vec<_> = all.iter().enumerate().map(line).collect();
                self.question = Some(Question::List(lines.join("\n")));
                None
            }
            "s" => {
                let line = |name: &str| format!("{}{}", readable(name), if name == own.session { "*" } else { "" });
                let names: Vec<_> = windows.sessions().into_iter().map(line).collect();
                self.question = Some(Question::List(format!("{}\nsofya attach -t NAME goes to one", names.join("\n"))));
                None
            }
            digit => {
                let digit = digit.parse().ok().filter(|digit| (1..=9).contains(digit));
                digit.and_then(|digit: usize| all.get(digit - 1)).map(to)
            }
        };
        if let Some(next) = next {
            self.go_to(next);
        }
        if key.code.starts_with("Arrow") || ["%", "\"", "o"].contains(&letter) {
            self.say_which()?;
        }
        Ok(None)
    }

    /// Says in the corner which pane of its window this is, if it isn't the only one. One may have just begun.
    fn say_which(&mut self) -> io::Result<()> {
        let (panes, splits) = self.list.read_windows()?;
        let windows = Windows::of(&panes, &splits);
        let parts: Vec<_> = windows.of_pane(self.link.pane.number).map_or_default(|window| window.panes().collect());
        if let Some(at) = parts.iter().position(|pane| pane.number == self.link.pane.number).filter(|_| parts.len() > 1)
        {
            self.arrived = Some(format!("[{}, {} of {}]", self.link.name, at + 1, parts.len()));
        }
        Ok(())
    }

    /// What the list says of a window: a name, how its agent is, and which of its panes this shows.
    fn line(&self, window: &Window<'_>) -> String {
        let own = window.panes().position(|pane| pane.number == self.link.pane.number);
        let awake = window.panes().filter(|pane| self.list.is_awake(pane.number));
        // That of the one that asks most.
        let how = awake.map(|pane| how_it_is(self.list, pane.number)).max_by_key(|how| weight(how));
        let which = match (own, window.panes().count()) {
            (_, 1) => String::new(),
            (Some(at), count) => format!(" ({} of {count})", at + 1),
            (None, count) => format!(" ({count})"),
        };
        let first = window.first();
        let runs = || self.program(first.number).unwrap_or_else(|| first.wakes_with());
        let name = if first.name.is_empty() { runs() } else { first.name.clone() };
        format!("{} {}{which}{}", if own.is_some() { "*" } else { "" }, readable(&name), how.unwrap_or(" sleeps"))
    }

    fn point(&mut self, Mouse { act, at, shift, ctrl, alt }: Mouse) {
        if self.place != Place::Shown {
            return;
        }
        let at = [at[0].min(self.size.cols - 1), at[1].min(self.size.rows - 1)];
        let has_moved = self.pointer.replace(at) != Some(at);
        let mut selects = false;
        match act {
            Act::Press(Button::Left) => {
                let again = self.pressed.is_some_and(|before| before.at == at && before.when.elapsed() < DOUBLE);
                self.pressed = Some(Press { at, when: Instant::now(), is_down: true, selects: again });
            }
            Act::Move => {
                if let Some(press) = self.pressed.as_mut().filter(|press| press.is_down) {
                    press.selects |= has_moved;
                }
            }
            Act::Release(Button::Left) => selects = self.pressed.is_some_and(|press| press.selects),
            _ => {}
        }
        let place = self.pixels(at);
        if let (Act::Release(Button::Left), Some(press)) = (act, &mut self.pressed) {
            press.is_down = false;
        }
        let act = match act {
            Act::Wheel(step) if !self.link.is_whole => Act::Wheel(step * LINES),
            act => act,
        };
        self.link.ask(&Request::Pointer(Pointer { act, at: place, shift, ctrl, alt }));
        if selects {
            self.link.ask(&Request::Copy); // this terminal never sends the key for a copy; the server ignores this when nothing is selected
        }
        if has_moved {
            self.find();
        }
    }

    /// The middle of a cell, in pixels. While something is being selected it's the far side of the cell, so that the
    /// cell is included.
    fn pixels(&self, at: [u16; 2]) -> [i32; 2] {
        let [width, height] = self.size.cell.map(i32::from);
        let [col, row] = at.map(i32::from);
        let from = self.pressed.filter(|press| press.is_down && press.selects).map(|press| (press.at[1], press.at[0]));
        let inside = match from.map(|from| (at[1], at[0]).cmp(&from)) {
            Some(std::cmp::Ordering::Greater) => width - 1,
            Some(std::cmp::Ordering::Less) => 0,
            _ => width / 2,
        };
        [col * width + inside, row * height + height / 2]
    }

    /// Asks which link is under the mouse, so that the terminal can show it as one.
    fn find(&mut self) {
        if let Some(at) = self.pointer.filter(|_| self.place == Place::Shown) {
            self.link.ask(&Request::Find(at));
        }
    }
}

fn blank(size: Size, painter: &Painter) -> Frame {
    let cells = vec![sofya_wire::Cell::default(); usize::from(size.cols) * usize::from(size.rows)];
    let (background, foreground) = (painter.colors.background, painter.colors.foreground);
    Frame { cols: size.cols, cells, background, foreground, ..Frame::default() }
}

pub fn in_base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for some in bytes.chunks(3) {
        let whole = some.iter().chain(&[0; 2]).take(3).fold(0, |whole, byte| whole << 8 | usize::from(*byte));
        for place in 0..4 {
            let letter = LETTERS[whole >> (18 - 6 * place) & 63];
            text.push(if place <= some.len() { char::from(letter) } else { '=' });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clipboard_gets_the_same_text() {
        for (text, wanted) in [("", ""), ("a", "YQ=="), ("ab", "YWI="), ("abc", "YWJj"), ("olá\n\x1b", "b2zDoQob")] {
            assert_eq!(in_base64(text.as_bytes()), wanted);
        }
    }
}
