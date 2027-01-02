//! Panes that are out of sight. When the user goes on to another machine with ssh, the tab shows that machine's pane,
//! and the pane where the ssh runs is covered. It's only a prompt at the end of an ssh, so no list shows it, but the
//! same tab can go back to it.
//!
//! It stays covered only while its holder runs: the app, or the `sofya relay` that listens to the app of another
//! machine. The holder is written down with it, and whoever reads the list checks that it still runs. If it was killed,
//! nobody will go back to the pane, so it shows again and the user finds it.

use std::{
    io, process, thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    List, Pane, Shape,
    plain::{is_plain_and_alone, is_shell},
    ssh,
};

/// Between two checks of an ssh that may have ended.
const BETWEEN: Duration = Duration::from_secs(1);

/// How often to check what else runs there once the ssh has ended. What its prompt runs is gone by the next check, and
/// a job isn't.
const LOOKS: usize = 10;

/// How imprecise the start of a process may be: Linux gives it to about a second.
const ABOUT: Duration = Duration::from_secs(2);

/// The program that goes back to a covered window.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    process: u32,
    /// When it became the holder, in milliseconds since 1970. If a process with its number began later, it's another
    /// one.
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
    pub(crate) fn is_held(&self) -> bool {
        self.holder.is_some_and(Holder::is_there)
    }

    /// Whether its file says that it was covered, and no command has used it since. An older build may set `kept` and
    /// leave `covered` as it was.
    pub(crate) const fn was_covered(&self) -> bool {
        self.covered && !self.kept
    }

    /// Somebody was in it `then`, so anything may run there now, and it's no longer covered. If they were there before
    /// it was covered, it stays so. But the clock may have gone back, so this only counts while its holder runs.
    pub(crate) fn note_somebody(&mut self, then: u64) {
        if self.holder.is_none_or(|holder| holder.since < then || !holder.is_there()) {
            (self.covered, self.holder) = (false, None);
        }
    }
}

impl List {
    /// Covers a plain pane, for as long as this program runs, or shows it again. From then on it may end even while its
    /// ssh runs. False if it isn't plain, or if a command uses it, and then nothing changes.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
    pub fn cover(&self, number: u32, is_covered: bool) -> io::Result<bool> {
        self.change(|panes| {
            let may = !is_covered || {
                let of = panes.iter().find(|pane| pane.number == number);
                of.is_some_and(|pane| !pane.kept && is_plain_and_alone(panes, &pane.session)) && self.is_alone(number)
            };
            let pane = panes.iter_mut().find(|pane| pane.number == number).filter(|_| may);
            let holder = is_covered.then(Holder::this);
            pane.map(|pane| (pane.covered, pane.holder) = (is_covered, holder)).is_some()
        })
    }

    /// Makes this program the holder of a pane that was covered. False if somebody has been in it since, or gave it a
    /// name or another window. Then it's theirs, with whatever runs there.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
    pub fn cover_again(&self, number: u32) -> io::Result<bool> {
        self.change(|panes| {
            let found = panes.iter().find(|pane| pane.number == number && pane.was_covered());
            let Some(is_nobodys) = found.map(|pane| is_plain_and_alone(panes, &pane.session) && self.is_alone(number))
            else {
                return false;
            };
            let holder = is_nobodys.then(Holder::this);
            let its = panes.iter_mut().filter(|pane| pane.number == number);
            its.for_each(|pane| (pane.covered, pane.holder) = (is_nobodys, holder));
            is_nobodys
        })
    }

    /// Whether no shape has it with another, as far as that's known. One whose shell is over counts too: if the machine
    /// is going down it will be there again, with this one beside it.
    fn is_alone(&self, number: u32) -> bool {
        let Ok(splits) = self.splits() else { return false };
        let mut beside = splits.shapes().filter(|shape| shape.has(number)).flat_map(Shape::panes);
        splits.damage().is_none() && !beside.any(|other| other != number && self.place(other).file.exists())
    }

    /// Shows it again, since the user of this program won't go back to it, unless another program is its holder by now.
    /// Until somebody is in it, it's still only the way of an ssh, and ends with the tab that came through it.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
    pub fn let_show(&self, number: u32) -> io::Result<()> {
        let is_own = |holder: &Holder| holder.process == process::id();
        self.edit(number, |pane| pane.holder = pane.holder.filter(|holder| !is_own(holder))).map(drop)
    }

    /// See `Pane::way`.
    pub(crate) fn is_way(&self, number: u32) -> io::Result<bool> {
        Ok(self.file(number)?.is_some_and(|pane| pane.was_covered()))
    }

    /// Whether the shell of a pane has nothing but the ssh that its user logged in by, or is at the prompt after it. If
    /// the user left something in the background, or has something run after the ssh has ended, this is false. Also if
    /// the ssh runs a command there, isn't what that line began with, as in a script, or doesn't have the keys of the
    /// terminal: then it's a job of this machine. And if it can't be found out.
    pub(crate) fn has_only_its_ssh(&self, number: u32) -> bool {
        let Ok(shell) = self.shell(number) else { return false };
        let Some(shell) = shell else { return true };
        let Some(front) = sofya_kernel::foreground(shell) else { return false };
        let (members, beside) = (sofya_kernel::members(front), sofya_kernel::beside(shell));
        let is_login = || ssh::login_of(front).is_some() && sofya_kernel::takes_keys(front);
        (front == shell && is_shell(shell) || is_login())
            && beside.contains(&shell)
            && beside.iter().all(|process| *process == shell || members.contains(process))
    }

    /// Waits until the ssh of a covered pane ends, and then ends the pane: the user went on by another way, and would
    /// never see the prompt that is left. It also returns if the pane is no longer covered, or if something else runs
    /// there.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
    pub fn end_after_ssh(&self, number: u32) -> io::Result<()> {
        let mut looks = 0;
        while looks < LOOKS && self.is_way(number)? {
            if self.is_back_at_its_prompt(number)? {
                if self.has_only_its_ssh(number) {
                    // The tab that came through it still has it in its way back, and will skip it.
                    let may: fn(&Self, u32) -> _ = |list, number| Ok(list.may_go(number)? && list.is_way(number)?);
                    return self.end_if(number, may, false).map(drop);
                }
                looks += 1;
            }
            thread::sleep(BETWEEN);
        }
        Ok(())
    }
}
