use std::str::FromStr;

use crate::list::{Pane, current, index, session};

/// Only digits, since `parse` alone also takes `+1`.
fn number<T: FromStr>(text: &str) -> Option<T> {
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten()
}

/// The name of a pane that `find` understands: `notes:2`. If any pane of the list can't be read it's `notes:-`, since
/// that one may come before this.
#[must_use]
pub fn address(panes: &[Pane], pane: &Pane) -> String {
    let is_sure = panes.iter().all(|pane| pane.damage.is_none());
    let index = if is_sure { index(panes, pane).to_string() } else { "-".into() };
    format!("{}:{index}", pane.session)
}

/// tmux adds this to a window for its first pane. Here a window has only one.
const PANE: &str = ".0";

/// The same as `find`, but the session may be left out: from a window of `notes`, both `3` and `:3` are `notes:3`, the
/// number that the row of windows shows.
///
/// It never means the session `3`, which is `3:`. Otherwise a command could end a window that nobody meant.
pub fn find_from<'a>(panes: &'a [Pane], target: &str, session: Option<&str>) -> Result<&'a Pane, String> {
    let window = target.strip_prefix(':').filter(|window| !window.is_empty());
    let is_session = || panes.iter().any(|pane| pane.session == target);
    let alone = target.strip_suffix(PANE).filter(|_| !is_session()).unwrap_or(target);
    let window = window.or_else(|| number::<usize>(alone).map(|_| alone));
    let Some((session, window)) = session.zip(window) else { return find(panes, target) };
    find(panes, &format!("{session}:{window}"))
        .map_err(|why| if is_session() { format!("{why}; the session {target} is {target}:") } else { why })
}

/// The window so many places after this one for `+1`, or before it for `-1`, without going around at the ends. None if
/// `target` has another form.
#[must_use]
pub fn find_beside<'a>(panes: &'a [Pane], target: &str, own: &Pane) -> Option<Result<&'a Pane, String>> {
    let steps = target.strip_prefix(':').unwrap_or(target);
    let is_back = steps.starts_with('-');
    let steps: usize = number(steps.strip_prefix(['+', '-'])?)?;
    let from = index(panes, own);
    let place = if is_back { from.checked_sub(steps) } else { from.checked_add(steps) };
    let found = place.and_then(|place| session(panes, &own.session).nth(place.checked_sub(1)?));
    let found = found.ok_or_else(|| format!("{} has no window at {target}", address(panes, own)));
    Some(check_places(panes, target).and(found))
}

/// The session that this names, if it names no window. Inside a session, a number alone may be one of its windows.
#[must_use]
pub fn only_session(target: &str, is_inside: bool) -> Option<&str> {
    let name = target.strip_prefix('=').unwrap_or(target);
    match name.split_once(':') {
        Some((name, window)) => window.is_empty().then_some(name),
        None if name.starts_with('%') || is_inside && number::<usize>(target).is_some() => None,
        None => Some(name),
    }
}

/// If any pane can't be read, the places of the others aren't certain, as it may come before them.
fn check_places(panes: &[Pane], target: &str) -> Result<(), String> {
    panes.iter().find(|pane| pane.damage.is_some()).map_or(Ok(()), |lost| {
        let lost = lost.number;
        Err(format!("%{lost} can't be read, and may have been {target}: say which one by its %NUMBER"))
    })
}

