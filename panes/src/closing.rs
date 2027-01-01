//! Closing what shows together: one shell of a split window, or all of it with its tab.
//!
//! `plain.rs` decides for a shell that is a window by itself, and never ends one that shows with others: an older app
//! asks for that when it closes the tab of a single one. These two are the only ways in which such a shell ends because
//! its user closed it, and each has its own conditions. In any doubt it goes on, as a window that they can find.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use crate::{List, Pane, Window, Windows};

/// Between two looks at a shell that may end soon.
const AGAIN: Duration = Duration::from_millis(50);

const MOMENT: Duration = Duration::from_millis(5);

/// How long a server has to say whether somebody gave its shell anything.
const PATIENCE: Duration = Duration::from_secs(1);

/// How long to look at most, as `List::close` does.
const SLOWEST: Duration = Duration::from_secs(10);

/// Says that what was being closed is done, or that the thread which did it is gone.
#[derive(Debug)]
pub struct Closing(Arc<AtomicBool>);

/// What is still being closed. Who closes the last shell of a window right after the others would find those there, and
/// take the window for one that is in use.
#[derive(Clone, Debug, Default)]
pub struct Closings(Vec<Arc<AtomicBool>>);

impl Closings {
    /// Notes that something begins to close. It's over when the result is dropped.
    #[must_use]
    pub fn begin(&mut self) -> Closing {
        let is_done = Arc::new(AtomicBool::new(false));
        self.0.retain(|one| !one.load(Relaxed));
        self.0.push(Arc::clone(&is_done));
        Closing(is_done)
    }

    /// Waits until all that had begun is over, or until the caller `gives_up`.
    pub fn wait(&self, gives_up: impl Fn() -> bool) {
        while !gives_up() && self.0.iter().any(|one| !one.load(Relaxed)) {
            thread::sleep(MOMENT);
        }
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// Whether a shell can end without a loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Ready {
    Now,
    /// It has just begun, or its window is still leaving.
    Soon,
    Never,
}

/// A shell that is being closed.
struct Leaving {
    number: u32,
    /// It was seen running.
    had_shell: bool,
    /// It was only waited for since nobody ever gave it anything, so it ends only if that's still so.
    untouched: bool,
}

impl Leaving {
    const fn new(number: u32) -> Self {
        Self { number, had_shell: false, untouched: false }
    }
}

impl Pane {
    /// Whether it's the user's own shell, and nothing says that somebody will want it again.
    pub(crate) const fn is_only_a_shell(&self) -> bool {
        self.damage.is_none()
            && self.command.is_empty()
            && !self.kept
            && self.ended.is_none()
            && self.conversation.is_none()
    }
}

impl List {
    /// Closes one shell of a split window. If it only waits at its prompt, it ends, whatever its session is called. Any
    /// other goes on as a window of its own, the last of the session. `app` is who closes it, by the name that it has in
    /// `note_tabs`: if another one has that session in a tab, the shell goes on too. True if it ended.
    ///
    /// One that shows alone by now stays as it is. Whoever can't wait for a shell that may end soon `gives_up`.
    ///
    ///  # Errors
    ///  When the list can't be read or changed. Then the shell is still where it was.
    pub fn close_split(&self, number: u32, app: &str, gives_up: impl Fn() -> bool) -> io::Result<bool> {
        let may = |list: &Self, number| list.may_end_split(number, app);
        let mut leaving = [Leaving::new(number)];
        // Whatever can't be found out is no reason to end it, nor to leave it where its user doesn't want it.
        if self.wait_until_ready(&mut leaving, false, may, gives_up).unwrap_or_default()
            && self.end_if(number, may, leaving[0].untouched).unwrap_or_default()
        {
            return Ok(true);
        }
        if self.shells_beside(number)?.len() > 1 {
            self.break_off(number)?.map_err(io::Error::other)?;
        }
        Ok(false)
    }

    /// Does what `close` does, for a window whose tab was closed. If it's split, its shells end only if all of them may
    /// end: no single one leaves a window that its user may want back as it was. One that got busy in the last moment
    /// stays. True if all are gone.
    ///
    ///  # Errors
    ///  As `close`.
    pub fn close_window(&self, number: u32, asleep_too: bool, gives_up: impl Fn() -> bool) -> io::Result<bool> {
        let panes = self.shells_beside(number)?;
        if panes.len() < 2 {
            return self.close(number, asleep_too, gives_up);
        }
        let mut leaving: Vec<_> = panes.into_iter().map(Leaving::new).collect();
        let is_ready = self.wait_until_ready(&mut leaving, asleep_too, Self::may_end_together, gives_up)?;
        if is_ready { self.end_together(&leaving, asleep_too) } else { Ok(false) }
    }

    /// The same as `end_plain`, for a window that may be split. It doesn't wait for a shell that has just begun.
    ///
    ///  # Errors
    ///  As `end_plain`.
    pub fn end_plain_window(&self, number: u32) -> io::Result<bool> {
        let panes = self.shells_beside(number)?;
        if panes.len() < 2 {
            return self.end_plain(number);
        }
        self.end_together(&panes.into_iter().map(Leaving::new).collect::<Vec<_>>(), false)
    }

