//! How the shell is, for those who don't look at it.

use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

use rustix::process::Pid;
use sofya_wire::Status;

/// It takes some questions to the kernel, so no more often than this.
const PACE: Duration = Duration::from_millis(100);
/// A program may start, or a folder change, after the last thing that was printed.
const LAST_LOOK: Duration = Duration::from_millis(500);

/// The status, and when to look at it again.
#[derive(Default)]
pub struct Watched {
    /// As it was at the last look.
    pub status: Status,
    /// Since a window showed it.
    pub printed: bool,
    pub rang: bool,
    last: Option<Instant>,
    due: Option<Instant>,
    /// Nothing happened since the look that is due was planned.
    settled: bool,
}

impl Watched {
    /// Something happened: it may be another by now.
    pub fn stir(&mut self) {
        let next = self.last.map_or_else(Instant::now, |last| last + PACE);
        self.due = Some(self.due.filter(|_| !self.settled).map_or(next, |due| due.min(next)));
        self.settled = false;
    }

    pub fn wait(&self) -> Option<Duration> {
        self.due.map(|due| due.saturating_duration_since(Instant::now()))
    }

    pub fn is_due(&self) -> bool {
        self.wait().is_some_and(|wait| wait.is_zero())
    }

    /// Looks again: at what the kernel knows of the shell and of the process in front of it, and the rest.
    pub fn look(&mut self, shell: Option<Pid>, front: Option<Pid>, title: String, shown: bool) {
        let now = Instant::now();
        self.last = Some(now);
        (self.due, self.settled) = if self.settled { (None, false) } else { (Some(now + LAST_LOOK), true) };
        let number = |process: Pid| process.as_raw_nonzero().get().unsigned_abs();
        let shell = shell.map(number);
        let folder = shell.and_then(sofya_kernel::cwd).map(OsString::from).or_else(|| self.status.folder.take());
        let programs = front.map_or_default(|front| programs(number(front)));
        self.status = Status { shell, folder, programs, title, shown, printed: self.printed, rang: self.rang };
    }
}

/// Of a process group, by the names of their files. The one that gives it its number comes first.
fn programs(group: u32) -> Vec<String> {
    let mut members = sofya_kernel::members(group);
    members.sort_by_key(|member| (*member != group, *member));
    let name = |process| Some(sofya_kernel::program(process)?.file_name()?.to_string_lossy().into_owned());
    members.into_iter().filter_map(name).collect()
}
