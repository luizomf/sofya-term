//! The other machines whose windows have a tab here. Each has an ssh that follows its list, by `sofya relay --orders`,
//! and does there what's asked for here. The way to a shell of it is another one, in `far/pipe.rs`, and both go by one
//! connection. So does what's pasted or dropped into one of its tabs, in `far/courier.rs`, and a page that it has for itself,
//! in `far/page.rs`.
//!
//! The app goes on knowing its windows by a number and its sessions by a name, so those of a machine get some that nothing
//! here has: the number has that of the machine above `SHIFT`, and the name ends in it, after a mark that no name can
//! have. A machine is the one that says so itself, by `List::machine`, whatever it was called to get there.
//!
//! What each was like is written down, for when there's no way to it.

mod courier;
mod follower;
mod key;
mod page;
mod pipe;

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    ffi::OsString,
    fs,
    io::{self, Write as _},
    mem,
    os::unix::{ffi::OsStrExt as _, net::UnixStream},
    path::{Path, PathBuf},
    process::{self, ChildStdin, Command},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use sofya_cli::{Answer, Hop, News, Order, Ordered, Window, ssh};
use sofya_panes::{List, Pane, check_session, make_private, readable, replace};
use sofya_wire::{Details, Doing, Past, Status};

use crate::{Outcome, missing::Prompt, open::open, quit::is_host};
pub use courier::{Courier, Load};
use follower::Nudge;
pub use page::Page;
use page::{Port, Shared};
pub use pipe::{Pipe, Verdict};

/// Where the number of the machine begins. No list gets to a million windows.
const SHIFT: u32 = 20;
/// One more than the last number that a machine may have: above it, the number of a window would be that of another machine's, or
/// of one of this machine.
const SLOTS: u32 = 1 << (u32::BITS - SHIFT);
/// How many windows of a machine are known here, and how long what it says of one may be, in bytes.
const MOST_WINDOWS: usize = 1 << 10;
const LONGEST_WINDOW: usize = 1 << 16;
/// How long what it says of all of them may be, in bytes: that much is kept, drawn and written down for each machine. A window
/// takes some 250 of them, and one with an agent that asks something a few times that.
const MOST_LIST: usize = 1 << 20;
/// How many things that programs there had to say wait for the app, and how long one may be, in bytes.
const MOST_WORDS: usize = 64;
const LONGEST_WORD: usize = 1 << 10;
/// How much of what the machines say is written down in a second, in bytes. Each time takes all of them, and a machine changes
/// what it says as often as it likes: a list of a hundred windows, some 30 KB, waits half a second for the next time, and the longest
/// that one machine may have 16 seconds.
const MOST_WRITTEN: u64 = 1 << 16;
/// How long the word that a machine says for itself may be, in bytes. One that Sofya makes has 32.
const LONGEST_ID: usize = 64;
/// The same of the folder of its user there.
const LONGEST_HOME: usize = 1 << 10;
/// How many other ways to a machine are kept, the last ones that its user took.
const MOST_WAYS: usize = 8;
/// Of the name of a machine that another one led to, in letters: a tab has room for some forty.
const LONGEST_LED: usize = 24;
/// Before the number of the machine, in the name of a session.
const MARK: char = '\u{1f}';
/// What the path of a socket may have, less what ssh puts after it while it makes one.
const LONGEST_PATH: usize = 104 - 20;

/// The machine that this window is of. None for this one.
pub const fn machine_of(pane: u32) -> Option<u32> {
    match pane >> SHIFT {
        0 => None,
        slot => Some(slot),
    }
}

/// As the machine itself numbers it.
pub const fn number(pane: u32) -> u32 {
    pane & ((1 << SHIFT) - 1)
}

/// What a session is called where it is.
pub fn name(session: &str) -> &str {
    session.split_once(MARK).map_or(session, |(name, _)| name)
}

/// What a window is called wherever it's named: `home:1`, as `-t` takes it, and `home:1 · garden` if it's on another machine,
/// where it's `sofya --host garden` that takes it.
pub fn address(session: &str, number: usize, host: Option<&str>) -> String {
    let host = host.map_or_default(|host| format!(" · {host}"));
    format!("{}:{number}{host}", name(session))
}

/// The machine that this session is of. None for this one.
pub fn machine_of_session(session: &str) -> Option<u32> {
    session.split_once(MARK)?.1.parse().ok()
}

/// The name that a session of the machine of this window has here.
pub fn session_like(pane: u32, name: &str) -> String {
    machine_of(pane).map_or_else(|| name.into(), |slot| format!("{name}{MARK}{slot}"))
}

/// What the machine at the end of this way is called for whoever looks at its tabs: by the name that they gave to `ssh`. The name of
/// one that is reached through another came from that one, which may say what it likes. So it goes with the name of the first, the
/// only one that was typed here, and has nothing in it that hides that.
fn called(way: &[Hop]) -> String {
    let host = way.last().map_or_default(Hop::host);
    let [first, _, ..] = way else { return host };
    let mut name: String = host.chars().map(|letter| if letter.is_ascii_graphic() { letter } else { '?' }).collect();
    if name.len() > LONGEST_LED {
        name.truncate(LONGEST_LED);
        name.push('\u{2026}');
    }
    format!("{name} via {}", first.host())
}

/// A command that is about to run on a machine.
struct There {
    ssh: Command,
    /// The machine where it's expected to get.
    id: String,
    host: String,
}

/// What the app hears from the machines, on other threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// Something changed in one of them, or in the way to it.
    Listed,
    /// How this visit went: the number of the machine, or None if it's this one.
    Arrived(u64, Result<Option<u32>, NoWay>),
    Answered(Answer),
}

/// Why nobody got to a machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoWay {
    pub said: String,
    /// When the way is a good one, and only Sofya isn't at the end of it.
    pub bare: Option<Box<Bare>>,
}

impl<T: Into<String>> From<T> for NoWay {
    fn from(said: T) -> Self {
        Self { said: said.into(), bare: None }
    }
}

/// A machine that has no Sofya, and may have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bare {
    pub way: Vec<Hop>,
    pub there: sofya_cli::There,
}

type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// What a window does, and whether its program says so by itself, more of it, and what came before, if its server tells that.
pub type Does = (Details, Option<bool>, Option<Doing>, Option<Past>);

/// How a window is, as its machine said last.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub host: String,
    pub awake: bool,
    pub status: Option<Status>,
    /// The host where the ssh in front goes, if there's one.
    pub goes_to: Option<String>,
    /// Of its user there, if it tells.
    pub home: Option<PathBuf>,
    /// None while there's a way to it. Otherwise what ssh said, if anything.
    pub trouble: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Machine {
    /// Its number here, which no other gets.
    slot: u32,
    id: String,
    way: Vec<Hop>,
    /// The others by which its user got to it, from here.
    ways: Vec<Vec<Hop>>,
    /// The key that ssh took from it the last time, with its kind, where ssh tells: see `key.rs`.
    key: Option<String>,
    home: Option<PathBuf>,
    #[serde(serialize_with = "without_what_is_said")]
    windows: BTreeMap<u32, Window>,
    /// When the user of this app was last in each of its windows, in milliseconds since 1970 by the clock of here. Where to go
    /// back to is told by these alone: what the machine says of it is its word, and it would have any window be the last one.
    visits: BTreeMap<u32, u64>,
    /// How long what it said of each window was, in bytes.
    #[serde(skip)]
    sizes: BTreeMap<u32, usize>,
    /// What each does, which may have a question in it that's nobody else's: it isn't written down.
    #[serde(skip)]
    details: BTreeMap<u32, Does>,
    /// What programs there had to say, until the app takes it, and the number of the last of each.
    #[serde(skip)]
    words: Vec<(u32, String)>,
    #[serde(skip)]
    last_words: BTreeMap<u32, u64>,
    /// Some tab has a window of it.
    #[serde(skip)]
    is_used: bool,
    /// A tab of it is about to come.
    #[serde(skip)]
    is_expected: bool,
    /// Its windows that have a tab here, by their numbers there. None until the app says it.
    #[serde(skip)]
    tabs: Option<BTreeSet<u32>>,
    /// Those that are out of sight there, while the tab that came by them is somewhere else.
    #[serde(skip)]
    covered: BTreeSet<u32>,
    /// What it was told to close, or has yet to be, by the number of each order, until it answers: a way that was cut may
    /// have taken the order with it, and with no way there was nobody to tell. It's said again by each new way.
    #[serde(skip)]
    owed: BTreeMap<u64, Order>,
    #[serde(skip)]
    reach: Reach,
    /// This app saw whether the Sofya there, if it brought it, is as new as its own.
    #[serde(skip)]
    is_renewed: bool,
}