    /// Whether `end_plain_window` would end it now if it had no tab, as far as can be told without waiting.
    #[must_use]
    pub fn is_idle_plain_window(&self, number: u32) -> bool {
        let panes = self.shells_beside(number).unwrap_or_default();
        if panes.len() < 2 {
            return self.is_idle_plain(number);
        }
        panes.iter().all(|pane| self.may_go_together(*pane).unwrap_or_default() && self.is_idle(*pane))
    }

    /// This one, and those that show with it. Empty if it's gone.
    ///
    ///  # Errors
    ///  When the list can't be read.
    pub fn shells_beside(&self, number: u32) -> io::Result<Vec<u32>> {
        let (panes, splits) = self.read_windows()?;
        let windows = Windows::of(&panes, &splits);
        Ok(windows.of_pane(number).map_or_default(|window| window.panes().map(|pane| pane.number).collect()))
    }

    /// Looks at all of them before the first one ends.
    fn end_together(&self, leaving: &[Leaving], asleep_too: bool) -> io::Result<bool> {
        for &Leaving { number, untouched, .. } in leaving {
            let is_free = || !untouched || matches!(self.touched_within(number, PATIENCE), Ok(Some(false)));
            let is_idle = || self.is_out_of_sight(number) && self.is_idle(number) && is_free();
            let is_ready = if self.process(number)?.is_none() { asleep_too } else { is_idle() };
            if !self.may_end_together(number)? || !is_ready {
                return Ok(false);
            }
        }
        let mut all = true;
        for &Leaving { number, untouched, .. } in leaving {
            all &= if asleep_too && self.process(number)?.is_none() {
                self.drop_if(number, Self::may_end_together)?
            } else {
                self.end_if(number, Self::may_end_together, untouched)?
            };
        }
        Ok(all)
    }

    /// Waits for shells that may all end soon. False as soon as one of them has a reason to go on.
    fn wait_until_ready(
        &self,
        leaving: &mut [Leaving],
        asleep_too: bool,
        may: impl Fn(&Self, u32) -> io::Result<bool>,
        gives_up: impl Fn() -> bool,
    ) -> io::Result<bool> {
        let late = Instant::now() + SLOWEST;
        let mut before = Ready::Soon;
        loop {
            let mut now = Ready::Now;
            for one in &mut *leaving {
                if !may(self, one.number)? {
                    return Ok(false);
                }
                now = now.max(self.readiness(one, asleep_too)?);
            }
            // What it waited for may have happened between two of these questions, so one more look decides.
            let is_over = now == Ready::Never && before == Ready::Never || Instant::now() > late || gives_up();
            if now == Ready::Now || is_over {
                return Ok(now == Ready::Now);
            }
            before = now;
            thread::sleep(AGAIN);
        }
    }

    fn readiness(&self, one: &mut Leaving, asleep_too: bool) -> io::Result<Ready> {
        let Some(server) = self.process(one.number)? else {
            // If it was seen running, somebody put it to sleep since.
            return Ok(if asleep_too && !one.had_shell { Ready::Now } else { Ready::Never });
        };
        one.had_shell |= sofya_kernel::child(server)?.is_some();
        let (is_idle, is_shown) = (self.is_idle(one.number), self.may_be_shown(one.number));
        Ok(if is_idle && !is_shown {
            Ready::Now
        } else if is_idle || !one.had_shell || self.is_new(one.number) {
            Ready::Soon
        } else {
            // As in `List::close`: one that nobody ever gave anything only runs its startup files, however long they
            // take, and one that doesn't answer in time may still say so before it ends.
            let may_be = !matches!(self.touched_within(one.number, PATIENCE), Ok(Some(true) | None));
            one.untouched |= may_be;
            if may_be { Ready::Soon } else { Ready::Never }
        })
    }

    /// Whether this shell may end as a part of its window, when the tab of that is closed: nobody named it, and no app
    /// has a tab with any of its shells.
    fn may_end_together(&self, number: u32) -> io::Result<bool> {
        if !self.may_go_together(number)? {
            return Ok(false);
        }
        for pane in self.shells_beside(number)? {
            if self.has_tab(pane)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn may_go_together(&self, number: u32) -> io::Result<bool> {
        let (panes, splits) = (self.read_all()?, self.splits()?);
        let windows = Windows::of(&panes, &splits);
        // One that can't be read may be another window of this session.
        let is_known = splits.damage().is_none() && panes.iter().all(|pane| pane.damage.is_none());
        let pane = windows.pane(number);
        Ok(is_known
            && !self.is_way(number)?
            && pane.is_some_and(|pane| pane.is_only_a_shell() && windows.is_plain(&pane.session)))
    }

    /// Whether this shell may end by itself when `app` closes it, and the others of its window go on. Its user sees what
    /// the session is called, and closed only this, so the name is no reason to keep it.
    fn may_end_split(&self, number: u32, app: &str) -> io::Result<bool> {
        let (panes, splits) = (self.read_all()?, self.splits()?);
        let windows = Windows::of(&panes, &splits);
        let Some(window) = windows.of_pane(number).filter(|window| window.is_split()) else { return Ok(false) };
        let pane = window.panes().find(|pane| pane.number == number);
        let session: Vec<_> =
            windows.session(window.session()).flat_map(Window::panes).map(|pane| pane.number).collect();
        Ok(splits.damage().is_none()
            && pane.is_some_and(Pane::is_only_a_shell)
            && !self.is_way(number)?
            && !self.has_tab_elsewhere(app, &session)?)
    }
}
