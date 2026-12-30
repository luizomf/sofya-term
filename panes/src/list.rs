//! The list: `panes/17.json` for the pane that has that number, which no other ever gets.
//!
//! Whoever changes it holds `list.lock` meanwhile, reads it again, and puts a whole new file in the place of
//! the old one. Nothing here deletes a file but `List::remove`, which is for a pane whose shell ended by
//! itself, or that its user wants gone, and `List::end_plain`, for a tab with nothing in it that was closed. One
//! that can't be read is left where it is.
//!
//! To read it takes files, and a program or a whole machine may have no more of them, or no memory, for a moment. Then nobody
//! gets a list, not even one with fewer panes: that a pane isn't there is only what its folder says. See `List::is_gone`.
//!
//! A session's name is in the file of each of its panes, so another name is written down once in `renaming`,
//! with their numbers, before any of them has it. From then on everybody reads the new one, and whoever changes
//! the list next finishes what was left. It goes once they all have it.

use std::{
    cmp::Reverse,
    collections::HashSet,
    env,
    ffi::OsString,
    fmt::{self, Display, Formatter},
    fs::{self, File, TryLockError},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    Conversation, Holder,
    names::{check_session, name_after, readable},
    place::{Place, make_private, state},
    plain::automatic,
    text,
};

/// How long to wait for whoever is changing the list, which takes milliseconds: one that stopped in the
/// middle of it holds nobody else for longer than this.
const PATIENCE: Duration = Duration::from_secs(5);

/// Held by whoever changes the list.
/// The folder of how the commands ended whose panes are gone.
const ENDED: &str = "ended";
const LONGEST_MEMORY: Duration = Duration::from_hours(24);
const LOCK: &str = "list.lock";

/// The file that says which session is getting another name.
const RENAMING: &str = "renaming";

/// How often to read them all again, when a session got another name meanwhile. That takes longer than reading.
const TRIES: usize = 9;

/// What's known of one, awake or not. Builds of several ages share these files, so a field never changes
/// its meaning, and whoever writes one keeps what it doesn't know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a field that other builds read")]
pub struct Pane {
    /// The one in the name of its file, for good.
    #[serde(skip)]
    pub number: u32,
    /// The session that it's in. There's nothing else to a session than the panes that say so.
    pub session: String,
    /// The name that Sofya found for that session, when nobody gave one. See `Pane::is_unnamed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic: Option<String>,
    /// A command opened it out of sight, typed there or waited for it, so somebody who doesn't see it counts on its number,
    /// and maybe on the name of its session. It never leaves the list by itself, and that name stays its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    /// It's the shell where an ssh went to another machine, which took its tab since. No list shows it until its user is back,
    /// and it ends with that ssh or with the tab. As it's read, only while its holder is there. See `List::cover`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub covered: bool,
    /// Who has it for that user, for this module and the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<Holder>,
    /// An ssh went from it so, and nobody was in it since, whether it's out of sight or not. It ends with the tab that came by it though
    /// that ssh runs, and nobody is led there who didn't ask for it. Only as it's read: no file has it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub way: bool,
    /// Empty for the name of its folder.
    pub name: String,
    /// It grows from one window of a session to the next.
    pub order: u32,
    /// Where its shell is, or was.
    #[serde(with = "text::path")]
    pub folder: Option<PathBuf>,
    /// What it was opened with. Empty for the user's shell.
    #[serde(with = "text::words")]
    pub command: Vec<OsString>,
    /// Whether that runs again when it wakes. Otherwise it's a shell that wakes.
    pub rerun: bool,
    /// What an agent and its user were at there, until they're done with it. A shell that opens there offers to go on with
    /// it, and nothing does so by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Conversation>,
    /// When somebody last went to it, in milliseconds since 1970, or 0.
    pub visited: u64,
    /// The columns and rows that it had last.
    pub size: Option<[u16; 2]>,
    /// The server whose shell ended by itself, and that is about to delete this. While it's there the pane
    /// isn't, and if it's made to end before that, the pane is asleep: see `List::retire`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<u32>,
    /// Why nothing else is known of it but its number.
    #[serde(skip)]
    pub damage: Option<Damage>,
    /// What a later build wrote.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// What's the matter with the file of a pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// It was read, and says nothing that anyone understands.
    Broken(String),
    /// It's there, and this program can't read it. What it says may be as good as ever, and what runs there too.
    Unread(String),
}