/// How things are with the ssh that follows it.
#[derive(Default)]
struct Reach {
    /// Which thread follows it: one that is on its way out says nothing more of it.
    turn: u64,
    /// Where its orders go. None while there's no way to it.
    orders: Option<ChildStdin>,
    /// The orders that it has yet to answer.
    asked: BTreeSet<u64>,
    /// What went wrong the last time.
    said: String,
    /// Wakes the thread that follows it, which ends when this goes. None if there's no such thread.
    nudge: Option<UnixStream>,
    /// The socket of the connection, for the others to go by.
    socket: Option<PathBuf>,
    /// The ports of this machine that go by it to pages there, each by the place of its page.
    pages: BTreeMap<String, Port>,
}

/// The machines, for all the windows of the app.
#[derive(Clone)]
pub struct Far {
    state: PathBuf,
    here: String,
    machines: Arc<Mutex<Vec<Machine>>>,
    /// Held by whoever writes them down, with when that may be done again: each machine has a thread that does.
    writes: Arc<Mutex<Option<Instant>>>,
    /// Something changed that isn't written down yet.
    unsaved: Arc<AtomicBool>,
    /// Held by a click on a page until it opens: of two on the same page, the second goes by the port of the first.
    clicks: Arc<Mutex<()>>,
    tell: Tell,
}

impl Far {
    /// With those that were written down. Nobody goes to any of them yet.
    pub fn new(list: &List, tell: impl Fn(Told) + Send + Sync + 'static) -> io::Result<Self> {
        let state = list.state().to_owned();
        let _ = fs::remove_dir_all(state.join("keys")); // of an app that crashed, if there's one
        let read = match fs::read(state.join(FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => vec![],
            read => read.map_err(|error| io::Error::new(error.kind(), format!("{FILE}: {error}")))?,
        };
        let read: Vec<Value> = serde_json::from_slice(&read).unwrap_or_default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_millis());
        let now = u64::try_from(now).unwrap_or(u64::MAX);
        let unsaved = Arc::new(AtomicBool::new(false));
        // A build from before the app kept where its user was wrote none of it down. Once, it's what each machine said last, and
        // no later than now: an agent that works there calls its user as before, and where they go from now on comes first.
        let known = |saved: Value| {
            let is_older = saved.get("visits").is_none();
            let mut machine: Machine = serde_json::from_value(saved).ok()?;
            if is_older {
                let said = machine.windows.iter().map(|(number, window)| (*number, window.pane.visited.min(now)));
                machine.visits = said.filter(|(_, visited)| *visited > 0).collect();
                unsaved.store(true, Relaxed);
            }
            Some(machine)
        };
        let mut machines: Vec<Machine> = read.into_iter().filter_map(known).collect();
        // The file is this app's own, and a number that isn't one of a machine would still name the windows of another.
        let mut slots = BTreeSet::new();
        machines.retain(|machine| (1..SLOTS).contains(&machine.slot) && slots.insert(machine.slot));
        for machine in &mut machines {
            machine.is_used = true; // until the tabs say otherwise
        }
        let machines = Arc::new(Mutex::new(machines));
        Ok(Self {
            state,
            here: list.machine()?,
            machines,
            writes: Arc::default(),
            unsaved,
            clicks: Arc::default(),
            tell: Arc::new(tell),
        })
    }

    fn machines(&self) -> MutexGuard<'_, Vec<Machine>> {
        self.machines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<T>(&self, slot: u32, look: impl FnOnce(&mut Machine) -> T) -> Option<T> {
        self.machines().iter_mut().find(|machine| machine.slot == slot).map(look)
    }

    /// The windows of those that have a tab, with the numbers and the names that they have here.
    pub fn panes(&self) -> Vec<Pane> {
        let mut panes: Vec<_> =
            self.machines().iter().filter(|machine| machine.is_used).flat_map(Machine::panes).collect();
        panes.sort_by(|one, other| {
            (&one.session, one.order, one.number).cmp(&(&other.session, other.order, other.number))
        });
        panes
    }

    /// Whether its machine says that it has it.
    pub fn is_there(&self, pane: u32) -> bool {
        let has = |machine: &mut Machine| machine.windows.contains_key(&number(pane));
        machine_of(pane).and_then(|slot| self.with(slot, has)).unwrap_or_default()
    }

    /// None if it's of this machine, or of none that is known.
    pub fn known(&self, pane: u32) -> Option<Known> {
        self.with(machine_of(pane)?, |machine| {
            let window = machine.windows.get(&number(pane));
            let status = window.and_then(|window| window.status.clone());
            let goes_to = status.as_ref().and_then(|status| status.goes_to.clone());
            Known {
                host: called(&machine.way),
                awake: window.is_some_and(|window| window.awake),
                status: status.map(Into::into),
                goes_to: goes_to.filter(|host| is_host(host)),
                home: machine.home.clone(),
                trouble: machine.reach.orders.is_none().then(|| machine.reach.said.clone()),
            }
        })
    }

    /// What the windows of those that have a tab do, as each machine said last. None for one that sleeps.
    pub fn details(&self) -> Vec<(u32, Option<Does>)> {
        self.machines().iter().filter(|machine| machine.is_used).flat_map(Machine::all_details).collect()
    }

    /// What programs in those windows had to say to their user since the last time.
    pub fn take_words(&self) -> Vec<(u32, String)> {
        self.machines().iter_mut().flat_map(|machine| mem::take(&mut machine.words)).collect()
    }

    /// Has these be followed, and no others, but for one that has yet to hear what to close: that one is followed until it
    /// answers, or for as long as `follower.rs` looks for a way. What's known of the others stays, for a tab that comes back.
    pub fn keep(&self, slots: &HashSet<u32>) {
        for machine in self.machines().iter_mut() {
            let is_shown = slots.contains(&machine.slot);
            machine.is_expected &= !is_shown;
            machine.is_used = is_shown || machine.is_expected;
            if !machine.is_used {
                machine.reach.pages.clear(); // though it may be followed for much longer, until it answers
            }
            if !machine.is_followed() {
                machine.reach = Reach::default();
            } else if machine.reach.nudge.is_none() {
                follower::keep(self.clone(), machine);
            }
        }
    }

    /// When somebody in this app was last in a window of another machine: the newest of them, or 0.
    pub fn last_visit(&self) -> u64 {
        self.machines().iter().flat_map(|machine| machine.visits.values()).copied().max().unwrap_or(0)
    }

    /// Somebody is in this window now, which is `at` by the clock of here.
    pub fn note_visit(&self, pane: u32, at: u64) {
        let Some(slot) = machine_of(pane) else { return };
        let noted = self.with(slot, |machine| {
            machine.windows.contains_key(&number(pane)).then(|| machine.visits.insert(number(pane), at)).is_some()
        });
        if noted == Some(true) {
            self.unsaved.store(true, Relaxed);
        }
    }

    /// Takes the windows that have a tab here, and those that are `covered`, and tells each machine of its own: nobody there is to
    /// end one that has.
    pub fn tell_tabs(&self, windows: &HashSet<u32>, covered: &HashSet<u32>) {
        for machine in self.machines().iter_mut() {
            let its = |windows: &HashSet<u32>| {
                windows.iter().filter(|pane| machine_of(**pane) == Some(machine.slot)).copied().map(number).collect()
            };
            let tabs = Some(its(windows));
            machine.covered = its(covered);
            // One that has a tab again isn't to close any more, whatever its machine heard of that.
            machine.owed.retain(|_, order| !matches!(order, Order::Close(pane) | Order::LetGo(pane) if windows.contains(&Self::pane(machine.slot, *pane))));
            if machine.tabs != tabs {
                machine.tabs = tabs;
                machine.say_tabs(&self.here);
            }
        }
    }

    /// Lists the windows of this one, as a tab of it is about to come back, or no more, as it won't.
    pub fn expect(&self, slot: u32, is_expected: bool) {
        self.with(slot, |machine| {
            machine.is_expected = is_expected;
            machine.is_used |= is_expected;
        });
    }

