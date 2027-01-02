//! The other machines with panes in the tabs of this app. For each, an ssh runs `sofya relay --orders` there, which
//! follows the list of that machine and does what is asked for here. Everything else goes by the same connection: the
//! shells (`far/pipe.rs`), files that are pasted or dropped (`far/courier.rs`), and pages that the machine serves only
//! to itself (`far/page.rs`).
//!
//! The app knows a pane by a number and a session by a name. Those of another machine get ones that nothing here has:
//! the bits of the number above `SHIFT` are the machine's, and the name ends in it, after a mark that no name can have.
//! Which machine it is, it says itself, by `List::machine`, whatever name led there.
//!
//! What each was like is saved, to show while it can't be reached.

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
use sofya_cli::{Answer, Hop, News, Order, Ordered, Question, Window, shapes, ssh};
use sofya_panes::{List, Pane, Splits, Windows, check_session, make_private, readable, replace};
use sofya_wire::{Details, Doing, Past, Status};

use crate::{
    Outcome,
    calls::{Moment, Since},
    missing::Prompt,
    open::open,
    quit::is_host,
};
pub use courier::{Courier, Load};
use follower::Nudge;
pub use page::Page;
use page::{Port, Shared};
pub use pipe::{Pipe, Verdict};

/// Where the number of the machine begins. No list gets to a million panes.
const SHIFT: u32 = 20;
/// One more than the highest number of a machine. Above it, the number of a pane would be one of another machine, or of
/// this one.
const SLOTS: u32 = 1 << (u32::BITS - SHIFT);
/// How many panes of a machine are kept, and the most bytes for one.
const MOST_WINDOWS: usize = 1 << 10;
const LONGEST_WINDOW: usize = 1 << 16;
/// The most bytes for all panes of a machine, since that is kept, drawn and saved. A pane takes some 250 of them, and
/// one with an agent that asks something a few times that.
const MOST_LIST: usize = 1 << 20;
/// The most bytes that say which of them show together. One takes some forty.
const MOST_SHAPES: usize = 1 << 17;
/// How many notifications from there may wait for the app, and the most bytes in one.
const MOST_WORDS: usize = 64;
const LONGEST_WORD: usize = 1 << 10;
/// How many bytes are saved in a second. Each time saves all machines, and a machine may send changes as often as it
/// likes. After a list of a hundred panes, some 30 KB, the next time waits half a second, and after the longest one of
/// a machine 16 seconds.
const MOST_WRITTEN: u64 = 1 << 16;
/// The longest id of a machine, in bytes. One made by Sofya has 32.
const LONGEST_ID: usize = 64;
/// The longest home folder, in bytes.
const LONGEST_HOME: usize = 1 << 10;
/// How many other ways to a machine are kept: the last ones used.
const MOST_WAYS: usize = 8;
/// The longest name of a machine that is reached through another, in letters. A tab has room for some forty.
const LONGEST_LED: usize = 24;
/// Comes before the number of the machine in the name of a session.
const MARK: char = '\u{1f}';
/// The longest path of a socket, minus what ssh adds to it while it makes one.
const LONGEST_PATH: usize = 104 - 20;

/// The machine of this pane. None for this one.
pub const fn machine_of(pane: u32) -> Option<u32> {
    match pane >> SHIFT {
        0 => None,
        slot => Some(slot),
    }
}

/// The number that the pane has on its own machine.
pub const fn number(pane: u32) -> u32 {
    pane & ((1 << SHIFT) - 1)
}

/// The name of a session on its own machine.
pub fn name(session: &str) -> &str {
    session.split_once(MARK).map_or(session, |(name, _)| name)
}

/// How a pane is shown: `home:1`, or `home:1.2` in a window with others, as `-t` takes it. On another machine it's
/// `home:1 · garden`, where `sofya --host garden` takes it.
pub fn address(windows: &Windows<'_>, pane: &Pane, host: Option<&str>) -> String {
    let address = windows.address_of(pane).unwrap_or_else(|| pane.session.clone());
    // The mark is between the name and the place.
    let place = address.strip_prefix(&pane.session).unwrap_or_default();
    at(&format!("{}{place}", name(&pane.session)), host)
}

/// Where a pane is in its session, as its address has it after the colon: `1`, or `1.2` in a window with others.
pub fn spot(windows: &Windows<'_>, pane: &Pane) -> String {
    let address = windows.address_of(pane).unwrap_or_default();
    address.strip_prefix(&pane.session).and_then(|place| place.strip_prefix(':')).unwrap_or_default().to_owned()
}

/// Something and its machine, if that's another one.
pub fn at(what: &str, host: Option<&str>) -> String {
    format!("{what}{}", host.map_or_default(|host| format!(" · {host}")))
}

/// The machine of this session. None for this one.
pub fn machine_of_session(session: &str) -> Option<u32> {
    session.split_once(MARK)?.1.parse().ok()
}

/// The name that a session on the machine of this pane has here.
pub fn session_like(pane: u32, name: &str) -> String {
    machine_of(pane).map_or_else(|| name.into(), |slot| format!("{name}{MARK}{slot}"))
}

/// The name to show for the machine at the end of this way: the one that was given to `ssh`. If it's reached through
/// another machine, that one chose the name and may have chosen any. So the name of the first machine, the only one
/// typed here, is shown too, and characters that could hide it are left out.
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