impl Display for Damage {
    fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
        let (Self::Broken(why) | Self::Unread(why)) = self;
        to.write_str(why)
    }
}

impl Pane {
    /// How it's called in a list.
    #[must_use]
    pub fn label(&self) -> String {
        if self.name.is_empty() { name_after(self.folder.as_deref()) } else { self.name.clone() }
    }

    /// What it runs when it wakes.
    #[must_use]
    pub fn runs(&self) -> &[OsString] {
        if self.rerun { &self.command } else { &[] }
    }

    /// The name of that program.
    #[must_use]
    pub fn wakes_with(&self) -> String {
        let shell = shell();
        let program = Path::new(self.runs().first().unwrap_or(&shell));
        readable(&program.file_name().unwrap_or(program.as_os_str()).to_string_lossy())
    }
}

/// What a window runs when nobody said: `$SHELL`, or the shell of the account where nothing sets that, as in a container or a service.
/// An account that nobody is to log in to has none that opens.
#[must_use]
pub fn shell() -> OsString {
    let opens = |shell: &OsString| {
        let shell = Path::new(shell);
        !["nologin", "false"].iter().any(|none| shell.ends_with(none)) && shell.is_file()
    };
    let given = env::var_os("SHELL").filter(|shell| !shell.is_empty());
    given.or_else(|| sofya_kernel::account_shell().filter(opens)).unwrap_or_else(|| "/bin/sh".into())
}

/// The panes of a session, in order, from a list that is in order.
pub fn session<'a>(panes: &'a [Pane], name: &str) -> impl Iterator<Item = &'a Pane> {
    panes.iter().filter(move |pane| pane.session == name)
}

/// The one of a session that its user is in, or was last.
#[must_use]
pub fn current<'a>(panes: &'a [Pane], name: &str) -> Option<&'a Pane> {
    latest(session(panes, name))
}

fn latest<'a>(panes: impl Iterator<Item = &'a Pane>) -> Option<&'a Pane> {
    panes.max_by_key(|pane| (pane.visited, Reverse(pane.order), Reverse(pane.number)))
}

/// Where to go in a session: to the last one that its user was in out of those that are awake. One that was put
/// to sleep wakes by this only when they all sleep.
pub fn entry<'a>(panes: &'a [Pane], name: &str, awake: impl Fn(u32) -> bool) -> Option<&'a Pane> {
    latest(session(panes, name).filter(|pane| awake(pane.number))).or_else(|| current(panes, name))
}

/// The one of these that somebody was in last. None if nobody ever was in any, but in one that an ssh went from.
pub fn last<'a>(panes: impl IntoIterator<Item = &'a Pane>) -> Option<&'a Pane> {
    panes.into_iter().filter(|pane| pane.visited > 0 && !pane.covered && !pane.way).max_by_key(|pane| pane.visited)
}

/// Its place in its session, from 1: there's never a gap.
#[must_use]
pub fn index(panes: &[Pane], pane: &Pane) -> usize {
    session(panes, &pane.session).take_while(|one| one.number != pane.number).count() + 1
}

/// A session that gets another name, and the panes that it has then.
#[derive(Debug, Serialize, Deserialize)]
struct Renaming {
    old: String,
    new: String,
    panes: Vec<u32>,
}

impl Renaming {
    /// Whether it's one of those that didn't get it yet.
    fn is_late(&self, pane: &Pane) -> bool {
        pane.damage.is_none() && pane.session == self.old && self.panes.contains(&pane.number)
    }

    /// Somebody gave this one, even if it's what Sofya had called it.
    fn give(&self, pane: &mut Pane) {
        pane.session.clone_from(&self.new);
        pane.automatic = None;
    }
}

