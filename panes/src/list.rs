//! The list: `panes/17.json` for the pane that has that number, which no other ever gets.
//!
//! Whoever changes it holds `list.lock` meanwhile, reads it again, and puts a whole new file in the place of
//! the old one. Nothing here deletes a file but `List::remove`, which is for a pane whose shell ended by
//! itself, or that its user wants gone. One that can't be read is left where it is.

use std::{
    cmp::Reverse,
    collections::HashSet,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    names::{check_session, name_after},
    place::{Place, make_private, state},
    text,
};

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

/// Where the list is.
#[derive(Clone, Debug)]
pub struct List {
    state: PathBuf,
    panes: PathBuf,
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
        Ok(Self { state: state.into(), panes })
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
        let mut panes = vec![];
        for entry in fs::read_dir(&self.panes)? {
            let path = entry?.path();
            let Some(number) = number(&path).filter(|_| path.extension().is_some_and(|kind| kind == "json")) else {
                continue;
            };
            match fs::read(&path) {
                Ok(bytes) => match serde_json::from_slice::<Pane>(&bytes) {
                    Ok(pane) => panes.push(Pane { number, ..pane }),
                    Err(error) => eprintln!("%{number} can't be read, and stays as it is: {}: {error}", path.display()),
                },
                Err(error) if error.kind() == ErrorKind::NotFound => {} // it has just ended
                Err(error) => eprintln!("%{number} can't be read: {error}"),
            }
        }
        sort(&mut panes);
        Ok(panes)
    }

    /// Changes some of them, and returns what `change` does. It can't take one away.
    pub fn change<T>(&self, change: impl FnOnce(&mut [Pane]) -> T) -> io::Result<T> {
        let _turn = self.lock()?;
        let mut panes = self.read()?;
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

    /// Gives a session another name, which no other has.
    pub fn rename_session(&self, old: &str, new: &str) -> io::Result<Result<(), String>> {
        if let Err(why) = check_session(new) {
            return Ok(Err(why));
        }
        self.change(|panes| {
            if old != new && panes.iter().any(|pane| pane.session == new) {
                return Err(format!("there's a session {new} already"));
            }
            panes.iter_mut().filter(|pane| pane.session == old).for_each(|pane| pane.session = new.into());
            Ok(())
        })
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

    /// Takes one off the list: its shell ended by itself, or its user wants it gone. There's no other reason,
    /// and no other way.
    pub fn remove(&self, number: u32) -> io::Result<()> {
        let _turn = self.lock()?;
        let Place { file, socket, lock, log } = self.place(number);
        // What its server left is of no use after the first one.
        for file in [file, socket, lock, log] {
            match fs::remove_file(file) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        Ok(())
    }

    /// Waits until nobody else changes the list. It's let go of even if this program crashes.
    fn lock(&self) -> io::Result<File> {
        let lock = File::options().create(true).truncate(false).write(true).open(self.state.join("list.lock"))?;
        lock.lock()?;
        Ok(lock)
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
        one.session.cmp(&other.session).then(key(one).cmp(&key(other)))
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
    file.write_all(contents)?;
    sofya_kernel::write_before(&file)?;
    fs::rename(draft, path)
}

/// Those of each session, once.
#[must_use]
pub fn sessions(panes: &[Pane]) -> Vec<&str> {
    let mut seen = HashSet::new();
    panes.iter().map(|pane| pane.session.as_str()).filter(|session| seen.insert(*session)).collect()
}