struct There {
    ssh: Command,
    /// The id of the machine that it should reach.
    id: String,
    host: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// Something changed on one of them, or in the connection to it.
    Listed,
    /// The result of the visit with this number: the machine, or None if it's this one.
    Arrived(u64, Result<Option<u32>, NoWay>),
    Answered(Answer),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoWay {
    pub said: String,
    /// Set if the machine was reached and only has no Sofya.
    pub bare: Option<Box<Bare>>,
}

impl<T: Into<String>> From<T> for NoWay {
    fn from(said: T) -> Self {
        Self { said: said.into(), bare: None }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bare {
    pub way: Vec<Hop>,
    pub there: sofya_cli::There,
}

type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// What goes on in a pane, whether its program reports that, and the rest that its server tells. The last is since when
/// it's so, if its machine tells.
pub type Does = (Details, Option<bool>, Option<Doing>, Option<Past>, Vec<Question>, Option<Since>);

#[derive(Clone, Debug, Default)]
pub struct Known {
    pub host: String,
    pub awake: bool,
    pub status: Option<Status>,
    /// The host of the ssh in front, if there's one.
    pub goes_to: Option<String>,
    pub home: Option<PathBuf>,
    /// None while the machine can be reached. Otherwise what ssh said, if anything.
    pub trouble: Option<String>,
    /// Whether the way there may be gone: see `Reach`.
    pub is_doubted: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Machine {
    slot: u32,
    id: String,
    way: Vec<Hop>,
    /// Other ways that led to it from here.
    ways: Vec<Vec<Hop>>,
    /// Its last host key with the type, if ssh tells: see `key.rs`.
    key: Option<String>,
    home: Option<PathBuf>,
    #[serde(serialize_with = "without_what_is_said")]
    windows: BTreeMap<u32, Window>,
    /// Which of them show together, by their own numbers. The ones of a newer build that this one can't read show
    /// alone, and that's no reason to forget the machine. None if it never said.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "shapes")]
    splits: Option<Splits>,
    /// When the user of this app was last in each of its panes, in milliseconds since 1970 by the clock of this
    /// machine. Only this decides which pane to go back to. What the machine itself says could make any pane the last
    /// one.
    visits: BTreeMap<u32, u64>,
    /// The size of what it said of each pane, in bytes.
    #[serde(skip)]
    sizes: BTreeMap<u32, usize>,
    /// What goes on in each. It may have a question in it, so it's never saved.
    #[serde(skip)]
    details: BTreeMap<u32, Does>,
    /// Notifications that wait for the app, and the number of the last one of each pane.
    #[serde(skip)]
    words: Vec<(u32, String)>,
    #[serde(skip)]
    last_words: BTreeMap<u32, u64>,
    /// Some tab shows a pane of it.
    #[serde(skip)]
    is_used: bool,
    #[serde(skip)]
    is_expected: bool,
    /// Its panes that have a tab here, by their own numbers. None until the app tells.
    #[serde(skip)]
    tabs: Option<BTreeSet<u32>>,
    /// Its panes that a tab here went through, which are hidden there meanwhile.
    #[serde(skip)]
    covered: BTreeSet<u32>,
    /// Orders to close a pane that it hasn't answered yet, by their numbers. The connection may have been lost before
    /// it got one, or there was none, so each new connection repeats them.
    #[serde(skip)]
    owed: BTreeMap<u64, Order>,
    #[serde(skip)]
    reach: Reach,
    /// Whether this app has checked already that the Sofya there, if it installed that, is up to date.
    #[serde(skip)]
    is_renewed: bool,
}

#[derive(Default)]
struct Reach {
    /// Which thread follows it. An older one that is about to end no longer counts.
    turn: u64,
    /// Where its orders go. None while there's no connection.
    orders: Option<ChildStdin>,
    asked: BTreeSet<u64>,
    /// A pane lost its connection, and the machine hasn't answered since. With the way there gone, each new ssh would
    /// be a login of its own, and a program that counts refused ones, such as fail2ban, would count them all.
    is_doubted: bool,
    /// The first question to the machine since then. An answer to an older order may have been on its way before that.
    question: Option<u64>,
    /// What ssh said the last time that it failed.
    said: String,
    /// Wakes the thread that follows it. When this is closed, the thread ends. None if there's none.
    nudge: Option<UnixStream>,
    /// The socket by which other ssh use the connection.
    socket: Option<PathBuf>,
    /// The ports of this machine that lead to pages there, each by the address of its page.
    pages: BTreeMap<String, Port>,
}

#[derive(Clone)]
pub struct Far {
    state: PathBuf,
    here: String,
    machines: Arc<Mutex<Vec<Machine>>>,
    /// Held while the machines are saved, with the time when that may be done again. Each machine has a thread that
    /// saves.
    writes: Arc<Mutex<Option<Instant>>>,
    unsaved: Arc<AtomicBool>,
    /// Held from a click on a page until that opens. After two clicks, the second one uses the port of the first.
    clicks: Arc<Mutex<()>>,
    tell: Tell,
}

impl Far {
    /// Reads the saved machines. Nothing connects yet.
    pub fn new(list: &List, tell: impl Fn(Told) + Send + Sync + 'static) -> io::Result<Self> {
        let state = list.state().to_owned();
        let _ = fs::remove_dir_all(state.join("keys")); // left by an app that crashed, if at all
        let read = match fs::read(state.join(FILE)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => vec![],
            read => read.map_err(|error| io::Error::new(error.kind(), format!("{FILE}: {error}")))?,
        };
        let read: Vec<Value> = serde_json::from_slice(&read).unwrap_or_default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_millis());
        let now = u64::try_from(now).unwrap_or(u64::MAX);
        let unsaved = Arc::new(AtomicBool::new(false));
        // Older builds didn't save where the user of the app was. For those, take what each machine said last, but
        // nothing in the future.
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
        // A file from an older build may have a number that is too high, and would name panes of another machine.
        let mut slots = BTreeSet::new();
        machines.retain(|machine| (1..SLOTS).contains(&machine.slot) && slots.insert(machine.slot));
        for machine in &mut machines {
            machine.is_used = true; // until `list_only` or `keep`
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

    /// The panes of all machines that have a tab, with their numbers and names here.
    pub fn panes(&self) -> Vec<Pane> {
        let mut panes: Vec<_> =
            self.machines().iter().filter(|machine| machine.is_used).flat_map(Machine::panes).collect();
        panes.sort_by(|one, other| {
            (&one.session, one.order, one.number).cmp(&(&other.session, other.order, other.number))
        });
        panes
    }

    /// Adds which of those show together, with their numbers here.
    pub fn take_splits(&self, to: &mut Splits) {
        for machine in self.machines().iter().filter(|machine| machine.is_used) {
            let here = |number| (number < 1 << SHIFT).then(|| Self::pane(machine.slot, number));
            machine.splits.iter().for_each(|splits| to.take_in(splits, here));
        }
    }

    /// Whether its machine lists it, with a tab here or without one.
    pub fn is_there(&self, pane: u32) -> bool {
        let has = |machine: &mut Machine| machine.windows.contains_key(&number(pane));
        machine_of(pane).and_then(|slot| self.with(slot, has)).unwrap_or_default()
    }

    /// The same, with a tab: whether `panes` has it.
    pub fn lists(&self, pane: u32) -> bool {
        let has = |machine: &mut Machine| machine.is_used && machine.windows.contains_key(&number(pane));
        machine_of(pane).and_then(|slot| self.with(slot, has)).unwrap_or_default()
    }

    /// None if it's on this machine, or isn't known.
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
                is_doubted: machine.reach.is_doubted,
            }
        })
    }

    /// What goes on in the panes of machines with a tab, as each machine said last. None for one that sleeps.
    pub fn details(&self) -> Vec<(u32, Option<Does>)> {
        self.machines().iter().filter(|machine| machine.is_used).flat_map(Machine::all_details).collect()
    }

    /// Takes the notifications that came since the last time.
    pub fn take_words(&self) -> Vec<(u32, String)> {
        self.machines().iter_mut().flat_map(|machine| mem::take(&mut machine.words)).collect()
    }

    /// Lists the panes of these machines and of no others. Nothing connects yet: a machine has to hear first of all
    /// which of its panes a tab went through, and only the tabs know.
    pub fn list_only(&self, slots: &HashSet<u32>) {
        for machine in self.machines().iter_mut() {
            machine.is_used &= slots.contains(&machine.slot) || machine.is_expected;
        }
    }

    /// Lists the panes of these machines too, as each said last, until `list_only` or `keep`. What was written down
    /// may have a tab of a machine that no tab shows now, and whoever reads it has to find that pane. Nothing is
    /// expected of them, so they go with the next `keep` unless a tab shows them by then.
    pub fn list_too(&self, slots: &HashSet<u32>) {
        for machine in self.machines().iter_mut() {
            machine.is_used |= slots.contains(&machine.slot);
        }
    }

