//! A window shown in the terminal where this runs, which may be any: the one of a phone, at the end of an ssh.
//!
//! To the server it's a window like those of the app. It gets frames, which `draw.rs` turns into what changes that terminal's
//! screen, and sends what `input.rs` makes of the keys and the mouse. `terminal.rs` has the terminal itself, and gives it back.
//!
//! Everything here is in one thread that sleeps in `poll`, and nothing in it waits for a slow link: a frame that comes meanwhile
//! takes the place of the one before.

mod candle;
mod draw;
mod input;
mod terminal;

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
use sofya_panes::{List, Pane, address, back, readable, session, sessions};
use sofya_wire::{
    Act, Activity, Button, Frame, Inbox, Key, Pointer, Reply, Request, SCROLLED, Scroll, Scrolled, Size, Stop, pack,
};

use crate::{
    Failure, check_read,
    come::receive,
    drive::start,
    in_sight, is_inside,
    orders::{Beginning, begin},
};
pub use candle::light;
use draw::Painter;
use input::{Answer, Input, Mouse};
use terminal::Terminal;

/// Of what is on its way to the terminal, in bytes: with more than this, a question goes along to know when it gets there.
/// What a slow link still holds is what Control C would have to wait for.
const HANDFUL: usize = 2048;
/// How many such questions may be unanswered before the next frame waits.
const UNANSWERED: usize = 2;
/// A terminal that forgot one isn't waited for any longer.
const LOST: Duration = Duration::from_secs(5);
/// How often to see whether anybody is there, while nothing says so.
const BEAT: Duration = Duration::from_secs(30);
/// A size often comes in several steps, as when a phone is turned, and a program draws all of its screen for each.
const SETTLED: Duration = Duration::from_millis(40);
/// How long a server may take before its user has to know.
const SILENCE: Duration = Duration::from_millis(1500);
/// The least between two bells.
const PACE: Duration = Duration::from_secs(1);
/// Between two clicks that are one.
const DOUBLE: Duration = Duration::from_millis(500);
/// Of the text for the clipboard, in bytes. Terminals leave out one that is longer, or much shorter ones.
const LONGEST_COPY: usize = 1 << 20;
/// How many lines the wheel moves by a step, through what scrolled away. A program that has the screen hears of each step.
const LINES: i32 = 3;
/// How long a window whose shell ended may take to have another, as after `sofya respawn-window`.
const BACK: Duration = Duration::from_secs(1);
const MOMENT: Duration = Duration::from_millis(20);
/// How long to wait for the name of what runs in a window and for how it is, for a list of them.
const NAMING: Duration = Duration::from_millis(200);

const KEYS: &str = "\
c a new window
n p l next, before, last
1 to 9 to that window
w s windows, sessions
L the session before
< > move the window
x & sleep, end
PageUp look back
d leave";

/// How it ended.
enum End {
    /// The window goes on.
    Left,
    /// It's over, and there's no other to go to.
    Over,
    Asleep,
    /// Somebody ended this program, or its terminal is gone.
    Killed,
}

/// What the app has a sign for, in a word: what an agent there does, or wants. Nothing when nobody can tell.
fn how_it_is(list: &List, pane: u32) -> &'static str {
    // It has nothing to say any more once somebody was there to read it.
    let is_unseen = || list.status_within(pane, NAMING).is_ok_and(|status| status.is_some_and(|it| it.printed));
    match list.told_within(pane, NAMING) {
        Ok(Some(Activity::Working)) => " works",
        Ok(Some(Activity::Stopped(Stop::Blocked { .. }))) => " needs you",
        Ok(Some(Activity::Stopped(Stop::Done(_) | Stop::Error(_)))) if is_unseen() => " answered",
        _ => "",
    }
}

