//! How the shell is, for those who don't look at it.

use std::{
    ffi::OsString,
    time::{Duration, Instant},
};

use rustix::process::Pid;
use sofya_wire::Status;

/// It takes some questions to the kernel, so no more often than this.
const PACE: Duration = Duration::from_millis(100);
/// The same, after so many looks that found nothing new, as in a film.
const SLOW_PACE: Duration = Duration::from_millis(500);
const MANY: u8 = 10;
/// A look waits so long for something else to wake the server, which a film does at each frame: to wake up
/// only for this costs more than the look.
const SLACK: Duration = Duration::from_millis(50);
/// A program may start, or a folder change, after the last thing that was printed. By then it also had time to end after its last
/// words: see `Session::forget_words`.
pub const LAST_LOOK: Duration = Duration::from_millis(500);

/// The status, and when to look at it again.
#[derive(Default)]
pub struct Watched {
    /// As it was at the last look.
    pub status: Status,
    /// The process group that was in front then. Another one may look the same: one `ssh` after another.
    pub front: Option<Pid>,
    /// Since a window showed it.
    pub printed: bool,
    pub rang: bool,
    last: Option<Instant>,
    due: Option<Instant>,
    /// Nothing happened since the look that is due was planned.
    settled: bool,
    /// The last looks that found nothing new.
    unchanged: u8,
}

impl Watched {
    /// Something happened: it may be another by now.
    pub fn stir(&mut self) {
        let pace = if self.unchanged >= MANY { SLOW_PACE } else { PACE };
        let next = self.last.map_or_else(Instant::now, |last| last + pace);
        self.due = Some(self.due.filter(|_| !self.settled).map_or(next, |due| due.min(next)));
        self.settled = false;
    }

    /// Something happened that somebody waits to see.
    pub fn hurry(&mut self) {
        self.unchanged = 0;
        self.stir();
    }

    /// How long to sleep at most. It may be due before that, for a server that's awake.
    pub fn wait(&self) -> Option<Duration> {
        self.due.map(|due| (due + SLACK).saturating_duration_since(Instant::now()))
    }

    pub fn is_due(&self) -> bool {
        self.due.is_some_and(|due| due <= Instant::now())
    }

    /// Looks again: at what the kernel knows of the shell and of the process in front of it, and the rest.
    pub fn look(&mut self, shell: Option<Pid>, front: Option<Pid>, title: String, shown: bool) {
        let now = Instant::now();
        self.last = Some(now);
        (self.due, self.settled) = if self.settled { (None, false) } else { (Some(now + LAST_LOOK), true) };
        let number = |process: Pid| process.as_raw_nonzero().get().unsigned_abs();
        let shell = shell.map(number);
        let folder = shell.and_then(sofya_kernel::cwd).map(OsString::from).or_else(|| self.status.folder.clone());
        let programs = front.map_or_default(|front| programs(number(front)));
        let status = Status { shell, folder, programs, title, shown, printed: self.printed, rang: self.rang };
        self.unchanged =
            if status == self.status && front == self.front { self.unchanged.saturating_add(1) } else { 0 };
        (self.status, self.front) = (status, front);
    }
}

/// Of a process group, by the names of their files. The one that gives it its number comes first.
fn programs(group: u32) -> Vec<String> {
    let mut members = sofya_kernel::members(group);
    members.sort_by_key(|member| (*member != group, *member));
    let name = |process| Some(sofya_kernel::program(process)?.file_name()?.to_string_lossy().into_owned());
    members.into_iter().filter_map(name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_film_is_looked_at_less_often_until_somebody_types() {
        let mut watched = Watched::default();
        let pace = |watched: &mut Watched, title: &str| {
            watched.look(None, None, title.into(), true);
            watched.stir();
            watched.due.unwrap() - watched.last.unwrap()
        };
        assert_eq!(pace(&mut watched, "film"), PACE);
        for _ in 1..MANY {
            assert_eq!(pace(&mut watched, "film"), PACE);
        }
        assert_eq!(pace(&mut watched, "film"), SLOW_PACE);
        watched.hurry();
        assert_eq!(watched.due.unwrap() - watched.last.unwrap(), PACE);
        assert_eq!(pace(&mut watched, "film"), PACE);
    }
}
