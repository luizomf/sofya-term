//! Where somebody was in this app, until the list says it. Whoever changes the list has it for themselves meanwhile, and no
//! window waits for them: what it had to say waits here, with when that was, and its user goes on.

use std::{
    io::{self, ErrorKind},
    mem,
    time::{Duration, Instant, SystemTime},
};

use sofya_panes::List;

/// How long until the list may be free again.
const LATER: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Visits {
    /// In the order that they went there.
    waiting: Vec<(u32, SystemTime)>,
    /// When to try again.
    due: Option<Instant>,
}

impl Visits {
    /// Somebody is in this window, since `at`.
    pub fn add(&mut self, pane: u32, at: SystemTime) {
        self.waiting.push((pane, at));
        self.due = Some(Instant::now());
    }

    /// Writes down all that wait, if it's time.
    pub fn write(&mut self, list: &List) -> io::Result<()> {
        if self.due.take_if(|due| *due <= Instant::now()).is_none() {
            return Ok(());
        }
        match list.without_waiting().note_visits(&self.waiting) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                self.due = Some(Instant::now() + LATER);
                Ok(())
            }
            // Of one that ended meanwhile there's nothing to say.
            written => {
                mem::take(&mut self.waiting);
                written.map(drop)
            }
        }
    }

    pub const fn due(&self) -> Option<Instant> {
        self.due
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process, thread};

    use sofya_panes::Pane;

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
        thread::sleep(Duration::from_millis(5));
        list.visit(3).unwrap(); // by another program, before these can be written down
        thread::sleep(LATER);
        assert_eq!((visits.write(&list).unwrap(), visits.due()), ((), None));
        assert_eq!(in_order(&list), [1, 2, 3], "each when it was");
        fs::remove_dir_all(state).unwrap();
    }
}
