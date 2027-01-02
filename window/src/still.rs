//! Keeps the rows of tabs and of panes still while somebody may be about to click: what changes by itself waits until
//! the mouse rests.

use std::{
    mem,
    time::{Duration, Instant},
};

use sofya_panes::agents::Agent;

use crate::signs::State;

/// How long after the mouse moved somebody may still be on their way to something.
const MOVING: Duration = Duration::from_millis(300);
/// The same, once the mouse is on one of the rows.
const CHOOSING: Duration = Duration::from_secs(2);

/// A tab or a pane in its row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Target {
    /// Never used again.
    pub id: u64,
    pub text: String,
    /// What Sofya knows of where a tab is, such as ` · machine`. It's written after the text and is never what gets cut.
    pub known: String,
    /// Nothing moves when only this changes.
    pub state: Option<State>,
    pub asleep: bool,
    /// The agent in each shell that shows with others there, or none for any other program.
    pub inside: Vec<Option<&'static Agent>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rows {
    pub tabs: Vec<Target>,
    pub tab: u64,
    /// The name of the session in front. Empty if it has none.
    pub session: String,
    /// The panes of the tab in front. None if that is plain, and has no row for them.
    pub windows: Vec<Target>,
    pub window: u64,
}

impl Rows {
    /// Whether nothing moved. A pane is as wide as its name, but all tabs have the same width.
    fn has_same_places(&self, other: &Self) -> bool {
        let tabs = |rows: &Self| rows.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
        let window = |window: &Target| (window.id, window.text.clone());
        let windows = |rows: &Self| rows.windows.iter().map(window).collect::<Vec<_>>();
        tabs(self) == tabs(other) && windows(self) == windows(other)
    }

    /// Takes the changes that move nothing.
    fn renew(&mut self, new: &Self) {
        for old in &mut self.tabs {
            if let Some(new) = new.tabs.iter().find(|new| new.id == old.id) {
                old.clone_from(new);
            }
        }
        for old in &mut self.windows {
            if let Some(new) = new.windows.iter().find(|new| new.id == old.id) {
                *old = Target { text: mem::take(&mut old.text), ..new.clone() };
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
    /// What waits to be shown.
    next: Option<Rows>,
    /// Until when nothing may move.
    until: Option<Instant>,
}

impl Still {
    /// What is painted, and so what a click is on.
    pub const fn shown(&self) -> &Rows {
        &self.shown
    }

    /// `asked` tells whether the user did this and expects to see it at once.
    pub fn set(&mut self, rows: Rows, asked: bool, now: Instant) {
        self.next = None;
        if asked || self.shown.has_same_places(&rows) || self.until.is_none_or(|until| until <= now) {
            self.shown = rows;
        } else {
            self.shown.renew(&rows);
            self.next = Some(rows);
        }
    }

    /// The mouse moved. `on_row` tells whether it's on one of the rows.
    pub fn moved(&mut self, on_row: bool, now: Instant) {
        self.until = Some(now + if on_row { CHOOSING } else { MOVING });
    }

    /// Shows what waited, if it's time. False if nothing changes.
    pub fn settle(&mut self, now: Instant) -> bool {
        let next = if self.due().is_some_and(|due| due <= now) { self.next.take() } else { None };
        let settles = next.is_some();
        self.shown = next.unwrap_or_else(|| mem::take(&mut self.shown));
        settles
    }

    /// When something that waits is due.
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
        renamed.windows[0].state = Some(State::Rang);
        still.set(renamed, false, start + MOVING);
        assert_eq!(ids(&still), [1, 2, 3], "the third is still where it was");
        let first = &still.shown().windows[0];
        assert_eq!(
            (first.text.as_str(), first.state),
            ("a", Some(State::Rang)),
            "a name moves the others, and a sign none"
        );
        assert_eq!(still.due(), Some(start + CHOOSING));
        assert!(!still.settle(start + MOVING));
        still.moved(true, start + CHOOSING);
        assert!(!still.settle(start + CHOOSING), "it moved again");
        assert!(still.settle(start + 2 * CHOOSING));
        assert_eq!((ids(&still), still.due()), (vec![1, 3], None));
        assert_eq!(still.shown().windows[0].text, "a longer name");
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