    /// How to get to the one of this window.
    pub fn way(&self, pane: u32) -> Option<Vec<Hop>> {
        self.with(machine_of(pane)?, |machine| machine.way.clone())
    }

    /// Whether a tab was of a machine at the end of this way before. What an ssh prints may ask for one only then, or when its
    /// user typed it.
    pub fn went(&self, way: &[Hop]) -> bool {
        self.machines().iter().any(|machine| machine.has(way))
    }

    /// Goes to a machine that may be new, this one, or one that has tabs. The answer is an `Arrived` with this number.
    pub fn visit(&self, way: Vec<Hop>) -> u64 {
        let visit = next();
        follower::visit(self.clone(), way, visit);
        visit
    }

    /// Goes to a machine where the shell found no Sofya, at this prompt, if that's the one at the end of this way and it's there
    /// all the same. The answer is that of `visit`.
    pub fn look_at(&self, way: Vec<Hop>, prompt: Option<Prompt>) -> u64 {
        let visit = next();
        follower::look_at(self.clone(), way, prompt, visit);
        visit
    }

    /// Puts Sofya on this machine, and then goes there. The answer is the same.
    pub fn bring(&self, bare: Bare) -> u64 {
        let visit = next();
        follower::bring(self.clone(), bare, visit);
        visit
    }

    /// Has all of them look if they're still there: the network may be another one, or have come back.
    pub fn look_again(&self) {
        for machine in self.machines().iter() {
            machine.nudge(Nudge::Moved);
        }
    }

    /// Has the one of this window looked for without waiting any longer, for somebody who wants it now.
    pub fn hurry(&self, pane: u32) {
        if let Some(slot) = machine_of(pane) {
            self.with(slot, |machine| machine.nudge(Nudge::Asked));
        }
    }

    /// Has the machine of this window do something. Its answer has the number that this returns. What a closed tab leaves to
    /// end there is no error with no way: the machine hears of it once there's one.
    pub fn order(&self, pane: u32, order: Order) -> Outcome<u64> {
        let slot = machine_of(pane).ok_or("that window is here")?;
        let id = next();
        let sent = self.with(slot, |machine| {
            let host = machine.host();
            let away = || format!("there's no way to {host} right now");
            let waits = matches!(order, Order::Close(_) | Order::LetGo(_));
            if waits {
                machine.owed.insert(id, order.clone());
            }
            let Some(to) = machine.reach.orders.as_mut() else { return if waits { Ok(()) } else { Err(away()) } };
            // The one who follows it is about to find out.
            match say(to, id, order) {
                Err(_) if !waits => return Err(away()),
                _ => drop(machine.reach.asked.insert(id)),
            }
            Ok::<_, String>(())
        });
        sent.ok_or("nobody knows that machine")??;
        Ok(id)
    }

    /// The number of the order to close this window that its machine has yet to answer, if there's one. Until then nobody knows if
    /// it's still there.
    pub fn closing(&self, pane: u32) -> Option<u64> {
        self.with(machine_of(pane)?, |machine| machine.closing(number(pane)))?
    }

    /// Changes what's known of a window before its machine says so, for what somebody is looking at.
    pub fn note(&self, pane: u32, change: impl FnOnce(&mut Pane)) {
        if let Some(slot) = machine_of(pane) {
            self.with(slot, |machine| machine.windows.get_mut(&number(pane)).map(|window| change(&mut window.pane)));
        }
    }

    /// The last window where somebody was on this machine, out of those that are `free`, or else the first of them. None if
    /// it has none. This is for who goes to that machine, and it's by what the machine says, which knows of those who came
    /// from elsewhere: it picks among its own windows.
    pub fn last(&self, slot: u32, free: impl Fn(&Pane) -> bool) -> Option<u32> {
        let panes = self.with(slot, |machine| machine.panes_as_said().filter(|pane| free(pane)).collect::<Vec<_>>())?;
        sofya_panes::last(&panes).or_else(|| panes.first()).map(|pane| pane.number)
    }

    /// A number for a window that this machine may not have yet, only to say which machine it is.
    pub const fn any_of(slot: u32) -> u32 {
        slot << SHIFT
    }

    /// The number here of one that this machine calls so.
    pub const fn pane(slot: u32, number: u32) -> u32 {
        (slot << SHIFT) | number
    }

    /// Opens the way to the shell of this window, which wakes. Nobody waits for it here.
    pub fn open(&self, pane: u32) -> Outcome<Pipe> {
        let there = self.sofya(pane, &["relay".into(), format!("%{}", number(pane)).into()])?;
        Ok(pipe::open(there)?)
    }

    /// Sends these to the machine of this window. `tell` hears on another thread where they are there, or why they aren't.
    pub fn send(
        &self,
        pane: u32,
        loads: Vec<Load>,
        tell: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
    ) -> Outcome<Courier> {
        let there = self.sofya(pane, &["relay".into(), "--files".into()])?;
        Ok(courier::send(there, loads, tell)?)
    }

    /// Opens a page that the machine of this window has for itself. `tell` hears on another thread why it couldn't be, if so.
    pub fn open_page(&self, pane: u32, wanted: Page, tell: impl FnOnce(String) + Send + 'static) -> Outcome<()> {
        let slot = machine_of(pane).ok_or("that window is here")?;
        let shared = self.with(slot, |machine| {
            if machine.reach.orders.is_none() {
                return Err("there's no way there right now".into());
            }
            // The connection of here ends at the first machine, and `localhost` would be that one.
            if let [first, _, ..] = machine.way.as_slice() {
                return Err(format!("the way there goes through {}", first.host()));
            }
            let socket = machine.reach.socket.clone().ok_or("nothing else can go by the connection to it")?;
            Ok(Shared::new(socket, machine.host()))
        });
        let (far, shared) = (self.clone(), shared.ok_or("nobody knows that machine")??);
        let look = move || match far.reach_page(slot, &shared, &wanted) {
            Ok(address) => open(&address),
            Err(why) => tell(why),
        };
        thread::Builder::new().name("click".into()).spawn(look)?;
        Ok(())
    }

    /// Where this page is here, once somebody serves it there.
    fn reach_page(&self, slot: u32, shared: &Shared, wanted: &Page) -> Result<String, String> {
        let _turn = self.clicks.lock().unwrap_or_else(PoisonError::into_inner);
        if !shared.serves(wanted)? {
            return Err("nothing answers there".into());
        }
        let known = |machine: &mut Machine| machine.reach.pages.get(&wanted.there()).map(|port| port.number);
        if let Some(number) = self.with(slot, known).flatten() {
            return Ok(wanted.here(number));
        }
        let port = Port::open(shared.clone(), wanted).ok_or("no port of this machine is free")?;
        let number = port.number;
        // The last tab may be closed by now, or the connection another. Then nobody would let go of it.
        let keep = |machine: &mut Machine| {
            let is_same = machine.is_used && machine.reach.socket.as_ref() == Some(&shared.socket);
            is_same.then(|| machine.reach.pages.insert(wanted.there(), port)).is_some()
        };
        let is_kept = self.with(slot, keep).unwrap_or(false);
        if is_kept { Ok(wanted.here(number)) } else { Err("the way there was cut".into()) }
    }

    /// What runs `sofya` with these words on the machine of this window, by the connection that there is.
    fn sofya(&self, pane: u32, words: &[OsString]) -> Outcome<There> {
        let slot = machine_of(pane).ok_or("that window is here")?;
        let found = self.with(slot, |machine| {
            let shared = machine.reach.socket.as_deref().map_or_default(|socket| share(socket, false));
            let ssh = ssh(&machine.way, &more(), &shared, words);
            (machine.reach.orders.is_some(), There { ssh, id: machine.id.clone(), host: machine.host() })
        });
        let (is_there, there) = found.ok_or("nobody knows that machine")?;
        if !is_there {
            return Err(format!("there's no way to {} right now", there.host).into());
        }
        Ok(there)
    }

    /// Writes down what's known of them, for the next time: what shows while there's no way there, and where its user was.
    /// No more of it than `MOST_WRITTEN` in a second: returns when to ask again, if what `changed` waits until then.
    fn save(&self, changed: bool) -> Option<Instant> {
        if changed {
            self.unsaved.store(true, Relaxed);
        }
        let mut next = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.unsaved.load(Relaxed) {
            return None;
        }
        let due = next.filter(|next| *next > Instant::now());
        if due.is_none() {
            let written = u64::try_from(self.write()).unwrap_or(u64::MAX);
            let rest = Duration::from_millis(written.saturating_mul(1000) / MOST_WRITTEN);
            *next = Some(Instant::now() + rest);
        }
        due
    }

