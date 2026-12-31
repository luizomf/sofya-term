//! The list of panes. `panes/17.json` is the pane with that number, which no other ever gets.
//!
//! Whoever changes the list holds `list.lock`, reads the list again, and replaces whole files. Only two things delete a
//! file: `List::remove`, for a pane whose shell ended by itself or that its user wants gone, and `List::drop_in_turn`,
//! for one that is asleep, and that nobody would miss or its user wants gone. A file that can't be read stays where it
//! is.
//!
//! Reading takes files too, and for a moment a program or the whole machine may have no more of them, or no memory.
//! Then there's an error, never a list with fewer panes. Only the folder says that a pane is gone. See `List::is_gone`.
//!
//! The name of a session is in the file of each of its panes. So a new name is first written down once, in `renaming`,
//! with the numbers of the panes. From then on everybody reads the new name, and whoever changes the list next finishes
//! what was left. The file goes when all the panes have the name.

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

/// How long to wait for whoever is changing the list. That takes milliseconds, and if one hangs in the middle of it,
/// others don't wait for longer than this.
const PATIENCE: Duration = Duration::from_secs(5);

/// The folder that says how the commands of panes that are gone ended.
const ENDED: &str = "ended";
const LONGEST_MEMORY: Duration = Duration::from_hours(24);
const LOCK: &str = "list.lock";

const RENAMING: &str = "renaming";

/// How often to read all of them again if a session was renamed meanwhile. That takes longer than reading.
const TRIES: usize = 9;

/// What is known of a pane, awake or not. Several versions of Sofya may share these files. So a field never changes its
/// meaning, and whoever writes a file keeps the fields that it doesn't know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "each is a field that other builds read")]
pub struct Pane {
    /// The number in the name of its file. It never changes.
    #[serde(skip)]
    pub number: u32,
    /// A session is nothing more than the panes that name it.
    pub session: String,
    /// The name that Sofya found for the session, when nobody gave one. See `Pane::is_unnamed`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automatic: Option<String>,
    /// A command opened it out of sight, typed in it or waited for it. Somebody who doesn't see it counts on its
    /// number, and maybe on the name of its session. So it never leaves the list by itself, and its session keeps that
    /// name.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
    /// An ssh went from here to another machine, which has the tab now. No list shows it until its user is back, and it
    /// ends with that ssh or with the tab. After reading, this is only true while its holder runs. See `List::cover`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub covered: bool,
    /// Who covered it. Only this module and the file need it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holder: Option<Holder>,
    /// An ssh went from here, and nobody has been in it since, whether it's covered or not. It ends with the tab that
    /// came through it, even while that ssh runs, and nobody is taken there unless they ask for it. It's found out when
    /// the list is read, and never written.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub way: bool,
    /// Empty if it's called after its folder.
    pub name: String,
    /// Its place in the session: the next window has a higher one.
    pub order: u32,
    /// The folder of its shell, now or before it went to sleep.
    #[serde(with = "text::path")]
    pub folder: Option<PathBuf>,
    /// The command that it was opened with. Empty for the user's shell.
    #[serde(with = "text::words")]
    pub command: Vec<OsString>,
    /// Whether that command runs again when it wakes. Otherwise a shell does.
    pub rerun: bool,
    /// The conversation that an agent had there, until its user is done with it. A shell that opens there offers to
    /// continue it, and nothing does so by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<Conversation>,
    /// When somebody last went to it, in milliseconds since 1970, or 0.
    pub visited: u64,
    /// The columns and rows that it had last.
    pub size: Option<[u16; 2]>,
    /// The number of a server whose shell ended by itself, and which is about to delete this file. While that server
    /// runs, the pane counts as gone. If the server is ended before it deletes the file, the pane is asleep. See
    /// `List::retire`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<u32>,
    /// Why nothing but its number is known.
    #[serde(skip)]
    pub damage: Option<Damage>,
    /// Fields of a later version.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Damage {
    /// It was read, but makes no sense.
    Broken(String),
    /// It exists, but this program can't read it. Its contents may be fine, and so may what runs there.
    Unread(String),
}

