//! What a window on another machine hears of the ones here, by an ssh that runs this.
//!
//! `sofya relay WINDOW` is the way to the server of one: it begins with a line that says who speaks, a `Greeting`, and from
//! then on what comes in goes to the server and what that says comes out, byte by byte. `sofya relay` tells of
//! all of them, a line of `News` each time that something changes, and with `--orders` it also does what its input says: see
//! `orders.rs`. `sofya relay --files` takes files: see `files.rs`.
//!
//! Whoever is at the other side says something every now and then, whatever it is, as an empty line or a `Seen`: after half a minute of
//! silence it's taken for gone.
//!
//! The lines are JSON, since the two machines may have builds of different ages: a field never changes its meaning, and
//! whoever reads one leaves out what it doesn't know. A shell there may print something of its own before the first, so
//! what makes no sense is skipped.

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
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Deserializer, Serialize, de::DeserializeOwned};
use serde_json::Value;
use sofya_kernel::Changes;
use sofya_panes::{List, Pane, find, text};
use sofya_wire::{COMMANDS, Details, Doing, Inbox, Notice, Past, Reply, Request, Status, pack};

use crate::{
    Done, Failure, check_read,
    drive::start,
    far::Hop,
    files,
    orders::{Answer, obey},
    parse_with,
    talk::wait,
};

/// More changes may come right after one, as when a server starts.
const TOGETHER: Duration = Duration::from_millis(30);
/// How long to wait for the servers just found to say how they are. They take a few milliseconds.
const MOMENT: Duration = Duration::from_millis(200);
/// Between two looks at a server that hangs.
const AGAIN: Duration = Duration::from_secs(1);
/// The least between two lines, for a program that never stops changing its title.
const PACE: Duration = Duration::from_millis(100);
/// How long the other side may say nothing before it's taken for gone. A window says something every `BEAT`.
const SILENCE: Duration = Duration::from_secs(30);
/// Three times as often, as a network may lose some.
pub const BEAT: Duration = Duration::from_secs(10);
/// What a shell may print before it runs a command, in bytes, for whoever waits for the first line.
const LONGEST_NOISE: usize = 1 << 20;
/// Of what a program notifies, in characters. No notification shows more.
const LONGEST_WORD: usize = 256;

/// The first line of `sofya relay WINDOW`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Greeting {
    /// See `List::machine`.
    pub machine: String,
    /// Those of the messages that the server speaks: `sofya_wire::shared` says in which one to begin.
    pub versions: RangeInclusive<u32>,
}

/// A line of `sofya relay`. The first has all the windows, and any other those that changed since the one before.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct News {
    pub machine: String,
    pub windows: Vec<Window>,
    /// Those that are on the list no more.
    pub gone: Vec<u32>,
    /// Of its user there, as a prompt calls it `~`. The first line has it, unless that machine doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<PathBuf>,
    /// To what was ordered, whose changes are in this line or in one before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<Answer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub number: u32,
    /// As the list has it.
    pub pane: Pane,
    pub awake: bool,
    /// None if it sleeps, or if its server doesn't say.
    pub status: Option<WindowStatus>,
    /// The same.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub details: Option<Details>,
    /// Whether its program says how it is by itself. None if its server doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub reports: Option<bool>,
    /// More of what goes on there. None if its server doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub doing: Option<Doing>,
    /// What only somebody who was there would know of that. None if its server doesn't tell.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "known")]
    pub past: Option<Past>,
    /// What its program had to say last, to a user who may be elsewhere. Not while a window shows it, which hears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<Word>,
}

/// A bell, or a notification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// How many came, up to this one, since this relay began.
    pub number: u64,
    /// Empty for a bell.
    pub text: String,
}

/// None for what a newer build may say.
fn known<'from, D: Deserializer<'from>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Value::deserialize(from).map(|value| serde_json::from_value(value).ok())
}

/// A `Status`, which may change with the version of the messages. What this one has stays as it is, and more may come.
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
    /// The host where the ssh in front goes. Only that machine can tell by what it was started with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goes_to: Option<String>,
}