    /// Writes down what waits for it, as the app leaves.
    pub fn save_now(&self) {
        let _turn = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        if self.unsaved.load(Relaxed) {
            self.write();
        }
    }

    /// For who has `writes`. Returns how long it was, in bytes.
    fn write(&self) -> usize {
        self.unsaved.store(false, Relaxed);
        let saved = serde_json::to_vec(&*self.machines()).map_err(io::Error::from);
        let size = saved.as_ref().map_or(0, Vec::len);
        if let Err(error) = saved.and_then(|bytes| replace(&self.state.join(FILE), &bytes)) {
            eprintln!("what the other machines have is not written down: {error}");
        }
        size
    }

    /// Where the ssh of a new connection writes the key of the machine. None if there's no place for it.
    fn key_file(&self) -> Option<PathBuf> {
        let folder = self.state.join("keys");
        make_private(&folder).ok()?;
        Some(folder.join(format!("{}-{}", process::id(), next())))
    }

    /// Where a new connection has its socket. None if there's no place for one: each ssh has its own then.
    fn socket(&self) -> Option<PathBuf> {
        let folder = self.state.join("ssh");
        make_private(&folder).ok()?;
        let socket = folder.join(format!("{}-{}", process::id(), next()));
        (socket.as_os_str().as_bytes().len() <= LONGEST_PATH).then_some(socket)
    }
}

const FILE: &str = "machines.json";
/// Of whoever has no answer: nobody waits for it.
const NOBODY: u64 = 0;

fn next() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(1);
    LAST.fetch_add(1, Relaxed)
}

/// A title is printed by a program, and where an ssh goes was typed at a prompt: nothing of either is written down.
fn without_what_is_said<S: Serializer>(windows: &BTreeMap<u32, Window>, to: S) -> Result<S::Ok, S::Error> {
    let without = |window: &Window| {
        let mut window = window.clone();
        if let Some(status) = &mut window.status {
            status.title.clear();
            status.goes_to = None;
        }
        window
    };
    to.collect_map(windows.iter().map(|(number, window)| (number, without(window))))
}

fn say(to: &mut (impl io::Write + ?Sized), id: u64, order: Order) -> io::Result<()> {
    let mut line = serde_json::to_vec(&Ordered { id, order })?;
    line.push(b'\n');
    to.write_all(&line)
}

/// What each ssh needs that nobody looks at: a question for a password would never be answered, nor even seen.
fn more() -> Vec<OsString> {
    ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "LogLevel=ERROR"].map(Into::into).into()
}

/// Has an ssh go by the connection that has this socket, or be it.
fn share(socket: &Path, is_first: bool) -> Vec<OsString> {
    let mut path = OsString::from("ControlPath=");
    // ssh would put something else in the place of a %.
    path.push(socket);
    let who = if is_first { "ControlMaster=yes" } else { "ControlMaster=no" };
    vec!["-o".into(), who.into(), "-o".into(), path, "-o".into(), "ControlPersist=no".into()]
}

/// What a machine that says an id is here, at the end of a way.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// The one at this index, by a way of its own. A new one has a place there.
    Own(usize),
    /// It says that it's the one at this index, by a way that isn't that one's: whoever is at the end of its own way is.
    Elsewhere(usize),
}

/// Where the machine that says this `id`, at the end of this way, is among those that are known.
///
/// A machine is the one that says so, and that is a word that any other may say. One that is known may come by a name that
/// nobody called before, from here: another name of it, or another network. But what's at the end of a way that goes through
/// another machine is what that one makes of it, and the name that led to one machine doesn't lead to another that is known. Or one
/// that its user goes to, and that somebody else took over, would say that it's one of the others while that one is away, by
/// itself or by a machine of its own further on, and have its tabs from then on. A machine is still the one at the end of its own
/// way then, and whoever asked goes there.
///
/// Where ssh tells the `key` of what's at a name, that settles a name that nobody called before: the machine that has the word and
/// that key, whatever its name or its network. With the word and another key it's a new machine, with tabs of its own, though
/// it says the word of one that is known, and so is the true one that comes after another said its word.
fn place(machines: &mut Vec<Machine>, way: &[Hop], id: &str, key: Option<&str>) -> Result<Place, String> {
    if id.len() > LONGEST_ID {
        return Err("what it says that it is is no word of a machine".into());
    }
    let is_new_name = way.len() == 1 && !machines.iter().any(|machine| machine.has(way));
    let find = |fits: &dyn Fn(&Machine) -> bool| machines.iter().position(|machine| machine.id == id && fits(machine));
    let known = if let Some(known) = find(&|machine| machine.has(way)) {
        Some(known)
    } else if let Some(key) = key.filter(|_| is_new_name) {
        // Of a name that nobody called, with its key: the one that has that key, or one whose key nobody knows. ssh may take a
        // key of another kind from the same machine, by another name: then the one that is known says who it is, by its own way.
        let kind = |key: &str| key.split(' ').next().map(ToOwned::to_owned);
        let is_other_kind = |machine: &Machine| machine.key.as_deref().is_some_and(|other| kind(other) != kind(key));
        let same =
            find(&|machine| machine.key.as_deref() == Some(key)).or_else(|| find(&|machine| machine.key.is_none()));
        match (same, find(&is_other_kind)) {
            (None, Some(other)) => return Ok(Place::Elsewhere(other)),
            (same, _) => same,
        }
    } else {
        // Through another machine, or by the name of another, where ssh tells no key of the machine itself. With more than
        // one that says the word, it's the one that has the name that the last ssh goes to.
        let is_named = |machine: &Machine| machine.way.last().map(Hop::host) == way.last().map(Hop::host);
        match machines.iter().filter(|machine| machine.id == id).count() {
            many if many < 2 || is_new_name => find(&|_| true),
            _ => Some(find(&is_named).ok_or("more than one machine says that, and none of them by that name")?),
        }
    };
    let Some(known) = known else {
        // It was another one before, which no tab has: that one is gone, or a machine would add one at each visit, for ever.
        // Its other names are those of whoever is there now. Or it would say next, by one of them, that it's a machine that
        // is known, and that would be a name that nobody had.
        let is_over = |machine: &mut Machine| machine.has(way) && !machine.is_used && !machine.is_expected;
        let names = |gone: Machine| [vec![gone.way], gone.ways].concat();
        let mut ways: Vec<_> = machines.extract_if(.., is_over).flat_map(names).collect();
        ways.retain(|other| other != way && !other.is_empty());
        ways.truncate(MOST_WAYS);
        let slot = machines.iter().map(|machine| machine.slot).max().unwrap_or(0) + 1;
        if slot >= SLOTS {
            return Err("this app knows of too many machines already".into());
        }
        machines.push(Machine { slot, id: id.into(), ways, ..Machine::default() });
        return Ok(Place::Own(machines.len() - 1));
    };
    let machine = &machines[known];
    let is_of_another = || machines.iter().enumerate().any(|(at, other)| at != known && other.has(way));
    let is_own = machine.way == way || way.len() == 1 && (machine.has(way) || !is_of_another());
    Ok(if is_own { Place::Own(known) } else { Place::Elsewhere(known) })
}

impl Machine {
    /// Whether its user got to it by this way.
    fn has(&self, way: &[Hop]) -> bool {
        !way.is_empty() && (self.way == way || self.ways.iter().any(|other| other == way))
    }

    /// Its user got to it by this way, while there's another that works.
    fn note_way(&mut self, way: &[Hop]) {
        if !self.has(way) {
            self.ways.push(way.into());
            let more = self.ways.len().saturating_sub(MOST_WAYS);
            self.ways.drain(..more);
        }
    }

    /// From now on this is the way to it.
    fn go_by(&mut self, way: &[Hop]) {
        if self.way != way {
            self.ways.retain(|other| other != way);
            let before = mem::replace(&mut self.way, way.into());
            if !before.is_empty() {
                self.note_way(&before);
            }
        }
    }

    fn host(&self) -> String {
        self.way.last().map_or_default(Hop::host)
    }

    /// Whether somebody follows it, by a way that works.
    const fn is_there(&self) -> bool {
        self.reach.nudge.is_some() && self.reach.orders.is_some()
    }

