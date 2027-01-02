//! Going through the windows that are awake one by one, as the panel lists them. This knows no window and no clock.
//!
//! The order is the one from when the walk began, whatever happens to the windows meanwhile: an agent that needs its
//! user, or no longer does, changes its place in the panel, and a walk in an order that moves would skip some and come
//! back to others.
//!
//! Most windows on the way are only in front for a moment. That doesn't count as having seen them, or a walk would take
//! away the check of an answer that nobody read.

use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

/// How long the order holds after a step. Long enough to look at what a window shows before the next one.
const HOLD: Duration = Duration::from_secs(10);
/// Whoever stays this long in a window has seen it.
const GLANCE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Down,
    Up,
}

/// The pane that somebody came to last, and when.
#[derive(Clone, Copy, Debug)]
pub struct Landing {
    pane: u32,
    since: Instant,
}

impl Landing {
    /// Whether its user has just come to this pane, and may go on.
    pub fn passes(self, pane: u32, now: Instant) -> bool {
        self.pane == pane && now < self.since + GLANCE
    }

    /// When the pane counts as seen.
    pub fn due(self, now: Instant) -> Option<Instant> {
        Some(self.since + GLANCE).filter(|due| *due > now)
    }
}

#[derive(Debug, Default)]
pub struct Walk {
    order: Vec<u32>,
    at: Option<Landing>,
    /// Those that were in front for less than a glance.
    passed: HashSet<u32>,
    /// The others, and first the one where it began.
    stays: Vec<u32>,
}

impl Walk {
    /// The next pane from `here` that is awake, round at the ends. None if there's no other. `now` is the order of the
    /// panel, for the panes that weren't there when the walk began.
    pub fn next(&mut self, now: &[u32], here: Option<u32>, way: Way, is_awake: impl Fn(u32) -> bool) -> Option<u32> {
        self.join(now);
        let here = here.and_then(|here| self.order.iter().position(|pane| *pane == here));
        // What isn't on top, such as one that sleeps, is below all of them.
        let (before, after) = here.map_or((&*self.order, &[][..]), |at| (&self.order[..at], &self.order[at + 1..]));
        let mut others: Vec<_> = after.iter().chain(before).copied().collect();
        if way == Way::Up {
            others.reverse();
        }
        others.into_iter().find(|pane| is_awake(*pane))
    }

    /// The same where the order of the panel is known at each step. A pane that it lists no more is no stop then: a
    /// window with several shells is there by one of them, which may be another by now.
    pub fn step(&mut self, now: &[u32], here: Option<u32>, way: Way, is_awake: impl Fn(u32) -> bool) -> Option<u32> {
        self.next(now, here, way, |pane| now.contains(&pane) && is_awake(pane))
    }

    pub fn order(&self) -> &[u32] {
        &self.order
    }

    /// Puts each new one after the one that it follows in the panel.
    fn join(&mut self, now: &[u32]) {
        let mut place = 0;
        for pane in now {
            let known = self.order.iter().position(|one| one == pane);
            place = known.unwrap_or_else(|| {
                self.order.insert(place, *pane);
                place
            }) + 1;
        }
    }

    /// It came from `left` to this one.
    pub fn arrive(&mut self, left: u32, pane: u32, now: Instant) {
        let before = self.at.replace(Landing { pane, since: now });
        if before.is_some_and(|before| now < before.since + GLANCE) {
            self.passed.insert(left);
        } else {
            self.passed.remove(&left);
            self.stays.push(left);
        }
    }

    /// Where its user was for more than a glance, in order, and then where it ended, if there are others that they only
    /// passed. Those have the time of a visit too, which is later than that of the one where it all began.
    pub fn stays(&self) -> Vec<u32> {
        let all = self.stays.iter().copied().chain(self.at.map(|at| at.pane));
        if self.passed.is_empty() { vec![] } else { all.collect() }
    }

    /// Where it ended, which its user may leave at once by another way.
    pub const fn last(&self) -> Option<Landing> {
        self.at
    }

    /// Whether its user only went through this pane, or has just come to it and may go on.
    pub fn passes(&self, pane: u32, now: Instant) -> bool {
        match self.at {
            Some(at) if at.pane == pane => at.passes(pane, now),
            _ => self.passed.contains(&pane),
        }
    }

    pub fn is_over(&self, now: Instant) -> bool {
        self.at.is_none_or(|at| now >= at.since + HOLD)
    }

