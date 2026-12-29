//! Which windows have a tab, in whatever app: the one of this machine and those of others, which say so by `sofya relay`.
//! Each writes down its own, in a file that has the machine of that app for a name. A server only knows who shows its
//! window now, and a tab that isn't in front, or whose app is closed or cut off, counts on its shell as much.
//!
//! An app that never comes back leaves its file, and then what it says stays: at worst, shells that nobody closes.

use std::{collections::BTreeSet, fs, io};

use crate::{List, list::replace, make_private};

const FOLDER: &str = "tabs";

impl List {
    /// Takes the windows that have a tab in the app of this machine, in the place of those that it had.
    ///
    /// # Errors
    /// When it can't be written down, or if that's no name of a machine.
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

    /// Whether some app has a tab with this window.
    ///
    /// # Errors
    /// When one of them can't be read, and may have it.
    pub fn has_tab(&self, number: u32) -> io::Result<bool> {
        let files = match fs::read_dir(self.state().join(FOLDER)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
            files => files?,
        };
        for file in files {
            let file = file?.path();
            if file.extension().is_some() {
                continue; // one that is being written
            }
            let windows: BTreeSet<u32> = match fs::read(file) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                bytes => serde_json::from_slice(&bytes?)?,
            };
            if windows.contains(&number) {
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
        list.note_tabs("a1", &[].into()).unwrap();
        list.note_tabs("a1", &[].into()).unwrap();
        assert_eq!([1, 2].map(has), [false, true]);
        assert!(list.note_tabs("../panes", &[1].into()).is_err());
        fs::write(list.state().join(FOLDER).join("c3"), "[").unwrap();
        assert!(list.has_tab(1).is_err(), "nobody can tell");
        fs::remove_dir_all(list.state()).unwrap();
    }
}