/// Of a window of this machine: its processes are here.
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

/// The first line that is one of these. It takes nothing of what comes after it.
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

/// Begins with an empty one, or what was printed before with no line break would be a part of it.
pub fn say(line: &impl Serialize, first: bool) -> io::Result<()> {
    let start = if first { "\n" } else { "" };
    let line = format!("{start}{}\n", serde_json::to_string(line)?);
    let mut out = io::stdout().lock();
    out.write_all(line.as_bytes())?;
    out.flush()
}

pub fn relay(list: &List, arguments: &[OsString]) -> Done {
    sofya_panes::files::ask_for_more(); // it has a link to each window that is awake
    let given = parse_with("relay", arguments, "", "", &["orders", "files"])?;
    match given.rest.as_slice() {
        [] if given.has_word("files") => files::take(list),
        [] => {
            files::sweep(list); // or the last of them would stay for good
            let (end, ended) = mpsc::channel();
            let (list, silent) = (list.clone(), given.has_word("orders").then(|| end.clone()));
            // On a thread of its own, which may be stuck saying something that goes nowhere.
            thread::spawn(move || end.send(tell(&list, silent)));
            ended.recv().unwrap_or(Err(Failure::Unheard))
        }
        [window] => {
            let window = window.to_str().ok_or_else(|| Failure::Other("a window is text".into()))?;
            pass(list, find(&list.read_all()?, window)?)
        }
        _ => Err(Failure::Usage("relay takes one window, or none for the list".into())),
    }
}

/// Until the server hangs up, or whoever is at the other side does.
fn pass(list: &List, pane: &Pane) -> Done {
    check_read(pane)?;
    // Somebody is in it from now on, and no tab that came by it is to end what they do there. Whoever goes back to it with no way here
    // yet can say so by nothing else.
    if pane.way {
        list.cover(pane.number, false)?;
    }
    let mut server = match list.knock(pane.number)? {
        Some(server) => server,
        // With no size: it begins with the one of the window that is about to show it.
        None => start(list, pane, None)?,
    };
    let versions = list.versions(pane.number)?.ok_or_else(|| format!("%{} doesn't say what it speaks", pane.number))?;
    say(&Greeting { machine: list.machine()?, versions }, true)?;
    // Not by `io::stdout`, which keeps some of it for later.
    let mut output = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let (mut input, mut to) = (Input::new()?, server.try_clone()?);
    let (end, ended) = mpsc::channel();
    let over = end.clone();
    thread::spawn(move || over.send(carry_all(&mut server, &mut output).map_err(Failure::from)));
    thread::spawn(move || {
        // It also fails when the server is gone, which the other way tells.
        if carry(&mut input, &mut to).is_err_and(|error| error.kind() == ErrorKind::TimedOut) {
            let _ = end.send(Err(Failure::Silent)); // it's over already
        }
        let _ = to.shutdown(Shutdown::Write);
    });
    ended.recv().unwrap_or(Err(Failure::Unheard)).map(|()| None)
}

/// All that a server says until it ends, which is no failure.
fn carry_all(server: &mut UnixStream, output: &mut impl Write) -> io::Result<()> {
    match carry(server, output) {
        // So says Linux of one that ended with something unread, once all that it said was read.
        Err(error) if error.kind() == ErrorKind::ConnectionReset => Ok(()),
        done => done,
    }
}

/// What comes in, for as long as somebody is there. When a link goes silent the sshd here may keep it for hours, and the
/// shell would be taken for one that its user sees: whoever has something to tell them would tell nobody.
pub struct Input(File);

impl Input {
    /// Not by `io::stdin`, which keeps some of it for later.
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

/// Until the end of what comes. On Linux `io::copy` would do it by `splice`, which holds the lock of a pipe for as long as
/// it waits for something to put there: the sshd that reads the pipe stops with it, and its whole connection.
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
    /// The list may be another.
    Listed,
    Status(u32, Box<Status>),
    Details(u32, Box<Details>, Option<bool>),
    Doing(u32, Doing),
    Past(u32, Past),
    /// It rang, or notified with this.
    Word(u32, String),
    /// Its server is gone.
    Over(u32),
    Answered(Answer),
    /// Whoever was told all this is.
    Left,
}

