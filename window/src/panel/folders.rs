//! Where a session could begin: the Git repositories beside those that already have one. A disk may take long to
//! answer, or never do, so nobody waits for it: what was found the last time is there meanwhile.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
};

/// Of the user's home folder: macOS asks before an app looks in these, and nobody asked for that.
const GUARDED: [&str; 8] =
    ["Applications", "Desktop", "Documents", "Downloads", "Library", "Movies", "Music", "Pictures"];

/// What was found next to the folders that are in one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    beside: PathBuf,
    folders: BTreeSet<PathBuf>,
}

#[derive(Debug, Default)]
pub struct Folders {
    known: BTreeMap<PathBuf, BTreeSet<PathBuf>>,
    /// Those that are being read, which one at a time is enough for.
    busy: Arc<Mutex<HashSet<PathBuf>>>,
}

impl Folders {
    /// Reads them again, for these folders of sessions. `tell` runs on other threads.
    pub fn read(&mut self, sessions: &[&Path], home: Option<&Path>, tell: impl Fn(Found) + Clone + Send + 'static) {
        self.read_with(sessions, home, tell, repositories);
    }

    fn read_with(
        &mut self,
        sessions: &[&Path],
        home: Option<&Path>,
        tell: impl Fn(Found) + Clone + Send + 'static,
        read: impl Fn(&Path, Option<&Path>) -> Vec<PathBuf> + Copy + Send + 'static,
    ) {
        let mut wanted: BTreeMap<PathBuf, BTreeSet<PathBuf>> = BTreeMap::new();
        for folder in sessions.iter().filter(|folder| folder.is_absolute()) {
            if let Some(parent) = folder.parent() {
                wanted.entry(parent.into()).or_default().insert((*folder).into());
            }
        }
        self.known.retain(|beside, _| wanted.contains_key(beside));
        for (beside, inside) in wanted {
            if !lock(&self.busy).insert(beside.clone()) {
                continue;
            }
            let (busy, home, tell) = (Arc::clone(&self.busy), home.map(PathBuf::from), tell.clone());
            let look = move || {
                let home = home.as_deref();
                let places: BTreeSet<_> = inside.iter().filter_map(|folder| place_of(folder, home)).collect();
                let folders = places.iter().flat_map(|place| read(place, home)).collect();
                lock(&busy).remove(&beside);
                tell(Found { beside, folders });
            };
            if let Err(error) = thread::Builder::new().name("folders".into()).spawn(look) {
                eprintln!("some folders won't show: {error}");
            }
        }
    }

    pub fn take(&mut self, Found { beside, folders }: Found) {
        self.known.insert(beside, folders);
    }

    /// By name, without those where a session is, or was last.
    pub fn without(&self, sessions: &[&Path]) -> Vec<PathBuf> {
        let all: BTreeSet<_> = self.known.values().flatten().collect();
        let mut free: Vec<_> =
            all.into_iter().filter(|folder| !sessions.iter().any(|one| one.starts_with(folder))).cloned().collect();
        free.sort_by_cached_key(|folder| folder.file_name().map(|name| name.to_string_lossy().to_lowercase()));
        free
    }
}

fn lock(busy: &Mutex<HashSet<PathBuf>>) -> std::sync::MutexGuard<'_, HashSet<PathBuf>> {
    busy.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where the project of this folder is. A shell may be deep inside a repository, and then it's the
/// repository's. None for what is nobody's place for projects: the root, and where homes are.
fn place_of(folder: &Path, home: Option<&Path>) -> Option<PathBuf> {
    if home == Some(folder) {
        return None;
    }
    let inside = folder.ancestors().take_while(|one| Some(*one) != home && one.parent().is_some());
    let project = inside.into_iter().find(|one| one.join(".git").exists()).unwrap_or(folder);
    let place = project.parent()?;
    let is_above_home = home.is_some_and(|home| home != place && home.starts_with(place));
    (place.parent().is_some() && !is_above_home).then(|| place.into())
}

/// The Git repositories in a folder. Neither those that are hidden, nor any deeper. One that can't be read has none.
fn repositories(place: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(place).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || home == Some(place) && GUARDED.contains(&&*name) {
            continue;
        }
        if entry.path().join(".git").exists() {
            found.push(entry.path());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, time::Duration};

    use super::*;
    use crate::folder::Folder;

    const SOON: Duration = Duration::from_secs(5);

    fn make(root: &Path, folders: &[&str]) {
        for folder in folders {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
    }

    fn names(root: &Path, folders: &[PathBuf]) -> Vec<String> {
        folders.iter().map(|one| one.strip_prefix(root).unwrap().display().to_string()).collect()
    }

    #[test]
    fn repositories_beside_those_of_sessions_are_found_and_nothing_else() {
        let root = Folder::new();
        make(&root, &["work/one/.git", "work/one/src/deep", "work/Two/.git", "work/three/.git", "work/plain"]);
        make(&root, &["work/.hidden/.git", "home/a/.git", "home/Desktop/.git", "home/b", "other/x/.git"]);
        fs::write(root.join("work/plain/.git"), "gitdir: elsewhere").unwrap(); // as a worktree has
        let home = root.join("home");
        // One is deep in its repository, and one is in the user's home, which has folders of its own.
        let sessions =
            [root.join("work/one/src/deep"), root.join("home/b"), home.clone(), "relative".into(), "/".into()];
        let sessions: Vec<_> = sessions.iter().map(PathBuf::as_path).collect();
        let mut folders = Folders::default();
        let (tell, told) = mpsc::channel();
        folders.read(&sessions, Some(&home), move |found| tell.send(found).unwrap());
        while let Ok(found) = told.recv_timeout(SOON) {
            folders.take(found);
        }
        assert_eq!(names(&root, &folders.without(&sessions)), ["home/a", "work/plain", "work/three", "work/Two"]);
        assert_eq!(place_of(&home, Some(&home)), None);
        assert_eq!(place_of(Path::new("/x"), None), None, "the root is no place for projects");
        assert_eq!(place_of(&root.join("other"), Some(&root.join("other/x"))), None, "nor is where homes are");
    }

    #[test]
    fn a_folder_that_never_answers_holds_nobody_and_is_asked_once() {
        fn read(place: &Path, _: Option<&Path>) -> Vec<PathBuf> {
            if place.ends_with("stuck") {
                thread::sleep(SOON * 100);
            }
            vec![place.join("found")]
        }
        let sessions = [Path::new("/a/stuck/x"), Path::new("/a/quick/x")];
        let mut folders = Folders::default();
        let (tell, told) = mpsc::channel();
        for _ in 0..3 {
            let tell = tell.clone();
            folders.read_with(&sessions, None, move |found| drop(tell.send(found)), read);
            folders.take(told.recv_timeout(SOON).unwrap());
            assert_eq!(folders.without(&sessions), [Path::new("/a/quick/found")]);
        }
        assert_eq!(lock(&folders.busy).len(), 1);
    }

    #[test]
    fn a_folder_that_is_gone_is_nothing_to_find() {
        let mut folders = Folders::default();
        let (tell, told) = mpsc::channel();
        folders.read(&[Path::new("/nowhere/at/all")], None, move |found| tell.send(found).unwrap());
        folders.take(told.recv_timeout(SOON).unwrap());
        assert_eq!(folders.without(&[]).len(), 0);
    }
}
