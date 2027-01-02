//! What a window on another machine hears of the windows here, through an ssh that runs this.
//!
//! `sofya relay WINDOW` is a way to the server of one window. It prints a line that says who speaks, a `Greeting`, and
//! then passes bytes both ways. `sofya relay` tells of all the windows, with a line of `News` for each change. With
//! `--orders` it also does what its input says: see `orders.rs`. `sofya relay --files` takes files: see `files.rs`.
//!
//! The other side has to say something every now and then, such as an empty line or a `Seen`. After half a minute of
//! silence it's taken for gone.
//!
//! The lines are JSON because the two machines may have builds of different ages: a field never changes its meaning,
//! and a reader ignores what it doesn't know. A shell there may print something of its own before the first line, so a
//! line that makes no sense is skipped.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    ffi::OsString,
    fs::File,
    io::{self, BufReader, ErrorKind, Read, Write},
    iter, mem,
    net::Shutdown,
    ops::RangeInclusive,
    os::{fd::AsFd as _, unix::net::UnixStream},
    path::PathBuf,
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sofya_kernel::Changes;
use sofya_panes::{List, Pane, Splits, Windows, text};
use sofya_wire::{COMMANDS, Details, Doing, Inbox, Notice, Past, Reply, Request, Status, pack};

use crate::{
    Done, Failure,
    between::{Question, asked},
    check_read,
    drive::start,
    far::Hop,
    files,
    orders::{Answer, obey},
    parse_with,
    talk::wait,
};

/// Changes often come together, as when a server starts, so this waits for more after the first.
const TOGETHER: Duration = Duration::from_millis(30);
/// How long to wait for servers that were just found to say how they are. They take a few milliseconds.
const MOMENT: Duration = Duration::from_millis(200);
const AGAIN: Duration = Duration::from_secs(1);
/// The least time between two lines, for a program that never stops changing its title.
const PACE: Duration = Duration::from_millis(100);
const SILENCE: Duration = Duration::from_secs(30);
/// How often a window says something. It fits three times in that silence, since a network may lose some.
pub const BEAT: Duration = Duration::from_secs(10);
/// Whoever waits for the first line reads at most this many bytes, since a shell may print something before it.
const LONGEST_NOISE: usize = 1 << 20;
/// The longest text of a notification that is passed on, in characters. No system shows more.
const LONGEST_WORD: usize = 256;

/// The first line of `sofya relay WINDOW`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Greeting {
    /// See `List::machine`.
    pub machine: String,
    /// The versions of the messages that its server speaks: `sofya_wire::shared` picks one.
    pub versions: RangeInclusive<u32>,
}

/// A line of `sofya relay`. The first has all the windows, and the next ones what changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct News {
    pub machine: String,
    pub windows: Vec<Window>,
    pub gone: Vec<u32>,
    /// Which windows are one on the screen, all of them, each time that it changes. The first line has it if any are.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "shapes")]
    pub splits: Option<Splits>,
    /// The user's home folder there, to show it as `~`. Only the first line has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    /// The answers to orders. What they changed is in this line, or in one before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answer>,
    /// What the clock of this machine said when the line was written, in milliseconds since 1970, if a window in it
    /// says `since` when. Whoever reads it has another clock, and knows by this for how long a window had been so.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub clock: Option<u64>,
}

impl News {
    const fn is_empty(&self) -> bool {
        self.windows.is_empty() && self.gone.is_empty() && self.answers.is_empty() && self.splits.is_none()
    }