/// The pane that this names, in a list that is in order. A session alone means the window that its user is in. Names
/// have to match exactly.
pub fn find<'a>(panes: &'a [Pane], target: &str) -> Result<&'a Pane, String> {
    let target = target.strip_prefix('=').unwrap_or(target); // how tmux asks for an exact match
    if let Some(wanted) = target.strip_prefix('%') {
        let pane = number(wanted).and_then(|number: u32| panes.iter().find(|pane| pane.number == number));
        return pane.ok_or_else(|| format!("there's no window {target}"));
    }
    let (name, window) = target.split_once(':').map_or((target, ""), |(name, window)| (name, window));
    let current = (!name.is_empty()).then(|| current(panes, name)).flatten();
    let current = current.ok_or_else(|| no_session(panes, name, window))?;
    if window.is_empty() {
        return Ok(current);
    }
    if let Some(wanted) = number::<usize>(window) {
        check_places(panes, target)?;
        if let Some(pane) = session(panes, name).nth(wanted.wrapping_sub(1)) {
            return Ok(pane);
        }
    }
    let found: Vec<&Pane> = session(panes, name).filter(|pane| pane.label() == window).collect();
    match found.as_slice() {
        [] => {
            let none = || Err(format!("there's no window {window} in the session {name}"));
            let whole = window.strip_suffix(PANE).filter(|window| !window.is_empty());
            whole.map_or_else(none, |window| find(panes, &format!("{name}:{window}")))
        }
        [pane] => Ok(pane),
        all => {
            let all: Vec<_> = all.iter().map(|pane| address_and_number(panes, pane)).collect();
            Err(format!("{target} is more than one window: {}", all.join(", ")))
        }
    }
}

/// Why there's no such session. If a window has this name, it says where, for somebody who left out the session.
fn no_session(panes: &[Pane], name: &str, window: &str) -> String {
    let (why, wanted) = if name.is_empty() {
        (format!(":{window} is for the session where it's typed, and this is in none: say SESSION:{window}"), window)
    } else {
        (format!("there's no session {name}"), if window.is_empty() { name } else { "" })
    };
    let has_name = |pane: &&Pane| !(wanted.is_empty() || pane.covered) && pane.name == wanted;
    let found: Vec<_> = panes.iter().filter(has_name).map(|pane| address_and_number(panes, pane)).collect();
    let has_id = |id: u32| panes.iter().any(|pane| !pane.covered && pane.number == id);
    if found.is_empty()
        && let Some(id) = number(wanted).filter(|id| has_id(*id))
    {
        return format!("{why}; there's a window with that id, which is %{id}");
    }
    if found.is_empty() { why } else { format!("{why}; there's a window {wanted}: {}", found.join(", ")) }
}

