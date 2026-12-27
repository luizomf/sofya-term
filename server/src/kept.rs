//! What the list keeps of a pane while it's awake: where its shell is and how large it is. It's all there is
//! to wake it by when the server is gone, and nobody can tell when that will be.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sofya_panes::List;

use crate::Outcome;

/// Each time that they change, but no more often than this.
const PACE: Duration = Duration::from_secs(1);

pub struct Kept {
    list: List,
    pub pane: u32,
    /// As they were last seen, and None before that.
    now: Option<Known>,
    /// As they are in the list.
    written: Option<Known>,
    last: Option<Instant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    folder: PathBuf,
    size: [u16; 2],
}

impl Kept {
    pub const fn new(list: List, pane: u32) -> Self {
        Self { list, pane, now: None, written: None, last: None }
    }

    /// The shell ended by itself, and the pane with it.
    pub fn forget(&self) -> Outcome<()> {
        Ok(self.list.remove(self.pane)?)
    }

    pub fn note(&mut self, folder: Option<&Path>, size: [u16; 2]) {
        if let Some(folder) = folder {
            self.now = Some(Known { folder: folder.into(), size });
        }
    }

    /// How long until there's something to write, if there is.
    pub fn wait(&self) -> Option<Duration> {
        let due = self.last.map_or_else(Instant::now, |last| last + PACE);
        (self.now != self.written).then(|| due.saturating_duration_since(Instant::now()))
    }

    /// Writes down what changed, if it's time. A list that can't be written is no reason to lose the shell.
    pub fn write(&mut self) {
        if !self.wait().is_some_and(|wait| wait.is_zero()) {
            return;
        }
        let Some(now) = &self.now else { return };
        // A shell whose folder wasn't there began elsewhere, and that one may be there the next time.
        let began = self.written.is_none();
        let moved = self.written.as_ref().is_some_and(|written| written.folder != now.folder);
        let written = self.list.edit(self.pane, |pane| {
            pane.size = Some(now.size);
            if moved || (began && pane.folder.is_none()) {
                pane.folder = Some(now.folder.clone());
            }
        });
        if let Err(error) = written {
            eprintln!("where the shell is was not written down: {error}");
        }
        self.written.clone_from(&self.now);
        self.last = Some(Instant::now());
    }
}