    /// With what the clock says now, if any of its windows says since when it's so.
    fn timed(mut self) -> Self {
        if self.windows.iter().any(|window| window.since.is_some()) {
            let clock = SystemTime::now().duration_since(UNIX_EPOCH).ok();
            self.clock = clock.and_then(|clock| clock.as_millis().try_into().ok());
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub number: u32,
    pub pane: Pane,
    pub awake: bool,
    /// None if it sleeps, or if its server didn't say.
    pub status: Option<WindowStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub details: Option<Details>,
    /// Whether its program reports how it is by itself. None if its server doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub reports: Option<bool>,
    /// None if its server doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub doing: Option<Doing>,
    /// Since when it's as `details` say, as in `Doing`. That one comes from the server before the details that it's
    /// about, and a line may be written between the two, with the time of what the next line has. None if its server
    /// doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub since: Option<u64>,
    /// Who began what goes on there, and whether a window showed it since. None if its server doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub past: Option<Past>,
    /// The questions of agents in other windows that the one here was told of, when it last said how it is.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<Question>,
    /// The last thing that its program notified. Not while some window shows it, which hears that by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<Word>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// How many came since this relay began, with this one.
    pub number: u64,
    pub text: String,
}

/// A field that this build can't read, since a newer one wrote it, is None.
fn known<'from, D: Deserializer<'from>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Value::deserialize(from).map(|value| serde_json::from_value(value).ok())
}

/// Which windows are one, from a build that may write it in another way. Then each pane is alone: None would say that
/// nothing changed.
///
/// # Errors
/// When it's no JSON at all.
pub fn shapes<'from, D: Deserializer<'from>>(from: D) -> Result<Option<Splits>, D::Error> {
    let read = |value| serde_json::from_value(value).unwrap_or_else(|why| Splits::unknown(why.to_string()));
    Value::deserialize(from).map(|value| Some(read(value)))
}

/// The part of `Status` that goes between machines. That one may change with the version of the messages, and this one
/// may only gain fields.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowStatus {
    pub shell: Option<u32>,
    #[serde(with = "text::path")]
    pub folder: Option<PathBuf>,
    pub programs: Vec<String>,
    pub title: String,
    pub shown: bool,
    pub printed: bool,
    pub rang: bool,
    /// The host of the ssh in front. Only the machine where it runs can see its arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes_to: Option<String>,
}

fn goes_to(status: &Status) -> Option<String> {
    let front = status.programs.first().filter(|program| *program == "ssh").and(status.shell)?;
    let arguments = sofya_kernel::arguments(sofya_kernel::foreground(front)?)?;
    Hop::of(&arguments).map(|hop| hop.host())
}

impl From<Status> for WindowStatus {
    fn from(status: Status) -> Self {
        let Status { shell, folder, programs, title, shown, printed, rang } = status;
        Self { shell, folder: folder.map(Into::into), programs, title, shown, printed, rang, goes_to: None }
    }
}

impl From<WindowStatus> for Status {
    fn from(status: WindowStatus) -> Self {
        let WindowStatus { shell, folder, programs, title, shown, printed, rang, goes_to: _ } = status;
        Self { shell, folder: folder.map(Into::into), programs, title, shown, printed, rang }
    }
}

/// Reads the first line that parses as this, and nothing after it.
pub fn hear<T: DeserializeOwned>(from: &mut impl Read) -> io::Result<T> {
    let (mut line, mut byte) = (vec![], [0]);
    for _ in 0..LONGEST_NOISE {
        from.read_exact(&mut byte)?;
        if byte != *b"\n" {
            line.extend(byte);
        } else if let Ok(said) = serde_json::from_slice(&line) {
            return Ok(said);
        } else {
            line.clear();
        }
    }
    Err(io::Error::new(ErrorKind::InvalidData, "there's no sofya relay at the other side"))
}

/// The first line begins with an empty one, to end whatever a shell printed without a line break.
pub fn say(line: &impl Serialize, first: bool) -> io::Result<()> {
    let start = if first { "\n" } else { "" };
    let line = format!("{start}{}\n", serde_json::to_string(line)?);
    let mut out = io::stdout().lock();
    out.write_all(line.as_bytes())?;
    out.flush()
}

