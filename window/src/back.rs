//! Where a tab goes by itself: what it showed sleeps or ended, or its user wants the session from before. It's
//! where somebody was last, and never a session that another tab shows, but when there's nothing else.

use std::collections::HashSet;

use sofya_panes::{Pane, current, entry, last};

use crate::saved::Spot;

/// The sessions that have one of these panes, whatever they were called when the tabs took them.
pub fn sessions_of(panes: &[Pane], shown: &HashSet<u32>) -> HashSet<String> {
    panes.iter().filter(|pane| shown.contains(&pane.number)).map(|pane| pane.session.clone()).collect()
}

/// The last window where somebody was that is `awake`, out of those that are `free`.
fn last_awake(panes: &[Pane], free: impl Fn(&Pane) -> bool, awake: impl Fn(u32) -> bool) -> Option<&Pane> {
    let mut left: Vec<_> = panes.iter().filter(|pane| free(pane)).collect();
    // The last one is nearly always awake, and to ask costs a call.
    while let Some(pane) = last(left.iter().copied()) {
        if awake(pane.number) {
            return Some(pane);
        }
        left.retain(|other| other.number != pane.number);
    }
    None
}

/// After this one went to sleep: to where somebody was last that this tab can show, or to one of this session where
/// nobody was yet, such as what a command opened out of sight. Only then to another tab, and to the rest.
pub fn after_sleep(panes: &[Pane], slept: &Pane, taken: &HashSet<String>, awake: impl Fn(u32) -> bool) -> Option<u32> {
    let here = |pane: &Pane| pane.session == slept.session || !taken.contains(&pane.session);
    let new = |free: &dyn Fn(&Pane) -> bool| {
        panes.iter().find(|pane| pane.visited == 0 && pane.number != slept.number && free(pane) && awake(pane.number))
    };
    last_awake(panes, |pane| pane.number != slept.number && here(pane), &awake)
        .or_else(|| new(&|pane| pane.session == slept.session))
        .or_else(|| last_awake(panes, |pane| !here(pane), &awake))
        .or_else(|| new(&here))
        .or_else(|| new(&|_| true))
        .map(|pane| pane.number)
}

/// After the last window of a session ended. With none awake, back to the session before this one, asleep.
pub fn after_end<'a>(
    panes: &'a [Pane],
    before: Option<&Spot>,
    taken: &HashSet<String>,
    awake: impl Fn(u32) -> bool,
) -> Option<&'a Pane> {
    let free = |pane: &Pane| !taken.contains(&pane.session);
    last_awake(panes, free, &awake)
        .or_else(|| entry(panes, &find(panes, before?)?.session, awake).filter(|pane| free(pane)))
}

/// The session that a tab showed before this one. If it's gone, or there was none, the last where somebody was. A
/// window that sleeps there wakes only if they all do.
pub fn before(
    panes: &[Pane],
    session: &str,
    before: Option<&Spot>,
    taken: &HashSet<String>,
    awake: impl Fn(u32) -> bool,
) -> Option<u32> {
    let free = |pane: &&Pane| pane.session != session && !taken.contains(&pane.session);
    let known = before.and_then(|spot| find(panes, spot)).filter(|pane| pane.session != session);
    let session = &known.or_else(|| last(panes.iter().filter(free)))?.session;
    entry(panes, session, awake).map(|pane| pane.number)
}