impl Display for Damage {
    fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
        let (Self::Broken(why) | Self::Unread(why)) = self;
        to.write_str(why)
    }
}

impl Pane {
    #[must_use]
    pub fn label(&self) -> String {
        if self.name.is_empty() { name_after(self.folder.as_deref()) } else { self.name.clone() }
    }

    #[must_use]
    pub fn runs(&self) -> &[OsString] {
        if self.rerun { &self.command } else { &[] }
    }

    #[must_use]
    pub fn wakes_with(&self) -> String {
        let shell = shell();
        let program = Path::new(self.runs().first().unwrap_or(&shell));
        readable(&program.file_name().unwrap_or(program.as_os_str()).to_string_lossy())
    }
}

/// What a window runs by default: `$SHELL`, or the shell of the account if that isn't set, as in a container or a
/// service. The shell of an account that nobody may log in to doesn't count.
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

/// The pane of a session that its user is in, or was last.
#[must_use]
pub fn current<'a>(panes: &'a [Pane], name: &str) -> Option<&'a Pane> {
    latest(session(panes, name))
}

fn latest<'a>(panes: impl Iterator<Item = &'a Pane>) -> Option<&'a Pane> {
    panes.max_by_key(|pane| (pane.visited, Reverse(pane.order), Reverse(pane.number)))
}

/// Where to go in a session: to the last pane that its user was in, among those that are awake. Only if all of them are
/// asleep, one wakes.
pub fn entry<'a>(panes: &'a [Pane], name: &str, awake: impl Fn(u32) -> bool) -> Option<&'a Pane> {
    latest(session(panes, name).filter(|pane| awake(pane.number))).or_else(|| current(panes, name))
}

/// The pane that somebody was in last. None if nobody has been in any. Those that an ssh went from don't count.
pub fn last<'a>(panes: impl IntoIterator<Item = &'a Pane>) -> Option<&'a Pane> {
    panes.into_iter().filter(|pane| pane.visited > 0 && !pane.covered && !pane.way).max_by_key(|pane| pane.visited)
}

/// Its place in its session, from 1 and without gaps.
#[must_use]
pub fn index(panes: &[Pane], pane: &Pane) -> usize {
    session(panes, &pane.session).take_while(|one| one.number != pane.number).count() + 1
}

/// A session that gets a new name, and the panes that it has at that time.
#[derive(Debug, Serialize, Deserialize)]
struct Renaming {
    old: String,
    new: String,
    panes: Vec<u32>,
}

impl Renaming {
    fn is_late(&self, pane: &Pane) -> bool {
        pane.damage.is_none() && pane.session == self.old && self.panes.contains(&pane.number)
    }

    /// Somebody gave this name, even if it's the one that Sofya had found.
    fn give(&self, pane: &mut Pane) {
        pane.session.clone_from(&self.new);
        pane.automatic = None;
    }
}

/// Whoever has this may change the list, until it's dropped.
pub struct Turn(File);

impl Drop for Turn {
    fn drop(&mut self) {
        // Closing it isn't enough. For a moment, a program that another thread is starting has a copy, and that would
        // keep the lock.
        let _ = self.0.unlock();
    }
}

#[derive(Clone, Debug)]
pub struct List {
    state: PathBuf,
    panes: PathBuf,
    patience: Duration,
}

impl List {
    pub fn open() -> io::Result<Self> {
        Self::at(&state()?)
    }

    pub fn at(state: &Path) -> io::Result<Self> {
        let panes = state.join("panes");
        make_private(state)?;
        make_private(&panes)?;
        Ok(Self { state: state.into(), panes, patience: PATIENCE })
    }

    /// The same, but a change fails at once with `WouldBlock` while somebody else makes one.
    #[must_use]
    pub fn without_waiting(&self) -> Self {
        Self { patience: Duration::ZERO, ..self.clone() }
    }

    #[must_use]
    pub fn state(&self) -> &Path {
        &self.state
    }

