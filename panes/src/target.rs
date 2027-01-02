use std::str::FromStr;

use crate::{Window, Windows, list::Pane};

/// Only digits, since `parse` alone also takes `+1`.
fn number<T: FromStr>(text: &str) -> Option<T> {
    text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse().ok()).flatten()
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

/// Why there's no such session, and the name that a window may have instead.
fn no_session<'t>(name: &'t str, window: &'t str) -> (String, &'t str) {
    if name.is_empty() {
        (format!(":{window} is for the session where it's typed, and this is in none: say SESSION:{window}"), window)
    } else {
        (format!("there's no session {name}"), if window.is_empty() { name } else { "" })
    }
}

/// What a target names: a window, and one of its panes if it says which or there is only one.
#[derive(Clone, Copy, Debug)]
pub struct Found<'b, 'a> {
    pub window: &'b Window<'a>,
    pub pane: Option<&'a Pane>,
}

/// `notes:2.1` is the first pane of `notes:2`. A script made for tmux may count from 0, and that is only taken where no
/// other can be meant.
fn split_target(target: &str) -> Option<(&str, usize)> {
    let (window, pane) = target.rsplit_once('.')?;
    Some((window, number(pane)?))
}

impl<'a> Windows<'a> {
    fn is_session(&self, name: &str) -> bool {
        self.session(name).next().is_some()
    }

    /// The name of a window that `find` understands: `notes:2`. It's `notes:-` if its place isn't certain.
    #[must_use]
    pub fn address(&self, window: &Window<'_>) -> String {
        let index = if self.doubt("").is_none() { self.index(window).to_string() } else { "-".into() };
        format!("{}:{index}", window.session())
    }

    /// The name of a pane that `find` understands: `notes:2.1`, or that of its window if it's alone there.
    #[must_use]
    pub fn address_of(&self, pane: &Pane) -> Option<String> {
        let window = self.of_pane(pane.number)?;
        let address = self.address(window);
        Some(if window.is_split() { format!("{address}.{}", window.index(pane)) } else { address })
    }