/// Shows this window here until its user leaves it. What it says at the end is for them.
///
/// `said` is what came from the terminal before this began.
pub fn show(list: &List, pane: u32, said: &[u8]) -> Result<(), Failure> {
    if env::var("TERM").is_ok_and(|term| term == "dumb") {
        return Err("this terminal can only print, and has no screen to show a window in".to_owned().into());
    }
    if is_around(list, pane) {
        return Err(format!("this terminal is in %{pane} already, and would show itself").into());
    }
    // Before the terminal is another: what goes wrong is to be read there.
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
        scrolled: Scrolled::default(),
        looks_back: false,
        pointer: None,
        pressed: None,
        rang: None,
    };
    client.attach();
    let end = {
        // What it says would be on a screen that goes away, and it has to be told.
        let hook = panic::take_hook();
        let (tell, told) = mpsc::channel();
        panic::set_hook(Box::new(move |info| drop(tell.send(info.to_string()))));
        let end = panic::catch_unwind(AssertUnwindSafe(|| client.go_on(typed)));
        panic::set_hook(hook);
        end.unwrap_or_else(|_| Err(format!("it broke: {}", told.try_recv().unwrap_or_default()).into()))
    };
    let (number, name) = (client.link.pane.number, client.name());
    drop(client); // the terminal is as it was
    let said = match end? {
        End::Left => format!("{name} goes on. sofya attach -t %{number} brings it back"),
        End::Over => format!("{name} ended"),
        End::Asleep => format!("{name} sleeps. sofya attach -t %{number} wakes it"),
        End::Killed => return Err(Failure::Unheard),
    };
    println!("[{said}]");
    Ok(())
}

/// Whether this terminal is a tmux in that window: each frame would be a change in it, and so another frame.
fn is_around(list: &List, pane: u32) -> bool {
    is_inside(list) && env::var("SOFYA_PANE").is_ok_and(|own| own == format!("%{pane}"))
}

/// The way to a server.
struct Link {
    pane: Pane,
    /// As its user calls it, when it was gone to.
    name: String,
    stream: UnixStream,
    inbox: Inbox,
    out: Vec<u8>,
    /// Another window shows it, as far as the server said.
    is_shown: bool,
    /// A program has the alternate screen.
    is_whole: bool,
    /// It says when it looks back, which older ones don't.
    tells_scroll: bool,
}

