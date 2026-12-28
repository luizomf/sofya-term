//! The list: `panes/17.json` for the pane that has that number, which no other ever gets.
//!
//! Whoever changes it holds `list.lock` meanwhile, reads it again, and puts a whole new file in the place of
//! the old one. Nothing here deletes a file but `List::remove`, which is for a pane whose shell ended by
//! itself, or that its user wants gone. One that can't be read is left where it is.
//!
//! A session's name is in the file of each of its panes, so another name is written down once in `renaming`,
//! with their numbers, before any of them has it. From then on everybody reads the new one, and whoever changes
//! the list next finishes what was left. It stays there until the next one: by then it changes nothing.

use std::{
    cmp::Reverse,
    collections::HashSet,
    ffi::OsString,
    fs::{self, File, TryLockError},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    names::{check_session, name_after},
    place::{Place, make_private, state},
    text,
};

/// How long to wait for whoever is changing the list, which takes milliseconds: one that stopped in the
/// middle of it holds nobody else for longer than this.
const PATIENCE: Duration = Duration::from_secs(5);

/// The file that says which session got another name last.
const RENAMING: &str = "renaming";

/// What's known of one, awake or not. Builds of several ages share these files, so a field never changes
/// its meaning, and whoever writes one keeps what it doesn't know.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pane {
    /// The one in the name of its file, for good.
    #[serde(skip)]
    pub number: u32,
    /// The session that it's in. There's nothing else to a session than the panes that say so.
    pub session: String,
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
    /// When somebody last went to it, in milliseconds since 1970, or 0.
    pub visited: u64,
    /// The columns and rows that it had last.
    pub size: Option<[u16; 2]>,
    /// The server whose shell ended by itself, and that is about to delete this. While it's there the pane
    /// isn't, and if it's made to end before that, the pane is asleep: see `List::retire`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<u32>,
    /// Why its file can't be read. Then nothing else is known of it but its number.
    #[serde(skip)]
    pub damage: Option<String>,
    /// What a later build wrote.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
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
}

/// The panes of a session, in order, from a list that is in order.
pub fn session<'a>(panes: &'a [Pane], name: &str) -> impl Iterator<Item = &'a Pane> {
    panes.iter().filter(move |pane| pane.session == name)
}

