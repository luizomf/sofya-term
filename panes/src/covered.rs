//! Windows that are out of sight: the shell where an ssh went to another machine, which has its tab since. Its user goes back to it by
//! that tab, and meanwhile it's no more than a prompt at the end of an ssh, so no list has it.
//!
//! It's so only while the program that has it for that user is there, which is the app, or the `sofya relay` that listens to the app of
//! another machine. That one writes down who it is, and whoever reads the list looks if it still runs: one that was killed says nothing
//! any more, and what nobody goes back to shows again, where its user finds it.

use std::{
    ffi::OsStr,
    io, process, thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{List, Pane, is_plain, plain::is_shell};

/// Between two looks at an ssh that may be over.
const BETWEEN: Duration = Duration::from_secs(1);

/// How many times to look at what's beside a shell once its ssh is over: what its prompt runs is gone by the next, and a job isn't.
const LOOKS: usize = 10;

/// By how much the start of a process may be off, as Linux tells it to a second or so.
const ABOUT: Duration = Duration::from_secs(2);

/// The program that goes back to a covered window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    process: u32,
    /// When it said so, in milliseconds since 1970. A process that began later only got the same number.
    pub(crate) since: u64,
}

impl Holder {
    fn this() -> Self {
        Self { process: process::id(), since: crate::list::since_1970(SystemTime::now()) }
    }

    fn is_there(self) -> bool {
        let began = sofya_kernel::began(self.process).and_then(|began| began.duration_since(UNIX_EPOCH).ok());
        began.is_some_and(|began| began <= Duration::from_millis(self.since) + ABOUT)
    }
}

impl Pane {
    /// Whether whoever covered it is still there to go back to it.
    pub(crate) fn is_held(&self) -> bool {
        self.holder.is_some_and(Holder::is_there)
    }

    /// Whether its file says that it was covered, and nobody used it since. A build from before there was a holder has a command use it
    /// and leaves the first as it was.
    pub(crate) const fn was_covered(&self) -> bool {
        self.covered && !self.kept
    }

    /// Somebody was in it `then`, and what's there now may be anything, unless that was before it was covered. The clock may have gone
    /// back since: with nobody to go back to it, whoever was there has it.
    pub(crate) fn note_somebody(&mut self, then: u64) {
        if self.holder.is_none_or(|holder| holder.since < then || !holder.is_there()) {
            (self.covered, self.holder) = (false, None);
        }
    }
}

impl List {
    /// Takes a plain one out of sight for as long as this program is there, as another machine has its tab now, or back. What it has is a
    /// prompt at the end of an ssh, so from then on it may end though that ssh runs. False if it's no plain one: that stays as it is.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn cover(&self, number: u32, is_covered: bool) -> io::Result<bool> {
        self.change(|panes| {
            let may = !is_covered || {
                let of = panes.iter().find(|pane| pane.number == number);
                of.is_some_and(|pane| !pane.kept && is_plain(panes, &pane.session))
            };
            let pane = panes.iter_mut().find(|pane| pane.number == number).filter(|_| may);
            let holder = is_covered.then(Holder::this);
            pane.map(|pane| (pane.covered, pane.holder) = (is_covered, holder)).is_some()
        })
    }

    /// Takes one out of sight again that already was, as whoever goes back to it is another program now, or is here again. False if
    /// somebody was in it meanwhile, as it was in the lists, or gave it a name or another window: it's theirs, with whatever runs there.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn cover_again(&self, number: u32) -> io::Result<bool> {
        self.change(|panes| {
            let found = panes.iter().find(|pane| pane.number == number && pane.was_covered());
            let Some(is_nobodys) = found.map(|pane| is_plain(panes, &pane.session)) else { return false };
            let holder = is_nobodys.then(Holder::this);
            let its = panes.iter_mut().filter(|pane| pane.number == number);
            its.for_each(|pane| (pane.covered, pane.holder) = (is_nobodys, holder));
            is_nobodys
        })
    }

    /// Has it show again, as the user of this program won't go back to it, unless another one covered it since. It's still only the way of
    /// an ssh until somebody is in it, and ends as such when the tab that it's of closes.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn let_show(&self, number: u32) -> io::Result<()> {
        let is_own = |holder: &Holder| holder.process == process::id();
        self.edit(number, |pane| pane.holder = pane.holder.filter(|holder| !is_own(holder))).map(drop)
    }

    /// See `Pane::way`.
    pub(crate) fn is_way(&self, number: u32) -> io::Result<bool> {
        Ok(self.file(number)?.is_some_and(|pane| pane.was_covered()))
    }

    /// Whether a shell that an ssh went from has nothing but that ssh, or is at the prompt after it. What its user left in the background
    /// before, or has it run after the ssh, as in `ssh box; make`, is theirs. So it is while nobody can tell.
    pub(crate) fn has_only_its_ssh(&self, number: u32) -> bool {
        let Ok(shell) = self.shell(number) else { return false };
        let Some(shell) = shell else { return true };
        let Some(front) = sofya_kernel::foreground(shell) else { return false };
        let (members, beside) = (sofya_kernel::members(front), sofya_kernel::beside(shell));
        let is_ssh = |process: &u32| {
            sofya_kernel::program(*process).is_some_and(|program| program.file_name() == Some(OsStr::new("ssh")))
        };
        (front == shell && is_shell(shell) || members.iter().any(is_ssh))
            && beside.contains(&shell)
            && beside.iter().all(|process| *process == shell || members.contains(process))
    }

    /// Waits until the ssh of one that is covered is over, and ends it: its user went on by another way, and what's left is a
    /// prompt that they never see. It returns when that's not so any more, too, or if something else of theirs goes on there.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn end_after_ssh(&self, number: u32) -> io::Result<()> {
        let mut looks = 0;
        while looks < LOOKS && self.is_way(number)? {
            if self.is_back_at_its_prompt(number)? {
                if self.has_only_its_ssh(number) {
                    // The tab that came by it has it still, and finds it gone: its way back is one step shorter.
                    let may: fn(&Self, u32) -> _ = |list, number| Ok(list.may_go(number)? && list.is_way(number)?);
                    return self.end_if(number, may).map(drop);
                }
                looks += 1;
            }
            thread::sleep(BETWEEN);
        }
        Ok(())
    }
}
