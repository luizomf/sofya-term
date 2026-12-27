//! What there is to click in the rows of tabs and of windows, kept still for whoever is about to click: what
//! comes or goes by itself waits until the mouse does.

use std::time::{Duration, Instant};

/// After the mouse moved, how long its user may be on the way to something.
const MOVING: Duration = Duration::from_millis(300);
/// The same, once it's on one of the rows.
const CHOOSING: Duration = Duration::from_secs(2);

/// Something to click.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    /// No other ever has it.
    pub id: u64,
    pub text: String,
    /// Something was printed since somebody was there.
    pub printed: bool,
    pub rang: bool,
    pub asleep: bool,
}

/// The targets of both rows, and which of them are in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub tabs: Vec<Target>,
    pub tab: u64,
    /// Those of the tab in front.
    pub windows: Vec<Target>,
    pub window: u64,
}

impl Rows {
    fn has_same_targets(&self, other: &Self) -> bool {
        let ids = |targets: &[Target]| targets.iter().map(|target| target.id).collect::<Vec<_>>();
        ids(&self.tabs) == ids(&other.tabs) && ids(&self.windows) == ids(&other.windows)
    }

    /// Takes what doesn't move anything.
    fn renew(&mut self, new: &Self) {
        for (old, new) in [(&mut self.tabs, &new.tabs), (&mut self.windows, &new.windows)] {
            for old in old {
                if let Some(new) = new.iter().find(|new| new.id == old.id) {
                    old.clone_from(new);
                }
            }
        }
        if self.tabs.iter().any(|tab| tab.id == new.tab) {
            self.tab = new.tab;
        }
        if self.windows.iter().any(|window| window.id == new.window) {
            self.window = new.window;
        }
    }
}

#[derive(Debug, Default)]
pub struct Still {
    shown: Rows,
    /// What they will be.
    next: Option<Rows>,
    /// Until when they stay as they are.
    until: Option<Instant>,
}

impl Still {
    /// What is painted, and so what a click is on.
    pub const fn shown(&self) -> &Rows {
        &self.shown
    }

    /// `asked` tells whether its user did this, and expects to see it.
    pub fn set(&mut self, rows: Rows, asked: bool, now: Instant) {
        self.next = None;
        if asked || self.shown.has_same_targets(&rows) || self.until.is_none_or(|until| until <= now) {
            self.shown = rows;
        } else {
            self.shown.renew(&rows);
            self.next = Some(rows);
        }
    }

    /// The mouse did, and is on one of the rows or not.
    pub fn moved(&mut self, on_row: bool, now: Instant) {
        self.until = Some(now + if on_row { CHOOSING } else { MOVING });
    }

    /// Changes what waited, if it's time. False if there's nothing to change.
    pub fn settle(&mut self, now: Instant) -> bool {
        let next = if self.due().is_some_and(|due| due <= now) { self.next.take() } else { None };
        let settles = next.is_some();
        self.shown = next.unwrap_or_else(|| std::mem::take(&mut self.shown));
        settles
    }

    /// When there's something to change.
    pub fn due(&self) -> Option<Instant> {
        self.next.as_ref().and(self.until)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(windows: &[(u64, &str)]) -> Rows {
        let target = |(id, text): &(u64, &str)| Target { id: *id, text: (*text).into(), ..Target::default() };
        Rows { windows: windows.iter().map(target).collect(), window: 1, ..Rows::default() }
    }

    fn ids(still: &Still) -> Vec<u64> {
        still.shown().windows.iter().map(|window| window.id).collect()
    }

    #[test]
    fn a_window_that_ends_by_itself_leaves_the_row_only_when_the_mouse_is_still() {
        let (mut still, start) = (Still::default(), Instant::now());
        still.set(rows(&[(1, "a"), (2, "b"), (3, "c")]), false, start);
        still.moved(true, start);
        still.set(rows(&[(1, "a"), (3, "new name")]), false, start + MOVING);
        assert_eq!(ids(&still), [1, 2, 3], "the third is still where it was");
        assert_eq!(still.shown().windows[2].text, "new name", "which moves nothing");
        assert_eq!(still.due(), Some(start + CHOOSING));
        assert!(!still.settle(start + MOVING));
        still.moved(true, start + CHOOSING);
        assert!(!still.settle(start + CHOOSING), "it moved again");
        assert!(still.settle(start + 2 * CHOOSING));
        assert_eq!((ids(&still), still.due()), (vec![1, 3], None));
        assert!(!still.settle(start + 3 * CHOOSING));
    }

    #[test]
    fn a_mouse_on_its_way_to_the_row_counts_too_but_for_less() {
        let (mut still, start) = (Still::default(), Instant::now());
        still.moved(false, start);
        still.set(rows(&[(1, "a"), (2, "b")]), false, start);
        assert!(ids(&still).is_empty(), "it would show up under it");
        assert!(still.settle(start + MOVING));
        assert_eq!(ids(&still), [1, 2]);
    }

    #[test]
    fn what_its_user_asked_for_does_not_wait() {
        let (mut still, start) = (Still::default(), Instant::now());
        still.moved(true, start);
        still.set(rows(&[(1, "a"), (2, "b")]), true, start);
        assert_eq!(ids(&still), [1, 2]);
        still.set(rows(&[(1, "a")]), false, start);
        still.set(rows(&[(1, "a"), (2, "b")]), false, start);
        assert_eq!(still.due(), None, "it came back before anyone saw it go");
    }
}
