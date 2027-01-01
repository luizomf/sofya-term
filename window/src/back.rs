//! Which pane to go to when a tab's own sleeps or ended, or its user wants the session from before: the one where
//! somebody was last. If a tab goes by itself, it only takes a session that another tab shows when there's nothing
//! else.

use std::collections::HashSet;

pub use sofya_panes::back::{NO_SESSION, NO_WINDOW, before, last_awake};
use sofya_panes::{Pane, Windows, back::after};

use crate::{far::machine_of, saved::Spot};

/// The sessions with one of these panes, by the names that they have now.
pub fn sessions_of(panes: &[Pane], shown: &HashSet<u32>) -> HashSet<String> {
    panes.iter().filter(|pane| shown.contains(&pane.number)).map(|pane| pane.session.clone()).collect()
}

/// After this pane went to sleep: the last used one, in any tab or machine, or else one of this machine.
pub fn after_sleep(panes: &[Pane], slept: &Pane, awake: impl Fn(u32) -> bool) -> Option<u32> {
    after(panes, slept, |pane| machine_of(pane.number) == machine_of(slept.number), awake)
}

/// After the last pane of a session ended. If none is awake, goes back to the session before this one, asleep.
///
/// It only goes to panes that are `near`.
pub fn after_end<'a>(
    windows: &Windows<'a>,
    near: impl Fn(&Pane) -> bool,
    before: Option<&Spot>,
    taken: &HashSet<String>,
    awake: impl Fn(u32) -> bool,
) -> Option<&'a Pane> {
    let free = |pane: &Pane| near(pane) && !taken.contains(&pane.session);
    let before = || windows.entry(&before?.find(windows)?.session, &awake).filter(|pane| free(pane));
    last_awake(windows.panes(), free, &awake).or_else(before)
}

#[cfg(test)]
mod tests {
    use sofya_panes::Splits;

    use super::*;

    /// Numbered from 1, each with its session and its last use.
    fn panes() -> Vec<Pane> {
        let pane = |(number, session, visited): (u32, &str, u64)| Pane {
            number,
            session: session.into(),
            order: number,
            visited,
            ..Pane::default()
        };
        [(1, "a", 10), (2, "a", 40), (3, "b", 30), (4, "b", 5), (5, "c", 20), (6, "d", 0)].map(pane).into()
    }

    fn taken(sessions: &[&str]) -> HashSet<String> {
        sessions.iter().copied().map(Into::into).collect()
    }

    #[test]
    fn one_that_sleeps_leads_to_the_last_that_is_awake() {
        let panes = panes();
        let next = |awake: &[u32]| after_sleep(&panes, &panes[1], |pane| awake.contains(&pane));
        assert_eq!(next(&[1, 3, 5]), Some(3), "of any session");
        assert_eq!(next(&[1, 4, 5]), Some(5), "in the order in which somebody was there");
        assert_eq!(next(&[1, 4]), Some(1));
        assert_eq!(next(&[2, 6]), Some(6), "nobody ever was there, and it's the only one awake");
        assert_eq!(next(&[2]), None);
    }

    #[test]
    fn where_nobody_was_comes_last_and_only_on_this_machine() {
        let mut panes = panes();
        let far = 1 << 20 | 1;
        let new = |number, session: &str| Pane { number, session: session.into(), order: number, ..Pane::default() };
        panes.extend([new(7, "a"), new(far, "b")]);
        let next = |awake: &[u32]| after_sleep(&panes, &panes[1], |pane| awake.contains(&pane));
        assert_eq!(next(&[4, 6, 7, far]), Some(4), "somebody was there");
        assert_eq!(next(&[6, 7, far]), Some(7), "in this session");
        assert_eq!(next(&[6, far]), Some(6));
        assert_eq!(next(&[far]), None);
    }

    #[test]
    fn a_session_that_ended_leaves_its_tab_to_one_that_no_tab_has() {
        let panes = panes();
        let windows = Windows::of(&panes, &Splits::default());
        let next = |others: &[&str], awake: &[u32], before: Option<(&str, u32)>| {
            let before =
                before.map(|(session, pane)| Spot { session: session.into(), pane, plain: false, left: false });
            after_end(&windows, |_| true, before.as_ref(), &taken(others), |pane| awake.contains(&pane))
                .map(|pane| pane.number)
        };
        assert_eq!(next(&["a"], &[1, 2, 3, 5], None), Some(3));
        assert_eq!(next(&["a", "b"], &[2, 3], None), None, "they all have a tab");
        assert_eq!(next(&["a"], &[2], Some(("c", 5))), Some(5), "asleep, but that's where it came from");
        assert_eq!(next(&["a", "c"], &[2], Some(("c", 5))), None);
        assert_eq!(next(&[], &[], None), None);
    }

    #[test]
    fn the_session_before_is_the_last_other_one_where_somebody_was() {
        let mut panes = panes();
        let go = |panes: &[Pane], from: &str| before(panes, from, |_| true);
        assert_eq!(go(&panes, "a"), Some(3), "of b, the last window");
        assert_eq!(go(&panes, "b"), Some(2), "and from there back again");
        panes[2].visited = 50;
        assert_eq!(go(&panes, "b"), Some(2));
        panes.retain(|pane| pane.session != "b");
        assert_eq!(go(&panes, "a"), Some(5), "that one ended");
        panes.retain(|pane| pane.session != "c");
        assert_eq!(go(&panes, "a"), None, "nobody was ever in the one left");
    }

    #[test]
    fn to_go_back_to_a_session_wakes_nothing() {
        let panes = panes();
        let go = |awake: &[u32]| before(&panes, "a", |pane| awake.contains(&pane));
        assert_eq!(go(&[3, 4]), Some(3));
        assert_eq!(go(&[4]), Some(4), "the other was put to sleep");
        assert_eq!(go(&[1, 5]), Some(5), "nor when only another session is");
        assert_eq!(go(&[1]), None, "they all sleep");
    }

    #[test]
    fn a_session_with_a_tab_is_known_by_its_windows() {
        assert_eq!(sessions_of(&panes(), &HashSet::from([2, 5, 99])), taken(&["a", "c"]));
    }
}