    /// Follows these machines and no others. One that hasn't answered an order to close is followed until it does, or
    /// for as long as `follower.rs` tries. What is known of the others stays, for a tab that comes back.
    pub fn keep(&self, slots: &HashSet<u32>) {
        for machine in self.machines().iter_mut() {
            let is_shown = slots.contains(&machine.slot);
            machine.is_expected &= !is_shown;
            machine.is_used = is_shown || machine.is_expected;
            if !machine.is_used {
                machine.reach.pages.clear(); // it may still be followed for a while, until it answers
            }
            if !machine.is_followed() {
                machine.reach = Reach::default();
            } else if machine.reach.nudge.is_none() {
                follower::keep(self.clone(), machine);
            }
        }
    }

    /// The last time when somebody was in a pane of another machine in this app, or 0.
    pub fn last_visit(&self) -> u64 {
        self.machines().iter().flat_map(|machine| machine.visits.values()).copied().max().unwrap_or(0)
    }

    /// Notes that somebody is in this pane now. `at` is by the clock of this machine.
    pub fn note_visit(&self, pane: u32, at: u64) {
        let Some(slot) = machine_of(pane) else { return };
        let noted = self.with(slot, |machine| {
            machine.windows.contains_key(&number(pane)).then(|| machine.visits.insert(number(pane), at)).is_some()
        });
        if noted == Some(true) {
            self.unsaved.store(true, Relaxed);
        }
    }

    /// Takes the panes that have a tab here and those that are `covered`, and tells each machine about its own, so that
    /// nobody there ends them.
    pub fn tell_tabs(&self, windows: &HashSet<u32>, covered: &HashSet<u32>) {
        for machine in self.machines().iter_mut() {
            let its = |windows: &HashSet<u32>| {
                windows.iter().filter(|pane| machine_of(**pane) == Some(machine.slot)).copied().map(number).collect()
            };
            let tabs = Some(its(windows));
            machine.covered = its(covered);
            // A pane that has a tab again isn't to be closed, even if its machine was told so before.
            machine.owed.retain(|_, order| {
                !closes(order).is_some_and(|pane| windows.contains(&Self::pane(machine.slot, pane)))
            });
            if machine.tabs != tabs {
                machine.tabs = tabs;
                machine.say_tabs(&self.here);
            }
        }
    }

    /// Lists the panes of this machine while a tab of it is about to come back.
    pub fn expect(&self, slot: u32, is_expected: bool) {
        self.with(slot, |machine| {
            machine.is_expected = is_expected;
            machine.is_used |= is_expected;
        });
    }

    pub fn way(&self, pane: u32) -> Option<Vec<Hop>> {
        self.with(machine_of(pane)?, |machine| machine.way.clone())
    }

    /// Whether a tab has reached a machine by this way before. What an ssh prints may ask for a tab only then, or when
    /// its user has typed `sofya`.
    pub fn went(&self, way: &[Hop]) -> bool {
        self.machines().iter().any(|machine| machine.has(way))
    }

    /// Goes to a machine, which may be new, this one, or one with tabs. The answer is an `Arrived` with this number.
    pub fn visit(&self, way: Vec<Hop>) -> u64 {
        let visit = next();
        follower::visit(self.clone(), way, visit);
        visit
    }

    /// Goes to a machine where the shell at this prompt found no `sofya`, if this way really leads to that prompt.
    /// Sofya may be there all the same. The answer is that of `visit`.
    pub fn look_at(&self, way: Vec<Hop>, prompt: Option<Prompt>) -> u64 {
        let visit = next();
        follower::look_at(self.clone(), way, prompt, visit);
        visit
    }

    /// Installs Sofya on this machine, and then goes there. The answer is that of `visit`.
    pub fn bring(&self, bare: Bare) -> u64 {
        let visit = next();
        follower::bring(self.clone(), bare, visit);
        visit
    }

    /// Checks all connections, since the network may have changed or come back.
    pub fn look_again(&self) {
        for machine in self.machines().iter() {
            machine.nudge(Nudge::Moved);
        }
    }

    /// Tries now to connect to the machine of this pane, since somebody wants it or the pane lost its connection. If
    /// there's a way already, the machine has to answer before anything else goes by it.
    pub fn hurry(&self, pane: u32) {
        if let Some(slot) = machine_of(pane) {
            self.with(slot, |machine| {
                (machine.reach.is_doubted, machine.reach.question) = (machine.reach.orders.is_some(), None);
                machine.nudge(Nudge::Asked);
            });
        }
    }

    /// Sends an order to the machine of this pane. The answer has the number that this returns. Without a connection
    /// that's an error, except for what a closed tab leaves to end there: the machine is told once it can be reached.
    pub fn order(&self, pane: u32, order: Order) -> Outcome<u64> {
        let slot = machine_of(pane).ok_or("that window is here")?;
        let id = next();
        let sent = self.with(slot, |machine| {
            let host = machine.host();
            let away = || format!("there's no way to {host} right now");
            let waits = closes(&order).is_some();
            if waits {
                machine.owed.insert(id, order.clone());
            }
            let Some(to) = machine.reach.orders.as_mut() else { return if waits { Ok(()) } else { Err(away()) } };
            // The thread that follows it is about to notice.
            match say(to, id, order) {
                Err(_) if !waits => return Err(away()),
                _ => drop(machine.reach.asked.insert(id)),
            }
            Ok::<_, String>(())
        });
        sent.ok_or("nobody knows that machine")??;
        Ok(id)
    }

    /// Closes one pane of a split window there, as `List::close_split` does for this app.
    pub fn close_split(&self, pane: u32) -> Outcome<u64> {
        self.order(pane, Order::CloseSplit(number(pane), self.here.clone()))
    }

    /// The number of the order to close this pane, while its machine hasn't answered. Until then nobody knows whether
    /// it's still there.
    pub fn closing(&self, pane: u32) -> Option<u64> {
        self.with(machine_of(pane)?, |machine| machine.closing(number(pane)))?
    }

    /// Changes what is known of a pane before its machine confirms it, for somebody who is looking at it.
    pub fn note(&self, pane: u32, change: impl FnOnce(&mut Pane)) {
        if let Some(slot) = machine_of(pane) {
            self.with(slot, |machine| machine.windows.get_mut(&number(pane)).map(|window| change(&mut window.pane)));
        }
    }

    /// The pane to show to somebody who goes to this machine: the last used one of those that are `free`, or else the
    /// first. None if it has none. This goes by what the machine says, which also knows of users on other machines, and
    /// it can only choose among its own panes.
    pub fn last(&self, slot: u32, free: impl Fn(&Pane) -> bool) -> Option<u32> {
        let panes = self.with(slot, |machine| machine.panes_as_said().filter(|pane| free(pane)).collect::<Vec<_>>())?;
        sofya_panes::last(&panes).or_else(|| panes.first()).map(|pane| pane.number)
    }