    /// The window or pane that this names. Names have to match exactly, and one that somebody gave comes before what
    /// its form would mean.
    ///
    /// Whoever asks from a pane of their `own` may leave out the session: from `notes`, both `3` and `:3` are
    /// `notes:3`, and `.2` is a pane of their own window. `3` never means the session `3`, which is `3:`. Otherwise a
    /// command could end a window that nobody meant.
    ///
    ///  # Errors
    ///  Why it names nothing, or more than one window.
    pub fn find<'b>(&'b self, target: &str, own: Option<&Pane>) -> Result<Found<'b, 'a>, String> {
        let Some(own) = own.filter(|_| !target.contains(':') || target.starts_with(':')) else {
            return self.find_anywhere(target);
        };
        let of_own = |window: &str| self.find_in(&own.session, window, &format!("{}:{window}", own.session));
        if let Some(window) = target.strip_prefix(':').filter(|window| !window.is_empty()) {
            return of_own(window);
        }
        let is_session = self.is_session(target);
        let is_place = number::<usize>(target).is_some();
        match split_target(target) {
            Some(("", pane)) if !is_session => match self.named(&own.session, target).as_slice() {
                [] => {
                    let window =
                        self.of_pane(own.number).ok_or_else(|| format!("there's no window %{}", own.number))?;
                    self.pane_of(window, pane, target)
                }
                _ => of_own(target),
            },
            Some((window, _)) if !is_session && number::<usize>(window).is_some() => of_own(target),
            _ if is_place => of_own(target)
                .map_err(|why| if is_session { format!("{why}; the session {target} is {target}:") } else { why }),
            _ => self.find_anywhere(target),
        }
    }

    fn find_anywhere<'b>(&'b self, target: &str) -> Result<Found<'b, 'a>, String> {
        let target = target.strip_prefix('=').unwrap_or(target); // how tmux asks for an exact match
        if let Some(wanted) = target.strip_prefix('%') {
            let window = number(wanted).and_then(|number| Some((self.of_pane(number)?, number)));
            let (window, number) = window.ok_or_else(|| format!("there's no window {target}"))?;
            return Ok(Found { window, pane: window.panes().find(|pane| pane.number == number) });
        }
        let (name, window) = target.split_once(':').unwrap_or((target, ""));
        let current = self.current(name).filter(|_| !name.is_empty());
        let current = current.ok_or_else(|| self.no_session(name, window))?;
        if window.is_empty() { Ok(self.found(current)) } else { self.find_in(name, window, target) }
    }

    /// A window with one pane names that, unless it may have another that can't be read.
    fn found<'b>(&self, window: &'b Window<'a>) -> Found<'b, 'a> {
        let is_one = !window.is_split() && self.doubt_in(window, "").is_none();
        Found { window, pane: is_one.then(|| window.first()) }
    }

    /// The window of a session that is called or stands so, or a pane of it.
    fn find_in<'b>(&'b self, name: &str, window: &str, target: &str) -> Result<Found<'b, 'a>, String> {
        if let Some(found) = self.find_window(name, window, target)? {
            return Ok(self.found(found));
        }
        if let Some((window, pane)) = split_target(window).filter(|(window, _)| !window.is_empty())
            && let Some(found) = self.find_window(name, window, target)?
        {
            return self.pane_of(found, pane, target);
        }
        Err(format!("there's no window {window} in the session {name}"))
    }

    fn find_window<'b>(&'b self, name: &str, window: &str, target: &str) -> Result<Option<&'b Window<'a>>, String> {
        if let Some(wanted) = number::<usize>(window) {
            self.doubt(target).map_or(Ok(()), Err)?;
            if let Some(found) = self.session(name).nth(wanted.wrapping_sub(1)) {
                return Ok(Some(found));
            }
        }
        match self.named(name, window).as_slice() {
            [] => Ok(None),
            [found] => Ok(Some(found)),
            all => Err(format!("{target} is more than one window: {}", self.addresses(all))),
        }
    }

    fn named<'b>(&'b self, session: &str, name: &str) -> Vec<&'b Window<'a>> {
        self.session(session).filter(|window| window.label() == name).collect()
    }

    fn pane_of<'b>(&self, window: &'b Window<'a>, pane: usize, target: &str) -> Result<Found<'b, 'a>, String> {
        self.doubt_in(window, target).map_or(Ok(()), Err)?;
        let count = window.panes().count();
        let pane = if pane == 0 && count == 1 { Some(0) } else { pane.checked_sub(1) };
        let found = pane.and_then(|pane| window.panes().nth(pane));
        let found = found.ok_or_else(|| {
            let address = self.address(window);
            let all = if count == 1 { "one shell only".into() } else { format!("{address}.1 to {address}.{count}") };
            format!("there's no split {target}: {address} has {all}")
        });
        Ok(Found { window, pane: Some(found?) })
    }

    /// The window so many places after that of `own` for `+1`, or before it for `-1`, without going around at the ends.
    /// None if `target` has another form.
    #[must_use]
    pub fn find_beside<'b>(&'b self, target: &str, own: &Pane) -> Option<Result<Found<'b, 'a>, String>> {
        let steps = target.strip_prefix(':').unwrap_or(target);
        let is_back = steps.starts_with('-');
        let steps: usize = number(steps.strip_prefix(['+', '-'])?)?;
        let own = self.of_pane(own.number)?;
        let from = self.index(own);
        let place = if is_back { from.checked_sub(steps) } else { from.checked_add(steps) };
        let found = place.and_then(|place| self.session(own.session()).nth(place.checked_sub(1)?));
        let found = found.ok_or_else(|| format!("{} has no window at {target}", self.address(own)));
        Some(self.doubt(target).map_or(Ok(()), Err).and(found).map(|found| self.found(found)))
    }

    /// Why there's no such session. If a window has this name, it says where, for somebody who left out the session.
    fn no_session(&self, name: &str, window: &str) -> String {
        let (why, wanted) = no_session(name, window);
        let has_name = |window: &&Window<'_>| {
            let first = window.first();
            !(wanted.is_empty() || first.covered) && first.name == wanted
        };
        let found: Vec<_> = self.iter().filter(has_name).collect();
        let is_in_sight = |id: &u32| self.pane(*id).is_some_and(|pane| !pane.covered);
        if let Some(id) = number(wanted).filter(is_in_sight)
            && found.is_empty()
        {
            return format!("{why}; there's a window with that id, which is %{id}");
        }
        if found.is_empty() { why } else { format!("{why}; there's a window {wanted}: {}", self.addresses(&found)) }
    }

    fn addresses(&self, windows: &[&Window<'_>]) -> String {
        let each = windows.iter().map(|window| format!("{} (%{})", self.address(window), window.first().number));
        each.collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Damage, Side, Splits, Spot};

    /// What is found where nothing is split.
    fn found(panes: &[Pane], target: &str, session: Option<&str>) -> Result<u32, String> {
        let windows = Windows::of(panes, &Splits::default());
        let own = session.and_then(|session| panes.iter().find(|pane| pane.session == session));
        windows.find(target, own).map(|found| found.pane.unwrap().number)
    }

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
            ("a:1.1", Some(4)), // its only pane,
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
            assert_eq!(found(&panes, target, None).ok(), number, "{target}");
        }
        let why = |target| found(&panes, target, None).unwrap_err();
        assert_eq!(why("a:y"), "a:y is more than one window: a:2 (%5), a:3 (%9)");
        assert_eq!(why("x"), "there's no session x; there's a window x: a:1 (%4)");
        assert_eq!(why("y"), "there's no session y; there's a window y: a:2 (%5), a:3 (%9)");
        assert_eq!(why("b:x"), "there's no session b");
        assert_eq!(why("%3"), "there's no window %3");
        assert_eq!(why("%"), "there's no window %");
        assert_eq!(why("a:z"), "there's no window z in the session a");
        assert_eq!(why(""), ": is for the session where it's typed, and this is in none: say SESSION:");
        let here =
            ":x is for the session where it's typed, and this is in none: say SESSION:x; there's a window x: a:1 (%4)";
        assert_eq!(why(":x"), here);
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
            assert_eq!(found(&panes, target, Some("a")).ok(), number, "{target}");
        }
        assert_eq!(found(&panes, "2.5", Some("a")).unwrap_err(), "there's no split a:2.5: a:2 has one shell only");
        assert_eq!(found(&panes, "8", Some("a")).unwrap_err(), "there's no window 8 in the session a");
        let why = "there's no window 9 in the session a; the session 9 is 9:";
        assert_eq!(found(&panes, "9", Some("a")).unwrap_err(), why);
        assert_eq!(found(&panes, "9", None), Ok(7), "typed elsewhere");
        let why = "there's no session 2; there's a window with that id, which is %2";
        assert_eq!(found(&panes, "2", None).unwrap_err(), why);
        assert_eq!(found(&panes, "8", None).unwrap_err(), "there's no session 8");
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
        assert_eq!(Windows::of(&panes, &Splits::default()).address_of(&panes[3]).unwrap(), "a:3");
    }

    #[test]
    fn a_place_names_nothing_while_one_that_cannot_be_read_may_have_been_before_it() {
        let pane = |number, session: &str| Pane { number, session: session.into(), ..Pane::default() };
        let panes =
            [pane(1, "a"), pane(3, "a"), Pane { damage: Some(Damage::Broken("half of it".into())), ..pane(2, "") }];
        for (target, number) in [("a:2", None), ("%2", Some(2)), ("%3", Some(3)), ("a", Some(1)), ("", None)] {
            assert_eq!(found(&panes, target, None).ok(), number, "{target}");
        }
        let windows = Windows::of(&panes, &Splits::default());
        assert_eq!(windows.address_of(&panes[1]).unwrap(), "a:-");
        assert!(windows.find_beside("+1", &panes[0]).unwrap().is_err());
        let why = "%2 can't be read, and may have been a:2: say which one by its %NUMBER";
        assert_eq!(found(&panes, "a:2", None).unwrap_err(), why);
        // A window that is found by its name has one pane, and none of the others can be in it.
        let named = [Pane { name: "x".into(), ..pane(1, "a") }, panes[2].clone()];
        assert_eq!(found(&named, "a:x.0", None).ok(), Some(1));
        assert_eq!(found(&named, "a:1.0", None).ok(), None);
        let splits: Splits =
            serde_json::from_str(r#"{"windows":[{"shape":{"across":0.5,"first":2,"second":1}}]}"#).unwrap();
        let windows = Windows::of(&named, &splits);
        assert!(windows.find("a:x.1", None).is_err(), "unless it's the other one of that window");
        for target in ["a", "a:x"] {
            assert!(windows.find(target, None).unwrap().pane.is_none(), "{target} isn't known to be one shell");
        }
        // The number of a window here must never lead to a window of another session.
        let panes =
            [pane(1, "a"), pane(4, "2"), Pane { damage: Some(Damage::Broken("half of it".into())), ..pane(5, "") }];
        assert_eq!(found(&panes, "2", Some("a")).ok(), None);
    }

    #[test]
    fn a_window_is_found_by_how_far_it_is_and_the_row_has_ends() {
        let pane = |number, session: &str| Pane { number, session: session.into(), order: number, ..Pane::default() };
        let panes = [pane(1, "a"), pane(2, "a"), pane(3, "a"), pane(4, "b")];
        let windows = Windows::of(&panes, &Splits::default());
        for (target, number) in [
            ("+1", Some(3)),
            (":+1", Some(3)),
            ("-1", Some(1)),
            ("+0", Some(2)),
            ("+2", None),
            ("-2", None),
            ("-9", None),
        ] {
            let found = windows.find_beside(target, &panes[1]).unwrap();
            assert_eq!(found.ok().map(|found| found.window.first().number), number, "{target}");
        }
        assert_eq!(windows.find_beside("+2", &panes[1]).unwrap().unwrap_err(), "a:2 has no window at +2");
        for target in ["1", "a", "", "+", "-", "+a", "++1", "a:+1", "%1"] {
            assert!(windows.find_beside(target, &panes[1]).is_none(), "{target}");
        }
    }

    #[test]
    fn a_split_window_is_one_in_its_row_and_each_of_its_panes_has_a_number_of_its_own() {
        let pane = |(number, order, name, visited): (u32, u32, &str, u64)| Pane {
            number,
            order,
            name: name.into(),
            visited,
            session: "a".into(),
            ..Pane::default()
        };
        let panes = [(2, 0, "x", 1), (3, 1, "y", 2), (5, 1, "y", 9), (8, 1, "y", 3), (4, 2, "z.1", 0), (6, 3, ".2", 0)];
        let panes = panes.map(pane);
        let mut splits = Splits::default();
        splits.add(8, Spot { of: 3, whole: false, with: None, side: Side::Left, share: 0.5 }).unwrap();
        splits.add(5, Spot { of: 3, whole: false, with: None, side: Side::Down, share: 0.5 }).unwrap();
        let windows = Windows::of(&panes, &splits);
        let find = |target, own: &Pane| {
            let found = windows.find(target, Some(own)).ok()?;
            Some((found.window.first().number, found.pane.map(|pane| pane.number)))
        };
        for (target, found) in [
            ("a", Some((8, None))), // its user is in one of them, and that may be another in a moment
            ("a:2", Some((8, None))),
            ("2", Some((8, None))),
            ("a:y", Some((8, None))),
            ("%3", Some((8, Some(3)))),
            ("a:2.1", Some((8, Some(8)))),
            (":2.2", Some((8, Some(3)))),
            ("2.3", Some((8, Some(5)))),
            ("a:y.3", Some((8, Some(5)))),
            ("a:2.0", None),
            ("2.0", None),
            ("2.4", None),
            ("3", Some((4, Some(4)))),
            ("3.0", Some((4, Some(4)))),
            ("3.1", Some((4, Some(4)))),
            ("a:z.1", Some((4, Some(4)))), // its name
            ("a:z.1.1", Some((4, Some(4)))),
            ("a:z", None),
            (".2", Some((6, Some(6)))), // so is this
            (".3", Some((8, Some(5)))),
            (".0", None),
            (".4", None),
        ] {
            assert_eq!(find(target, &panes[1]), found, "{target}");
        }
        assert_eq!(find(".1", &panes[0]), Some((2, Some(2))));
        let why = "there's no split a:2.0: a:2 has a:2.1 to a:2.3";
        assert_eq!(windows.find("2.0", Some(&panes[1])).unwrap_err(), why);
        let addresses = panes.iter().map(|pane| windows.address_of(pane).unwrap()).collect::<Vec<_>>();
        assert_eq!(addresses, ["a:1", "a:2.2", "a:2.3", "a:2.1", "a:3", "a:4"]);
        let beside = |target| windows.find_beside(target, &panes[2]).unwrap().map(|found| found.window.first().number);
        assert_eq!([beside("+1"), beside("-1")], [Ok(4), Ok(2)]);
        assert_eq!(windows.find("b:2", None).unwrap_err(), "there's no session b");
        assert_eq!(windows.find("y", None).unwrap_err(), "there's no session y; there's a window y: a:2 (%8)");
    }
}