fn address_and_number(panes: &[Pane], pane: &Pane) -> String {
    format!("{} (%{})", address(panes, pane), pane.number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Damage;

    #[test]
    fn a_window_is_found_by_its_exact_name() {
        let pane = |(number, session, name, visited): (u32, &str, &str, u64)| Pane {
            number,
            session: session.into(),
            name: name.into(),
            order: number,
            visited,
            ..Pane::default()
        };
        let panes = [(4, "a", "x", 1), (5, "a", "y", 9), (9, "a", "y", 0), (12, "a", "7", 0), (2, "ab", "z", 0)];
        let panes = panes.map(pane);
        for (target, number) in [
            ("%2", Some(2)),
            ("%3", None),
            ("%", None),
            ("a", Some(5)),
            ("=a", Some(5)),
            ("a:", Some(5)),
            ("a:1", Some(4)),
            ("a:3", Some(9)),
            ("a:7", Some(12)),
            ("a:1.0", Some(4)),
            ("a:x.0", Some(4)),
            ("a:1.1", None),
            ("a:.0", None),
            ("a:0", None),
            ("a:+1", None),
            ("a:-1", None),
            ("%+2", None),
            ("a:x", Some(4)),
            ("a:y", None),
            ("a:z", None),
            ("ab", Some(2)),
            ("b", None),
            ("", None),
        ] {
            assert_eq!(find(&panes, target).ok().map(|pane| pane.number), number, "{target}");
        }
        assert_eq!(find(&panes, "a:y").unwrap_err(), "a:y is more than one window: a:2 (%5), a:3 (%9)");
        assert_eq!(find(&panes, "x").unwrap_err(), "there's no session x; there's a window x: a:1 (%4)");
        assert_eq!(find(&panes, "y").unwrap_err(), "there's no session y; there's a window y: a:2 (%5), a:3 (%9)");
        assert_eq!(find(&panes, "b:x").unwrap_err(), "there's no session b");
        let why =
            ":x is for the session where it's typed, and this is in none: say SESSION:x; there's a window x: a:1 (%4)";
        assert_eq!(find(&panes, ":x").unwrap_err(), why);
    }

    #[test]
    fn whoever_is_in_a_session_says_only_the_window() {
        let pane = |number, session: &str| Pane { number, session: session.into(), order: number, ..Pane::default() };
        let panes = [pane(1, "3"), pane(2, "a"), pane(4, "a"), pane(5, "a"), pane(6, "a"), pane(7, "9")];
        for (target, number) in [
            ("2", Some(4)),
            (":2", Some(4)),
            (":3", Some(5)),
            ("3", Some(5)), // and not the session
            ("3:", Some(1)),
            ("9", None),
            ("9:", Some(7)),
            ("=9", Some(7)),
            (":+1", None),
            ("a:3", Some(5)),
            ("%4", Some(4)),
            ("8", None),
            (":", None),
            ("", None),
        ] {
            assert_eq!(find_from(&panes, target, Some("a")).ok().map(|pane| pane.number), number, "{target}");
        }
        assert_eq!(find_from(&panes, "8", Some("a")).unwrap_err(), "there's no window 8 in the session a");
        let why = "there's no window 9 in the session a; the session 9 is 9:";
        assert_eq!(find_from(&panes, "9", Some("a")).unwrap_err(), why);
        assert_eq!(find_from(&panes, "9", None).unwrap().number, 7, "typed elsewhere");
        let why = "there's no session 2; there's a window with that id, which is %2";
        assert_eq!(find_from(&panes, "2", None).unwrap_err(), why);
        assert_eq!(find_from(&panes, "8", None).unwrap_err(), "there's no session 8");
        for (target, inside, session) in [
            ("a", true, Some("a")),
            ("=a", true, Some("a")),
            ("9:", true, Some("9")),
            ("9", true, None),
            ("9", false, Some("9")),
            (":3", true, None),
            ("a:3", true, None),
            ("%3", false, None),
        ] {
            assert_eq!(only_session(target, inside), session, "{target}");
        }
        assert_eq!(address(&panes, &panes[3]), "a:3");
    }

    #[test]
    fn a_place_names_nothing_while_one_that_cannot_be_read_may_have_been_before_it() {
        let pane = |number, session: &str| Pane { number, session: session.into(), ..Pane::default() };
        let panes =
            [pane(1, "a"), pane(3, "a"), Pane { damage: Some(Damage::Broken("half of it".into())), ..pane(2, "") }];
        for (target, number) in [("a:2", None), ("%2", Some(2)), ("%3", Some(3)), ("a", Some(1)), ("", None)] {
            assert_eq!(find(&panes, target).ok().map(|pane| pane.number), number, "{target}");
        }
        assert_eq!(address(&panes, &panes[1]), "a:-");
        assert_eq!(find_beside(&panes, "+1", &panes[0]).unwrap().ok(), None);
        // The number of a window here must never lead to a window of another session.
        let panes =
            [pane(1, "a"), pane(4, "2"), Pane { damage: Some(Damage::Broken("half of it".into())), ..pane(5, "") }];
        assert_eq!(find_from(&panes, "2", Some("a")).ok(), None);
    }

    #[test]
    fn a_window_is_found_by_how_far_it_is_and_the_row_has_ends() {
        let pane = |number, session: &str| Pane { number, session: session.into(), order: number, ..Pane::default() };
        let panes = [pane(1, "a"), pane(2, "a"), pane(3, "a"), pane(4, "b")];
        for (target, number) in [
            ("+1", Some(3)),
            (":+1", Some(3)),
            ("-1", Some(1)),
            ("+0", Some(2)),
            ("+2", None),
            ("-2", None),
            ("-9", None),
        ] {
            let found = find_beside(&panes, target, &panes[1]).unwrap();
            assert_eq!(found.ok().map(|pane| pane.number), number, "{target}");
        }
        assert_eq!(find_beside(&panes, "+2", &panes[1]).unwrap().unwrap_err(), "a:2 has no window at +2");
        for target in ["1", "a", "", "+", "-", "+a", "++1", "a:+1", "%1"] {
            assert!(find_beside(&panes, target, &panes[1]).is_none(), "{target}");
        }
    }
}