impl Link {
    /// One that sleeps is woken only for somebody who asked for it.
    fn to(list: &List, number: u32, wakes: bool) -> Result<Self, Failure> {
        let gone = || Failure::Other(format!("%{number} has just ended"));
        let panes = list.read_all()?;
        let pane = panes.iter().find(|pane| pane.number == number).ok_or_else(gone)?.clone();
        let name = readable(&address(&panes, &pane));
        check_read(&pane)?;
        let stream = match list.knock(number)? {
            Some(stream) => stream,
            // With no size: it begins with the one of this terminal.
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
        // The last one says that each screen will be told of when it's taken, and has to come before the first.
        for request in [Request::Hello(version), Request::Watch, Request::Seen] {
            link.ask(&request);
        }
        // Its user is here, and no tab that closes elsewhere is to end it.
        list.keep(&link.pane)?;
        list.visit(number)?;
        Ok(link)
    }

    fn ask(&mut self, request: &Request) {
        // It fails for one that is larger than any message, and nothing of it goes.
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

    /// The next thing that it said, if there's one. An error when it's gone.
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

/// Where the window is seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Shown,
    /// Another window has it.
    Taken,
    /// Here, and nobody answers: until somebody does, it counts as one that nobody sees.
    Away,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Client<'a> {
    list: &'a List,
    terminal: Terminal,
    painter: Painter,
    signals: Signals,
    link: Link,
    /// What the server showed last.
    frame: Frame,
    size: Size,
    place: Place,
    focused: bool,
    /// The terminal may show something else than it should.
    stale: bool,
    /// Screens that the server has yet to hear that this took.
    unseen: usize,
    /// Bytes for the terminal since the last question.
    on_the_way: usize,
    /// When each question was asked that it has yet to answer.
    asked: VecDeque<Instant>,
    /// When something last came from the terminal.
    heard: Instant,
    /// Since when it has another size.
    resized: Option<Instant>,
    /// Since when the server owes a frame.
    owed: Option<Instant>,
    /// Control B was pressed, and the next key is for this.
    waits: bool,
    /// It was told to sleep from here, and has no other shell coming.
    sends_to_sleep: bool,
    /// What waits for a yes.
    question: Option<Question>,
    /// Nobody pressed a key since the last paste.
    pasted: bool,
    /// What there is to know, until the next key, which is for the window all the same.
    said: Option<String>,
    /// For the clipboard, once the terminal took what went before. Only the last: a program may copy all the time.
    copied: Option<String>,
    scrolled: Scrolled,
    /// Its user began to look back, by a key, in one whose server doesn't tell.
    looks_back: bool,
    /// The cell where the mouse is.
    pointer: Option<[u16; 2]>,
    /// The last time that the left button went down.
    pressed: Option<Press>,
    rang: Option<Instant>,
}

/// What a `y` does, and any other key doesn't.
enum Question {
    /// Nothing: it's a list that somebody asked for, and any key takes it away.
    List(String),
    /// Pastes it, though it would run.
    Paste(String),
    Sleep(u32),
    End(u32),
}

#[derive(Clone, Copy)]
struct Press {
    at: [u16; 2],
    when: Instant,
    /// It still is.
    is_down: bool,
    /// The mouse left that cell meanwhile, or it's not the first click there.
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
            let _ = self.link.flush(); // when it's gone, what it said last says so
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

    /// Until the terminal or the server says something, or it's time for something else.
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

    /// When to see whether anybody is there, or to give up on them.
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
            // One that said something since then only lost the question.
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

    /// Something waits to be written.
    const fn has_news(&self) -> bool {
        self.stale || self.copied.is_some()
    }

    fn is_late(&self) -> bool {
        self.owed.is_some_and(|since| since.elapsed() >= SILENCE)
    }

    /// Asks the terminal to say when it got as far as this.
    fn question(&mut self) {
        self.terminal.write(b"\x1b[5n");
        self.asked.push_back(Instant::now());
        self.on_the_way = 0;
    }

    /// Somebody is there.
    fn hear_from_terminal(&mut self) {
        self.heard = Instant::now();
        if self.place == Place::Away {
            // Who went there meanwhile has it.
            if self.link.is_shown {
                self.place = Place::Taken;
                self.stale = true;
            } else {
                self.attach();
            }
        }
    }

    /// Has the server show the window here.
    fn attach(&mut self) {
        self.link.ask(&Request::Attach { size: self.size, colors: Box::new(self.painter.colors.clone()) });
        if self.focused {
            self.link.ask(&Request::Focus(true));
        }
        (self.place, self.owed) = (Place::Shown, Some(Instant::now()));
    }

    fn name(&self) -> String {
        let panes = self.list.read().unwrap_or_default(); // it had one when it was gone to
        let pane = panes.iter().find(|pane| pane.number == self.link.pane.number);
        pane.map_or_else(|| self.link.name.clone(), |pane| readable(&address(&panes, pane)))
    }

    /// What to say over the window, when that isn't all that there is.
    fn notice(&self) -> Option<String> {
        match &self.question {
            Some(Question::Paste(text)) => {
                let lines = text.trim_end().lines().count();
                let what = if lines == 1 { "this line" } else { &format!("these {lines} lines") };
                return Some(format!("the program there would run {what}\ny pastes, any other key doesn't"));
            }
            Some(Question::List(list)) => return Some(list.clone()),
            Some(Question::Sleep(_)) => return Some("its shell ends, and the window stays\ny puts it to sleep".into()),
            Some(Question::End(_)) => return Some("its shell ends, and the window goes for good\ny ends it".into()),
            None => {}
        }
        let taken = || (self.place == Place::Taken).then(|| "open in another window, Enter brings it back".into());
        let late = || self.is_late().then(|| "not answering, Control B d leaves".into());
        self.said.clone().or_else(taken).or_else(late)
    }

    /// The terminal gets the last frame once it took what went before. When it hasn't, `poll` says when it has room: a frame that
    /// waits for anything else than that, or an answer, would wait for good.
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
        // One of another size is from before the last change, and the next one is on its way. Nobody else sends one.
        let fits =
            [self.frame.cols, u16::try_from(self.frame.rows().len()).unwrap_or(0)] == [self.size.cols, self.size.rows];
        let Scrolled { above, below } = self.scrolled;
        let mark = (below > 0).then(|| format!("[{below}/{}]", above.saturating_add(below)));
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

    /// Hears the server. Where that leads, when it's over.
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
                        self.find(); // what's under the mouse may be something else
                    }
                }
                Reply::Taken => (self.place, self.stale, self.owed) = (Place::Taken, true, None),
                Reply::Status(status) => self.link.is_shown = status.shown,
                Reply::Alternate(is_whole) => self.link.is_whole = is_whole,
                Reply::Clipboard(text) if text.len() <= LONGEST_COPY => self.copied = Some(text),
                Reply::Risky(text) if self.pasted => (self.question, self.stale) = (Some(Question::Paste(text)), true),
                // Their next keys would be the answer.
                Reply::Risky(_) => self.say("nothing was pasted: each line would have run, and you went on typing"),
                Reply::Scrolled(scrolled) => self.scrolled = scrolled,
                Reply::Link(link) => self.stale |= self.painter.show_link(link.as_ref()),
                Reply::Bell | Reply::Notice(_) => self.ring(),
                // Somebody typed `sofya attach` in the window that shows. At the end of an ssh in it, it's for a window that can go
                // to other machines.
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
                _ => {} // pictures, and what the commands ask for
            }
        }
    }

    /// For what a program says to a user who may be looking elsewhere: this terminal can't say more.
    fn ring(&mut self) {
        if self.rang.is_none_or(|rang| rang.elapsed() >= PACE) {
            self.rang = Some(Instant::now());
            self.terminal.write(b"\x07");
        }
    }

    /// The terminal has the clipboard of whoever looks at it.
    fn copy(&mut self) {
        if let Some(text) = self.copied.take().filter(|text| !text.is_empty()) {
            let text = in_base64(text.as_bytes());
            self.on_the_way += text.len();
            self.terminal.write(format!("\x1b]52;c;{text}\x1b\\").as_bytes());
        }
    }

    /// The shell ended, or sleeps: to where its user was last, of what is awake and shows nowhere, since they may be typing in that
    /// one. The end if that's nowhere, or if this one didn't show here any more: then its user is elsewhere too.
    fn go_elsewhere(&mut self) -> Result<Option<End>, Failure> {
        let (own, place) = (self.link.pane.clone(), self.place);
        let late = Instant::now() + BACK;
        // Another shell may take its place in a moment. That's for whoever ended this one to do: `is_awake` also says yes while nobody
        // can tell, and a shell from here would come before the one that they wanted.
        while !self.sends_to_sleep && !self.list.is_gone(own.number) && Instant::now() < late {
            if self.list.is_awake(own.number) && self.follow(own.number, false).is_ok() {
                if place == Place::Shown {
                    self.attach();
                }
                return Ok(None);
            }
            thread::sleep(MOMENT);
        }
        let mut panes = if place == Place::Shown { in_sight(self.list.read()?) } else { vec![] };
        let is_free = |pane| self.list.status_within(pane, BACK).is_ok_and(|status| status.is_some_and(|it| !it.shown));
        while let Some(next) = back::after(&panes, &own, |_| true, is_free) {
            if self.follow(next, false).is_ok() {
                self.attach();
                self.drop_typed()?;
                return Ok(None);
            }
            panes.retain(|pane| pane.number != next);
        }
        Ok(Some(if self.list.is_gone(own.number) { End::Over } else { End::Asleep }))
    }

    /// What was typed for a window that's gone isn't for the next one, where an Enter may be a yes.
    fn drop_typed(&mut self) -> Result<(), Failure> {
        for input in self.terminal.read()? {
            if let Input::Answer(answer) = input {
                self.learn(&answer);
            }
        }
        Ok(())
    }

    /// Hears another window from now on, and leaves it where it shows.
    fn follow(&mut self, pane: u32, wakes: bool) -> Result<(), Failure> {
        self.link = Link::to(self.list, pane, wakes)?;
        (self.frame, self.unseen, self.scrolled) = (Frame::default(), 0, Scrolled::default());
        (self.question, self.said, self.sends_to_sleep, self.stale) = (None, None, false, true);
        self.looks_back = false;
        self.painter.show_link(None);
        Ok(())
    }

    /// If that fails, it stays and says why.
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

    /// Does what somebody did, which may be the end.
    fn take(&mut self, input: Input) -> Result<Option<End>, Failure> {
        match input {
            Input::Answer(answer) => self.learn(&answer),
            Input::Key(key, command) => return self.press(key, command),
            // No key after Control B types these.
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
            // All that was asked is answered.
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

    /// A key, or something else that was typed, may be for a question over the window, and not for the window.
    fn is_answered(&mut self, letter: Option<&str>) -> io::Result<bool> {
        self.stale |= self.said.take().is_some();
        let Some(question) = self.question.take() else { return Ok(false) };
        self.stale = true;
        match question {
            Question::Paste(text) if letter == Some("y") => self.link.ask(&Request::PasteAnyway(text)),
            Question::Sleep(pane) if letter == Some("y") => self.sends_to_sleep = self.list.sleep(pane)?,
            Question::End(pane) if letter == Some("y") => self.list.kill(pane)?,
            _ => {}
        }
        Ok(true)
    }

    fn press(&mut self, key: Key, command: bool) -> Result<Option<End>, Failure> {
        let is_prefix = key.ctrl && !key.alt && !key.shift && !command && key.plain == Some('b');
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
        // As in tmux, where who looks back goes on so, and leaves with these.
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

    /// The keys of the app after Control B, but for those that need more than a screen.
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
        let panes = in_sight(self.list.read()?);
        let number = self.link.pane.number;
        // It may have another name by now.
        let own = panes.iter().find(|pane| pane.number == number).unwrap_or(&self.link.pane);
        let all: Vec<_> = session(&panes, &own.session).collect();
        let here = all.iter().position(|pane| pane.number == number);
        let beside = |by: usize| here.and_then(|here| all.get((here + by) % all.len()));
        let is_awake = |pane: u32| self.list.is_awake(pane);
        let next = match letter {
            "c" => Some(begin(self.list, &Beginning { like: Some(number), beside: true, ..Beginning::default() })?),
            "n" => beside(1).map(|pane| pane.number),
            "p" => beside(all.len().saturating_sub(1)).map(|pane| pane.number),
            "l" => {
                let is_beside = |pane: &Pane| pane.session == own.session && pane.number != number;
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
                    self.list.swap(number, other.number)?;
                }
                None
            }
            "x" | "&" => {
                self.question = Some(if letter == "x" { Question::Sleep(number) } else { Question::End(number) });
                None
            }
            "w" => {
                let name = |pane: &Pane| {
                    let runs =
                        || self.list.status_within(pane.number, NAMING).ok().flatten()?.programs.first().cloned();
                    if pane.name.is_empty() { runs().unwrap_or_else(|| pane.wakes_with()) } else { pane.name.clone() }
                };
                let line = |(at, pane): (usize, &&Pane)| {
                    let mark = if pane.number == number { "*" } else { "" };
                    let how = if is_awake(pane.number) { how_it_is(self.list, pane.number) } else { " sleeps" };
                    format!("{}{mark} {}{how}", at + 1, readable(&name(pane)))
                };
                let lines: Vec<_> = all.iter().enumerate().map(line).collect();
                self.question = Some(Question::List(lines.join("\n")));
                None
            }
            "s" => {
                let line = |name: &str| format!("{}{}", readable(name), if name == own.session { "*" } else { "" });
                let names: Vec<_> = sessions(&panes).into_iter().map(line).collect();
                self.question = Some(Question::List(format!("{}\nsofya attach -t NAME goes to one", names.join("\n"))));
                None
            }
            "?" => {
                self.question = Some(Question::List(KEYS.into()));
                None
            }
            "," => {
                self.said = Some("sofya rename-window NAME".into());
                None
            }
            "$" => {
                self.said = Some("sofya rename-session NAME".into());
                None
            }
            "%" | "\"" => {
                self.said = Some("there are no splits here: Control B c opens another window".into());
                None
            }
            "[" => {
                self.said = Some("Control B PageUp looks back, and so does the wheel".into());
                None
            }
            digit => {
                let digit = digit.parse().ok().filter(|digit| (1..=9).contains(digit));
                digit.and_then(|digit: usize| all.get(digit - 1)).map(|pane| pane.number)
            }
        };
        if let Some(next) = next {
            self.go_to(next);
        }
        Ok(None)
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
            self.link.ask(&Request::Copy); // no key of this terminal gets here for that, and with nothing selected nothing comes
        }
        if has_moved {
            self.find();
        }
    }

    /// The middle of a cell. While something is selected, its side away from where that began, so that the cell is a part of it.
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

    /// Asks which link is under the mouse, for the terminal to know it as one.
    fn find(&mut self) {
        if let Some(at) = self.pointer.filter(|_| self.place == Place::Shown) {
            self.link.ask(&Request::Find(at));
        }
    }
}

/// A screen with nothing on it, for a window that has yet to show anything.
fn blank(size: Size, painter: &Painter) -> Frame {
    let cells = vec![sofya_wire::Cell::default(); usize::from(size.cols) * usize::from(size.rows)];
    let (background, foreground) = (painter.colors.background, painter.colors.foreground);
    Frame { cols: size.cols, cells, background, foreground, ..Frame::default() }
}

fn in_base64(bytes: &[u8]) -> String {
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