    /// The folder that changes whenever the list does, or a server starts.
    #[must_use]
    pub fn folder(&self) -> &Path {
        &self.panes
    }

    #[must_use]
    pub fn place(&self, pane: u32) -> Place {
        Place::inside(&self.panes, pane)
    }

    /// All panes, by session and in order. One that can't be read is reported and left out.
    pub fn read(&self) -> io::Result<Vec<Pane>> {
        let mut panes = self.read_all()?;
        panes.retain(|pane| {
            let damage = pane.damage.as_ref();
            damage.inspect(|damage| eprintln!("%{} can't be read, and stays as it is: {damage}", pane.number)).is_none()
        });
        Ok(panes)
    }

    /// The same, but those that can't be read come last, in no session.
    pub fn read_all(&self) -> io::Result<Vec<Pane>> {
        let mut renamed = self.renamed()?;
        for _ in 1..TRIES {
            let panes = self.read_once()?;
            let now = self.renamed()?;
            if now == renamed {
                return Ok(panes);
            }
            // A session got a new name meanwhile, from beginning to end, and only some of these have it.
            renamed = now;
        }
        // On a busy machine names may change faster than this reads, so this makes the next change wait. If somebody
        // else holds the lock for too long, it has to do without.
        let _turn = self.lock();
        self.read_once()
    }

