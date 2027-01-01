//! Back and forth between the windows that were used last, with Control and the key above Tab. A tap goes to the one
//! from before. While Control stays down, a card lists them by their last use, and each tap goes one down. Letting go
//! of Control goes there. This knows no window and no clock.
//!
//! Until then nobody was in any of them: nothing is shown but the list, which doesn't change meanwhile.

use std::time::{Duration, Instant};

use crate::walk::{Walk, Way};

/// Whoever lets go before this only wants the one from before, and sees no list. An easy tap takes some 150 ms until
/// Control is up too, and a list that only flashes would be worse than one that comes a little late.
const TAP: Duration = Duration::from_millis(200);

#[derive(Debug)]
pub struct Recent {
    walk: Walk,
    lit: u32,
    /// When to show the list. None once it shows.
    shows: Option<Instant>,
    let_go: bool,
}

impl Recent {
    /// `order` has the panes that are awake by their last use, and `here` is where the user is. None if there's nowhere
    /// else to go.
    pub fn begin(order: &[u32], here: u32, way: Way, now: Instant, is_awake: impl Fn(u32) -> bool) -> Option<Self> {
        let mut walk = Walk::default();
        let lit = walk.next(order, Some(here), way, is_awake)?;
        Some(Self { walk, lit, shows: Some(now + TAP), let_go: false })
    }

    /// Another tap, which is for somebody who wants to see where it goes.
    pub fn go_on(&mut self, way: Way, now: Instant, is_awake: impl Fn(u32) -> bool) {
        self.lit = self.walk.next(&[], Some(self.lit), way, is_awake).unwrap_or(self.lit);
        self.shows = self.shows.map(|_| now);
    }

    /// The mouse chose this one. The next tap goes on from there.
    pub const fn light(&mut self, pane: u32) {
        self.lit = pane;
    }

    pub const fn lit(&self) -> u32 {
        self.lit
    }

    pub fn order(&self) -> &[u32] {
        self.walk.order()
    }

    /// When to ask again whether the list shows.
    pub fn due(&self) -> Option<Instant> {
        self.shows.filter(|_| !self.let_go)
    }

    /// Whether the list shows now. It doesn't begin to once Control is up.
    pub fn shows(&mut self, now: Instant) -> bool {
        self.shows = self.shows.filter(|shows| self.let_go || *shows > now);
        self.shows.is_none()
    }

    /// Notes that Control is up. Going there can wait for the next event: when the keyboard goes to another app, winit
    /// first says that no modifier is down, and only then that the window lost the keyboard.
    pub const fn let_go(&mut self) {
        self.let_go = true;
    }

    pub const fn is_let_go(&self) -> bool {
        self.let_go
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORDER: [u32; 4] = [7, 3, 9, 1];

    fn begin(way: Way, now: Instant) -> Recent {
        Recent::begin(&ORDER, 7, way, now, |_| true).unwrap()
    }

    #[test]
    fn a_tap_goes_to_the_one_before_and_more_go_on_from_there() {
        let now = Instant::now();
        let mut recent = begin(Way::Down, now);
        let mut go = |way| {
            recent.go_on(way, now, |_| true);
            recent.lit()
        };
        assert_eq!([Way::Down, Way::Down, Way::Down, Way::Down].map(&mut go), [9, 1, 7, 3], "round, by where they are");
        assert_eq!([Way::Up, Way::Up].map(&mut go), [7, 1]);
        recent.light(3);
        recent.go_on(Way::Down, now, |_| true);
        assert_eq!(recent.lit(), 9, "on from where the mouse was");
        assert_eq!(begin(Way::Down, now).lit(), 3);
        assert_eq!(begin(Way::Up, now).lit(), 1, "the one that was used longest ago");
    }

    #[test]
    fn it_leads_to_none_that_sleeps() {
        let now = Instant::now();
        let mut recent = Recent::begin(&ORDER, 7, Way::Down, now, |pane| pane != 3).unwrap();
        assert_eq!(recent.lit(), 9);
        recent.go_on(Way::Down, now, |pane| pane == 9);
        assert_eq!(recent.lit(), 9, "the others went to sleep meanwhile");
        assert!(Recent::begin(&ORDER, 7, Way::Down, now, |pane| pane == 7).is_none());
        let from_one_that_sleeps = Recent::begin(&ORDER[1..], 7, Way::Down, now, |_| true).unwrap();
        assert_eq!(from_one_that_sleeps.lit(), 3, "the last one where they were");
    }

    #[test]
    fn the_list_shows_once_control_is_held_or_the_key_comes_again() {
        let now = Instant::now();
        let mut recent = begin(Way::Down, now);
        assert!(!recent.shows(now));
        assert_eq!(recent.due(), Some(now + TAP));
        assert!(recent.shows(now + TAP));
        assert_eq!(recent.due(), None, "it shows from now on");
        let mut recent = begin(Way::Down, now);
        recent.go_on(Way::Down, now, |_| true);
        assert!(recent.shows(now), "nobody taps twice to go back to one");
        recent.go_on(Way::Down, now, |_| true);
        assert!(recent.shows(now));
    }

    #[test]
    fn no_list_flashes_when_a_tap_is_over() {
        let now = Instant::now();
        let mut recent = begin(Way::Down, now);
        recent.let_go();
        assert!(!recent.shows(now + 2 * TAP), "the next event, which goes there, may come late");
        assert_eq!(recent.due(), None, "or it would be asked again and again");
    }
}