    /// Its windows as the app knows them, each with when somebody was there, in this app.
    fn panes(&self) -> impl Iterator<Item = Pane> {
        self.panes_as_said().map(|pane| {
            let visited = self.visits.get(&number(pane.number)).copied().unwrap_or(0);
            Pane { visited, ..pane }
        })
    }

    /// The same, with when somebody was there by what the machine says.
    fn panes_as_said(&self) -> impl Iterator<Item = Pane> {
        self.windows.values().map(|window| {
            let name = |name: &str| format!("{name}{MARK}{}", self.slot);
            let pane = &window.pane;
            Pane {
                number: Far::pane(self.slot, window.number),
                session: name(&pane.session),
                automatic: pane.automatic.as_deref().map(name),
                // It says so only once it heard that this app is back, and the panel would show it for a moment.
                covered: pane.covered || pane.way && self.covered.contains(&window.number),
                ..pane.clone()
            }
        })
    }

    /// Not those that are awake and have yet to say it.
    fn all_details(&self) -> impl Iterator<Item = (u32, Option<Does>)> {
        self.windows.values().filter_map(|window| {
            let details = self.details.get(&window.number).cloned();
            (details.is_some() || !window.awake).then(|| (Far::pane(self.slot, window.number), details))
        })
    }

    fn say_tabs(&mut self, here: &str) {
        if let Some((to, windows)) = self.reach.orders.as_mut().zip(self.tabs.clone()) {
            let _ = say(to, NOBODY, Order::Have { app: here.into(), windows }); // it hears it by the next way
        }
    }

    /// Says what the one before this way knew, which let go of it, and after that what it has yet to close.
    fn say_all(&mut self, here: &str) {
        self.say_tabs(here);
        if let Some(to) = &mut self.reach.orders {
            for number in &self.covered {
                let _ = say(to, NOBODY, Order::CoverAgain(*number)); // the same
            }
            for (id, order) in &self.owed {
                let _ = say(to, *id, order.clone()); // the same
                self.reach.asked.insert(*id);
            }
        }
    }

    /// Whether somebody is to follow it: a tab has a window of it, or is about to, or it has yet to hear what to close.
    fn is_followed(&self) -> bool {
        self.is_used || !self.owed.is_empty()
    }

    /// See `Far::closing`. One that it was never told, as there's no way to it, is no reason to wait.
    fn closing(&self, window: u32) -> Option<u64> {
        let closes = |order: &Order| matches!(order, Order::Close(number) | Order::LetGo(number) if *number == window);
        self.owed.iter().find(|(id, order)| closes(order) && self.reach.asked.contains(id)).map(|(id, _)| *id)
    }

    /// Tells it that somebody is here.
    fn beat(&mut self) {
        if let Some(to) = &mut self.reach.orders {
            let _ = to.write_all(b"\n"); // the one who follows it is about to find out
        }
    }

    fn nudge(&self, why: Nudge) {
        if let Some(mut nudge) = self.reach.nudge.as_ref() {
            let _ = nudge.write_all(&[why as u8]); // it has enough of them already, or it's leaving
        }
    }

    /// Takes its answers to what was asked of it, and returns those. It may answer anything, and what another machine was
    /// asked is for that one to answer.
    fn take_answers(&mut self, answers: Vec<Answer>) -> Vec<Answer> {
        self.owed.retain(|id, _| answers.iter().all(|answer| answer.id != *id));
        answers.into_iter().filter(|answer| self.reach.asked.remove(&answer.id)).collect()
    }

    /// Takes what it says, which was `weighed`. True if it's worth writing down.
    fn take(&mut self, news: &News, weighed: &Weighed, is_first: bool) -> bool {
        let is_new = |window: &Window| self.windows.get(&window.number).is_none_or(|before| before.pane != window.pane);
        let changed = is_first || !news.gone.is_empty() || news.windows.iter().any(is_new);
        if is_first {
            self.home = news.home.clone().filter(|home| home.is_absolute() && home.as_os_str().len() <= LONGEST_HOME);
            self.windows.clear();
            self.sizes.clear();
            self.details.clear();
            self.last_words.clear();
        }
        let stays = |number: &u32| !weighed.gone.contains(number);
        self.windows.retain(|number, _| stays(number));
        self.sizes.retain(|number, _| stays(number));
        self.visits.retain(|number, _| stays(number));
        self.details.retain(|number, _| stays(number));
        self.last_words.retain(|number, _| stays(number));
        // The rest of the app takes the names that this list would, and nobody there may make it take another for one of
        // this machine.
        // Nor a number that would be one of another machine here.
        // Nor more than a list has, or longer: all of it is kept, written down and drawn.
        let mut room = MOST_WINDOWS.saturating_sub(self.windows.len());
        let mut used: usize = self.sizes.values().sum();
        for (window, size) in news.windows.iter().zip(&weighed.sizes) {
            let before = self.sizes.get(&window.number).copied();
            let fits = *size <= LONGEST_WINDOW && used - before.unwrap_or(0) + size <= MOST_LIST;
            let is_fine = window.number < 1 << SHIFT && check_session(&window.pane.session).is_ok() && fits;
            if !is_fine || before.is_none() && room == 0 {
                continue;
            }
            room -= usize::from(before.is_none());
            used = used - before.unwrap_or(0) + size;
            self.sizes.insert(window.number, *size);
            self.store(window.clone());
        }
        if is_first {
            // Nobody was in one that it has no more.
            self.visits.retain(|number, _| self.windows.contains_key(number));
        }
        changed
    }

    /// Keeps a window that is fine, and what it has that isn't written down.
    fn store(&mut self, mut window: Window) {
        window.pane.name = readable(&window.pane.name);
        let (reports, doing, past) = (window.reports.take(), window.doing.take(), window.past.take());
        match window.details.take() {
            Some(details) => self.details.insert(window.number, (details, reports, doing, past)),
            None => self.details.remove(&window.number),
        };
        if let Some(mut word) = window.word.take()
            && self.last_words.insert(window.number, word.number) != Some(word.number)
            && self.words.len() < MOST_WORDS
        {
            let end = (0..=LONGEST_WORD.min(word.text.len())).rev().find(|end| word.text.is_char_boundary(*end));
            word.text.truncate(end.unwrap_or(0));
            self.words.push((Far::pane(self.slot, window.number), word.text));
        }
        self.windows.insert(window.number, window);
    }
}

/// What takes long to find out of a line, which may be as long as millions of numbers: it's done before anybody holds the
/// machines, or the app would wait for it.
struct Weighed {
    /// How long what it says of each window is, in bytes.
    sizes: Vec<usize>,
    gone: HashSet<u32>,
}

fn weigh(news: &News) -> Weighed {
    let size = |window: &Window| serde_json::to_vec(window).map_or(usize::MAX, |all| all.len());
    Weighed { sizes: news.windows.iter().map(size).collect(), gone: news.gone.iter().copied().collect() }
}

/// Lets so many things pass in a second, at once or one by one, and has whoever brings more wait for its turn. What comes
/// from another machine is done here as fast as it comes, and one that somebody took over would send nothing else.
struct Pace {
    most: u32,
    /// When there's nothing left to wait for, if no other comes.
    due: Instant,
}

impl Pace {
    fn new(most: u32) -> Self {
        Self { most, due: Instant::now() }
    }

    /// Takes one more, and returns how long to wait before the next.
    fn take(&mut self, now: Instant) -> Duration {
        const SECOND: Duration = Duration::from_secs(1);
        self.due = self.due.max(now) + SECOND / self.most;
        self.due.saturating_duration_since(now + SECOND)
    }

    fn wait(&mut self) {
        let wait = self.take(Instant::now());
        if !wait.is_zero() {
            thread::sleep(wait);
        }
    }
}

