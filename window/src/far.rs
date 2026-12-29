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
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    thread,
};

use serde::{Deserialize, Serialize};
use sofya_cli::{Answer, Hop, News, Order, Ordered, Window, ssh};
use sofya_panes::{List, Pane, check_session, make_private, readable, replace};
use sofya_wire::{Details, Status};

use crate::{Outcome, open::open};
pub use courier::{Courier, Load};
pub use page::Page;
use page::{Port, Shared};
pub use pipe::{Pipe, Verdict};

/// Where the number of the machine begins. No list gets to a million windows.
const SHIFT: u32 = 20;
/// One more than the last number that a machine may have: above it, the number of a window would be that of another machine's, or
/// of one of this machine.
const SLOTS: u32 = 1 << (u32::BITS - SHIFT);
/// How many windows of a machine are known here, and how long what it says of one may be, in bytes.
const MOST_WINDOWS: usize = 1 << 12;
const LONGEST_WINDOW: usize = 1 << 16;
/// How many other ways to a machine are kept, the last ones that its user took.
const MOST_WAYS: usize = 8;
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

/// The machine that this session is of. None for this one.
pub fn machine_of_session(session: &str) -> Option<u32> {
    session.split_once(MARK)?.1.parse().ok()
}

/// The name that a session of the machine of this window has here.
pub fn session_like(pane: u32, name: &str) -> String {
    machine_of(pane).map_or_else(|| name.into(), |slot| format!("{name}{MARK}{slot}"))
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
    Arrived(u64, Result<Option<u32>, String>),
    Answered(Answer),
}

type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// What a window does, and whether its program says so by itself, if its server tells that.
pub type Does = (Details, Option<bool>);

/// How a window is, as its machine said last.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub host: String,
    pub awake: bool,
    pub status: Option<Status>,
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
    windows: BTreeMap<u32, Window>,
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
    /// Held by whoever writes them down: each machine has a thread that does.
    writes: Arc<Mutex<()>>,
    /// Held by a click on a page until it opens: of two on the same page, the second goes by the port of the first.
    clicks: Arc<Mutex<()>>,
    tell: Tell,
}