    /// A number that is only good to tell which machine it's of.
    pub const fn any_of(slot: u32) -> u32 {
        slot << SHIFT
    }

    /// The number here of a pane that has `number` on its machine.
    pub const fn pane(slot: u32, number: u32) -> u32 {
        (slot << SHIFT) | number
    }

    /// Connects to the shell of this pane, and wakes it. Doesn't wait for that.
    pub fn open(&self, pane: u32) -> Outcome<Pipe> {
        let there = self.sofya(pane, &["relay".into(), format!("%{}", number(pane)).into()])?;
        Ok(pipe::open(there)?)
    }

    /// Sends these to the machine of this pane. `tell` gets their paths there, or why that failed, on another thread.
    pub fn send(
        &self,
        pane: u32,
        loads: Vec<Load>,
        tell: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
    ) -> Outcome<Courier> {
        let there = self.sofya(pane, &["relay".into(), "--files".into()])?;
        Ok(courier::send(there, loads, tell)?)
    }

    /// Opens a page that the machine of this pane serves only to itself. If that fails, `tell` gets the reason on
    /// another thread.
    pub fn open_page(&self, pane: u32, wanted: Page, tell: impl FnOnce(String) + Send + 'static) -> Outcome<()> {
        let slot = machine_of(pane).ok_or("that window is here")?;
        let shared = self.with(slot, |machine| {
            if machine.reach.orders.is_none() {
                return Err("there's no way there right now".into());
            }
            // The connection ends at the first machine, so `localhost` would be that one.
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

    /// The address of this page here, once something serves it there.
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
        // Meanwhile the last tab may have closed, or the connection may be another. Then nothing would ever close the
        // port.
        let keep = |machine: &mut Machine| {
            let is_same = machine.is_used && machine.reach.socket.as_ref() == Some(&shared.socket);
            is_same.then(|| machine.reach.pages.insert(wanted.there(), port)).is_some()
        };
        let is_kept = self.with(slot, keep).unwrap_or(false);
        if is_kept { Ok(wanted.here(number)) } else { Err("the way there was cut".into()) }
    }

    /// A command that runs `sofya` with these arguments on the machine of this pane, by the connection that exists.
    fn sofya(&self, pane: u32, words: &[OsString]) -> Outcome<There> {
        let slot = machine_of(pane).ok_or("that window is here")?;
        let found = self.with(slot, |machine| {
            let shared = machine.reach.socket.as_deref().map_or_default(|socket| share(socket, false));
            let ssh = ssh(&machine.way, &more(), &shared, words);
            let is_there = machine.reach.orders.is_some() && !machine.reach.is_doubted;
            (is_there, There { ssh, id: machine.id.clone(), host: machine.host() })
        });
        let (is_there, there) = found.ok_or("nobody knows that machine")?;
        if !is_there {
            return Err(format!("there's no way to {} right now", there.host).into());
        }
        Ok(there)
    }

    /// Saves what is known of the machines, to show while one can't be reached and to know where its user was. At most
    /// `MOST_WRITTEN` in a second: if it's too early for what `changed`, returns when to ask again.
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

    /// Saves what is still waiting for that, as the app quits.
    pub fn save_now(&self) {
        let _turn = self.writes.lock().unwrap_or_else(PoisonError::into_inner);
        if self.unsaved.load(Relaxed) {
            self.write();
        }
    }

    /// Only for a thread that holds `writes`. Returns the size in bytes.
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

    /// Where a new connection has its socket. None if there's no place for it, and then each ssh connects by itself.
    fn socket(&self) -> Option<PathBuf> {
        let folder = self.state.join("ssh");
        make_private(&folder).ok()?;
        let socket = folder.join(format!("{}-{}", process::id(), next()));
        (socket.as_os_str().as_bytes().len() <= LONGEST_PATH).then_some(socket)
    }
}

const FILE: &str = "machines.json";
/// The number of orders whose answer nobody waits for.
const NOBODY: u64 = 0;

fn next() -> u64 {
    static LAST: AtomicU64 = AtomicU64::new(1);
    LAST.fetch_add(1, Relaxed)
}

/// Leaves out the title, which a program sets, and the host of an ssh, which was typed at a prompt. Neither is ever
/// saved.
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

/// The options of an ssh that nobody sees. A question for a password would never be answered.
fn more() -> Vec<OsString> {
    // A screen has some hundred kilobytes, and four with this. Without it, a network takes several round trips for each,
    // since it begins with little after every pause.
    ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "LogLevel=ERROR", "-o", "Compression=yes"]
        .map(Into::into)
        .into()
}

/// The options that make an ssh use the connection with this socket, or open it.
fn share(socket: &Path, is_first: bool) -> Vec<OsString> {
    let mut path = OsString::from("ControlPath=");
    // ssh would replace a % by something else.
    path.push(socket);
    let who = if is_first { "ControlMaster=yes" } else { "ControlMaster=no" };
    vec!["-o".into(), who.into(), "-o".into(), path, "-o".into(), "ControlPersist=no".into()]
}

/// Where a machine belongs that says an id, at the end of a way.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// It's the machine at this index, or a new one with that index.
    Own(usize),
    /// It says the id of the machine at this index, but by a way that isn't that machine's own. The one at the end of
    /// its own way decides.
    Elsewhere(usize),
}

/// Which of the known machines says this `id`, at the end of this way.
///
/// An id is no secret, so any machine could say that of another. If a machine that its user goes to was taken over, it
/// could pretend to be one of the others while that one is away, and get its tabs. So these are the rules:
///
/// A name that wasn't used before, from here, may be another name or network of a known machine. If ssh tells the `key`
/// of the host, that decides: with the known id and the known key it's that machine. With the known id and another key
/// it's a new machine with tabs of its own, even if it's the real one and another used its id first.
///
/// What is at the end of a way through another machine is whatever that machine makes of it. And a name that led to one
/// machine doesn't lead to another known one. In both cases the known machine is still the one at the end of its own
/// way, and that's where the user goes.
fn place(machines: &mut Vec<Machine>, way: &[Hop], id: &str, key: Option<&str>) -> Result<Place, String> {
    if id.len() > LONGEST_ID {
        return Err("what it says that it is is no word of a machine".into());
    }
    let is_new_name = way.len() == 1 && !machines.iter().any(|machine| machine.has(way));
    let find = |fits: &dyn Fn(&Machine) -> bool| machines.iter().position(|machine| machine.id == id && fits(machine));
    let known = if let Some(known) = find(&|machine| machine.has(way)) {
        Some(known)
    } else if let Some(key) = key.filter(|_| is_new_name) {
        // A new name, and its key: the machine with that key, or one whose key isn't known. By another name ssh may get
        // a key of another type from the same machine. Then the known one has to confirm it, by its own way.
        let kind = |key: &str| key.split(' ').next().map(ToOwned::to_owned);
        let is_other_kind = |machine: &Machine| machine.key.as_deref().is_some_and(|other| kind(other) != kind(key));
        let same =
            find(&|machine| machine.key.as_deref() == Some(key)).or_else(|| find(&|machine| machine.key.is_none()));
        match (same, find(&is_other_kind)) {
            (None, Some(other)) => return Ok(Place::Elsewhere(other)),
            (same, _) => same,
        }
    } else {
        // Through another machine, or by the name of another, there's no key of the machine itself. If several say this
        // id, it's the one with the host name of the last ssh.
        let is_named = |machine: &Machine| machine.way.last().map(Hop::host) == way.last().map(Hop::host);
        match machines.iter().filter(|machine| machine.id == id).count() {
            many if many < 2 || is_new_name => find(&|_| true),
            _ => Some(find(&is_named).ok_or("more than one machine says that, and none of them by that name")?),
        }
    };
    let Some(known) = known else {
        // This way led to another machine before. If no tab has that one, forget it with all its names, or a machine
        // could add a new one at each visit. The names now lead to whoever is there: if they were only dropped, it
        // could next use one of them as a name that nobody had, and pretend to be a known machine.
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

/// The pane that this order closes, if it does. Such an order is kept until the machine answers.
const fn closes(order: &Order) -> Option<u32> {
    match order {
        Order::Close(number) | Order::LetGo(number) | Order::CloseSplit(number, _) | Order::CloseWindow(number, _) => {
            Some(*number)
        }
        _ => None,
    }
}

impl Machine {
    fn has(&self, way: &[Hop]) -> bool {
        !way.is_empty() && (self.way == way || self.ways.iter().any(|other| other == way))
    }

    fn note_way(&mut self, way: &[Hop]) {
        if !self.has(way) {
            self.ways.push(way.into());
            let more = self.ways.len().saturating_sub(MOST_WAYS);
            self.ways.drain(..more);
        }
    }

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

    const fn is_there(&self) -> bool {
        self.reach.nudge.is_some() && self.reach.orders.is_some()
    }

    /// Its panes as the app knows them, with the last use in this app.
    fn panes(&self) -> impl Iterator<Item = Pane> {
        self.panes_as_said().map(|pane| {
            let visited = self.visits.get(&number(pane.number)).copied().unwrap_or(0);
            Pane { visited, ..pane }
        })
    }

    /// Its panes, with the last use that the machine tells.
    fn panes_as_said(&self) -> impl Iterator<Item = Pane> {
        self.windows.values().filter(|window| !self.is_split_off(window.number)).map(|window| {
            let name = |name: &str| format!("{name}{MARK}{}", self.slot);
            let pane = &window.pane;
            Pane {
                number: Far::pane(self.slot, window.number),
                session: name(&pane.session),
                automatic: pane.automatic.as_deref().map(name),
                // The machine only hides it again once it hears that this app is back, and until then the panel would
                // show it.
                covered: pane.covered || pane.way && self.covered.contains(&window.number),
                ..pane.clone()
            }
        })
    }

    /// Leaves out panes that are awake and haven't said yet what goes on.
    fn all_details(&self) -> impl Iterator<Item = (u32, Option<Does>)> {
        self.windows.values().filter_map(|window| {
            let mut details = self.details.get(&window.number).cloned();
            for question in details.iter_mut().flat_map(|(.., asked, _)| asked) {
                question.pane = Far::pane(self.slot, question.pane);
            }
            (details.is_some() || !window.awake).then(|| (Far::pane(self.slot, window.number), details))
        })
    }

    fn say_tabs(&mut self, here: &str) {
        if let Some((to, windows)) = self.reach.orders.as_mut().zip(self.tabs.clone()) {
            let _ = say(to, NOBODY, Order::Have { app: here.into(), windows }); // if this fails, the next connection does it
        }
    }

    /// Tells a new connection what the last one knew, and then which panes are still to be closed.
    fn say_all(&mut self, here: &str) {
        self.say_tabs(here);
        if let Some(to) = &mut self.reach.orders {
            for number in &self.covered {
                let _ = say(to, NOBODY, Order::CoverAgain(*number));
            }
            for (id, order) in &self.owed {
                let _ = say(to, *id, order.clone());
                self.reach.asked.insert(*id);
            }
        }
    }

    /// Whether a thread has to follow it: a tab shows a pane of it, or is about to, or it hasn't answered an order to
    /// close.
    fn is_followed(&self) -> bool {
        self.is_used || !self.owed.is_empty()
    }

    /// See `Far::closing`. If it was never told, since there was no connection, nobody has to wait.
    fn closing(&self, window: u32) -> Option<u64> {
        let is_it = |id: &u64, order: &Order| closes(order) == Some(window) && self.reach.asked.contains(id);
        self.owed.iter().find(|(id, order)| is_it(id, order)).map(|(id, _)| *id)
    }

    /// Whether its user closed this pane out of a split window, and the machine hasn't answered. It ends, or goes on
    /// as a window of its own, and shows nowhere until that's known.
    fn is_split_off(&self, window: u32) -> bool {
        self.owed.values().any(|order| matches!(order, Order::CloseSplit(number, _) if *number == window))
    }

    /// Tells the machine that this app is still here.
    fn beat(&mut self) {
        if let Some(to) = &mut self.reach.orders {
            let _ = to.write_all(b"\n"); // if this fails, the thread that follows it notices
        }
    }

    fn nudge(&self, why: Nudge) {
        if let Some(mut nudge) = self.reach.nudge.as_ref() {
            let _ = nudge.write_all(&[why as u8]); // it's full of these already, or the thread is ending
        }
    }

    /// Takes its answers, and returns those to something that it was asked. A machine may answer anything, so the rest
    /// is ignored: it could be what another machine was asked.
    fn take_answers(&mut self, answers: Vec<Answer>) -> Vec<Answer> {
        self.owed.retain(|id, _| answers.iter().all(|answer| answer.id != *id));
        answers.into_iter().filter(|answer| self.reach.asked.remove(&answer.id)).collect()
    }

    /// Takes news of the machine, with their sizes. True if they're worth saving.
    fn take(&mut self, news: &News, weighed: &Weighed, is_first: bool) -> bool {
        let heard = Moment::now();
        // Compared as they're kept: without what `store` leaves out, or a machine with a field that this build doesn't
        // know would have news worth saving in every line.
        let is_new = |window: &Window| {
            self.windows.get(&window.number).is_none_or(|before| {
                let mut pane = window.pane.clone();
                pane.rest.clear();
                pane.name = readable(&pane.name);
                before.pane != pane
            })
        };
        let mut changed = is_first || !news.gone.is_empty() || news.windows.iter().any(is_new);
        if is_first {
            self.home = news.home.clone().filter(|home| home.is_absolute() && home.as_os_str().len() <= LONGEST_HOME);
            self.windows.clear();
            self.sizes.clear();
            self.details.clear();
            self.last_words.clear();
            self.splits = None;
        }
        if let Some(splits) = &news.splits {
            // Kept with only what this build knows, as the panes are, and for the same two reasons.
            let said =
                if weighed.splits <= MOST_SHAPES { splits.clone().known() } else { Splits::unknown("it's too long") };
            changed |= self.splits.as_ref() != Some(&said);
            self.splits = Some(said);
        }
        let stays = |number: &u32| !weighed.gone.contains(number);
        self.windows.retain(|number, _| stays(number));
        self.sizes.retain(|number, _| stays(number));
        self.visits.retain(|number, _| stays(number));
        self.details.retain(|number, _| stays(number));
        self.last_words.retain(|number, _| stays(number));
        // The app relies on these limits. A machine can't take a name of a session here, or it could make the app show
        // another as one of this machine. Its numbers can't be those of another machine. And it can't have more panes,
        // or longer texts, than all of them may take.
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
            self.store(window.clone(), news.clock.map(|clock| (clock, heard)));
        }
        if is_first {
            // Forget the visits to panes that are gone.
            self.visits.retain(|number, _| self.windows.contains_key(number));
        }
        changed
    }

    /// Keeps a pane that is valid, together with what isn't saved. `clock` is what the clock of its machine said when
    /// it told this, and when that was heard here.
    fn store(&mut self, mut window: Window, clock: Option<(u64, Moment)>) {
        window.pane.name = readable(&window.pane.name);
        // What this build doesn't know of a pane is of no use here, and the machine chose it: nested deep enough, it
        // would be read from its line and not from the file, and the next app would know no machine at all.
        window.pane.rest.clear();
        let (reports, doing, past) = (window.reports.take(), window.doing.take(), window.past.take());
        let since = window.since.take().zip(clock).map(|(at, (clock, heard))| Since::new(at, clock, heard));
        // A question of a number above its own would be of a window of another machine.
        let mut asked = mem::take(&mut window.asked);
        asked.retain(|question| question.pane < 1 << SHIFT);
        match window.details.take() {
            Some(details) => self.details.insert(window.number, (details, reports, doing, past, asked, since)),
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

/// What takes long to compute for a line, which may have millions of numbers in it. It's done before the machines are
/// locked, or the app would have to wait.
struct Weighed {
    /// The size of what it says of each pane, in bytes.
    sizes: Vec<usize>,
    gone: HashSet<u32>,
    /// The size of what it says of which show together.
    splits: usize,
}

fn weigh(news: &News) -> Weighed {
    fn size<T: Serialize>(all: &T) -> usize {
        serde_json::to_vec(all).map_or(usize::MAX, |all| all.len())
    }
    Weighed {
        sizes: news.windows.iter().map(size).collect(),
        gone: news.gone.iter().copied().collect(),
        splits: news.splits.as_ref().map_or(0, size),
    }
}

/// Allows this many things in a second, at once or one by one. After that the caller has to wait. The app does
/// something for each message of another machine, and one that was taken over could send them without end.
struct Pace {
    most: u32,
    /// When all that has passed is paid for.
    due: Instant,
}

impl Pace {
    fn new(most: u32) -> Self {
        Self { most, due: Instant::now() }
    }

    /// Counts one more, and returns how long to wait before the next.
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

/// Deletes the files of an app that crashed.
fn sweep(folder: &Path) {
    let Ok(files) = fs::read_dir(folder) else { return };
    for file in files.flatten().map(|file| file.path()) {
        if sofya_kernel::connect(&file).is_err_and(|error| error.kind() == io::ErrorKind::ConnectionRefused) {
            let _ = fs::remove_file(file); // it would only be untidy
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

    /// What a machine says of a pane that sleeps.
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

    fn shapes(news: News, shapes: &str) -> News {
        News { splits: Some(serde_json::from_str(shapes).unwrap()), ..news }
    }

    /// The app, with the machine 3 that has these windows, and what it says of them.
    fn with_machine(folder: &Folder, news: &News) -> Far {
        let far = Far::new(&List::at(folder).unwrap(), |_| ()).unwrap();
        far.machines().push(Machine { slot: 3, id: "c".into(), is_used: true, ..Machine::default() });
        far.with(3, |machine| machine.hear(news, true));
        far
    }

    const TWO: &str = r#"{"windows":[{"shape":{"across":0.5,"first":1,"second":2}}]}"#;

    /// Each window, by the numbers that its machine has for its panes.
    fn windows(far: &Far) -> Vec<Vec<u32>> {
        let (panes, mut splits) = (far.panes(), Splits::default());
        far.take_splits(&mut splits);
        Windows::of(&panes, &splits)
            .iter()
            .map(|window| window.panes().map(|pane| number(pane.number)).collect())
            .collect()
    }

    /// The machine sends the shapes only when they change, and a first line without them says that there are none. Else
    /// every window after that one would have another number here than there.
    #[test]
    fn what_another_machine_splits_shows_so_here_until_it_says_otherwise() {
        let folder = Folder::new();
        let all = [window(1, 0, "/"), window(2, 0, "/"), window(3, 0, "/")];
        let far = with_machine(&folder, &shapes(news(&all, &[]), TWO));
        let now = || windows(&far);
        assert_eq!(now(), [vec![1, 2], vec![3]]);
        let hear = |news: News, is_first| far.with(3, |machine| machine.hear(&news, is_first));
        hear(news(&[window(3, 5, "/")], &[]), false);
        assert_eq!(now(), [vec![1, 2], vec![3]], "a line of something else");
        assert_eq!(hear(shapes(news(&[], &[]), r#"{"windows":[]}"#), false), Some(true), "worth saving");
        assert_eq!(now(), [[1], [2], [3]], "broken off");
        hear(shapes(news(&[], &[]), TWO), false);
        hear(news(&all, &[]), true);
        assert_eq!(now(), [[1], [2], [3]], "broken off while the connection was cut");
        let long = format!(r#"{{"windows":[],"later":"{}"}}"#, "a".repeat(MOST_SHAPES));
        hear(shapes(news(&[], &[]), &long), false);
        assert_eq!(now(), [[1], [2], [3]]);
    }

    #[test]
    fn a_shell_of_another_machine_is_told_by_its_place_in_its_session_as_a_command_takes_it() {
        let folder = Folder::new();
        let all = [window(1, 0, "/"), window(2, 0, "/"), window(3, 0, "/")];
        let far = with_machine(&folder, &shapes(news(&all, &[]), TWO));
        let (panes, mut splits) = (far.panes(), Splits::default());
        far.take_splits(&mut splits);
        let windows = Windows::of(&panes, &splits);
        let spots: Vec<_> = panes.iter().map(|pane| (number(pane.number), spot(&windows, pane))).collect();
        assert_eq!(spots, [(1, "1.1".into()), (2, "1.2".into()), (3, "2".into())]);
        let gone = Pane { number: 9, session: panes[0].session.clone(), ..Pane::default() };
        assert_eq!(spot(&windows, &gone), "", "the list has it no more");
    }

    /// What this build can't read of them is no reason to lose the machine and its tabs.
    #[test]
    fn shapes_of_a_newer_build_cost_no_machine_and_trouble_no_other() {
        let folder = Folder::new();
        with_machine(&folder, &shapes(news(&[window(1, 0, "/"), window(2, 0, "/")], &[]), TWO)).save(true);
        let file = folder.join(FILE);
        let saved = fs::read_to_string(&file).unwrap();
        let shape = saved.find(r#""across""#).expect("they are saved");
        let newer = format!("{}{}{}", &saved[..shape], r#""around""#, &saved[shape + r#""across""#.len()..]);
        for (written, wanted) in [(&saved, vec![vec![1, 2]]), (&newer, vec![vec![1], vec![2]])] {
            fs::write(&file, written).unwrap();
            let far = Far::new(&List::at(&folder).unwrap(), |_| ()).unwrap();
            far.machines().iter_mut().for_each(|machine| machine.is_used = true);
            assert_eq!(windows(&far), wanted, "{written}");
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

    /// Goes there as a visit does when nobody follows the machine. Returns its slot, or as an error the slot of the
    /// machine that has to confirm it by its own way.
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

        // Through another machine, which decides what is there.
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
        // A new machine at each visit, and no tab for any.
        for visit in 0..2 * SLOTS {
            assert_eq!(arrive(&mut machines, &way("garden"), &format!("new-{visit}")), Ok(4), "{visit}");
        }
        assert_eq!(machines.len(), 4);
        for known in 0..2 * MOST_WAYS {
            assert_eq!(arrive(&mut machines, &way(&format!("name-{known}")), "a"), Ok(1));
        }
        assert_eq!(machines[0].ways.len(), MOST_WAYS);
    }

    /// It said a new id by one of its names, and was forgotten with all of them. By another of its names, which nobody
    /// had then, it claimed to be a known machine.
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

    /// The first start after an older build, which didn't save where its user was.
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

    /// A new name could once claim to be any known machine, and got its tabs.
    #[test]
    fn a_new_name_is_the_machine_that_has_its_word_and_its_key_and_a_new_one_with_another_key() {
        let mut machines = vec![];
        let mut arrive = |host: &str, id: &str, key: Option<&str>| {
            let Ok(Place::Own(at)) = place(&mut machines, &way(host), id, key) else { return Err(()) };
            machines[at].go_by(&way(host));
            machines[at].key = key.map(Into::into).or_else(|| machines[at].key.take()); // as the thread that follows it does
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
        // A machine that uses the id of another before anybody goes to that one.
        assert_eq!(arrive("mask", "b", Some("ed k4")), Ok((3, key("ed k4"))));
        assert_eq!(arrive("true", "b", Some("ed k5")), Ok((4, key("ed k5"))), "the true one is none of that");
        assert_eq!(
            arrive("mask", "a", Some("ed k4")),
            Err(()),
            "and a name that led to a machine is still no way to another"
        );
        // With a key of another type it may be the same machine, which has to confirm that by its own way.
        assert_eq!(arrive("other", "b", Some("rsa k9")), Err(()));
        // The key of a machine from an older build isn't known.
        assert_eq!(arrive("old", "c", None), Ok((5, None)));
        assert_eq!(arrive("old.local", "c", Some("ed k6")), Ok((5, key("ed k6"))));
        // Two machines say the same id, and somebody gets to one of them through another machine.
        let mut by = |hosts: &[&str]| {
            place(&mut machines, &through(hosts), "b", None).map(|found| match found {
                Place::Own(at) | Place::Elsewhere(at) => machines[at].slot,
            })
        };
        assert_eq!((by(&["box", "true"]), by(&["box", "mask"])), (Ok(4), Ok(3)), "the one of that name");
        assert!(by(&["box", "third"]).is_err(), "nobody knows which");
    }

    /// A machine says that its agent was told of a question, by a number that would be of a window of another machine.
    #[test]
    fn no_machine_names_the_question_of_a_window_of_another() {
        let mut machine = Machine { slot: 1, ..Machine::default() };
        let details = r#""details":{"at_prompt":false,"activity":"Working"}"#;
        let asked = format!(r#""asked":[{{"pane":{},"told":5}},{{"pane":9,"told":5}}]"#, 2 << SHIFT | 5);
        let said = window(7, 1, "/").replacen(r#""status":null"#, &format!(r#""status":null,{details},{asked}"#), 1);
        machine.hear(&news(&[said], &[]), true);
        let asked: Vec<_> = machine.all_details().flat_map(|(_, does)| does.unwrap().4).map(|one| one.pane).collect();
        assert_eq!(asked, [Far::pane(1, 9)], "the other one is the window 5 of the machine 3: {asked:?}");
    }

    /// A machine says since when a window is so by its own clock, and what that clock said as it wrote the line. Here
    /// it's known for how long the window had been so, whatever the clock here says.
    #[test]
    fn since_when_a_window_is_so_is_told_by_the_clock_of_its_machine() {
        let mut machine = Machine { slot: 1, ..Machine::default() };
        let details = r#""details":{"at_prompt":false,"activity":"Working"}"#;
        let timed = format!(r#""status":null,{details},"since":40000"#);
        let said = |with: &str| window(7, 1, "/").replacen(r#""status":null"#, with, 1);
        let since = |machine: &Machine| machine.all_details().next().unwrap().1.unwrap().5;
        let before = Moment::now();
        machine.hear(&News { clock: Some(45_000), ..news(&[said(&timed)], &[]) }, true);
        let so = since(&machine).unwrap();
        assert_eq!((so.at, so.lasted), (40_000, Duration::from_secs(5)), "by its clock alone");
        assert!(so.heard.steady >= before.steady && so.is_before(&before, Duration::from_secs(4)));
        machine.hear(&News { clock: Some(30_000), ..news(&[said(&timed)], &[]) }, false);
        assert_eq!(since(&machine).unwrap().lasted, Duration::ZERO, "its clock went back: nothing says for how long");
        machine.hear(&news(&[said(&timed)], &[]), false);
        assert_eq!(since(&machine), None, "a line with no clock says nothing of how long");
        machine.hear(&news(&[said(&format!(r#""status":null,{details}"#))], &[]), false);
        assert_eq!(since(&machine), None, "from a machine that doesn't say");
    }

    /// A newer Sofya says things of a window that this build doesn't know, in every line.
    #[test]
    fn what_this_build_does_not_know_of_a_window_is_no_news_worth_saving() {
        let mut machine = Machine { slot: 1, ..Machine::default() };
        let later = window(7, 1, "/").replacen(r#""session":"a""#, r#""session":"a","later":[1]"#, 1);
        let said = news(&[later], &[]);
        assert!(machine.hear(&said, true));
        assert!(!machine.hear(&said, false), "the same line again");
        assert!(machine.hear(&news(&[window(7, 1, "/tmp")], &[]), false), "and what it knows still is");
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

    /// Without this limit, a machine could make the app keep and save 256 MB at each change.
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

        // Notifications wait for the app, which may be busy.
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

    /// As after the last tab of a machine closed: what it said stays, for what was written down of its tabs.
    #[test]
    fn a_machine_that_no_tab_shows_is_listed_again_for_whoever_reads_what_was_saved_and_no_longer() {
        let folder = Folder::new();
        let far = with_machine(&folder, &news(&[window(1, 0, "/")], &[]));
        far.machines().push(Machine { slot: 4, id: "d".into(), ..Machine::default() });
        far.with(4, |machine| machine.hear(&news(&[window(1, 0, "/")], &[]), true));
        let listed = || far.panes().iter().map(|pane| pane.number).collect::<Vec<_>>();
        far.keep(&HashSet::new());
        assert_eq!(listed(), [0; 0], "no tab shows it");
        far.list_too(&HashSet::from([3]));
        assert_eq!(listed(), [Far::pane(3, 1)], "and no other machine comes with it");
        assert!(far.is_there(Far::pane(3, 1)));
        far.list_only(&HashSet::new());
        assert_eq!(listed(), [0; 0], "until the list is for the tabs again");
        far.list_too(&HashSet::from([3]));
        far.keep(&HashSet::new());
        assert_eq!(listed(), [0; 0], "nothing was expected of it, so it isn't followed for that");
        far.with(3, |machine| assert!(!machine.is_followed()));
    }

    /// A machine says when somebody was in each of its panes, and could make the app go to any of them.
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
        // Somebody who goes to that machine gets the pane that it says, since it knows of its other users.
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

    /// Its machine may take long to say whether it ended, or can't be reached now.
    #[test]
    fn a_shell_closed_out_of_a_split_window_shows_nowhere_until_its_machine_answers() {
        let mut machine = Machine::default();
        machine.hear(&news(&[window(1, 0, "/"), window(2, 0, "/")], &[]), true);
        let shown = |machine: &Machine| machine.panes_as_said().map(|pane| number(pane.number)).collect::<Vec<_>>();
        machine.owed.insert(5, Order::CloseSplit(2, "here".into()));
        machine.reach.asked = BTreeSet::from([5]);
        assert_eq!((shown(&machine), machine.closing(2)), (vec![1], Some(5)));
        machine.take_answers(vec![Answer { id: 5, ..Answer::default() }]);
        assert_eq!(shown(&machine), [1, 2], "it goes on, as a window of its own");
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

    /// A machine may send changes as often as it likes, and each time all machines were saved again.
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

    /// Many shells put the command in the title.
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

    /// Otherwise the next app could read half of a file, and have no tabs of any machine.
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

    /// What one machine says must not cost the tabs of the others at the next start.
    #[test]
    fn what_a_machine_says_is_read_again_at_the_next_start_with_all_the_others() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let far = Far::new(&list, |_| ()).unwrap();
        let mut honest = Machine { slot: 1, id: "honest".into(), way: way("honest"), ..Machine::default() };
        honest.hear(&news(&[window(1, 0, "/")], &[]), true);
        far.machines().push(honest);
        // The deepest value that a line of news may have, in a field that this build doesn't know.
        let deep = |depth: usize| {
            let later = format!(r#""session":"a","later":{}1{}"#, "[".repeat(depth), "]".repeat(depth));
            window(2, 0, "/").replace(r#""session":"a""#, &later)
        };
        let line = |depth| format!(r#"{{"machine":"c","windows":[{}],"gone":[]}}"#, deep(depth));
        let depth = (1..200).rev().find(|depth| serde_json::from_str::<News>(&line(*depth)).is_ok()).unwrap();
        let heard: News = serde_json::from_str(&line(depth)).unwrap();
        let mut other = Machine { slot: 2, id: "other".into(), way: way("other"), ..Machine::default() };
        other.hear(&heard, true);
        assert!(other.windows.contains_key(&2), "it's taken, {depth} deep");
        far.machines().push(other);
        far.save(true);
        let next = Far::new(&list, |_| ()).unwrap();
        let known: Vec<_> = next.machines().iter().map(|machine| machine.id.clone()).collect();
        assert!(known.contains(&"honest".to_owned()), "{depth} deep, and the next app knows {known:?}");
        assert!(next.went(&way("honest")), "and a tab went there before");
    }

    /// The same for what it says of its windows, wherever a later build may add a field to that.
    #[test]
    fn the_shapes_that_a_machine_says_are_read_again_at_the_next_start_with_all_the_others() {
        let places = [
            r#"{"windows":[{"shape":{"across":0.5,"first":1,"second":2,"later":LATER}}]}"#,
            r#"{"windows":[{"shape":{"across":0.5,"first":1,"second":2},"later":LATER}]}"#,
            r#"{"windows":[{"shape":{"across":0.5,"first":1,"second":2}}],"later":LATER}"#,
        ];
        for shapes in places {
            let folder = Folder::new();
            let list = List::at(&folder).unwrap();
            let far = Far::new(&list, |_| ()).unwrap();
            let mut honest = Machine { slot: 1, id: "honest".into(), way: way("honest"), ..Machine::default() };
            honest.hear(&news(&[window(1, 0, "/")], &[]), true);
            far.machines().push(honest);
            let line = |depth: usize| {
                let later = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
                let shapes = shapes.replace("LATER", &later);
                let windows = [window(1, 0, "/"), window(2, 0, "/")].join(",");
                format!(r#"{{"machine":"c","windows":[{windows}],"gone":[],"splits":{shapes}}}"#)
            };
            let depth = (1..200).rev().find(|depth| serde_json::from_str::<News>(&line(*depth)).is_ok()).unwrap();
            let heard: News = serde_json::from_str(&line(depth)).unwrap();
            let mut other = Machine { slot: 2, id: "other".into(), way: way("other"), ..Machine::default() };
            other.hear(&heard, true);
            let kept = serde_json::to_string(&other.splits).unwrap();
            assert_eq!(kept, TWO, "the two are one window, {depth} deep, and the rest is gone");
            far.machines().push(other);
            far.save(true);
            let next = Far::new(&list, |_| ()).unwrap();
            let known: Vec<_> = next.machines().iter().map(|machine| machine.id.clone()).collect();
            assert_eq!(known, ["honest", "other"], "{depth} deep in {shapes}");
        }
    }

    /// A machine says how its windows are whenever one changes, and a newer one may say more of them than this build
    /// reads. The file is written for what changed here.
    #[test]
    fn the_same_shapes_again_are_no_news_worth_saving() {
        let folder = Folder::new();
        let all = [window(1, 0, "/"), window(2, 0, "/")];
        let later = TWO.replace(r#""first""#, r#""later":{"more":1},"first""#);
        let far = with_machine(&folder, &shapes(news(&all, &[]), &later));
        let hear = |said: &str| far.with(3, |machine| machine.hear(&shapes(news(&[], &[]), said), false));
        assert_eq!(hear(&later), Some(false));
        assert_eq!(hear(TWO), Some(false), "what this build doesn't read is no difference");
        assert_eq!(hear(&TWO.replace("0.5", "0.25")), Some(true), "the line between them moved");
        let long = format!(r#"{{"windows":[],"later":"{}"}}"#, "a".repeat(MOST_SHAPES));
        assert_eq!(hear(&long), Some(true), "nothing is known of them now");
        assert_eq!(hear(&long), Some(false));
    }
}