/// The turn of whoever changes the list, until it goes.
pub struct Turn(File);

impl Drop for Turn {
    fn drop(&mut self) {
        // To close it isn't enough: a program that another thread is starting has a copy for a moment, and would
        // keep the list with it.
        let _ = self.0.unlock();
    }
}

/// Where the list is.
#[derive(Clone, Debug)]
pub struct List {
    state: PathBuf,
    panes: PathBuf,
    patience: Duration,
}

impl List {
    /// The one of this program.
    pub fn open() -> io::Result<Self> {
        Self::at(&state()?)
    }

    pub fn at(state: &Path) -> io::Result<Self> {
        let panes = state.join("panes");
        make_private(state)?;
        make_private(&panes)?;
        Ok(Self { state: state.into(), panes, patience: PATIENCE })
    }

    /// The same, for who has something better to do than to wait: a change fails with `WouldBlock` while
    /// somebody else makes one.
    #[must_use]
    pub fn without_waiting(&self) -> Self {
        Self { patience: Duration::ZERO, ..self.clone() }
    }

    /// For the other files of Sofya.
    #[must_use]
    pub fn state(&self) -> &Path {
        &self.state
    }

    /// The folder that changes whenever the list does, or whenever a server starts.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.panes
    }

    #[must_use]
    pub fn place(&self, pane: u32) -> Place {
        Place::inside(&self.panes, pane)
    }

    /// All of them, by session and in order. One that can't be read is reported, and nothing else.
    pub fn read(&self) -> io::Result<Vec<Pane>> {
        let mut panes = self.read_all()?;
        panes.retain(|pane| {
            let damage = pane.damage.as_ref();
            damage.inspect(|damage| eprintln!("%{} can't be read, and stays as it is: {damage}", pane.number)).is_none()
        });
        Ok(panes)
    }

    /// The same, with those that can't be read after the others, in no session.
    pub fn read_all(&self) -> io::Result<Vec<Pane>> {
        let mut renamed = self.renamed()?;
        for _ in 1..TRIES {
            let panes = self.read_once()?;
            let now = self.renamed()?;
            if now == renamed {
                return Ok(panes);
            }
            // A session got another name meanwhile, from beginning to end, and only some of these have it.
            renamed = now;
        }
        // Names come faster than this reads, on a busy machine, so the next one waits. When somebody else has the turn for too long,
        // this is as good as it gets.
        let _turn = self.lock();
        self.read_once()
    }

    fn read_once(&self) -> io::Result<Vec<Pane>> {
        // Before and after: one that began meanwhile may be in some of the files only.
        let before = self.renaming()?;
        let mut panes = self.files()?;
        for renaming in before.into_iter().chain(self.renaming()?) {
            let late = panes.iter_mut().filter(|pane| renaming.is_late(pane));
            late.for_each(|pane| renaming.give(pane));
        }
        panes.retain(|pane| !self.is_over(pane));
        for pane in &mut panes {
            pane.way = pane.was_covered();
            pane.covered = pane.way && pane.is_held();
            pane.holder = None; // of no use to anybody else, nor to another machine
        }
        sort(&mut panes);
        Ok(panes)
    }

    /// Whether its server is about to delete it, or did since it was read. While nobody can tell it isn't.
    fn is_over(&self, pane: &Pane) -> bool {
        pane.ended.is_some_and(|server| {
            self.process(pane.number).is_ok_and(|process| process == Some(server))
                || self.has(pane.number).is_ok_and(|is_there| !is_there)
        })
    }

    /// Whether it's in the list, awake or not.
    ///
    /// # Errors
    /// When nobody can tell.
    pub fn has(&self, number: u32) -> io::Result<bool> {
        self.place(number).file.try_exists()
    }

    /// Whether it's known to be in the list no more. That it can't be read, or that somebody couldn't look, is no reason to
    /// think so.
    #[must_use]
    pub fn is_gone(&self, number: u32) -> bool {
        match self.file(number) {
            Ok(None) => true,
            Ok(Some(pane)) => pane.damage.is_none() && self.is_over(&pane),
            Err(_) => false,
        }
    }

    /// What the file of a pane says. None if it has none.
    pub(crate) fn file(&self, number: u32) -> io::Result<Option<Pane>> {
        let read = match fs::read(self.place(number).file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) if is_of_this_file(&error) => Err(Damage::Unread(error.to_string())),
            read => serde_json::from_slice::<Pane>(&read?).map_err(|error| Damage::Broken(error.to_string())),
        };
        let pane = read.unwrap_or_else(|damage| Pane { damage: Some(damage), ..Pane::default() });
        Ok(Some(Pane { number, ..pane }))
    }

    /// What there is to go on with in this one.
    #[must_use]
    pub fn conversation(&self, number: u32) -> Option<Conversation> {
        self.file(number).ok()??.conversation
    }

    /// What they all say.
    pub(crate) fn files(&self) -> io::Result<Vec<Pane>> {
        let mut panes = vec![];
        for entry in fs::read_dir(&self.panes)? {
            let path = entry?.path();
            let Some(number) = number(&path).filter(|_| path.extension().is_some_and(|kind| kind == "json")) else {
                continue;
            };
            panes.extend(self.file(number)?); // it may have just ended
        }
        Ok(panes)
    }

    fn renaming(&self) -> io::Result<Option<Renaming>> {
        let bytes = match fs::read(self.panes.join(RENAMING)) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) if is_of_this_file(&error) => Err(error.to_string()),
            read => Ok(read?),
        };
        let read = bytes.and_then(|bytes| serde_json::from_slice(&bytes).map_err(|error| error.to_string()));
        // Without it the panes have the names that they say.
        Ok(read.inspect_err(|error| eprintln!("which session got another name can't be read: {error}")).ok())
    }

    /// How many times a session got another name, for who reads without a turn. It's in the file of the lock.
    fn renamed(&self) -> io::Result<Vec<u8>> {
        match fs::read(self.state.join(LOCK)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(vec![]),
            read => read,
        }
    }

    /// Lets go of what says so, for who has the lock, when none of its panes needs it any more. One that can't be
    /// read now may still say the old name.
    fn forget_renaming(&self, renaming: &Renaming, panes: &[Pane]) -> io::Result<()> {
        let mut its = panes.iter().filter(|pane| renaming.panes.contains(&pane.number));
        if its.any(|pane| pane.damage.is_some() || renaming.is_late(pane)) {
            return Ok(());
        }
        let count: u64 = String::from_utf8_lossy(&self.renamed()?).parse().unwrap_or(0);
        fs::write(self.state.join(LOCK), count.wrapping_add(1).to_string())?; // before it's gone
        fs::remove_file(self.panes.join(RENAMING))
    }

    /// Changes some of them, and returns what `change` does. It can't take one away.
    pub fn change<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let _turn = self.lock()?;
        self.change_in_turn(change)
    }

    /// The same, for who has the lock. It also finishes a new name that some of them didn't get.
    fn change_in_turn<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let mut panes = self.files()?;
        if let Some(renaming) = self.renaming()? {
            let mut done = true;
            for pane in panes.iter_mut().filter(|pane| renaming.is_late(pane)) {
                renaming.give(pane);
                done &= self.write(pane).is_ok(); // if it can't, everybody goes on reading it as if it had
            }
            if done {
                let _ = self.forget_renaming(&renaming, &panes); // or the next one does
            }
        }
        panes.retain(|pane| pane.damage.is_none() && !self.is_over(pane));
        sort(&mut panes);
        let before = panes.clone();
        let result = change(&mut panes);
        for (pane, _) in panes.iter().zip(&before).filter(|(pane, before)| pane != before) {
            self.write(pane)?;
        }
        Ok(result)
    }

    /// Changes this one. False if it isn't there any more: nobody brings it back.
    pub fn edit(&self, number: u32, change: impl FnOnce(&mut Pane)) -> io::Result<bool> {
        let is_there =
            self.change(|panes| panes.iter_mut().find(|pane| pane.number == number).map(change).is_some())?;
        match self.file(number).map(|pane| pane?.damage) {
            Ok(Some(Damage::Unread(why))) if !is_there => {
                Err(io::Error::other(format!("%{number} can't be read: {why}")))
            }
            _ => Ok(is_there),
        }
    }

    /// Has it be there for a command that is about to use it: see `Pane::kept`. False if it isn't any more.
    pub fn keep(&self, pane: &Pane) -> io::Result<bool> {
        if pane.kept {
            return Ok(true);
        }
        // What it's used for from now on is more than the way of an ssh.
        self.edit(pane.number, |pane| (pane.kept, pane.covered, pane.holder) = (true, false, None))
    }

    /// Gives a session another name, which no other has. It has it from one moment to the next.
    pub fn rename_session(&self, old: &str, new: &str) -> io::Result<Result<(), String>> {
        if let Err(why) = check_session(new) {
            return Ok(Err(why));
        }
        if old == new {
            let its = |panes: &mut [Pane]| {
                panes.iter_mut().filter(|pane| pane.session == old).for_each(|pane| pane.automatic = None);
            };
            return self.change(its).map(Ok); // by now somebody wants it
        }
        let _turn = self.lock()?;
        // This finishes the one before, too.
        if self.change_in_turn(|panes| panes.iter().any(|pane| pane.session == new))? {
            return Ok(Err(format!("there's a session {new} already")));
        }
        let files = self.files()?;
        if let Some(renaming) = self.renaming()?.filter(|renaming| files.iter().any(|pane| renaming.is_late(pane))) {
            return Err(io::Error::other(format!("the session {} is still getting that name", renaming.new)));
        }
        let its = |pane: &&Pane| pane.damage.is_none() && pane.session == old;
        let panes = files.iter().filter(its).map(|pane| pane.number).collect();
        let renaming = Renaming { old: old.into(), new: new.into(), panes };
        replace(&self.panes.join(RENAMING), &serde_json::to_vec(&renaming)?)?;
        let _ = self.change_in_turn(|_| ()); // it has the name by now, and whoever comes next tries again
        Ok(Ok(()))
    }

    /// Two windows of a session change places. False if one of them isn't there, or is in another session.
    pub fn swap(&self, one: u32, other: u32) -> io::Result<bool> {
        self.arrange(one, |row| {
            let place = |number| row.iter().position(|one| *one == number);
            let places = place(one).zip(place(other));
            places.inspect(|(one, other)| row.swap(*one, *other)).is_some()
        })
    }

    /// Puts a window in another place of its session: after the last of these that is there.
    pub fn move_after(&self, number: u32, left: &[u32]) -> io::Result<bool> {
        self.arrange(number, |row| {
            row.retain(|one| *one != number);
            row.insert(row.iter().rposition(|one| left.contains(one)).map_or(0, |index| index + 1), number);
            true
        })
    }

    /// Has the session of a window in the order that `change` leaves these numbers in, which are the same.
    /// Whoever stops half way leaves some of them where they were.
    fn arrange(&self, number: u32, change: impl FnOnce(&mut Vec<u32>) -> bool) -> io::Result<bool> {
        self.change(|panes| {
            let Some(name) = panes.iter().find(|pane| pane.number == number).map(|pane| pane.session.clone()) else {
                return false;
            };
            let (mut row, orders): (Vec<_>, Vec<_>) =
                session(panes, &name).map(|pane| (pane.number, pane.order)).unzip();
            let before = row.clone();
            let changed = change(&mut row);
            if row == before {
                return changed; // and nothing to write
            }
            // The places stay as they are, for one among them that can't be read now. Two may have the same.
            let mut free = 0;
            for (number, order) in row.into_iter().zip(orders) {
                let order = order.max(free);
                free = order.saturating_add(1);
                panes.iter_mut().filter(|pane| pane.number == number).for_each(|pane| pane.order = order);
            }
            changed
        })
    }

    /// Adds the one that `make` returns, looking at the others, after those of its session, which has no more of a
    /// name than it had. Its number is one that no pane ever had.
    pub fn add<E: From<io::Error>>(&self, make: impl FnOnce(&[Pane]) -> Result<Pane, E>) -> Result<Pane, E> {
        let _turn = self.lock()?;
        let panes = self.read()?;
        let mut pane = make(&panes)?;
        pane.order = session(&panes, &pane.session).map(|one| one.order.saturating_add(1)).max().unwrap_or(0);
        pane.automatic = automatic(&panes, &pane.session).or(pane.automatic);
        pane.number = self.next()?;
        self.write(&pane)?;
        Ok(pane)
    }

    /// Notes that somebody is in this one now.
    pub fn visit(&self, number: u32) -> io::Result<bool> {
        self.note_visits(&[(number, SystemTime::now())])
    }

    /// Notes that somebody was in each of these then, in the order that they went there. What others wrote down of later stays
    /// later. False if one of them isn't there any more.
    pub fn note_visits(&self, visits: &[(u32, SystemTime)]) -> io::Result<bool> {
        self.change(|panes| {
            let (now, mut before, mut all) = (since_1970(SystemTime::now()), 0, true);
            for (number, at) in visits {
                let (then, last) = (since_1970(*at), panes.iter().map(|pane| pane.visited).max().unwrap_or(0));
                // The clock may have gone back, and this is later than the others all the same.
                let at = if last > now || last == then { last.saturating_add(1) } else { then };
                let at = at.max(before);
                before = at.saturating_add(1);
                let Some(pane) = panes.iter_mut().find(|pane| pane.number == *number) else {
                    all = false;
                    continue;
                };
                pane.visited = pane.visited.max(at);
                pane.note_somebody(then);
            }
            all
        })
    }

    /// Takes one out of sight whose shell ended by itself, for its server, which waits a moment before it calls
    /// `remove`. A Mac that's turned off ends the shell too, and many then say that they ended well. It ends
    /// the server next, and then the pane is still there, asleep.
    pub fn retire(&self, number: u32) -> io::Result<bool> {
        self.edit(number, |pane| pane.ended = Some(process::id()))
    }

    /// Takes back what a server said that was made to end just after its shell, for the next one, before that
    /// answers: it may have the same number. And the shell that begins there now is not the one that an ssh went from.
    pub fn wake(&self, number: u32) -> io::Result<()> {
        if self.file(number)?.is_some_and(|pane| pane.ended.is_some() || pane.covered) {
            self.edit(number, |pane| (pane.ended, pane.covered, pane.holder) = (None, false, None))?;
        }
        Ok(())
    }

    /// Takes one off the list: its shell ended by itself, or its user wants it gone. The only other way is
    /// `end_plain`.
    pub fn remove(&self, number: u32) -> io::Result<()> {
        let turn = self.lock()?;
        self.remove_in_turn(number, &turn)
    }

    pub(crate) fn remove_in_turn(&self, number: u32, _turn: &Turn) -> io::Result<()> {
        let Place { file, socket, lock, log } = self.place(number);
        // What its server left is of no use after the first one, and `is_over` counts on this order.
        for file in [file, socket, lock, log] {
            match fs::remove_file(file) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Writes down how the command of a pane ended that is about to leave the list, for who asks after that.
    pub fn note_end(&self, number: u32, code: i32) -> io::Result<()> {
        let folder = self.state.join(ENDED);
        make_private(&folder)?;
        for old in fs::read_dir(&folder)?.flatten() {
            let age = old.metadata().and_then(|file| file.modified()).ok().and_then(|then| then.elapsed().ok());
            if age.is_some_and(|age| age > LONGEST_MEMORY) {
                let _ = fs::remove_file(old.path()); // or the next one does
            }
        }
        fs::write(folder.join(number.to_string()), code.to_string())
    }

    /// How the command of one that left the list by itself ended, for a day.
    ///
    /// # Errors
    /// When nobody can tell.
    pub fn end_of(&self, number: u32) -> io::Result<Option<i32>> {
        match fs::read_to_string(self.state.join(ENDED).join(number.to_string())) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            code => Ok(code?.parse().ok()),
        }
    }

    /// Waits until nobody else changes the list, but not forever. It's let go of even if this program crashes.
    pub(crate) fn lock(&self) -> io::Result<Turn> {
        let lock = File::options().create(true).truncate(false).write(true).open(self.state.join(LOCK))?;
        let end = Instant::now() + self.patience;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(Turn(lock)),
                Err(TryLockError::Error(error)) => return Err(error),
                Err(TryLockError::WouldBlock) if Instant::now() < end => thread::sleep(Duration::from_millis(1)),
                Err(TryLockError::WouldBlock) => {
                    return Err(io::Error::new(ErrorKind::WouldBlock, "another program is changing the list"));
                }
            }
        }
    }

    /// The number for a new one, which is used by then even if nothing comes of it.
    fn next(&self) -> io::Result<u32> {
        let counter = self.state.join("next");
        let said = match fs::read_to_string(&counter) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            said => said.unwrap_or_default().trim().parse().unwrap_or(1),
        };
        // If the counter was lost, by what panes left behind.
        let mut used = 0;
        for entry in fs::read_dir(&self.panes)? {
            used = used.max(number(&entry?.path()).unwrap_or(0));
        }
        let next = said.max(used.saturating_add(1));
        let after = next.checked_add(1).ok_or_else(|| io::Error::other("there are no numbers left"))?;
        replace(&counter, after.to_string().as_bytes())?;
        Ok(next)
    }

    fn write(&self, pane: &Pane) -> io::Result<()> {
        replace(&self.place(pane.number).file, &serde_json::to_vec_pretty(pane)?)
    }
}