pub fn relay(list: &List, arguments: &[OsString]) -> Done {
    sofya_panes::files::ask_for_more(); // it has a connection for each window that is awake
    let given = parse_with("relay", arguments, "", "", &["orders", "files"])?;
    match given.rest.as_slice() {
        [] if given.has_word("files") => files::take(list),
        [] => {
            files::sweep(list); // so that the last files don't stay for good on a machine that gets no more
            let (end, ended) = mpsc::channel();
            let (list, silent) = (list.clone(), given.has_word("orders").then(|| end.clone()));
            // On a thread of its own, since it may be stuck in a write that goes nowhere.
            thread::spawn(move || end.send(tell(&list, silent)));
            ended.recv().unwrap_or(Err(Failure::Unheard))
        }
        [window] => {
            let window = window.to_str().ok_or_else(|| Failure::Other("a window is text".into()))?;
            let (panes, splits) = list.read_windows()?;
            let found = Windows::of(&panes, &splits).find(window, None)?.pane;
            pass(list, found.ok_or_else(|| format!("{window} has more than one split: say which one by its %NUMBER"))?)
        }
        _ => Err(Failure::Usage("relay takes one window, or none for the list".into())),
    }
}

fn pass(list: &List, pane: &Pane) -> Done {
    check_read(pane)?;
    // Somebody uses it from now on, so a tab that was opened on the way to it must no longer end it. `cover` says that
    // too, for a user who goes back to it before the relay with the orders is there.
    if pane.way {
        list.cover(pane.number, false)?;
    }
    let mut server = match list.knock(pane.number)? {
        Some(server) => server,
        None => start(list, pane, None)?,
    };
    let versions = list.versions(pane.number)?.ok_or_else(|| format!("%{} doesn't say what it speaks", pane.number))?;
    say(&Greeting { machine: list.machine()?, versions }, true)?;
    // Without the buffer of `io::stdout`.
    let mut output = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let (mut input, mut to) = (Input::new()?, server.try_clone()?);
    let (end, ended) = mpsc::channel();
    let over = end.clone();
    thread::spawn(move || over.send(carry_all(&mut server, &mut output).map_err(Failure::from)));
    thread::spawn(move || {
        // Any other error is a server that is gone, and the thread above reports that.
        if carry(&mut input, &mut to).is_err_and(|error| error.kind() == ErrorKind::TimedOut) {
            let _ = end.send(Err(Failure::Silent)); // fails when that one was first
        }
        let _ = to.shutdown(Shutdown::Write);
    });
    ended.recv().unwrap_or(Err(Failure::Unheard)).map(|()| None)
}

/// Passes on what a server says until it ends, which is no failure.
fn carry_all(server: &mut UnixStream, output: &mut impl Write) -> io::Result<()> {
    match carry(server, output) {
        // Linux says this when a server ended without reading everything, after its last words were read.
        Err(error) if error.kind() == ErrorKind::ConnectionReset => Ok(()),
        done => done,
    }
}

/// The input, which fails after a long silence. When a network dies, the sshd here may hold the connection for hours.
/// The server would think that its user is watching, and tell nobody else of what happens there.
pub struct Input(File);

impl Input {
    /// Without the buffer of `io::stdin`.
    pub fn new() -> io::Result<Self> {
        Ok(Self(File::from(io::stdin().as_fd().try_clone_to_owned()?)))
    }
}

impl Read for Input {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let until = Timespec::try_from(SILENCE).map_err(io::Error::other)?;
        match poll(&mut [PollFd::new(&self.0, PollFlags::IN)], Some(&until))? {
            0 => Err(ErrorKind::TimedOut.into()),
            _ => self.0.read(bytes),
        }
    }
}