/// What the server of a window said since it let this in.
#[derive(Clone, Default)]
struct Heard {
    details: Option<Details>,
    reports: Option<bool>,
    doing: Option<Doing>,
    past: Option<Past>,
    word: Option<Word>,
}

impl Heard {
    /// All that there is to tell of the window.
    fn of(self, pane: &Pane, awake: bool, status: Option<WindowStatus>) -> Window {
        let Self { details, reports, doing, past, word } = self;
        Window { number: pane.number, pane: pane.clone(), awake, status, details, reports, doing, past, word }
    }
}

/// Until whoever reads it leaves, or says that there are no more orders. With `silent` it takes them, and that hears if
/// nobody is there.
fn tell(list: &List, silent: Option<Sender<Done>>) -> Done {
    let machine = list.machine()?;
    let (tell, told) = mpsc::channel();
    watch(list, &tell)?;
    let orders = silent.map(|silent| take_orders(list, &tell, silent)).transpose()?;
    let done = report(list, &machine, &tell, &told);
    // Nobody reads it any more, and what they said to close as they left may still be closing.
    if let Some(orders) = orders {
        let _ = orders.join(); // one that panicked said so
    }
    done
}

fn report(list: &List, machine: &str, tell: &Sender<Event>, told: &Receiver<Event>) -> Done {
    let mut answers = vec![];
    // Those that are awake, with what they say of themselves once they do.
    let mut awake: HashMap<u32, Option<WindowStatus>> = HashMap::new();
    // Those whose server is there and lets nobody in, or that nobody can tell more of now.
    let mut hung = HashSet::new();
    let mut heard: HashMap<u32, Heard> = HashMap::new();
    let mut panes = vec![];
    let mut said: Option<BTreeMap<u32, Window>> = None;
    // Whether to read the list, and whether to do that again though nothing tells of a change.
    let (mut stale, mut looks_again) = (true, false);
    // Until when the servers may take to answer, and until when it's too soon for another line.
    let (mut late, mut soon) = (Instant::now(), Instant::now());
    loop {
        if mem::take(&mut stale) {
            looks_again = false;
            match list.read_all() {
                Ok(read) => panes = keep_known(read, said.as_ref()),
                Err(error) if said.is_none() => return Err(error.into()),
                Err(_) => looks_again = true, // this program may have no files left for a moment, and nothing ended for that
            }
            hung.clear();
            for number in panes.iter().map(|pane| pane.number) {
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
                        // One that slept goes on sleeping, as far as anyone knows.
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
        let waits = !left.is_zero() && answers.is_empty(); // somebody is looking at what comes of those
        if !waits {
            let window = |pane: &Pane| {
                let is_awake = awake.contains_key(&pane.number) || hung.contains(&pane.number);
                let status = awake.get(&pane.number).cloned().flatten();
                heard.get(&pane.number).cloned().unwrap_or_default().of(pane, is_awake, status)
            };
            let now = panes.iter().map(|pane| (pane.number, window(pane))).collect();
            let home = if said.is_none() { env::home_dir() } else { None };
            let news = News { answers: mem::take(&mut answers), home, ..compare(machine, said.as_ref(), &now) };
            if said.is_none() || !(news.windows.is_empty() && news.gone.is_empty() && news.answers.is_empty()) {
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
                stale = !waits; // nobody tells when one that hangs goes on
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
                Event::Details(number, news, reports) => {
                    let heard = heard.entry(number).or_default();
                    (heard.details, heard.reports) = (Some(*news), reports);
                }
                Event::Doing(number, news) => heard.entry(number).or_default().doing = Some(news),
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
                // The system may tell of what it did only later, and the answer would come first.
                Event::Answered(answer) => {
                    answers.push(answer);
                    stale = true;
                }
                Event::Left => return Err(Failure::Unheard),
            }
        }
    }
}

/// What was read of each. One whose file can't be read is as it was before, and it's in no list if nobody ever knew more of it:
/// whoever hears that it's gone closes its tab.
fn keep_known(read: Vec<Pane>, before: Option<&BTreeMap<u32, Window>>) -> Vec<Pane> {
    let known = |number: u32| before.and_then(|before| before.get(&number)).map(|window| window.pane.clone());
    read.into_iter().filter_map(|pane| if pane.damage.is_none() { Some(pane) } else { known(pane.number) }).collect()
}

/// What's another by now.
fn compare(machine: &str, before: Option<&BTreeMap<u32, Window>>, now: &BTreeMap<u32, Window>) -> News {
    let changed = now.iter().filter(|(number, window)| before.and_then(|before| before.get(number)) != Some(window));
    let gone = before.into_iter().flat_map(BTreeMap::keys).filter(|number| !now.contains_key(number));
    News {
        machine: machine.into(),
        windows: changed.map(|(_, window)| window.clone()).collect(),
        gone: gone.copied().collect(),
        home: None,
        answers: vec![],
    }
}

/// Does them on a thread of its own, which ends with the program.
fn take_orders(list: &List, tell: &Sender<Event>, silent: Sender<Done>) -> io::Result<JoinHandle<()>> {
    let (list, tell, input) = (list.clone(), tell.clone(), BufReader::new(Input::new()?));
    Ok(thread::spawn(move || {
        let answers = tell.clone();
        // It fails when the program ends.
        let ended = obey(&list, input, &move |answer| drop(answers.send(Event::Answered(answer))));
        if ended.is_err_and(|error| error.kind() == ErrorKind::TimedOut) {
            let _ = silent.send(Err(Failure::Silent)); // the same
        }
        let _ = tell.send(Event::Left); // the same
    }))
}

/// Tells of each change in the list, and when nobody reads this any more.
fn watch(list: &List, tell: &Sender<Event>) -> io::Result<()> {
    let changes = Changes::of(list.folder())?;
    let listed = tell.clone();
    // They end with the program.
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

/// Has a thread hear of this window, if it's awake.
fn reach(list: &List, pane: u32, tell: &Sender<Event>) -> io::Result<bool> {
    let Some(server) = list.knock(pane)? else { return Ok(false) };
    follow(pane, server, list.version(pane)?, tell.clone()).map(|()| true)
}

/// Tells how the shell of a pane is, each time that it changes. One of another version says nothing, until it's gone.
fn follow(pane: u32, mut server: UnixStream, version: Option<u32>, tell: Sender<Event>) -> io::Result<()> {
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
            match inbox.take() {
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

    /// Another build may be at the other side: what's here is only added to.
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
            past: None,
            word: None,
        };
        let mut news = News { machine: "a1".into(), windows: vec![window], gone: vec![3], home: None, answers: vec![] };
        let line = concat!(
            r#"{"machine":"a1","windows":[{"number":17,"pane":{"session":"notes","name":"","order":0,"folder":"/a","#,
            r#""command":[],"rerun":false,"visited":0,"size":null},"awake":true,"status":{"shell":7,"#,
            r#""folder":"/a","programs":["vim"],"title":"t","shown":true,"printed":false,"rang":true}}],"gone":[3]}"#
        );
        assert_eq!(serde_json::to_string(&news).unwrap(), line);
        assert_eq!(serde_json::from_str::<News>(line).unwrap(), news);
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
        (news.windows[0].past, news.windows[0].details) = (None, None);
        let newer = line.replace("Blocked", "Asleep");
        assert_eq!(serde_json::from_str::<News>(&newer).unwrap(), news, "from one that stops in other ways");
        news.windows[0].reports = None;
        let newer = newer.replace(r#""reports":false"#, r#""reports":{"since":1}"#);
        assert_eq!(serde_json::from_str::<News>(&newer).unwrap(), news, "and from one that says more of who reports");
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