/// The one of a session that its user is in, or was last.
#[must_use]
pub fn current<'a>(panes: &'a [Pane], name: &str) -> Option<&'a Pane> {
    session(panes, name).max_by_key(|pane| (pane.visited, Reverse(pane.order), Reverse(pane.number)))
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
        // Before and after: one that began meanwhile may be in some of the files only.
        let before = self.renaming();
        let mut panes = self.files()?;
        for renaming in before.into_iter().chain(self.renaming()) {
            let late = panes.iter_mut().filter(|pane| renaming.is_late(pane));
            late.for_each(|pane| pane.session.clone_from(&renaming.new));
        }
        panes.retain(|pane| !self.is_over(pane));
        sort(&mut panes);
        Ok(panes)
    }

    /// Whether its server is about to delete it, or did since it was read.
    fn is_over(&self, pane: &Pane) -> bool {
        pane.ended
            .is_some_and(|server| self.process(pane.number) == Some(server) || !self.place(pane.number).file.exists())
    }

    /// Whether it's in the list, awake or not.
    #[must_use]
    pub fn has(&self, number: u32) -> bool {
        self.place(number).file.exists()
    }

    /// Whether it's there, but nobody can tell what it is.
    #[must_use]
    pub fn is_damaged(&self, number: u32) -> bool {
        self.file(number).is_some_and(|pane| pane.damage.is_some())
    }

    /// What the file of a pane says. None if it has none.
    fn file(&self, number: u32) -> Option<Pane> {
        let read = match fs::read(self.place(number).file) {
            Err(error) if error.kind() == ErrorKind::NotFound => return None,
            Err(error) => Err(error.to_string()),
            Ok(bytes) => serde_json::from_slice::<Pane>(&bytes).map_err(|error| error.to_string()),
        };
        let pane = read.unwrap_or_else(|damage| Pane { damage: Some(damage), ..Pane::default() });
        Some(Pane { number, ..pane })
    }

    /// What they all say.
    fn files(&self) -> io::Result<Vec<Pane>> {
        let mut panes = vec![];
        for entry in fs::read_dir(&self.panes)? {
            let path = entry?.path();
            let Some(number) = number(&path).filter(|_| path.extension().is_some_and(|kind| kind == "json")) else {
                continue;
            };
            panes.extend(self.file(number)); // it may have just ended
        }
        Ok(panes)
    }

    fn renaming(&self) -> Option<Renaming> {
        let read = fs::read(self.panes.join(RENAMING)).and_then(|bytes| Ok(serde_json::from_slice(&bytes)?));
        // Without it the panes have the names that they say.
        read.inspect_err(|error: &io::Error| {
            if error.kind() != ErrorKind::NotFound {
                eprintln!("which session got another name can't be read: {error}");
            }
        })
        .ok()
    }

    /// Changes some of them, and returns what `change` does. It can't take one away.
    pub fn change<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let _turn = self.lock()?;
        self.change_in_turn(change)
    }

    /// The same, for who has the lock. It also finishes a new name that some of them didn't get.
    fn change_in_turn<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let mut panes = self.files()?;
        if let Some(renaming) = self.renaming() {
            for pane in panes.iter_mut().filter(|pane| renaming.is_late(pane)) {
                pane.session.clone_from(&renaming.new);
                let _ = self.write(pane); // if it can't, everybody goes on reading it as if it had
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
        self.change(|panes| panes.iter_mut().find(|pane| pane.number == number).map(change).is_some())
    }

    /// Gives a session another name, which no other has. It has it from one moment to the next.
    pub fn rename_session(&self, old: &str, new: &str) -> io::Result<Result<(), String>> {
        if let Err(why) = check_session(new) {
            return Ok(Err(why));
        }
        if old == new {
            return Ok(Ok(()));
        }
        let _turn = self.lock()?;
        // This finishes the one before, too, which is forgotten with the next.
        if self.change_in_turn(|panes| panes.iter().any(|pane| pane.session == new))? {
            return Ok(Err(format!("there's a session {new} already")));
        }
        let files = self.files()?;
        if let Some(renaming) = self.renaming().filter(|renaming| files.iter().any(|pane| renaming.is_late(pane))) {
            return Err(io::Error::other(format!("the session {} is still getting that name", renaming.new)));
        }
        let its = |pane: &&Pane| pane.damage.is_none() && pane.session == old;
        let panes = files.iter().filter(its).map(|pane| pane.number).collect();
        let renaming = Renaming { old: old.into(), new: new.into(), panes };
        replace(&self.panes.join(RENAMING), &serde_json::to_vec(&renaming)?)?;
        let _ = self.change_in_turn(|_| ()); // it has the name by now, and whoever comes next tries again
        Ok(Ok(()))
    }

    /// Adds the one that `make` returns, looking at the others, after those of its session. Its number is
    /// one that no pane ever had.
    pub fn add<E: From<io::Error>>(&self, make: impl FnOnce(&[Pane]) -> Result<Pane, E>) -> Result<Pane, E> {
        let _turn = self.lock()?;
        let panes = self.read()?;
        let mut pane = make(&panes)?;
        pane.order = session(&panes, &pane.session).map(|one| one.order.saturating_add(1)).max().unwrap_or(0);
        pane.number = self.next()?;
        self.write(&pane)?;
        Ok(pane)
    }

    /// Notes that somebody is in this one now.
    pub fn visit(&self, number: u32) -> io::Result<bool> {
        self.change(|panes| {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
            // The clock may have gone back, and this is later than the others all the same.
            let last = panes.iter().map(|pane| pane.visited).max().unwrap_or(0);
            let now = u64::try_from(now).unwrap_or(u64::MAX).max(last.saturating_add(1));
            panes.iter_mut().find(|pane| pane.number == number).map(|pane| pane.visited = now).is_some()
        })
    }

    /// Takes one out of sight whose shell ended by itself, for its server, which waits a moment before it calls
    /// `remove`. A Mac that's turned off ends the shell too, and many then say that they ended well. It ends
    /// the server next, and then the pane is still there, asleep.
    pub fn retire(&self, number: u32) -> io::Result<bool> {
        self.edit(number, |pane| pane.ended = Some(process::id()))
    }

    /// Takes back what a server said that was made to end just after its shell, for the next one, before that
    /// answers: it may have the same number.
    pub fn wake(&self, number: u32) -> io::Result<()> {
        if self.file(number).is_some_and(|pane| pane.ended.is_some()) {
            self.edit(number, |pane| pane.ended = None)?;
        }
        Ok(())
    }

    /// Takes one off the list: its shell ended by itself, or its user wants it gone. There's no other reason,
    /// and no other way.
    pub fn remove(&self, number: u32) -> io::Result<()> {
        let _turn = self.lock()?;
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

    /// Waits until nobody else changes the list, but not forever. It's let go of even if this program crashes.
    fn lock(&self) -> io::Result<File> {
        let lock = File::options().create(true).truncate(false).write(true).open(self.state.join("list.lock"))?;
        let end = Instant::now() + self.patience;
        loop {
            match lock.try_lock() {
                Ok(()) => return Ok(lock),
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
