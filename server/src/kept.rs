//! Writes to the list what it takes to wake a pane without its server: the folder and the size of its shell, and the
//! conversation there. The server may be gone at any moment, so this happens while it runs.
//!
//! A thread of its own does the writing. Whoever writes the list waits until it's on the disk, and a busy disk takes
//! its time for that. The shell and its windows would stand still meanwhile, and the first write comes right after a
//! start, with the first words of the shell.

use std::{
    io::{self, ErrorKind},
    mem,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender},
    thread::{self, JoinHandle},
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
    /// What the writer was last given.
    given: Option<Known>,
    next: Option<Instant>,
    /// None once it's finished.
    writer: Option<Writer>,
}

struct Writer {
    /// Takes one more while it writes another.
    news: SyncSender<Known>,
    thread: JoinHandle<()>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Known {
    folder: PathBuf,
    size: [u16; 2],
    conversation: Option<Conversation>,
}

impl Kept {
    /// # Errors
    /// When there's no room for the thread that writes.
    pub fn new(list: List, pane: u32) -> io::Result<Self> {
        let (news, waiting) = mpsc::sync_channel(1);
        let busy = list.without_waiting();
        let thread = thread::Builder::new().spawn(move || write_each(&busy, pane, &waiting))?;
        Ok(Self { list, pane, now: None, given: None, next: None, writer: Some(Writer { news, thread }) })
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
            self.next = None;
        }
    }

    pub fn wait(&self) -> Option<Duration> {
        let wait = self.next.map_or(Duration::ZERO, |next| next.saturating_duration_since(Instant::now()));
        (self.now != self.given).then_some(wait)
    }

    /// Gives the writer what changed, if it's time. A writer that has its hands full only means another try later:
    /// nothing here waits for it, and so neither does the shell.
    pub fn write(&mut self) {
        if !self.wait().is_some_and(|wait| wait.is_zero()) {
            return;
        }
        let (Some(now), Some(writer)) = (&self.now, &self.writer) else { return };
        if writer.news.try_send(now.clone()).is_ok() {
            self.given.clone_from(&self.now);
        }
        self.next = Some(Instant::now() + PACE);
    }

    /// Gives the writer what it doesn't have yet, whether it's time or not, and waits until it's through. Nothing is
    /// written after that.
    ///
    /// This comes once the shell has ended, and before the pane leaves the list: that takes the lock of the list, which
    /// the writer has for as long as the disk takes. A pane whose shell was ended from outside stays, and wakes by what
    /// is written here. One that is put to sleep has its server ended at once, and never comes here.
    pub fn finish(&mut self) {
        let Some(Writer { news, thread }) = self.writer.take() else { return };
        if let Some(last) = self.now.take().filter(|now| self.given.as_ref() != Some(now)) {
            let _ = news.send(last); // it only fails if the writer is gone
        }
        drop(news);
        let _ = thread.join();
    }
}

/// Writes each one that comes, until no more can. What the list or the disk didn't take is tried again later, or at
/// once if there's news. An error, or a list that is busy, may not cost the shell.
fn write_each(list: &List, pane: u32, news: &Receiver<Known>) {
    let (mut written, mut failed) = (None::<Known>, false);
    let mut next = news.recv().ok();
    while let Some(now) = next {
        // If the folder of a shell was missing it began elsewhere, and the old one may be there the next time.
        let began = written.is_none();
        let moved = written.as_ref().is_some_and(|written| written.folder != now.folder);
        let done = list.edit(pane, |pane| {
            pane.size = Some(now.size);
            pane.conversation.clone_from(&now.conversation);
            if moved || (began && pane.folder.is_none()) {
                pane.folder = Some(now.folder.clone());
            }
        });
        let wait = match done {
            Ok(_) => {
                (written, failed) = (Some(now), false);
                next = news.recv().ok();
                continue;
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => PACE,
            Err(error) => {
                if !mem::replace(&mut failed, true) {
                    eprintln!("where the shell is is not written down: {error}");
                }
                SLOW_PACE
            }
        };
        next = match news.recv_timeout(wait) {
            Ok(newer) => Some(newer),
            Err(RecvTimeoutError::Timeout) => Some(now),
            Err(RecvTimeoutError::Disconnected) => None,
        };
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::*;

    #[test]
    fn what_was_noted_a_moment_before_the_end_is_written_too() {
        let home = env::temp_dir().join(format!("sofya-finish-{}", process::id()));
        let list = List::at(&home).unwrap();
        fs::write(list.place(7).file, "{}").unwrap();
        let mut kept = Kept::new(list.clone(), 7).unwrap();
        for cols in [40, 50] {
            kept.note(Some(Path::new("/")), [cols, 10], None);
            kept.write();
        }
        assert!(kept.wait().is_some_and(|wait| !wait.is_zero()), "the second isn't due yet");
        kept.finish();
        let size = list.read().unwrap().remove(0).size;
        fs::remove_dir_all(home).unwrap();
        assert_eq!(size, Some([50, 10]));
    }
}
