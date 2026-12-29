//! What the list keeps of a pane while it's awake: where its shell is and how large it is. It's all there is
//! to wake it by when the server is gone, and nobody can tell when that will be. The conversation that somebody has there
//! is for that too.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sofya_panes::{Conversation, List};

/// Each time that they change, but no more often than this.
const PACE: Duration = Duration::from_secs(1);
/// After it failed, as with a full disk.
const SLOW_PACE: Duration = Duration::from_secs(10);

pub struct Kept {
    pub list: List,
    pub pane: u32,
    /// As they were last seen, and None before that.
    now: Option<Known>,
    /// As they are in the list.
    written: Option<Known>,
    /// When to write again, at the earliest.
    next: Option<Instant>,
    failed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    folder: PathBuf,
    size: [u16; 2],
    conversation: Option<Conversation>,
}

impl Kept {
    pub const fn new(list: List, pane: u32) -> Self {
        Self { list, pane, now: None, written: None, next: None, failed: false }
    }

    pub fn note(&mut self, folder: Option<&Path>, size: [u16; 2], conversation: Option<&Conversation>) {
        if let Some(folder) = folder {
            self.now = Some(Known { folder: folder.into(), size, conversation: conversation.cloned() });
        }
    }

    /// The same, for what can't wait for the next look: the tab of a shell where somebody is done may close at once.
    pub fn note_conversation(&mut self, conversation: Option<&Conversation>) {
        if let Some(now) = self.now.as_mut().filter(|now| now.conversation.as_ref() != conversation) {
            now.conversation = conversation.cloned();
            self.next = self.next.filter(|_| self.failed);
        }
    }

    /// How long until there's something to write, if there is.
    pub fn wait(&self) -> Option<Duration> {
        let wait = self.next.map_or(Duration::ZERO, |next| next.saturating_duration_since(Instant::now()));
        (self.now != self.written).then_some(wait)
    }

    /// Writes down what changed, if it's time. A list that can't be written is no reason to lose the shell, nor
    /// one that somebody else is changing to keep it waiting: there's another time.
    pub fn write(&mut self) {
        if !self.wait().is_some_and(|wait| wait.is_zero()) {
            return;
        }
        let Some(now) = &self.now else { return };
        // A shell whose folder wasn't there began elsewhere, and that one may be there the next time.
        let began = self.written.is_none();
        let moved = self.written.as_ref().is_some_and(|written| written.folder != now.folder);
        let written = self.list.without_waiting().edit(self.pane, |pane| {
            pane.size = Some(now.size);
            pane.conversation.clone_from(&now.conversation);
            if moved || (began && pane.folder.is_none()) {
                pane.folder = Some(now.folder.clone());
            }
        });
        let pace = match written {
            Ok(_) => {
                self.written.clone_from(&self.now);
                self.failed = false;
                PACE
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => PACE,
            Err(error) => {
                if !self.failed {
                    eprintln!("where the shell is is not written down: {error}");
                }
                self.failed = true;
                SLOW_PACE
            }
        };
        self.next = Some(Instant::now() + pace);
    }
}