/// Of a file that nobody has any more: an app that crashed left it.
fn sweep(folder: &Path) {
    let Ok(files) = fs::read_dir(folder) else { return };
    for file in files.flatten().map(|file| file.path()) {
        if sofya_kernel::connect(&file).is_err_and(|error| error.kind() == io::ErrorKind::ConnectionRefused) {
            let _ = fs::remove_file(file); // it's only untidy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::Folder;

    fn way(host: &str) -> Vec<Hop> {
        vec![Hop::to(host.as_ref())]
    }

    fn through(hosts: &[&str]) -> Vec<Hop> {
        hosts.iter().map(|host| Hop::to(host.as_ref())).collect()
    }

    /// What a machine says of a window, which sleeps.
    fn window(number: u32, visited: u64, folder: &str) -> String {
        let pane = format!(
            r#"{{"session":"a","name":"","order":{number},"folder":"{folder}","command":[],"rerun":false,"visited":{visited},"size":null}}"#
        );
        format!(r#"{{"number":{number},"pane":{pane},"awake":false,"status":null}}"#)
    }

    #[test]
    fn a_machine_says_once_where_its_user_has_their_home() {
        let mut machine = Machine { slot: 1, ..Machine::default() };
        let of = |home: &str| News { home: Some(home.into()), ..news(&[], &[]) };
        machine.hear(&of("/home/me"), true);
        machine.hear(&news(&[], &[]), false);
        assert_eq!(machine.home.as_deref(), Some(Path::new("/home/me")), "a later line doesn't say it");
        for wrong in ["me", &format!("/{}", "a".repeat(LONGEST_HOME))] {
            machine.hear(&of(wrong), true);
            assert_eq!(machine.home, None);
        }
    }

    fn news(windows: &[String], gone: &[u32]) -> News {
        serde_json::from_str(&format!(r#"{{"machine":"c","windows":[{}],"gone":{gone:?}}}"#, windows.join(",")))
            .unwrap()
    }

    impl Machine {
        fn hear(&mut self, news: &News, is_first: bool) -> bool {
            self.take(news, &weigh(news), is_first)
        }
    }

    #[test]
    fn a_window_that_a_tab_here_came_by_is_out_of_sight_from_the_first_line_unless_somebody_was_in_it() {
        let mut machine = Machine { slot: 1, covered: [1, 2].into(), ..Machine::default() };
        let way = |number| window(number, 7, "/").replacen(r#""visited""#, r#""way":true,"visited""#, 1);
        machine.hear(&news(&[way(1), window(2, 9, "/"), way(3)], &[]), true);
        let covered = machine.panes().map(|pane| pane.covered).collect::<Vec<_>>();
        assert_eq!(covered, [true, false, false], "the second is somebody's by now, and the third is of another app");
    }

    /// Goes there as whoever arrives does, when nobody follows the machine: its slot, or that of the machine whose own way
    /// is the one to go by.
    fn arrive(machines: &mut Vec<Machine>, way: &[Hop], id: &str) -> Result<u32, u32> {
        match place(machines, way, id, None).unwrap() {
            Place::Own(at) => {
                machines[at].go_by(way);
                Ok(machines[at].slot)
            }
            Place::Elsewhere(at) => Err(machines[at].slot),
        }
    }

    #[test]
    fn a_machine_comes_by_a_new_name_and_never_by_the_way_of_another() {
        let mut machines = vec![];
        assert_eq!(arrive(&mut machines, &way("studio"), "a"), Ok(1));
        assert_eq!(arrive(&mut machines, &way("garden"), "b"), Ok(2));
        assert_eq!(arrive(&mut machines, &way("studio"), "a"), Ok(1));
        assert_eq!(arrive(&mut machines, &way("studio.local"), "a"), Ok(1), "another name of it");
        assert_eq!(arrive(&mut machines, &way("studio"), "a"), Ok(1), "and the first one again");
        assert_eq!(arrive(&mut machines, &way("garden"), "a"), Err(1), "the one that was b says that it's a");
        assert_eq!(arrive(&mut machines, &way("studio"), "b"), Err(2));
        assert_eq!(
            (&machines[0].way, &machines[0].ways, &machines[1].way),
            (&way("studio"), &vec![way("studio.local")], &way("garden")),
            "the tabs of each go where they went, and no way was learned from it"
        );

        // By a machine of its own, further on: what's there is what the one in between makes of it.
        assert_eq!(arrive(&mut machines, &through(&["garden", "studio"]), "a"), Err(1));
        assert_eq!(arrive(&mut machines, &through(&["garden", "mask"]), "a"), Err(1));
        assert_eq!(arrive(&mut machines, &through(&["garden", "den"]), "d"), Ok(3), "one that nobody knew is new");
        assert_eq!(arrive(&mut machines, &through(&["garden", "den"]), "d"), Ok(3), "and that is its own way");
        assert_eq!(arrive(&mut machines, &through(&["studio", "den"]), "d"), Err(3));
        assert_eq!(arrive(&mut machines, &way("den"), "d"), Ok(3), "a name of it, called from here");
        assert_eq!(arrive(&mut machines, &through(&["garden", "den"]), "d"), Err(3), "which it has from then on");
        assert_eq!(machines[0].way, way("studio"));

        assert!(
            place(&mut machines, &way("attic"), &"a".repeat(LONGEST_ID + 1), None).is_err(),
            "no machine says so much"
        );
        assert_eq!(machines.len(), 3);

        machines[1].is_used = true;
        assert_eq!(arrive(&mut machines, &way("garden"), "c"), Ok(4), "somebody set it up again, and it's a new one");
        assert_eq!(arrive(&mut machines, &way("garden"), "a"), Err(1), "which is none of the others either");
        assert_eq!(
            arrive(&mut machines, &way("garden"), "b"),
            Ok(2),
            "the one from before has a tab, and is there again"
        );
        // A new one at each visit, and no tab for any of them.
        for visit in 0..2 * SLOTS {
            assert_eq!(arrive(&mut machines, &way("garden"), &format!("new-{visit}")), Ok(4), "{visit}");
        }
        assert_eq!(machines.len(), 4);
        for known in 0..2 * MOST_WAYS {
            assert_eq!(arrive(&mut machines, &way(&format!("name-{known}")), "a"), Ok(1));
        }
        assert_eq!(machines[0].ways.len(), MOST_WAYS);
    }

    /// It said by one of its names that it was a new machine, which no tab had, and was forgotten with all of them. By another
    /// of them, which nobody had then, it said that it was one that is known.
    #[test]
    fn a_machine_that_says_that_it_is_new_keeps_its_names_and_is_none_of_the_others_by_them() {
        let mut machines = vec![];
        assert_eq!(arrive(&mut machines, &way("box"), "box"), Ok(1));
        assert_eq!(arrive(&mut machines, &way("cave"), "cave"), Ok(2));
        assert_eq!(arrive(&mut machines, &way("cave.local"), "cave"), Ok(2));
        assert_eq!(arrive(&mut machines, &way("cave"), "new"), Ok(2), "nobody has a tab of the one that it was");
        assert_eq!((machines.len(), &machines[1].way, &machines[1].ways), (2, &way("cave"), &vec![way("cave.local")]));
        assert_eq!(arrive(&mut machines, &way("cave.local"), "box"), Err(1));
        assert_eq!(arrive(&mut machines, &way("cave"), "box"), Err(1));
        assert_eq!(machines[0].way, way("box"));
        assert_eq!(arrive(&mut machines, &way("cave.local"), "newer"), Ok(2));
        assert_eq!((&machines[1].way, &machines[1].ways), (&way("cave.local"), &vec![way("cave")]));
    }

    /// The first start of a build that keeps where its user was: they were where each machine said, and no later than now.
    #[test]
    fn where_somebody_was_before_the_app_kept_it_is_what_each_machine_said_last() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let windows =
            format!(r#"{{"1":{},"2":{},"3":{}}}"#, window(1, 50, "/"), window(2, u64::MAX, "/"), window(3, 0, "/"));
        let saved = format!(
            r#"[{{"slot":1,"id":"a","windows":{windows}}},{{"slot":2,"id":"b","windows":{windows},"visits":{{"1":7}}}}]"#
        );
        fs::write(list.state().join(FILE), saved).unwrap();
        let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
        let far = Far::new(&list, |_| ()).unwrap();
        let visits = |slot| far.with(slot, |machine| machine.visits.clone()).unwrap();
        assert_eq!((visits(1)[&1], visits(1).len(), visits(2)), (50, 2, BTreeMap::from([(1, 7)])));
        assert!(u128::from(visits(1)[&2]) >= before && visits(1)[&2] < u64::MAX, "no later than now");
        far.save(false);
        let again = Far::new(&list, |_| ()).unwrap();
        again.with(1, |machine| machine.visits.clear());
        again.save(true);
        let third = Far::new(&list, |_| ()).unwrap();
        assert_eq!(third.last_visit(), 7, "only once: nobody was in those any more");
    }

    #[test]
    fn a_machine_that_another_one_led_to_says_through_which() {
        let named = |hosts: &[&str]| called(&through(hosts));
        assert_eq!(named(&["me@cave"]), "cave");
        assert_eq!(named(&["caverna-á"]), "caverna-á", "typed here");
        assert_eq!(named(&["me@cave", "box"]), "box via cave");
        assert_eq!(named(&["cave", "den", "box"]), "box via cave", "that one led to both");
        assert_eq!(named(&["cave", "box\u{a0}\u{3164}\u{202e}"]), "box??? via cave");
        let long = named(&["cave", &"box.".repeat(100)]);
        assert!(long.starts_with("box.box.") && long.ends_with("… via cave") && long.len() < 40, "{long}");
    }

    /// A name that nobody called before was taken at its word, with the tabs of the machine that it said it was.
    #[test]
    fn a_new_name_is_the_machine_that_has_its_word_and_its_key_and_a_new_one_with_another_key() {
        let mut machines = vec![];
        let mut arrive = |host: &str, id: &str, key: Option<&str>| {
            let Ok(Place::Own(at)) = place(&mut machines, &way(host), id, key) else { return Err(()) };
            machines[at].go_by(&way(host));
            machines[at].key = key.map(Into::into).or_else(|| machines[at].key.take()); // as whoever follows it does
            Ok((machines[at].slot, machines[at].key.clone()))
        };
        let key = |key: &str| Some(key.to_owned());
        assert_eq!(arrive("box", "a", Some("ed k1")), Ok((1, key("ed k1"))));
        assert_eq!(arrive("box.local", "a", Some("ed k1")), Ok((1, key("ed k1"))), "another name, or another network");
        assert_eq!(
            arrive("cave", "a", Some("ed k2")),
            Ok((2, key("ed k2"))),
            "it says the word, and it's another machine"
        );
        assert_eq!(arrive("cave", "a", Some("ed k2")), Ok((2, key("ed k2"))), "which has tabs of its own from then on");
        assert_eq!(
            arrive("box", "a", Some("ed k3")),
            Ok((1, key("ed k3"))),
            "a name that it has: it has another key now"
        );
        assert_eq!(arrive("box.local", "a", Some("ed k1")), Ok((1, key("ed k1"))));
        assert_eq!(arrive("box", "a", None), Ok((1, key("ed k1"))), "ssh didn't tell");
        assert_eq!(arrive("den", "a", None), Ok((1, key("ed k1"))), "then a new name is taken at its word, as before");
        // One that says the word of a machine before anybody went to that one.
        assert_eq!(arrive("mask", "b", Some("ed k4")), Ok((3, key("ed k4"))));
        assert_eq!(arrive("true", "b", Some("ed k5")), Ok((4, key("ed k5"))), "the true one is none of that");
        assert_eq!(
            arrive("mask", "a", Some("ed k4")),
            Err(()),
            "and a name that led to a machine is still no way to another"
        );
        // Another kind of key may be of the same machine: the one that is known says so, by its own way.
        assert_eq!(arrive("other", "b", Some("rsa k9")), Err(()));
        // Nobody knew the key of a machine from before.
        assert_eq!(arrive("old", "c", None), Ok((5, None)));
        assert_eq!(arrive("old.local", "c", Some("ed k6")), Ok((5, key("ed k6"))));
        // Two say the same word, and somebody gets to one of them through another machine.
        let mut by = |hosts: &[&str]| {
            place(&mut machines, &through(hosts), "b", None).map(|found| match found {
                Place::Own(at) | Place::Elsewhere(at) => machines[at].slot,
            })
        };
        assert_eq!((by(&["box", "true"]), by(&["box", "mask"])), (Ok(4), Ok(3)), "the one of that name");
        assert!(by(&["box", "third"]).is_err(), "nobody knows which");
    }

    #[test]
    fn no_machine_gets_a_number_that_names_the_windows_of_another() {
        assert_eq!((machine_of(Far::pane(SLOTS - 1, 7)), machine_of(Far::pane(SLOTS, 7))), (Some(SLOTS - 1), None));
        let mut machines = vec![Machine { slot: SLOTS - 2, id: "a".into(), ..Machine::default() }];
        assert_eq!(arrive(&mut machines, &way("b"), "b"), Ok(SLOTS - 1));
        assert!(place(&mut machines, &way("c"), "c", None).is_err());
        assert_eq!(machines.len(), 2);

        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let saved = r#"[{"slot":0,"id":"a"},{"slot":4096,"id":"b"},{"slot":3,"id":"c"},{"slot":3,"id":"d"}]"#;
        fs::write(list.state().join(FILE), saved).unwrap();
        let far = Far::new(&list, |_| ()).unwrap();
        let known: Vec<_> = far.machines().iter().map(|machine| (machine.slot, machine.id.clone())).collect();
        assert_eq!(known, [(3, "c".to_owned())]);

        let heard = news(&[window(7, 1, "/"), window(1 << SHIFT | 7, 1, "/")], &[]);
        let numbers = far.with(3, |machine| {
            machine.hear(&heard, true);
            machine.all_details().map(|(pane, _)| pane).collect::<Vec<_>>()
        });
        assert_eq!(numbers, Some(vec![Far::pane(3, 7)]), "the other would be a window of the machine 4");

        let long = window(8, 1, &"a".repeat(LONGEST_WINDOW));
        let many: Vec<_> = (0..2 * MOST_WINDOWS).map(|number| window(u32::try_from(number).unwrap(), 1, "/")).collect();
        let heard = news(&[vec![long], many].concat(), &[]);
        let known = far.with(3, |machine| {
            machine.hear(&heard, true);
            machine.hear(&heard, false);
            (machine.windows.len(), machine.windows.contains_key(&8))
        });
        assert_eq!(known, Some((MOST_WINDOWS, true)), "the first of them, and the short one with that number");
    }

    /// It was all the windows that a list may have, each as long as one may be: 256 MB for a machine, kept and written down at
    /// each change.
    #[test]
    fn what_a_machine_says_of_all_its_windows_is_no_longer_than_a_list() {
        let mut machine = Machine { slot: 1, ..Machine::default() };
        let long = |number: u32, turn: u32| window(number, 1, &format!("/{turn}{}", "a".repeat(LONGEST_WINDOW / 2)));
        let most = MOST_LIST / (LONGEST_WINDOW / 2) - 1;
        for turn in 0..3 {
            let all: Vec<_> = (0..200).map(|number| long(number, turn)).collect();
            assert!(machine.hear(&news(&all, &[]), turn == 0));
            assert_eq!(machine.windows.len(), most, "the first ones, which change as they like");
            let folder = machine.windows[&0].pane.folder.as_ref().unwrap().to_string_lossy();
            assert!(folder.starts_with(&format!("/{turn}a")));
            assert!(serde_json::to_vec(&machine).unwrap().len() <= MOST_LIST);
        }
        machine.hear(&news(&[window(500, 1, "/")], &[0]), false);
        assert!(machine.windows.contains_key(&500) && !machine.sizes.contains_key(&0), "one that went left its room");

        // What its programs say waits for the app, which may have something else to do.
        let said = |turn: usize| {
            let word = format!(r#","word":{{"number":{turn},"text":"{}"}}}}"#, "é".repeat(LONGEST_WORD));
            news(&[window(500, 1, "/").trim_end_matches('}').to_owned() + &word], &[])
        };
        for turn in 1..=2 * MOST_WORDS {
            machine.hear(&said(turn), false);
            machine.hear(&said(turn), false);
        }
        assert_eq!(machine.words.len(), MOST_WORDS);
        assert!(machine.words.iter().all(|(_, text)| text.len() <= LONGEST_WORD && text.starts_with('é')));
    }

    /// A machine said when somebody was in each of its windows, and the app went back to the last of all the machines by that.
    #[test]
    fn where_somebody_was_last_is_what_this_app_saw_and_not_what_a_machine_says() {
        let folder = Folder::new();
        let far = Far::new(&List::at(&folder).unwrap(), |_| ()).unwrap();
        far.machines().push(Machine { slot: 3, is_used: true, ..Machine::default() });
        let visited = || far.panes().iter().map(|pane| (number(pane.number), pane.visited)).collect::<Vec<_>>();
        let all = [window(1, u64::MAX, "/"), window(2, 5, "/"), window(4, 0, "/")];
        far.with(3, |machine| machine.hear(&news(&all, &[]), true));
        assert_eq!(visited(), [(1, 0), (2, 0), (4, 0)], "nobody was there, in this app");
        assert_eq!(far.last_visit(), 0);
        far.note_visit(Far::pane(3, 2), 70);
        far.note_visit(Far::pane(3, 9), 80);
        far.note_visit(Far::pane(2, 1), 80);
        assert_eq!(visited(), [(1, 0), (2, 70), (4, 0)], "nor in a window that it doesn't have");
        far.with(3, |machine| machine.hear(&news(&[window(2, 9, "/")], &[]), false));
        assert_eq!((visited(), far.last_visit()), (vec![(1, 0), (2, 70), (4, 0)], 70));
        // Whoever goes to that machine picks among its windows, and it knows who else was there.
        assert_eq!(far.last(3, |_| true), Some(Far::pane(3, 1)));
        assert_eq!(far.last(3, |pane| number(pane.number) > 2), Some(Far::pane(3, 4)), "nobody ever was in that one");

        far.save(true);
        let again = Far::new(&List::at(&folder).unwrap(), |_| ()).unwrap();
        assert_eq!(again.last_visit(), 70, "the next app knows it too");
        far.with(3, |machine| machine.hear(&news(&[], &[2]), false));
        far.note_visit(Far::pane(3, 4), 90);
        far.with(3, |machine| machine.hear(&news(&all[..2], &[]), true));
        assert_eq!(visited(), [(1, 0), (2, 0)], "one that went, and came back, is another");
        assert_eq!(far.last_visit(), 0, "and one that isn't there any more is nowhere to go back to");
    }

    #[test]
    fn a_machine_answers_what_it_was_asked_and_nothing_else() {
        let mut machine = Machine::default();
        machine.reach.asked = BTreeSet::from([5, 6]);
        machine.owed.insert(6, Order::Close(1));
        let answers = |ids: &[u64]| ids.iter().map(|id| Answer { id: *id, ..Answer::default() }).collect::<Vec<_>>();
        let ids = |answers: Vec<Answer>| answers.iter().map(|answer| answer.id).collect::<Vec<_>>();
        assert_eq!(
            ids(machine.take_answers(answers(&[1, 6, 7, 6, NOBODY]))),
            [6],
            "the others were asked of another machine"
        );
        assert!(machine.owed.is_empty());
        assert_eq!(ids(machine.take_answers(answers(&[5, 6]))), [5], "and each has one answer");
        assert!(machine.reach.asked.is_empty());
    }

    #[test]
    fn a_window_is_closing_until_its_machine_says_how_that_went() {
        let mut machine = Machine::default();
        machine.owed.extend([(5, Order::Close(1)), (6, Order::LetGo(2)), (7, Order::Close(3))]);
        machine.reach.asked = BTreeSet::from([4, 5, 6]);
        assert_eq!([1, 2, 3, 4].map(|window| machine.closing(window)), [Some(5), Some(6), None, None]);
        machine.take_answers(vec![Answer { id: 5, ..Answer::default() }]);
        assert_eq!(machine.closing(1), None);
    }

    #[test]
    fn so_many_pass_in_a_second_and_whatever_comes_after_waits_for_its_turn() {
        const SECOND: Duration = Duration::from_secs(1);
        let mut pace = Pace::new(4);
        let begun = Instant::now();
        assert_eq!([(); 4].map(|()| pace.take(begun)), [Duration::ZERO; 4], "all at once");
        assert_eq!([pace.take(begun), pace.take(begun)], [SECOND / 4, SECOND / 2]);
        assert_eq!(pace.take(begun + 5 * SECOND), Duration::ZERO, "nobody came for a while");
        let (mut now, mut passed) = (begun + 10 * SECOND, 0);
        while now < begun + 20 * SECOND {
            now += pace.take(now) + SECOND / 1000;
            passed += 1;
        }
        assert!((40..=45).contains(&passed), "{passed}");
    }

    /// A machine changes what it says as often as it likes, and each time all of them were written down again.
    #[test]
    fn what_changed_is_written_down_at_once_and_the_more_it_is_the_longer_the_next_time_waits() {
        let folder = Folder::new();
        let far = Far::new(&List::at(&folder).unwrap(), |_| ()).unwrap();
        let read = || fs::read_to_string(far.state.join(FILE)).unwrap_or_default();
        assert_eq!((far.save(false), read()), (None, String::new()), "nothing changed");
        for slot in 1..=3 {
            far.machines().push(Machine { slot, ..Machine::default() });
            thread::sleep(Duration::from_millis(20));
            assert_eq!(far.save(true), None, "a few bytes, a moment ago");
            assert!(read().contains(&format!(r#""slot":{slot},"#)));
        }
        far.with(1, |machine| machine.id = "a".repeat(MOST_LIST));
        thread::sleep(Duration::from_millis(20));
        assert_eq!(far.save(true), None);
        far.with(1, |machine| machine.id = "b".into());
        let due = far.save(true).expect("it waits");
        let rest = Duration::from_secs(u64::try_from(MOST_LIST).unwrap() / MOST_WRITTEN);
        let left = due.saturating_duration_since(Instant::now());
        assert!(left > rest / 2 && left <= rest + Duration::from_secs(1), "{left:?}");
        assert_eq!(far.save(false), Some(due));
        assert!(read().len() > MOST_LIST, "as it was");
        far.save_now();
        assert!(read().len() < MOST_LIST, "the app is leaving");
        assert_eq!(far.save(false), None);
    }

    #[test]
    fn a_machine_tells_where_an_ssh_there_goes_and_only_a_host_is_taken() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let far = Far::new(&list, |_| ()).unwrap();
        far.machines().push(Machine { slot: 1, ..Machine::default() });
        for (said, taken) in [(r#","goes_to":"anvil""#, Some("anvil")), (r#","goes_to":"an anvil""#, None), ("", None)]
        {
            let status = format!(
                r#"{{"shell":7,"folder":"/","programs":["ssh"],"title":"","shown":false,"printed":false,"rang":false{said}}}"#
            );
            let one = window(1, 0, "/").replace(r#""status":null"#, &format!(r#""status":{status}"#));
            far.with(1, |machine| machine.hear(&news(&[one], &[]), true));
            assert_eq!(far.known(Far::pane(1, 1)).unwrap().goes_to.as_deref(), taken, "{said}");
        }
    }

    /// Many shells put the command in it, and what's in that is nobody else's.
    #[test]
    fn what_a_program_calls_itself_is_known_and_never_written_down() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let status = r#"{"shell":7,"folder":"/","programs":["ssh"],"title":"a secret","shown":false,"printed":false,"rang":false,"goes_to":"anvil"}"#;
        let said =
            window(1, 0, "/").replace(r#""awake":false,"status":null"#, &format!(r#""awake":true,"status":{status}"#));
        let far = Far::new(&list, |_| ()).unwrap();
        let mut machine = Machine { slot: 1, ..Machine::default() };
        machine.hear(&news(&[said], &[]), true);
        far.machines().push(machine);
        far.save(true);
        let status = |far: &Far| far.known(Far::pane(1, 1)).and_then(|known| known.status).unwrap();
        assert_eq!(status(&far).title, "a secret", "while the app is there");
        assert_eq!(far.known(Far::pane(1, 1)).unwrap().goes_to.as_deref(), Some("anvil"));
        let written = fs::read_to_string(far.state.join(FILE)).unwrap();
        assert!(!written.contains("secret") && !written.contains("anvil"), "{written}");
        let next = status(&Far::new(&list, |_| ()).unwrap());
        assert_eq!(
            (next.programs, next.title),
            (vec!["ssh".into()], String::new()),
            "the rest is there for the next one"
        );
    }

    /// Or the next app would find nothing in the file, and have no tab of any of them.
    #[test]
    fn what_is_known_of_the_machines_is_whole_though_several_write_it_down_at_once() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let far = Far::new(&list, |_| ()).unwrap();
        far.machines().push(Machine { slot: 1, ..Machine::default() });
        thread::scope(|scope| {
            for length in [1, 9000, 40, 20000] {
                let far = &far;
                scope.spawn(move || {
                    for _ in 0..100 {
                        far.with(1, |machine| machine.id = "a".repeat(length));
                        far.unsaved.store(true, Relaxed);
                        far.save_now();
                        let read = fs::read(far.state.join(FILE)).unwrap();
                        serde_json::from_slice::<Vec<Machine>>(&read).unwrap();
                    }
                });
            }
        });
    }
}
