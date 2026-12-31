//! Writes to the list what it takes to wake a pane without its server: the folder and the size of its shell, and the
//! conversation there. The server may be gone at any moment, so this happens while it runs.

use std::{
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use sofya_panes::{Conversation, List};

const PACE: Duration = Duration::from_secs(1);
/// The same after an error, as with a full disk.
const SLOW_PACE: Duration = Duration::from_secs(10);

pub struct Kept {
    pub list: List,
    pub pane: u32,
    /// What was last seen, or None before that.
    now: Option<Known>,
    written: Option<Known>,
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

    /// Written without waiting for the next look: once its user is done with a conversation, the tab may close at once.
    pub fn note_conversation(&mut self, conversation: Option<&Conversation>) {
        if let Some(now) = self.now.as_mut().filter(|now| now.conversation.as_ref() != conversation) {
            now.conversation = conversation.cloned();
            self.next = self.next.filter(|_| self.failed);
        }
    }

    pub fn wait(&self) -> Option<Duration> {
        let wait = self.next.map_or(Duration::ZERO, |next| next.saturating_duration_since(Instant::now()));
        (self.now != self.written).then_some(wait)
    }

    /// Writes what changed, if it's time. An error, or a list that is busy, only means another try later: neither may
    /// cost the shell or keep it waiting.
    pub fn write(&mut self) {
        if !self.wait().is_some_and(|wait| wait.is_zero()) {
            return;
        }
        let Some(now) = &self.now else { return };
        // If the folder of a shell was missing it began elsewhere, and the old one may be there the next time.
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
