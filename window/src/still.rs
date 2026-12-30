//! What there is to click in the rows of tabs and of windows, kept still for whoever is about to click: what
//! comes or goes by itself waits until the mouse does.

use std::{
    mem,
    time::{Duration, Instant},
};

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
    pub call: Option<Call>,
    pub asleep: bool,
}

/// How a window calls its user. Of two, what shows is the greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Call {
    /// Or its agent answered.
    Rang,
    /// Its agent asks something.
    Needs,
}

/// The targets of both rows, and which of them are in front.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub tabs: Vec<Target>,
    pub tab: u64,
    /// The one of the tab in front, by its name. Empty if nobody gave one.
    pub session: String,
    /// Those of the tab in front. None if that is plain, and then there's no row for them.
    pub windows: Vec<Target>,
    pub window: u64,
}

impl Rows {
    /// Whether each is where it was. A window has as much room as its name and its call take, and a tab as
    /// much as the others.
    fn has_same_places(&self, other: &Self) -> bool {
        let tabs = |rows: &Self| rows.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
        let window = |window: &Target| (window.id, window.text.clone(), window.call.is_some());
        let windows = |rows: &Self| rows.windows.iter().map(window).collect::<Vec<_>>();
        tabs(self) == tabs(other) && windows(self) == windows(other)
    }

    /// Takes what doesn't move anything.
    fn renew(&mut self, new: &Self) {
        for old in &mut self.tabs {
            if let Some(new) = new.tabs.iter().find(|new| new.id == old.id) {
                old.clone_from(new);
            }
        }
        for old in &mut self.windows {
            if let Some(new) = new.windows.iter().find(|new| new.id == old.id) {
                // One takes the place of the other, and the first or the last of them moves the names.
                let call = if old.call.is_some() == new.call.is_some() { new.call } else { old.call };
                *old = Target { text: mem::take(&mut old.text), call, ..new.clone() };
            }
        }
        self.session.clone_from(&new.session);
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
        if asked || self.shown.has_same_places(&rows) || self.until.is_none_or(|until| until <= now) {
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
        self.shown = next.unwrap_or_else(|| mem::take(&mut self.shown));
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
        let mut renamed = rows(&[(1, "a longer name"), (3, "c")]);
        (renamed.windows[0].call, renamed.windows[0].printed) = (Some(Call::Rang), true);
        still.set(renamed, false, start + MOVING);
        assert_eq!(ids(&still), [1, 2, 3], "the third is still where it was");
        let first = &still.shown().windows[0];
        assert_eq!((first.text.as_str(), first.call), ("a", None), "a name moves the others, and so does a bell");
        assert!(first.printed, "that moves nothing");
        assert_eq!(still.due(), Some(start + CHOOSING));
        assert!(!still.settle(start + MOVING));
        still.moved(true, start + CHOOSING);
        assert!(!still.settle(start + CHOOSING), "it moved again");
        assert!(still.settle(start + 2 * CHOOSING));
        assert_eq!((ids(&still), still.due()), (vec![1, 3], None));
        let first = &still.shown().windows[0];
        assert_eq!((first.text.as_str(), first.call), ("a longer name", Some(Call::Rang)));
        let mut asks = still.shown().clone();
        asks.windows[0].call = Some(Call::Needs);
        still.moved(true, start + 2 * CHOOSING);
        still.set(asks, false, start + 2 * CHOOSING);
        assert_eq!(still.shown().windows[0].call, Some(Call::Needs), "in the place of the bell");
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
