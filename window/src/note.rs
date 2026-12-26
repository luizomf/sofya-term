//! What is written down of each tab, beside the socket of its session: which window it was in, and
//! where. Shells go on without their window, and this tells the next one which of them belong
//! together. A session without a note, as those of an older Sofya, gets a window of its own.

use std::{
    fs,
    io::{self, ErrorKind},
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
}

impl Note {
    /// None if there isn't one, or it's from before this start of the Mac.
    pub fn read(place: &Place) -> Option<Self> {
        Self::parse(&fs::read(file(place)).ok()?).filter(|(boot, _)| *boot == *BOOT).map(|(_, note)| note)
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
        let Self { window, order, shown } = self;
        format!("{boot} {window} {order} {}", u8::from(*shown)).into_bytes()
    }

    /// With the start of the Mac that it's from.
    fn parse(bytes: &[u8]) -> Option<(String, Self)> {
        let words: Vec<_> = str::from_utf8(bytes).ok()?.split(' ').collect();
        let [boot, window, order, shown] = words[..] else { return None };
        let note = Self { window: window.parse().ok()?, order: order.parse().ok()?, shown: shown == "1" };
        Some((boot.to_owned(), note))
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
        let note = Note { window: u128::MAX, order: 7, shown: true };
        note.write(&place);
        assert_eq!(Note::read(&place), Some(note.clone()));
        fs::write(file(&place), note.bytes("another-start")).unwrap();
        assert_eq!(Note::read(&place), None, "it was about another session of the same name");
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