    /// When the pane in front counts as seen, or else when the walk is over.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        let at = self.at?;
        at.due(now).or_else(|| Some(at.since + HOLD).filter(|due| *due > now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    /// Goes on from `here`, and returns where that was each time.
    fn steps(walk: &mut Walk, now: &[u32], mut here: u32, ways: &[Way]) -> Vec<u32> {
        let step = |way: &Way| {
            here = walk.next(now, Some(here), *way, |_| true).unwrap();
            here
        };
        ways.iter().map(step).collect()
    }

    #[test]
    fn it_goes_through_each_of_them_and_round_at_the_ends() {
        let order = [3, 1, 4, 2];
        assert_eq!(steps(&mut Walk::default(), &order, 1, &[Way::Down; 5]), [4, 2, 3, 1, 4]);
        assert_eq!(steps(&mut Walk::default(), &order, 1, &[Way::Up; 5]), [3, 2, 4, 1, 3]);
        assert_eq!(steps(&mut Walk::default(), &order, 2, &[Way::Down, Way::Up]), [3, 2], "there and back");
    }

    /// As when one that needs its user is answered, and another one begins to need them.
    #[test]
    fn the_order_holds_while_the_one_of_the_panel_changes() {
        let mut walk = Walk::default();
        assert_eq!(steps(&mut walk, &[3, 1, 2, 4], 3, &[Way::Down]), [1]);
        assert_eq!(steps(&mut walk, &[4, 1, 2, 3], 1, &[Way::Down; 3]), [2, 4, 3], "none twice, and none left out");
        assert_eq!(steps(&mut walk, &[4, 1, 5, 2, 3], 3, &[Way::Down; 4]), [1, 5, 2, 4], "with one that has just come");
        assert_eq!(steps(&mut Walk::default(), &[4, 1, 2, 3], 1, &[Way::Down; 2]), [2, 3], "another walk");
    }

    #[test]
    fn what_sleeps_is_left_out_however_it_was_when_the_walk_began() {
        let mut walk = Walk::default();
        let order = [1, 2, 3, 4];
        assert_eq!(walk.next(&order, Some(1), Way::Down, |pane| pane != 2), Some(3));
        assert_eq!(walk.next(&order, Some(3), Way::Up, |pane| pane > 2), Some(4), "round");
        assert_eq!(walk.next(&order, Some(3), Way::Down, |pane| pane == 3), None, "they're there already");
        assert_eq!([Way::Down, Way::Up].map(|way| walk.next(&order, None, way, |_| true)), [Some(1), Some(4)]);
        assert_eq!(Walk::default().next(&[], None, Way::Down, |_| true), None);
    }

    /// The panel lists a window with several shells by the one where its user was last. A command may end that one
    /// during a walk, or put it in another window.
    #[test]
    fn a_window_is_one_stop_whichever_of_its_shells_stands_for_it() {
        let mut walk = Walk::default();
        let mut steps = |now: &[u32], mut here: u32, ways: &[Way]| -> Vec<u32> {
            let step = |way: &Way| {
                here = walk.step(now, Some(here), *way, |_| true).unwrap();
                here
            };
            ways.iter().map(step).collect()
        };
        assert_eq!(steps(&[1, 2, 4], 1, &[Way::Down]), [2]);
        assert_eq!(steps(&[1, 3, 4], 4, &[Way::Down; 4]), [1, 3, 4, 1], "3 is there for the window of 2 now");
        assert_eq!(steps(&[1, 3, 4], 2, &[Way::Up; 2]), [3, 1], "from the one that stood for it before");
        // The card has one order for as long as it shows, and asks with none.
        assert_eq!(walk.next(&[], Some(4), Way::Down, |_| true), Some(1));
    }

    #[test]
    fn whoever_goes_on_at_once_has_not_seen_it() {
        let (mut walk, start) = (Walk::default(), Instant::now());
        walk.arrive(9, 1, start);
        assert!(walk.passes(1, start) && !walk.passes(9, start), "the one where they began was seen");
        assert_eq!(walk.stays(), [0; 0], "the times of their visits are right");
        walk.arrive(1, 2, start + seconds(1));
        walk.arrive(2, 3, start + seconds(4));
        assert_eq!(walk.stays(), [9, 2, 3], "they went through the first one");
        let later = start + seconds(5);
        assert_eq!([1, 2, 3].map(|pane| walk.passes(pane, later)), [true, false, true]);
        assert!(!walk.passes(3, start + seconds(6)), "they stay");
        walk.arrive(3, 1, start + seconds(7));
        walk.arrive(1, 2, start + seconds(10));
        assert!(!walk.passes(1, start + seconds(10)), "the second time they stayed");
    }

    #[test]
    fn it_is_over_a_while_after_the_last_step() {
        let (mut walk, start) = (Walk::default(), Instant::now());
        assert!(walk.is_over(start) && walk.due(start).is_none(), "it went nowhere");
        walk.arrive(9, 1, start);
        assert_eq!(walk.due(start), Some(start + GLANCE));
        assert_eq!(walk.due(start + GLANCE), Some(start + HOLD));
        assert!(!walk.is_over(start + seconds(9)) && walk.is_over(start + HOLD));
        assert_eq!(walk.due(start + HOLD), None);
        walk.arrive(1, 2, start + seconds(9));
        assert!(!walk.is_over(start + seconds(18)));
    }
}