    fn read_once(&self) -> io::Result<Vec<Pane>> {
        // Both before and after, since a change of name that began meanwhile may be in only some of the files.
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
            pane.holder = None; // nobody else needs it, here or on another machine
        }
        sort(&mut panes);
        Ok(panes)
    }

    /// Whether its server is about to delete it, or has done so since it was read. False if it can't be found out.
    fn is_over(&self, pane: &Pane) -> bool {
        pane.ended.is_some_and(|server| {
            self.process(pane.number).is_ok_and(|process| process == Some(server))
                || self.has(pane.number).is_ok_and(|is_there| !is_there)
        })
    }

    /// Whether it's in the list, awake or not.
    ///
    ///  # Errors
    ///  When it can't be found out.
    pub fn has(&self, number: u32) -> io::Result<bool> {
        self.place(number).file.try_exists()
    }

    /// Whether it's certain that this pane is no longer in the list. An error, or a file that can't be read, doesn't
    /// prove that.
    #[must_use]
    pub fn is_gone(&self, number: u32) -> bool {
        match self.file(number) {
            Ok(None) => true,
            Ok(Some(pane)) => pane.damage.is_none() && self.is_over(&pane),
            Err(_) => false,
        }
    }

    /// What the file of a pane says. None if there's no such file.
    pub(crate) fn file(&self, number: u32) -> io::Result<Option<Pane>> {
        let read = match fs::read(self.place(number).file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) if is_of_this_file(&error) => Err(Damage::Unread(error.to_string())),
            read => serde_json::from_slice::<Pane>(&read?).map_err(|error| Damage::Broken(error.to_string())),
        };
        let pane = read.unwrap_or_else(|damage| Pane { damage: Some(damage), ..Pane::default() });
        Ok(Some(Pane { number, ..pane }))
    }

    #[must_use]
    pub fn conversation(&self, number: u32) -> Option<Conversation> {
        self.file(number).ok()??.conversation
    }

    /// Whether an agent has this conversation open now, in any pane or, if it tells by files of its own, anywhere.
    #[must_use]
    pub fn is_open(&self, conversation: &Conversation) -> bool {
        let is_there =
            |pane: Pane| pane.conversation.is_some_and(|other| other.is_with(conversation) && other.is_open());
        conversation.is_open() || self.files().is_ok_and(|panes| panes.into_iter().any(is_there))
    }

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
        // Then the panes keep the names in their own files.
        Ok(read.inspect_err(|error| eprintln!("which session got another name can't be read: {error}")).ok())
    }

    /// How often sessions have been renamed, for those that read without the lock. The number is in the lock's own
    /// file.
    fn renamed(&self) -> io::Result<Vec<u8>> {
        match fs::read(self.state.join(LOCK)) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(vec![]),
            read => read,
        }
    }

    /// Deletes `renaming` when none of its panes needs it any more. The caller has the lock. A file that can't be read
    /// now may still have the old name.
    fn forget_renaming(&self, renaming: &Renaming, panes: &[Pane]) -> io::Result<()> {
        let mut its = panes.iter().filter(|pane| renaming.panes.contains(&pane.number));
        if its.any(|pane| pane.damage.is_some() || renaming.is_late(pane)) {
            return Ok(());
        }
        let count: u64 = String::from_utf8_lossy(&self.renamed()?).parse().unwrap_or(0);
        fs::write(self.state.join(LOCK), count.wrapping_add(1).to_string())?; // before the file goes
        fs::remove_file(self.panes.join(RENAMING))
    }

    /// Changes some panes, and returns what `change` does. It can't remove any.
    pub fn change<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let _turn = self.lock()?;
        self.change_in_turn(change)
    }

    /// The same, for a caller with the lock. It also gives the new name to panes that didn't get it yet.
    fn change_in_turn<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let mut panes = self.files()?;
        if let Some(renaming) = self.renaming()? {
            let mut done = true;
            for pane in panes.iter_mut().filter(|pane| renaming.is_late(pane)) {
                renaming.give(pane);
                done &= self.write(pane).is_ok(); // if this fails, everybody still reads the new name
            }
            if done {
                let _ = self.forget_renaming(&renaming, &panes); // or the next change does it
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

    /// Changes this pane. False if it's gone, since nothing may bring it back.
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

    /// Notes that a command is about to use it: see `Pane::kept`. False if it's gone.
    pub fn keep(&self, pane: &Pane) -> io::Result<bool> {
        if pane.kept {
            return Ok(true);
        }
        // From now on it's more than the way of an ssh.
        self.edit(pane.number, |pane| (pane.kept, pane.covered, pane.holder) = (true, false, None))
    }

    /// Gives a session a new name, unless another has it. All its panes change at the same moment.
    pub fn rename_session(&self, old: &str, new: &str) -> io::Result<Result<(), String>> {
        if let Err(why) = check_session(new) {
            return Ok(Err(why));
        }
        if old == new {
            let its = |panes: &mut [Pane]| {
                panes.iter_mut().filter(|pane| pane.session == old).for_each(|pane| pane.automatic = None);
            };
            return self.change(its).map(Ok); // from now on it's a name that somebody gave
        }
        let _turn = self.lock()?;
        // This also finishes the change of name before this one.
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
        let _ = self.change_in_turn(|_| ()); // it already has the name, and the next change tries again
        Ok(Ok(()))
    }

    /// Two windows of a session change places. False if one of them is gone, or is in another session.
    pub fn swap(&self, one: u32, other: u32) -> io::Result<bool> {
        self.arrange(one, |row| {
            let place = |number| row.iter().position(|one| *one == number);
            let places = place(one).zip(place(other));
            places.inspect(|(one, other)| row.swap(*one, *other)).is_some()
        })
    }

    /// Moves a window of a session: after the last of these that is there, or to the beginning.
    pub fn move_after(&self, number: u32, left: &[u32]) -> io::Result<bool> {
        self.arrange(number, |row| {
            row.retain(|one| *one != number);
            row.insert(row.iter().rposition(|one| left.contains(one)).map_or(0, |index| index + 1), number);
            true
        })
    }

    /// Puts the windows of a session in the order in which `change` leaves their numbers. It has to keep all of them.
    /// If this is stopped half way, some are still where they were.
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
            // The same places are used again, so that one that can't be read now keeps its own. Two may have the same
            // place.
            let mut free = 0;
            for (number, order) in row.into_iter().zip(orders) {
                let order = order.max(free);
                free = order.saturating_add(1);
                panes.iter_mut().filter(|pane| pane.number == number).for_each(|pane| pane.order = order);
            }
            changed
        })
    }

    /// Adds the pane that `make` returns, which gets to see the others. It comes last in its session, and doesn't give
    /// that a name. Its number has never been used.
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

    pub fn visit(&self, number: u32) -> io::Result<bool> {
        self.note_visits(&[(number, SystemTime::now())])
    }

    /// Notes when somebody was in these panes, in the order of their visits. A later visit that is already in the list
    /// stays. False if one of the panes is gone.
    pub fn note_visits(&self, visits: &[(u32, SystemTime)]) -> io::Result<bool> {
        self.change(|panes| {
            let (now, mut before, mut all) = (since_1970(SystemTime::now()), 0, true);
            for (number, at) in visits {
                let (then, last) = (since_1970(*at), panes.iter().map(|pane| pane.visited).max().unwrap_or(0));
                // Even if the clock has gone back, this visit has to come after the others.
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

    /// Takes a pane whose shell ended by itself out of sight. Its server calls this, and waits a moment before it calls
    /// `remove`. When a Mac is turned off, that ends the shells too, and many of them then exit as if all was well. But
    /// next it ends the servers, and so the pane is still there, asleep.
    pub fn retire(&self, number: u32) -> io::Result<bool> {
        self.edit(number, |pane| pane.ended = Some(process::id()))
    }

    /// Undoes `retire` for the next server, if the last one was ended before it could call `remove`. It has to come
    /// before that server answers, since both may have the same number. The new shell isn't the one that an ssh went
    /// from either.
    pub fn wake(&self, number: u32) -> io::Result<()> {
        if self.file(number)?.is_some_and(|pane| pane.ended.is_some() || pane.covered) {
            self.edit(number, |pane| (pane.ended, pane.covered, pane.holder) = (None, false, None))?;
        }
        Ok(())
    }

    /// Takes a pane off the list: its shell ended by itself, or its user wants it gone. The only other way is
    /// `drop_in_turn`.
    pub fn remove(&self, number: u32) -> io::Result<()> {
        let turn = self.lock()?;
        self.remove_in_turn(number, &turn)
    }

    pub(crate) fn remove_in_turn(&self, number: u32, _turn: &Turn) -> io::Result<()> {
        let Place { file, socket, lock, log } = self.place(number);
        // The pane's own file goes first: `is_over` needs this order, and without it the others are useless.
        for file in [file, socket, lock, log] {
            match fs::remove_file(file) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Writes down how the command of a pane ended that is about to leave the list, for whoever asks later.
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

    /// How the command of a pane ended that has left the list. It's known for a day.
    ///
    ///  # Errors
    ///  When it can't be found out.
    pub fn end_of(&self, number: u32) -> io::Result<Option<i32>> {
        match fs::read_to_string(self.state.join(ENDED).join(number.to_string())) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            code => Ok(code?.parse().ok()),
        }
    }

    /// Waits until nobody else changes the list, but not forever. If this program crashes, the lock is free again.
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

    /// The number for a new pane. It's used up even if there never is such a pane.
    fn next(&self) -> io::Result<u32> {
        let counter = self.state.join("next");
        let said = match fs::read_to_string(&counter) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
            said => said.unwrap_or_default().trim().parse().unwrap_or(1),
        };
        // If the counter was lost, the files of the panes tell.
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

/// Whether an error is about the file that was read, and not about this program or the machine, such as having no more
/// files to open. Those may be over in a moment, and concern all files.
fn is_of_this_file(error: &io::Error) -> bool {
    [ErrorKind::PermissionDenied, ErrorKind::IsADirectory].contains(&error.kind())
        || Errno::from_io_error(error) == Some(Errno::IO)
}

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

fn number(path: &Path) -> Option<u32> {
    path.file_stem()?.to_str()?.parse().ok()
}

/// Writes a file as a whole or not at all, even if the power fails.
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    let draft = path.with_extension("new");
    let mut file = File::create(&draft)?;
    let written = file.write_all(contents).and_then(|()| sofya_kernel::write_before(&file));
    let done = written.and_then(|()| fs::rename(&draft, path));
    if done.is_err() {
        let _ = fs::remove_file(draft); // it may be incomplete, on a full disk
    }
    done
}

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