/// Whether what went wrong is a matter of the file that was read, and the others say what they say. Anything else is of this
/// program or of the machine, as having no more files to open, and may be over in a moment.
fn is_of_this_file(error: &io::Error) -> bool {
    [ErrorKind::PermissionDenied, ErrorKind::IsADirectory].contains(&error.kind())
        || Errno::from_io_error(error) == Some(Errno::IO)
}

/// In milliseconds.
pub fn since_1970(time: SystemTime) -> u64 {
    let time = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}

fn sort(panes: &mut [Pane]) {
    panes.sort_by(|one, other| {
        let key = |pane: &Pane| (pane.order, pane.number);
        let session = one.damage.is_some().cmp(&other.damage.is_some()).then(one.session.cmp(&other.session));
        session.then(key(one).cmp(&key(other)))
    });
}

/// The one in the name of a pane's file, whichever it is.
fn number(path: &Path) -> Option<u32> {
    path.file_stem()?.to_str()?.parse().ok()
}

/// Puts this in a file, whole or not at all, even if the power goes.
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    let draft = path.with_extension("new");
    let mut file = File::create(&draft)?;
    let written = file.write_all(contents).and_then(|()| sofya_kernel::write_before(&file));
    let done = written.and_then(|()| fs::rename(&draft, path));
    if done.is_err() {
        let _ = fs::remove_file(draft); // half of one, on a disk that may be full
    }
    done
}

/// Those of each session, once.
#[must_use]
pub fn sessions(panes: &[Pane]) -> Vec<&str> {
    let mut seen = HashSet::new();
    panes.iter().map(|pane| pane.session.as_str()).filter(|session| seen.insert(*session)).collect()
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    /// A program that another thread is starting has a copy of the file for a moment.
    #[test]
    fn whoever_is_done_lets_go_of_the_list_whoever_has_a_copy_of_its_file() {
        let list = List::at(&env::temp_dir().join(format!("sofya-copy-{}", process::id()))).unwrap();
        let turn = list.lock().unwrap();
        let _copy = turn.0.try_clone().unwrap();
        assert!(list.without_waiting().lock().is_err());
        drop(turn);
        assert!(list.without_waiting().lock().is_ok());
        fs::remove_dir_all(list.state()).unwrap();
    }
}
