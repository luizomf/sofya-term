//! Which panes have a tab, in any app: the one of this machine, and those of others, which report theirs by `sofya
//! relay`. Each app has its own file here, named after its machine. A server only knows who shows its pane now, but a
//! tab that isn't in front, or whose app is closed or offline, needs its shell too.
//!
//! If an app never comes back, its file stays, and at worst some shells are never closed.

use std::{collections::BTreeSet, fs, io};

use crate::{List, list::replace, make_private};

const FOLDER: &str = "tabs";

impl List {
    /// Replaces the panes that have a tab in the app of this machine.
    ///
    ///  # Errors
    ///  When it can't be written, or if this can't be the name of a machine.
    pub fn note_tabs(&self, machine: &str, windows: &BTreeSet<u32>) -> io::Result<()> {
        if machine.is_empty() || !machine.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err(io::Error::other("that's no machine"));
        }
        let folder = self.state().join(FOLDER);
        make_private(&folder)?;
        let file = folder.join(machine);
        if windows.is_empty() {
            return match fs::remove_file(file) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        replace(&file, &serde_json::to_vec(windows)?)
    }

    /// Whether any app has a tab with this pane.
    ///
    ///  # Errors
    ///  When one of the files can't be read, since it may name this pane.
    pub fn has_tab(&self, number: u32) -> io::Result<bool> {
        self.has_tab_elsewhere("", &[number])
    }

    /// Whether any app but this one has a tab with one of these panes.
    ///
    ///  # Errors
    ///  As above.
    pub fn has_tab_elsewhere(&self, app: &str, panes: &[u32]) -> io::Result<bool> {
        let files = match fs::read_dir(self.state().join(FOLDER)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            files => files?,
        };
        for file in files {
            let file = file?.path();
            if file.extension().is_some() || file.file_name().is_some_and(|name| name == app) {
                continue; // one that is being written, or that of the app that asks
            }
            let windows: BTreeSet<u32> = match fs::read(file) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                bytes => serde_json::from_slice(&bytes?)?,
            };
            if panes.iter().any(|pane| windows.contains(pane)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    #[test]
    fn a_window_has_a_tab_until_no_app_says_so() {
        let list = List::at(&env::temp_dir().join(format!("sofya-tabs-{}", process::id()))).unwrap();
        let has = |number| list.has_tab(number).unwrap();
        assert!(!has(1));
        list.note_tabs("a1", &[1, 2].into()).unwrap();
        list.note_tabs("b2", &[2].into()).unwrap();
        assert_eq!([1, 2, 3].map(has), [true, true, false]);
        let elsewhere = |app, panes: &[u32]| list.has_tab_elsewhere(app, panes).unwrap();
        assert!(!elsewhere("a1", &[1]) && elsewhere("a1", &[1, 2]) && elsewhere("b2", &[1]));
        list.note_tabs("a1", &[].into()).unwrap();
        list.note_tabs("a1", &[].into()).unwrap();
        assert_eq!([1, 2].map(has), [false, true]);
        assert!(list.note_tabs("../panes", &[1].into()).is_err());
        fs::write(list.state().join(FOLDER).join("c3"), "[").unwrap();
        assert!(list.has_tab(1).is_err() && list.has_tab_elsewhere("a1", &[1]).is_err(), "nobody can tell");
        fs::remove_dir_all(list.state()).unwrap();
    }
}