/// It may have another name by now, or have lost that window.
fn find<'a>(panes: &'a [Pane], spot: &Spot) -> Option<&'a Pane> {
    panes.iter().find(|pane| pane.number == spot.pane).or_else(|| current(panes, &spot.session))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// By number: the session and when somebody was there last.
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
    fn one_that_sleeps_leaves_its_tab_to_the_last_that_is_awake() {
        let panes = panes();
        let next = |others: &[&str], awake: &[u32]| {
            let all = [&["a"], others].concat(); // the tab's own too
            after_sleep(&panes, &panes[1], &taken(&all), |pane| awake.contains(&pane))
        };
        assert_eq!(next(&[], &[1, 3, 5]), Some(3), "of any session");
        assert_eq!(next(&[], &[1, 4, 5]), Some(5), "in the order in which somebody was there");
        assert_eq!(next(&[], &[1, 4]), Some(1));
        assert_eq!(next(&["b"], &[1, 3, 5]), Some(5), "another tab has that one, and goes on having it");
        assert_eq!(next(&["b"], &[1, 3]), Some(1));
        assert_eq!(next(&["b"], &[3]), Some(3), "it's awake, and nothing else is");
        assert_eq!(next(&[], &[2, 6]), Some(6), "nobody ever was there, and it's the only one awake");
        assert_eq!(next(&["d"], &[2, 6]), Some(6));
        assert_eq!(next(&[], &[2]), None);
    }

    #[test]
    fn one_of_the_session_where_nobody_was_comes_before_another_tab_and_the_rest_after() {
        let mut panes = panes();
        let new = |number, session: &str| Pane { number, session: session.into(), order: number, ..Pane::default() };
        panes.extend([new(7, "a"), new(8, "a"), new(9, "e")]);
        let next =
            |awake: &[u32]| after_sleep(&panes, &panes[1], &taken(&["a", "b", "d"]), |pane| awake.contains(&pane));
        assert_eq!(next(&[1, 3, 5, 6, 7, 8, 9]), Some(5), "somebody was there, and no tab shows it");
        assert_eq!(next(&[3, 6, 7, 8, 9]), Some(7), "in this tab, though somebody was in the other");
        assert_eq!(next(&[3, 6, 9]), Some(3));
        assert_eq!(next(&[2, 6, 9]), Some(9), "no tab shows it");
        assert_eq!(next(&[2, 6]), Some(6));
    }

    #[test]
    fn a_session_that_ended_leaves_its_tab_to_one_that_no_tab_has() {
        let panes = panes();
        let next = |others: &[&str], awake: &[u32], before: Option<(&str, u32)>| {
            let before = before.map(|(session, pane)| Spot { session: session.into(), pane });
            after_end(&panes, before.as_ref(), &taken(others), |pane| awake.contains(&pane)).map(|pane| pane.number)
        };
        assert_eq!(next(&["a"], &[1, 2, 3, 5], None), Some(3));
        assert_eq!(next(&["a", "b"], &[2, 3], None), None, "they all have a tab");
        assert_eq!(next(&["a"], &[2], Some(("c", 5))), Some(5), "asleep, but that's where it came from");
        assert_eq!(next(&["a", "c"], &[2], Some(("c", 5))), None);
        assert_eq!(next(&[], &[], None), None);
    }

    #[test]
    fn the_session_before_is_the_one_of_this_tab_by_whatever_name() {
        let panes = panes();
        let go = |spot: Option<(&str, u32)>, others: &[&str]| {
            let spot = spot.map(|(session, pane)| Spot { session: session.into(), pane });
            before(&panes, "a", spot.as_ref(), &taken(others), |_| false)
        };
        assert_eq!(go(Some(("c", 5)), &["a"]), Some(5), "and not the last where somebody was, in another tab");
        assert_eq!(go(Some(("old name", 5)), &["a"]), Some(5));
        assert_eq!(go(Some(("b", 99)), &["a"]), Some(3), "that window ended");
        assert_eq!(go(Some(("b", 3)), &["a", "b"]), Some(3), "another tab has it by now, and it's gone to there");
        assert_eq!(go(Some(("gone", 99)), &["a"]), Some(3));
        assert_eq!(go(None, &["a", "b"]), Some(5));
        assert_eq!(go(None, &["a", "b", "c"]), None, "nobody was ever in the one left");
    }

    #[test]
    fn to_go_back_to_a_session_wakes_nothing_while_one_of_its_windows_is_awake() {
        let panes = panes();
        let spot = Spot { session: "b".into(), pane: 3 };
        let go = |awake: &[u32]| before(&panes, "a", Some(&spot), &taken(&["a"]), |pane| awake.contains(&pane));
        assert_eq!(go(&[3, 4]), Some(3));
        assert_eq!(go(&[4]), Some(4), "the other was put to sleep");
        assert_eq!(go(&[1]), Some(3), "they all sleep");
    }

    #[test]
    fn a_session_with_a_tab_is_known_by_its_windows() {
        assert_eq!(sessions_of(&panes(), &HashSet::from([2, 5, 99])), taken(&["a", "c"]));
    }
}