/// Copies until the end. `io::copy` would use `splice` on Linux, which holds the lock of a pipe while it waits for more
/// to come. The sshd that reads that pipe would stop, and its whole connection with it.
pub fn carry(from: &mut impl Read, to: &mut impl Write) -> io::Result<()> {
    let mut bytes = vec![0; 1 << 16];
    loop {
        match from.read(&mut bytes) {
            Ok(0) => return Ok(()),
            Ok(size) => to.write_all(&bytes[..size])?,
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

enum Event {
    Listed,
    Status(u32, Box<Status>),
    Details(u32, Box<Details>, Option<bool>),
    Doing(u32, Doing),
    Past(u32, Past),
    /// Comes before what it does next.
    Asked(u32, Vec<Question>),
    /// It rang, or sent this notification.
    Word(u32, String),
    Over(u32),
    Answered(Answer),
    /// Nobody listens any more.
    Left,
}

/// What the server of a window said since this connected to it.
#[derive(Clone, Default)]
struct Heard {
    details: Option<Details>,
    reports: Option<bool>,
    doing: Option<Doing>,
    since: Option<u64>,
    past: Option<Past>,
    asked: Vec<Question>,
    word: Option<Word>,
}

impl Heard {
    fn of(self, pane: &Pane, awake: bool, status: Option<WindowStatus>) -> Window {
        let Self { details, reports, doing, since, past, asked, word } = self;
        let (number, pane) = (pane.number, pane.clone());
        Window { number, pane, awake, status, details, reports, doing, since, past, asked, word }
    }

    /// The details that its server says now. What it said last of the time was for these.
    fn take(&mut self, details: Details, reports: Option<bool>) {
        self.since = self.doing.as_ref().map(|doing| doing.since);
        (self.details, self.reports) = (Some(details), reports);
    }
}

/// Runs until nobody reads this any more, or until the orders end. With `silent` it takes orders, and tells that one
/// when the other side goes silent.
fn tell(list: &List, silent: Option<Sender<Done>>) -> Done {
    let machine = list.machine()?;
    let (tell, told) = mpsc::channel();
    watch(list, &tell)?;
    let orders = silent.map(|silent| take_orders(list, &tell, silent)).transpose()?;
    let done = report(list, &machine, &tell, &told);
    // The windows that the app wanted closed as it left may still be closing.
    if let Some(orders) = orders {
        let _ = orders.join(); // one that panicked said so
    }
    done
}

/// What the list said when it was last read.
#[derive(Default)]
struct Listed {
    panes: Vec<Pane>,
    splits: Splits,
    /// The same, while the other side wasn't told.
    changed: Option<Splits>,
}

impl Listed {
    fn read(&mut self, list: &List, before: Option<&BTreeMap<u32, Window>>) -> io::Result<()> {
        let (panes, splits) = list.read_windows()?;
        self.panes = keep_known(panes, before);
        // If the file makes no sense, each pane is a window here, and so it is for the other side: the next split begins
        // from what its user sees.
        if splits != self.splits {
            self.changed = Some(splits.clone());
            self.splits = splits;
        }
        Ok(())
    }
}

fn report(list: &List, machine: &str, tell: &Sender<Event>, told: &Receiver<Event>) -> Done {
    let mut answers = vec![];
    // The awake windows, with their status once they told it.
    let mut awake: HashMap<u32, Option<WindowStatus>> = HashMap::new();
    // Those whose server exists and doesn't answer.
    let mut hung = HashSet::new();
    let mut heard: HashMap<u32, Heard> = HashMap::new();
    let mut listed = Listed::default();
    let mut said: Option<BTreeMap<u32, Window>> = None;
    // Whether to read the list again now, and whether to do it again later though nothing says that it changed.
    let (mut stale, mut looks_again) = (true, false);
    // Until when to wait for the servers to answer, and when the next line may go.
    let (mut late, mut soon) = (Instant::now(), Instant::now());
    loop {
        if mem::take(&mut stale) {
            looks_again = false;
            match listed.read(list, said.as_ref()) {
                Ok(()) => {}
                Err(error) if said.is_none() => return Err(error.into()),
                Err(_) => looks_again = true, // this program may be out of files for a moment, and that ended no window
            }
            hung.clear();
            for number in listed.panes.iter().map(|pane| pane.number) {
                if awake.contains_key(&number) {
                    continue;
                }
                match reach(list, number, tell) {
                    Ok(true) => {
                        awake.insert(number, None);
                        late = Instant::now() + MOMENT;
                    }
                    Ok(false) => {}
                    Err(error) => {
                        looks_again = true;
                        // A window that slept is still taken to sleep.
                        let was_awake = said.as_ref().and_then(|said| said.get(&number)).is_none_or(|was| was.awake);
                        if was_awake || error.kind() == ErrorKind::WouldBlock {
                            hung.insert(number);
                        }
                    }
                }
            }
        }
        let until = if awake.values().any(Option::is_none) { soon.max(late) } else { soon };
        let left = until.saturating_duration_since(Instant::now());
        let waits = !left.is_zero() && answers.is_empty(); // somebody is waiting for an answer
        if !waits {
            let window = |pane: &Pane| {
                let is_awake = awake.contains_key(&pane.number) || hung.contains(&pane.number);
                let status = awake.get(&pane.number).cloned().flatten();
                heard.get(&pane.number).cloned().unwrap_or_default().of(pane, is_awake, status)
            };
            let now = listed.panes.iter().map(|pane| (pane.number, window(pane))).collect();
            let home = if said.is_none() { env::home_dir() } else { None };
            let (answers, splits) = (mem::take(&mut answers), listed.changed.take());
            let news = News { splits, home, answers, ..compare(machine, said.as_ref(), &now) }.timed();
            if said.is_none() || !news.is_empty() {
                say(&news, said.is_none())?;
                soon = Instant::now() + PACE;
            }
            said = Some(now);
        }
        let event = match waits {
            true => told.recv_timeout(left),
            false if !looks_again => told.recv().map_err(Into::into),
            false => told.recv_timeout(AGAIN),
        };
        let first = match event {
            Err(RecvTimeoutError::Timeout) => {
                stale = !waits; // nothing tells when a server stops hanging
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return Err(Failure::Unheard),
            Ok(event) => event,
        };
        for event in iter::once(first).chain(told.try_iter()) {
            match event {
                Event::Listed => stale = true,
                Event::Status(number, status) => {
                    let goes_to = goes_to(&status);
                    awake.insert(number, Some(WindowStatus { goes_to, ..(*status).into() }));
                }
                Event::Details(number, news, reports) => heard.entry(number).or_default().take(*news, reports),
                Event::Doing(number, news) => heard.entry(number).or_default().doing = Some(news),
                Event::Asked(number, news) => heard.entry(number).or_default().asked = news,
                Event::Past(number, news) => heard.entry(number).or_default().past = Some(news),
                Event::Word(number, text) => {
                    let word = &mut heard.entry(number).or_default().word;
                    *word = Some(Word { number: word.as_ref().map_or(0, |word| word.number) + 1, text });
                }
                Event::Over(number) => {
                    awake.remove(&number);
                    heard.remove(&number);
                    stale = true;
                }
                // The news of the change itself may come later than its answer, so the list is read again first.
                Event::Answered(answer) => {
                    answers.push(answer);
                    stale = true;
                }
                Event::Left => return Err(Failure::Unheard),
            }
        }
    }
}

/// Keeps what was known of a window whose file can't be read now: whoever hears that a window is gone closes its tab.
/// One that was never read is left out.
fn keep_known(read: Vec<Pane>, before: Option<&BTreeMap<u32, Window>>) -> Vec<Pane> {
    let known = |number: u32| before.and_then(|before| before.get(&number)).map(|window| window.pane.clone());
    read.into_iter().filter_map(|pane| if pane.damage.is_none() { Some(pane) } else { known(pane.number) }).collect()
}

fn compare(machine: &str, before: Option<&BTreeMap<u32, Window>>, now: &BTreeMap<u32, Window>) -> News {
    let changed = now.iter().filter(|(number, window)| before.and_then(|before| before.get(number)) != Some(window));
    let gone = before.into_iter().flat_map(BTreeMap::keys).filter(|number| !now.contains_key(number));
    News {
        machine: machine.into(),
        windows: changed.map(|(_, window)| window.clone()).collect(),
        gone: gone.copied().collect(),
        splits: None,
        home: None,
        answers: vec![],
        clock: None,
    }
}

/// On a thread of its own, which ends with the program.
fn take_orders(list: &List, tell: &Sender<Event>, silent: Sender<Done>) -> io::Result<JoinHandle<()>> {
    let (list, tell, input) = (list.clone(), tell.clone(), BufReader::new(Input::new()?));
    Ok(thread::spawn(move || {
        let answers = tell.clone();
        // A send fails when the program is ending.
        let ended = obey(&list, input, &move |answer| drop(answers.send(Event::Answered(answer))));
        if ended.is_err_and(|error| error.kind() == ErrorKind::TimedOut) {
            let _ = silent.send(Err(Failure::Silent));
        }
        let _ = tell.send(Event::Left);
    }))
}

/// Tells of each change in the list, and of the moment when nobody reads the output any more.
fn watch(list: &List, tell: &Sender<Event>) -> io::Result<()> {
    let changes = Changes::of(list.folder())?;
    let listed = tell.clone();
    // These end with the program.
    thread::spawn(move || {
        while changes.wait().is_ok() {
            thread::sleep(TOGETHER);
            if listed.send(Event::Listed).is_err() {
                break;
            }
        }
    });
    let left = tell.clone();
    thread::spawn(move || {
        let _ = wait(None, None);
        left.send(Event::Left)
    });
    Ok(())
}

/// Listens to this window on a thread, if it's awake.
fn reach(list: &List, pane: u32, tell: &Sender<Event>) -> io::Result<bool> {
    let Some(server) = list.knock(pane)? else { return Ok(false) };
    follow(list, pane, server, tell.clone()).map(|()| true)
}

/// Tells how the shell of a pane is, each time that it changes. A server of a version that isn't shared only tells when
/// it's gone.
fn follow(list: &List, pane: u32, mut server: UnixStream, tell: Sender<Event>) -> io::Result<()> {
    let (list, version) = (list.clone(), list.version(pane)?);
    let follows = move || {
        let mut hello = vec![];
        if let Some(version) = version {
            pack(&Request::Hello(version), &mut hello)?;
            pack(&Request::Watch, &mut hello)?;
            if version >= COMMANDS {
                pack(&Request::Follow, &mut hello)?;
            }
        }
        let mut inbox = Inbox::default();
        let mut hears = server.write_all(&hello).is_ok();
        while hears {
            let reply = inbox.take();
            if matches!(reply, Ok(Some(Reply::Details(_) | Reply::Reported { .. } | Reply::Doing(_)))) {
                drop(tell.send(Event::Asked(pane, asked(&list, pane))));
            }
            match reply {
                Ok(Some(Reply::Status(status))) => drop(tell.send(Event::Status(pane, status))),
                Ok(Some(Reply::Details(details))) => drop(tell.send(Event::Details(pane, details, None))),
                Ok(Some(Reply::Reported { details, reports, .. })) => {
                    drop(tell.send(Event::Details(pane, details, Some(reports))));
                }
                Ok(Some(Reply::Doing(doing))) => drop(tell.send(Event::Doing(pane, doing))),
                Ok(Some(Reply::Past(past))) => drop(tell.send(Event::Past(pane, past))),
                Ok(Some(Reply::Bell)) => drop(tell.send(Event::Word(pane, String::new()))),
                Ok(Some(Reply::Notice(Notice { title, body }))) => {
                    let text = if body.is_empty() { title } else { body };
                    drop(tell.send(Event::Word(pane, text.chars().take(LONGEST_WORD).collect())));
                }
                Ok(Some(_)) => {}
                Ok(None) => hears = inbox.fill(&mut server).unwrap_or(false),
                Err(_) => hears = false,
            }
        }
        drop(tell.send(Event::Over(pane)));
        Ok::<_, io::Error>(())
    };
    thread::Builder::new().spawn(follows).map(drop)
}

#[cfg(test)]
mod tests {
    use sofya_wire::{Activity, Stop};

    use super::*;

    #[test]
    fn a_server_that_ends_with_something_unread_ends_well() {
        let (mut here, mut server) = UnixStream::pair().unwrap();
        server.write_all(b"the last").unwrap();
        here.write_all(b"nobody reads this").unwrap();
        drop(server);
        let mut said = vec![];
        carry_all(&mut here, &mut said).unwrap();
        assert_eq!(said, b"the last");
    }

    /// The other side may be another build, so these lines may only gain fields.
    #[test]
    fn what_a_line_says_stays_as_it_is() {
        let greeting = Greeting { machine: "a1".into(), versions: 1..=3 };
        let line = r#"{"machine":"a1","versions":{"start":1,"end":3}}"#;
        assert_eq!(serde_json::to_string(&greeting).unwrap(), line);
        let status = WindowStatus {
            shell: Some(7),
            folder: Some("/a".into()),
            programs: vec!["vim".into()],
            title: "t".into(),
            shown: true,
            printed: false,
            rang: true,
            goes_to: None,
        };
        let pane = Pane { session: "notes".into(), folder: Some("/a".into()), ..Pane::default() };
        let window = Window {
            number: 17,
            pane: Pane { number: 0, ..pane },
            awake: true,
            status: Some(status),
            details: None,
            reports: None,
            doing: None,
            since: None,
            past: None,
            asked: vec![],
            word: None,
        };
        let mut news = compare("a1", None, &BTreeMap::new());
        (news.windows, news.gone) = (vec![window], vec![3]);
        let line = concat!(
            r#"{"machine":"a1","windows":[{"number":17,"pane":{"session":"notes","name":"","order":0,"folder":"/a","#,
            r#""command":[],"rerun":false,"visited":0,"size":null},"awake":true,"status":{"shell":7,"#,
            r#""folder":"/a","programs":["vim"],"title":"t","shown":true,"printed":false,"rang":true}}],"gone":[3]}"#
        );
        assert_eq!(serde_json::to_string(&news).unwrap(), line);
        assert_eq!(serde_json::from_str::<News>(line).unwrap(), news);
        let shapes = r#"{"windows":[{"shape":{"across":0.5,"first":17,"second":19}}]}"#;
        let split = News { splits: serde_json::from_str(shapes).unwrap(), ..news.clone() };
        let whole = line.replace(r#""gone":[3]"#, &format!(r#""gone":[3],"splits":{shapes}"#));
        assert_eq!(serde_json::to_string(&split).unwrap(), whole);
        assert_eq!(serde_json::from_str::<News>(&whole).unwrap(), split);
        let newer = serde_json::from_str::<News>(&whole.replace("across", "around")).unwrap();
        assert!(newer.splits.is_some_and(|splits| splits.damage().is_some()), "from one that splits in other ways");
        let newer = line.replace(r#""gone""#, r#""later":{"a":1},"gone""#);
        assert_eq!(serde_json::from_str::<News>(&newer).unwrap(), news, "from a build that says more");
        let blocked = Stop::Blocked { kind: "question".into(), why: "tea?".into() };
        let details = Details { at_prompt: Some(false), activity: Activity::Stopped(blocked) };
        news.windows[0].details = Some(details);
        let said =
            r#","details":{"at_prompt":false,"activity":{"Stopped":{"Blocked":{"kind":"question","why":"tea?"}}}}}],"#;
        let line = line.replace("}],", said);
        assert_eq!(serde_json::to_string(&news).unwrap(), line);
        assert_eq!(serde_json::from_str::<News>(&line).unwrap(), news);
        news.windows[0].word = Some(Word { number: 2, text: "ready".into() });
        let line = line.replace("}],", r#","word":{"number":2,"text":"ready"}}],"#);
        assert_eq!(serde_json::to_string(&news).unwrap(), line);
        assert_eq!(serde_json::from_str::<News>(&line).unwrap(), news);
        news.windows[0].reports = Some(false);
        let line = line.replace(r#","word""#, r#","reports":false,"word""#);
        assert_eq!(serde_json::to_string(&news).unwrap(), line);
        assert_eq!(serde_json::from_str::<News>(&line).unwrap(), news);
        news.windows[0].past = Some(Past { by_hand: true, seen: false });
        let told = line.replace(r#","word""#, r#","past":{"by_hand":true,"seen":false},"word""#);
        assert_eq!(serde_json::to_string(&news).unwrap(), told);
        assert_eq!(serde_json::from_str::<News>(&told).unwrap(), news);
        news.windows[0].asked = vec![Question { pane: 18, told: 5 }];
        let told = told.replace(r#","word""#, r#","asked":[{"pane":18,"told":5}],"word""#);
        assert_eq!(serde_json::to_string(&news).unwrap(), told);
        assert_eq!(serde_json::from_str::<News>(&told).unwrap(), news);
        (news.windows[0].since, news.clock) = (Some(40), Some(90));
        let timed =
            told.replace(r#","past""#, r#","since":40,"past""#).replace(r#""gone":[3]"#, r#""gone":[3],"clock":90"#);
        assert_eq!(serde_json::to_string(&news).unwrap(), timed);
        assert_eq!(serde_json::from_str::<News>(&timed).unwrap(), news);
        (news.windows[0].since, news.clock) = (None, None);
        news.windows[0].asked = vec![];
        (news.windows[0].past, news.windows[0].details) = (None, None);
        let newer = line.replace("Blocked", "Asleep");
        assert_eq!(serde_json::from_str::<News>(&newer).unwrap(), news, "from one that stops in other ways");
        news.windows[0].reports = None;
        let newer = newer.replace(r#""reports":false"#, r#""reports":{"since":1}"#);
        assert_eq!(serde_json::from_str::<News>(&newer).unwrap(), news, "and from one that says more of who reports");
    }

    /// A server says since when and then how it is, and a line may be written between the two. Whoever reads it takes
    /// the same state since another time for another one, so the time of a state is the one that came before it.
    #[test]
    fn the_time_of_a_state_is_the_one_that_its_server_said_before_it() {
        let done = || Details { at_prompt: Some(false), activity: Activity::Stopped(Stop::Done(String::new())) };
        let mut heard = Heard::default();
        let window = |heard: &Heard| heard.clone().of(&Pane::default(), true, None);
        heard.doing = Some(Doing { words: String::new(), since: 40 });
        heard.take(done(), Some(true));
        assert_eq!(window(&heard).since, Some(40));
        heard.doing = Some(Doing { words: "Tests".into(), since: 90 });
        let between = window(&heard);
        assert_eq!((between.since, between.details), (Some(40), Some(done())), "the new time is of what comes next");
        heard.take(Details { at_prompt: Some(false), activity: Activity::Working }, Some(true));
        assert_eq!(window(&heard).since, Some(90));
        let mut old = Heard::default();
        old.take(done(), None);
        assert_eq!(window(&old).since, None, "from a server that doesn't say");
        // A line says what its clock shows only for a time that is in it.
        let line = |window| News { windows: vec![window], ..compare("a1", None, &BTreeMap::new()) }.timed();
        assert_eq!(line(window(&old)).clock, None);
        assert!(line(window(&heard)).clock.is_some_and(|clock| clock > 90));
    }

    #[test]
    fn what_a_shell_prints_before_is_skipped_and_what_comes_after_stays() {
        let mut said =
            "Welcome {\"to\":1}\nno line break\n{\"machine\":\"a\",\"versions\":{\"start\":1,\"end\":2}}\nbytes"
                .as_bytes();
        assert_eq!(hear::<Greeting>(&mut said).unwrap(), Greeting { machine: "a".into(), versions: 1..=2 });
        assert_eq!(said, b"bytes");
        assert!(hear::<Greeting>(&mut b"sofya: not found\n".as_slice()).is_err());
    }
}
