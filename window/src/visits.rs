//! Visits to panes that aren't in the list yet. While another program changes the list it's locked, and no window
//! should wait for that. So a visit waits here, with its time.

use std::{
    io::{self, ErrorKind},
    mem,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use sofya_panes::{List, Pane};

const LATER: Duration = Duration::from_millis(100);

#[derive(Clone, Default)]
pub struct Visits {
    waiting: Vec<(u32, SystemTime)>,
    due: Option<Instant>,
}

impl Visits {
    pub fn add(&mut self, pane: u32, at: SystemTime) {
        self.waiting.push((pane, at));
        self.due = Some(Instant::now());
    }

    /// Writes all of them to the list, if it's time.
    pub fn write(&mut self, list: &List) -> io::Result<()> {
        if self.due.take_if(|due| *due <= Instant::now()).is_none() {
            return Ok(());
        }
        match list.without_waiting().note_visits(&self.waiting) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                self.due = Some(Instant::now() + LATER);
                Ok(())
            }
            // If a pane has ended meanwhile, there's nothing to note.
            written => {
                mem::take(&mut self.waiting);
                written.map(drop)
            }
        }
    }

    /// Adds the waiting visits to these panes, for whoever looks for the last one: the list may be locked for long.
    pub fn tell(&self, panes: &mut [Pane]) {
        for (number, at) in &self.waiting {
            let at = at.duration_since(UNIX_EPOCH).map_or(0, |at| at.as_millis());
            let at = u64::try_from(at).unwrap_or(u64::MAX);
            panes.iter_mut().filter(|pane| pane.number == *number).for_each(|pane| pane.visited = pane.visited.max(at));
        }
    }

    pub const fn due(&self) -> Option<Instant> {
        self.due
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process, thread};

    use super::*;

    #[test]
    fn a_visit_that_waits_for_the_list_keeps_its_window_and_its_time() {
        let state = env::temp_dir().join(format!("sofya-visits-{}", process::id()));
        let list = List::at(&state).unwrap();
        for _ in 0..3 {
            list.add(|_| Ok::<_, io::Error>(Pane::default())).unwrap();
        }
        let mut visits = Visits::default();
        let in_order = |list: &List| {
            let mut panes = list.read().unwrap();
            panes.sort_by_key(|pane| pane.visited);
            panes.into_iter().filter(|pane| pane.visited > 0).map(|pane| pane.number).collect::<Vec<_>>()
        };
        let mut go = |pane, list: &List| {
            visits.add(pane, SystemTime::now());
            visits.write(list).unwrap();
            visits.due()
        };
        let taken = list.change(|_| [go(1, &list), go(2, &list)]).unwrap();
        assert!(taken.iter().all(Option::is_some) && in_order(&list).is_empty(), "somebody has the list");
        let mut panes = list.read().unwrap();
        visits.tell(&mut panes);
        assert_eq!(sofya_panes::last(&panes).map(|pane| pane.number), Some(2), "who asks knows of them");
        thread::sleep(Duration::from_millis(5));
        list.visit(3).unwrap(); // by another program, before the waiting ones are written
        thread::sleep(LATER);
        assert_eq!((visits.write(&list).unwrap(), visits.due()), ((), None));
        assert_eq!(in_order(&list), [1, 2, 3], "each when it was");
        fs::remove_dir_all(state).unwrap();
    }
}