impl Far {
    /// With those that were written down. Nobody goes to any of them yet.
    pub fn new(list: &List, tell: impl Fn(Told) + Send + Sync + 'static) -> io::Result<Self> {
        let state = list.state().to_owned();
        let read = fs::read(state.join(FILE)).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
        let mut machines: Vec<Machine> = read.unwrap_or_default();
        // The file is this app's own, and a number that isn't one of a machine would still name the windows of another.
        let mut slots = BTreeSet::new();
        machines.retain(|machine| (1..SLOTS).contains(&machine.slot) && slots.insert(machine.slot));
        for machine in &mut machines {
            machine.is_used = true; // until the tabs say otherwise
        }
        let (machines, writes) = (Arc::new(Mutex::new(machines)), Arc::default());
        Ok(Self { state, here: list.machine()?, machines, writes, clicks: Arc::default(), tell: Arc::new(tell) })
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

    /// None if it's of this machine, or of none that is known.
    pub fn known(&self, pane: u32) -> Option<Known> {
        self.with(machine_of(pane)?, |machine| {
            let window = machine.windows.get(&number(pane));
            let status = window.and_then(|window| window.status.clone());
            Known {
                host: machine.host(),
                awake: window.is_some_and(|window| window.awake),
                status: status.map(Into::into),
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

    /// Has all of them look if they're still there: the network may be another one, or have come back.
    pub fn look_again(&self) {
        for machine in self.machines().iter() {
            machine.look_again();
        }
    }

    /// The same, for the one of this window.
    pub fn hurry(&self, pane: u32) {
        if let Some(slot) = machine_of(pane) {
            self.with(slot, |machine| machine.look_again());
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

    /// Changes what's known of a window before its machine says so, for what somebody is looking at.
    pub fn note(&self, pane: u32, change: impl FnOnce(&mut Pane)) {
        if let Some(slot) = machine_of(pane) {
            self.with(slot, |machine| machine.windows.get_mut(&number(pane)).map(|window| change(&mut window.pane)));
        }
    }

    /// The last window where somebody was, on this machine. None if it has none.
    pub fn last(&self, slot: u32) -> Option<u32> {
        let panes = self.with(slot, |machine| machine.panes().collect::<Vec<_>>())?;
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

    /// Writes down what's known of them, for the next time. It's only what shows while there's no way there.
    fn save(&self) {
        let _turn = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        let saved = serde_json::to_vec(&*self.machines()).map_err(io::Error::from);
        if let Err(error) = saved.and_then(|bytes| replace(&self.state.join(FILE), &bytes)) {
            eprintln!("what the other machines have is not written down: {error}");
        }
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
fn place(machines: &mut Vec<Machine>, way: &[Hop], id: &str) -> Result<Place, String> {
    let Some(known) = machines.iter().position(|machine| machine.id == id) else {
        // It was another one before, which no tab has: that one is gone, or a machine would add one at each visit, for ever.
        machines.retain(|machine| !machine.has(way) || machine.is_used || machine.is_expected);
        let slot = machines.iter().map(|machine| machine.slot).max().unwrap_or(0) + 1;
        if slot >= SLOTS {
            return Err("this app knows of too many machines already".into());
        }
        machines.push(Machine { slot, id: id.into(), ..Machine::default() });
        return Ok(Place::Own(machines.len() - 1));
    };
    let machine = &machines[known];
    let is_of_another = || machines.iter().any(|other| other.id != id && other.has(way));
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

    fn panes(&self) -> impl Iterator<Item = Pane> {
        self.windows.values().map(|window| {
            let name = |name: &str| format!("{name}{MARK}{}", self.slot);
            let pane = &window.pane;
            Pane {
                number: Far::pane(self.slot, window.number),
                session: name(&pane.session),
                automatic: pane.automatic.as_deref().map(name),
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
                let _ = say(to, NOBODY, Order::Cover(*number, true)); // the same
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

    /// Tells it that somebody is here.
    fn beat(&mut self) {
        if let Some(to) = &mut self.reach.orders {
            let _ = to.write_all(b"\n"); // the one who follows it is about to find out
        }
    }

    fn look_again(&self) {
        if let Some(mut nudge) = self.reach.nudge.as_ref() {
            let _ = nudge.write_all(b"."); // it has enough of them already, or it's leaving
        }
    }

    /// Takes what it says. True if it's worth writing down.
    fn take(&mut self, news: &News, is_first: bool) -> bool {
        let is_new = |window: &Window| self.windows.get(&window.number).is_none_or(|before| before.pane != window.pane);
        let changed = is_first || !news.gone.is_empty() || news.windows.iter().any(is_new);
        if is_first {
            self.windows.clear();
            self.details.clear();
            self.last_words.clear();
        }
        // The rest of the app takes the names that this list would, and nobody there may make it take another for one of
        // this machine.
        // Nor a number that would be one of another machine here.
        // Nor more than a list has, or longer: all of it is kept, written down and drawn.
        let fits = |window: &Window| serde_json::to_vec(window).is_ok_and(|all| all.len() <= LONGEST_WINDOW);
        let fine = |window: &&Window| {
            window.number < 1 << SHIFT && check_session(&window.pane.session).is_ok() && fits(window)
        };
        let mut room = MOST_WINDOWS.saturating_sub(self.windows.len());
        let fine = news.windows.iter().filter(fine).filter(|window| {
            let is_new = !self.windows.contains_key(&window.number);
            let has_room = !is_new || room > 0;
            room -= usize::from(is_new && room > 0);
            has_room
        });
        let fine: Vec<_> = fine.cloned().collect();
        self.windows.extend(fine.into_iter().map(|mut window| {
            window.pane.name = readable(&window.pane.name);
            let reports = window.reports.take();
            match window.details.take() {
                Some(details) => self.details.insert(window.number, (details, reports)),
                None => self.details.remove(&window.number),
            };
            if let Some(word) = window.word.take()
                && self.last_words.insert(window.number, word.number) != Some(word.number)
            {
                self.words.push((Far::pane(self.slot, window.number), word.text));
            }
            (window.number, window)
        }));
        self.windows.retain(|number, _| !news.gone.contains(number));
        self.details.retain(|number, _| !news.gone.contains(number));
        changed
    }
}

/// Of a file that nobody has any more: an app that crashed left it.
fn sweep(folder: &Path) {
    let Ok(files) = fs::read_dir(folder) else { return };
    for file in files.flatten().map(|file| file.path()) {
        if UnixStream::connect(&file).is_err_and(|error| error.kind() == io::ErrorKind::ConnectionRefused) {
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

    /// Goes there as whoever arrives does, when nobody follows the machine: its slot, or that of the machine whose own way
    /// is the one to go by.
    fn arrive(machines: &mut Vec<Machine>, way: &[Hop], id: &str) -> Result<u32, u32> {
        match place(machines, way, id).unwrap() {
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

    #[test]
    fn no_machine_gets_a_number_that_names_the_windows_of_another() {
        assert_eq!((machine_of(Far::pane(SLOTS - 1, 7)), machine_of(Far::pane(SLOTS, 7))), (Some(SLOTS - 1), None));
        let mut machines = vec![Machine { slot: SLOTS - 2, id: "a".into(), ..Machine::default() }];
        assert_eq!(arrive(&mut machines, &way("b"), "b"), Ok(SLOTS - 1));
        assert!(place(&mut machines, &way("c"), "c").is_err());
        assert_eq!(machines.len(), 2);

        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let saved = r#"[{"slot":0,"id":"a"},{"slot":4096,"id":"b"},{"slot":3,"id":"c"},{"slot":3,"id":"d"}]"#;
        fs::write(list.state().join(FILE), saved).unwrap();
        let far = Far::new(&list, |_| ()).unwrap();
        let known: Vec<_> = far.machines().iter().map(|machine| (machine.slot, machine.id.clone())).collect();
        assert_eq!(known, [(3, "c".to_owned())]);

        let window = |number: u32| {
            let pane = r#"{"session":"a","name":"","order":0,"folder":"/","command":[],"rerun":false,"visited":1,"size":null}"#;
            format!(r#"{{"number":{number},"pane":{pane},"awake":false,"status":null}}"#)
        };
        let news = format!(r#"{{"machine":"c","windows":[{},{}],"gone":[]}}"#, window(7), window(1 << SHIFT | 7));
        let news: News = serde_json::from_str(&news).unwrap();
        let numbers = far.with(3, |machine| {
            machine.take(&news, true);
            machine.all_details().map(|(pane, _)| pane).collect::<Vec<_>>()
        });
        assert_eq!(numbers, Some(vec![Far::pane(3, 7)]), "the other would be a window of the machine 4");

        let long = window(8).replace(r#""name":"""#, &format!(r#""name":"{}""#, "a".repeat(LONGEST_WINDOW)));
        let many: Vec<_> = (0..2 * MOST_WINDOWS).map(|number| window(u32::try_from(number).unwrap())).collect();
        let news = format!(r#"{{"machine":"c","windows":[{long},{}],"gone":[]}}"#, many.join(","));
        let news: News = serde_json::from_str(&news).unwrap();
        let known = far.with(3, |machine| {
            machine.take(&news, true);
            machine.take(&news, false);
            (machine.windows.len(), machine.windows.contains_key(&8))
        });
        assert_eq!(known, Some((MOST_WINDOWS, true)), "the first of them, and the short one with that number");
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
                        far.save();
                        let read = fs::read(far.state.join(FILE)).unwrap();
                        serde_json::from_slice::<Vec<Machine>>(&read).unwrap();
                    }
                });
            }
        });
    }
}
