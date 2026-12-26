//! What is written down of each tab, beside the socket of its session: which window it was in, and
//! where. Shells go on without their window, and this tells the next one which of them belong
//! together. A session without a note, as those of an older Sofya, gets a window of its own.
//!
//! No shell outlives the Mac, and then the note is all there is: enough for a new one like it.

use std::{
    ffi::{OsStr, OsString},
    fs,
    io::{self, ErrorKind},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    str,
    sync::LazyLock,
};

use sofya_wire::Place;

/// Names of sessions are used again after the Mac starts, and what was said of the old ones is not
/// about the new.
static BOOT: LazyLock<String> = LazyLock::new(|| sofya_kernel::boot().unwrap_or_default());

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Note {
    /// The window, by when it was born. 0 for none yet.
    pub window: u128,
    /// It grows from one tab to the next, but isn't their place in the row: one that was closed
    /// keeps its own, to come back between the same two.
    pub order: u32,
    /// Whether it was the one in front.
    pub shown: bool,
    /// Where its shell was, as far as we know.
    pub folder: Option<PathBuf>,
    /// What it was opened with. Empty for the user's shell.
    pub command: Vec<OsString>,
}

impl Note {
    /// None if there isn't one, or it's from before this start of the Mac.
    pub fn read(place: &Place) -> Option<Self> {
        Self::find(place).filter(|(boot, _)| *boot == *BOOT).map(|(_, note)| note)
    }

    /// One from before this start of the Mac: its shell had no choice but to end.
    pub fn left(place: &Place) -> Option<Self> {
        Self::find(place).filter(|(boot, _)| *boot != *BOOT).map(|(_, note)| note)
    }

    fn find(place: &Place) -> Option<(String, Self)> {
        Self::parse(&fs::read(file(place)).ok()?)
    }

    pub fn write(&self, place: &Place) {
        // Whole or not at all, even if the power goes.
        let draft = place.lock.with_extension("tab.new");
        if let Err(error) = fs::write(&draft, self.bytes(&BOOT)).and_then(|()| fs::rename(&draft, file(place))) {
            eprintln!("where the tab was is lost: {error}");
        }
    }

    /// Writes it again, unless it was forgotten: the shell ended, and others are closing its tab.
    pub fn renew(&self, place: &Place) {
        if file(place).exists() {
            self.write(place);
        }
    }

    fn bytes(&self, boot: &str) -> Vec<u8> {
        let Self { window, order, shown, folder, command } = self;
        let numbers = format!("{boot} {window} {order} {}", u8::from(*shown));
        let folder = folder.as_ref().map(|folder| folder.as_os_str()).unwrap_or_default();
        let command = command.iter().map(OsString::as_os_str);
        // Nothing that the system takes for a folder or an argument has a null in it.
        let parts: Vec<_> = [OsStr::new(&numbers), folder].into_iter().chain(command).map(OsStr::as_bytes).collect();
        parts.join(&0)
    }

    /// With the start of the Mac that it's from.
    fn parse(bytes: &[u8]) -> Option<(String, Self)> {
        let mut parts = bytes.split(|byte| *byte == 0);
        let words: Vec<_> = str::from_utf8(parts.next()?).ok()?.split(' ').collect();
        let [boot, window, order, shown] = words[..] else { return None };
        let mut parts = parts.map(OsStr::from_bytes);
        let folder = parts.next().filter(|folder| !folder.is_empty()).map(PathBuf::from);
        let command = parts.map(OsStr::to_owned).collect();
        let (window, order) = (window.parse().ok()?, order.parse().ok()?);
        Some((boot.to_owned(), Self { window, order, shown: shown == "1", folder, command }))
    }
}

/// The shell ended, and its tab doesn't come back.
pub fn forget(place: &Place) {
    match fs::remove_file(file(place)) {
        Err(error) if error.kind() != ErrorKind::NotFound => complain(&error),
        _ => {}
    }
}

fn complain(error: &io::Error) {
    eprintln!("a tab that's over may come back: {error}");
}

fn file(place: &Place) -> PathBuf {
    place.lock.with_extension("tab")
}

/// Makes the order grow from one to the next, changing as few as it can.
pub fn push_apart<'a>(notes: impl Iterator<Item = &'a mut Note>) {
    let mut least = 0;
    for note in notes {
        note.order = note.order.max(least);
        least = note.order.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    fn place(name: &str) -> Place {
        Place::inside(&env::temp_dir().join(format!("sofya-{name}-{}", process::id())), "main").unwrap()
    }

    #[test]
    fn a_note_reads_as_it_was_written() {
        let place = place("note");
        assert_eq!(Note::read(&place), None);
        let plain = Note { window: u128::MAX, order: 7, shown: true, folder: None, command: vec![] };
        let folder = OsStr::from_bytes(b"/a folder/\n\xff").into();
        let command = ["ssh", "", "-t", "a b\nc"].map(OsString::from).to_vec();
        for note in [Note { folder: Some(folder), command, ..plain.clone() }, plain] {
            note.write(&place);
            assert_eq!((Note::read(&place), Note::left(&place)), (Some(note.clone()), None));
            fs::write(file(&place), note.bytes("another-start")).unwrap();
            // It isn't about whoever has the name of that session now.
            assert_eq!((Note::read(&place), Note::left(&place)), (None, Some(note)));
        }
        for broken in ["", "x", "x 1 2", "x 1 y 1", "x 1 2 1 and more"] {
            assert_eq!(Note::parse(broken.as_bytes()), None, "{broken}");
        }
        fs::remove_dir_all(place.lock.parent().unwrap()).unwrap();
    }

    #[test]
    fn what_was_forgotten_stays_so() {
        let place = place("forget");
        let note = Note::default();
        note.write(&place);
        forget(&place);
        note.renew(&place);
        assert_eq!(Note::read(&place), None);
        forget(&place);
        fs::remove_dir_all(place.lock.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_closed_tab_keeps_its_place_between_the_others() {
        let pushed = |orders: &[u32]| {
            let mut notes: Vec<_> = orders.iter().map(|order| Note { order: *order, ..Note::default() }).collect();
            push_apart(notes.iter_mut());
            notes.iter().map(|note| note.order).collect::<Vec<_>>()
        };
        assert_eq!(pushed(&[0, 2, 5]), [0, 2, 5], "those between were closed");
        assert_eq!(pushed(&[0, 0, 2]), [0, 1, 2], "a new one after the first");
        assert_eq!(pushed(&[0, 1, 0, 2, 9]), [0, 1, 2, 3, 9], "it pushes only those in its way");
    }
}
