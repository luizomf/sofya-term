//! How a pane is named in a command: `%17`, `session`, `session:2` or `session:name`.

use crate::list::{Pane, current, index, session};

/// Which window of its session a pane is, as `find` takes it: `notes:2`. While one of the list can't be read it's
/// `notes:-`, since nobody knows whether that one comes before it.
#[must_use]
pub fn address(panes: &[Pane], pane: &Pane) -> String {
    let is_sure = panes.iter().all(|pane| pane.damage.is_none());
    let index = if is_sure { index(panes, pane).to_string() } else { "-".into() };
    format!("{}:{index}", pane.session)
}

/// The same as `find`, for who may leave the session out: from a window of `notes`, `3` and `:3` are `notes:3`, as
/// the row says it.
pub fn find_from<'a>(panes: &'a [Pane], target: &str, session: Option<&str>) -> Result<&'a Pane, String> {
    let is_number = target.bytes().all(|byte| byte.is_ascii_digit()) && !target.is_empty();
    let window = target.strip_prefix(':').filter(|window| !window.is_empty());
    let Some((session, window)) = session.zip(window.or_else(|| is_number.then_some(target))) else {
        return find(panes, target);
    };
    let here = find(panes, &format!("{session}:{window}"));
    if is_number && here.is_ok() && panes.iter().any(|pane| pane.session == target) {
        return Err(format!("{target} is a session, and a window of this one: say {target}: or :{target}"));
    }
    here.or_else(|why| if is_number { find(panes, target).map_err(|_| why) } else { Err(why) })
}

/// The pane that this names, in a list that is in order. A session alone means the window that its user is
/// in. Names are exact: one that's only the beginning of another names nothing.
pub fn find<'a>(panes: &'a [Pane], target: &str) -> Result<&'a Pane, String> {
    let target = target.strip_prefix('=').unwrap_or(target); // that's how tmux asks for an exact one
    if let Some(number) = target.strip_prefix('%') {
        let pane = number.parse().ok().and_then(|number: u32| panes.iter().find(|pane| pane.number == number));
        return pane.ok_or_else(|| format!("there's no window {target}"));
    }
    let (name, window) = target.split_once(':').map_or((target, ""), |(name, window)| (name, window));
    let current = (!name.is_empty()).then(|| current(panes, name)).flatten();
    let current = current.ok_or_else(|| format!("there's no session {name}"))?;
    if window.is_empty() {
        return Ok(current);
    }
    if let Ok(wanted) = window.parse::<usize>() {
        // It may have been one of these, and then those after it have another place now.
        if let Some(lost) = panes.iter().find(|pane| pane.damage.is_some()) {
            let lost = lost.number;
            return Err(format!("%{lost} can't be read, and may have been {target}: say which one by its %NUMBER"));
        }
        if let Some(pane) = session(panes, name).nth(wanted.wrapping_sub(1)) {
            return Ok(pane);
        }
    }
    let found: Vec<&Pane> = session(panes, name).filter(|pane| pane.label() == window).collect();
    match found.as_slice() {
        [] => Err(format!("there's no window {window} in the session {name}")),
        [pane] => Ok(pane),
        all => {
            let all: Vec<_> = all.iter().map(|pane| format!("{} (%{})", address(panes, pane), pane.number)).collect();
            Err(format!("{target} is more than one window: {}", all.join(", ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ("a:0", None),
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
    }

    #[test]
    fn whoever_is_in_a_session_says_only_the_window() {
        let pane = |number, session: &str| Pane { number, session: session.into(), order: number, ..Pane::default() };
        let panes = [pane(1, "3"), pane(2, "a"), pane(4, "a"), pane(5, "a"), pane(6, "a"), pane(7, "9")];
        for (target, number) in [
            ("2", Some(4)),
            (":2", Some(4)),
            (":3", Some(5)),
            ("3", None), // which one?
            ("3:", Some(1)),
            ("9", Some(7)),
            ("a:3", Some(5)),
            ("%4", Some(4)),
            ("8", None),
            (":", None),
            ("", None),
        ] {
            assert_eq!(find_from(&panes, target, Some("a")).ok().map(|pane| pane.number), number, "{target}");
        }
        assert_eq!(find_from(&panes, "8", Some("a")).unwrap_err(), "there's no window 8 in the session a");
        assert_eq!(find_from(&panes, "2", None).unwrap_err(), "there's no session 2", "typed elsewhere");
        assert_eq!(address(&panes, &panes[3]), "a:3");
    }

    #[test]
    fn a_place_names_nothing_while_one_that_cannot_be_read_may_have_been_before_it() {
        let pane = |number, session: &str| Pane { number, session: session.into(), ..Pane::default() };
        let panes = [pane(1, "a"), pane(3, "a"), Pane { damage: Some("half of it".into()), ..pane(2, "") }];
        for (target, number) in [("a:2", None), ("%2", Some(2)), ("%3", Some(3)), ("a", Some(1)), ("", None)] {
            assert_eq!(find(&panes, target).ok().map(|pane| pane.number), number, "{target}");
        }
        assert_eq!(address(&panes, &panes[1]), "a:-");
    }
}
