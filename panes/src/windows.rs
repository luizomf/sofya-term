//! The windows of the list: one or more panes that show together, in one place of the row and with one name.
//!
//! Each pane has a copy of both, so that they outlive any of them. The place is the lowest of its panes, and the name
//! that of the first one. A pane that can't be shown with the others is a window by itself, so that each is always in
//! exactly one.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    iter,
};

use crate::{
    Damage, Pane, Shape, Splits,
    list::{compare, place},
};

#[derive(Clone, Debug)]
pub struct Window<'a> {
    first: &'a Pane,
    others: Vec<&'a Pane>,
    /// Where each of its panes is. It has no others.
    pub shape: Shape,
}

impl<'a> Window<'a> {
    const fn alone(pane: &'a Pane) -> Self {
        Self { first: pane, others: vec![], shape: Shape::One(pane.number) }
    }

    /// Its panes, in the order of `Shape::panes`.
    pub fn panes(&self) -> impl Iterator<Item = &'a Pane> + '_ {
        iter::once(self.first).chain(self.others.iter().copied())
    }

    /// The one that gives the window its name.
    #[must_use]
    pub const fn first(&self) -> &'a Pane {
        self.first
    }

    #[must_use]
    pub const fn is_split(&self) -> bool {
        !self.others.is_empty()
    }

    #[must_use]
    pub fn has(&self, number: u32) -> bool {
        self.panes().any(|pane| pane.number == number)
    }

    #[must_use]
    pub fn session(&self) -> &'a str {
        &self.first.session
    }

    #[must_use]
    pub fn label(&self) -> String {
        self.first.label()
    }

    /// The pane that its user is in, or was last.
    #[must_use]
    pub fn current(&self) -> &'a Pane {
        self.panes().max_by_key(|pane| (pane.visited, Reverse(self.index(pane)))).unwrap_or(self.first)
    }

    /// Which of its panes this is, from 1.
    #[must_use]
    pub fn index(&self, pane: &Pane) -> usize {
        self.panes().take_while(|one| one.number != pane.number).count() + 1
    }

    /// The pane that stands for it in the row, as it does in an older version, which shows each of them there.
    pub(crate) fn lowest(&self) -> &'a Pane {
        self.panes().min_by_key(|pane| place(pane)).unwrap_or(self.first)
    }
}

/// All windows, by session and in the order of their row. A pane that can't be read comes last, in no session.
#[derive(Clone, Debug)]
pub struct Windows<'a> {
    all: Vec<Window<'a>>,
    /// A pane that can't be read. It may be before any other.
    lost: Option<u32>,
    /// The panes of windows that one of those belongs to.
    torn: HashSet<u32>,
    /// Why it isn't known which panes are one window.
    damage: Option<Damage>,
}

impl<'a> Windows<'a> {
    #[must_use]
    pub fn of(panes: &'a [Pane], splits: &Splits) -> Self {
        let known: HashMap<_, _> =
            panes.iter().filter(|pane| pane.damage.is_none()).map(|pane| (pane.number, pane)).collect();
        let mut all: Vec<_> = splits.shapes().filter_map(|shape| together(shape, &known)).collect();
        let taken: HashSet<_> = all.iter().flat_map(Window::panes).map(|pane| pane.number).collect();
        all.extend(panes.iter().filter(|pane| !taken.contains(&pane.number)).map(Window::alone));
        all.sort_by(|one, other| compare(one.lowest(), other.lowest()));
        let lost: Vec<_> = panes.iter().filter(|pane| pane.damage.is_some()).map(|pane| pane.number).collect();
        let torn = splits.shapes().filter(|shape| lost.iter().any(|lost| shape.has(*lost))).flat_map(Shape::panes);
        Self { all, torn: torn.collect(), lost: lost.first().copied(), damage: splits.damage().cloned() }
    }

    /// The same for a place in this window, whose own place is certain.
    #[must_use]
    pub fn doubt_in(&self, window: &Window<'_>, target: &str) -> Option<String> {
        let is_sure = self.damage.is_none() && !self.torn.contains(&window.first.number);
        if is_sure { None } else { self.doubt(target) }
    }

    /// Why the window in a place may not be the one that somebody means, if that is so.
    pub(crate) fn doubt(&self, target: &str) -> Option<String> {
        let lost = self.lost.map(|lost| format!("%{lost} can't be read, and may have been {target}"));
        let unknown = || {
            self.damage
                .as_ref()
                .map(|why| format!("panes/splits, which says what windows are split, can't be read ({why})"))
        };
        lost.or_else(unknown).map(|why| format!("{why}: say which one by its %NUMBER"))
    }

    pub fn iter(&self) -> impl Iterator<Item = &Window<'a>> {
        self.all.iter()
    }

    /// The panes of all windows.
    pub fn panes(&self) -> impl Iterator<Item = &'a Pane> + '_ {
        self.iter().flat_map(Window::panes)
    }

    #[must_use]
    pub fn pane(&self, number: u32) -> Option<&'a Pane> {
        self.panes().find(|pane| pane.number == number)
    }

    /// The names of the sessions, in the order of the list.
    #[must_use]
    pub fn sessions(&self) -> Vec<&'a str> {
        let mut seen = HashSet::new();
        let names = self.iter().filter(|window| window.first.damage.is_none()).map(Window::session);
        names.filter(|name| seen.insert(*name)).collect()
    }

    /// Whether nobody asked for this session: it has one window, split or not, and nobody gave a name to either.
    #[must_use]
    pub fn is_plain(&self, name: &str) -> bool {
        let mut windows = self.session(name);
        windows.next().is_some_and(|window| window.panes().all(Pane::is_unnamed)) && windows.next().is_none()
    }

    /// Where to go in a session: to the last pane that its user was in, among those that are awake. Only if all of
    /// them are asleep, one wakes.
    pub fn entry(&self, name: &str, awake: impl Fn(u32) -> bool) -> Option<&'a Pane> {
        let awake = self.session(name).flat_map(Window::panes).filter(|pane| awake(pane.number));
        let place = |pane: &&Pane| (pane.visited, Reverse((pane.order, pane.number)));
        awake.max_by_key(place).or_else(|| self.current(name).map(Window::current))
    }

    /// The windows of a session, in the order of their row.
    pub fn session<'b>(&'b self, name: &str) -> impl Iterator<Item = &'b Window<'a>> {
        self.iter().filter(move |window| window.first.damage.is_none() && window.session() == name)
    }

    /// The window where this pane is.
    #[must_use]
    pub fn of_pane(&self, number: u32) -> Option<&Window<'a>> {
        self.iter().find(|window| window.has(number))
    }

    /// The window of a session that its user is in, or was last.
    #[must_use]
    pub fn current(&self, name: &str) -> Option<&Window<'a>> {
        self.session(name).max_by_key(|window| {
            let lowest = window.lowest();
            (window.current().visited, Reverse((lowest.order, lowest.number)))
        })
    }

    /// Its place in its session, from 1 and without gaps.
    #[must_use]
    pub fn index(&self, window: &Window<'_>) -> usize {
        self.session(window.session()).take_while(|one| one.first.number != window.first.number).count() + 1
    }
}

/// The panes of a shape that can show together: those that are there, in the session of the first.
fn together<'a>(shape: &Shape, known: &HashMap<u32, &'a Pane>) -> Option<Window<'a>> {
    let mut panes = shape.panes().into_iter().filter_map(|number| known.get(&number).copied());
    let first = panes.next()?;
    let others: Vec<_> = panes.filter(|pane| pane.session == first.session).collect();
    let is_here = |number| number == first.number || others.iter().any(|pane| pane.number == number);
    let shape = shape.clone().with_only(&mut { is_here })?;
    Some(Window { first, others, shape })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Side, Spot};

    #[test]
    fn a_session_with_one_split_window_has_one_window_and_stays_plain() {
        let pane = |number, session: &str, visited| Pane {
            number,
            session: session.into(),
            automatic: Some(session.into()),
            order: number,
            visited,
            ..Pane::default()
        };
        let mut panes = [pane(1, "a", 5), pane(2, "a", 9), pane(3, "b", 0), pane(4, "b", 7)];
        let mut splits = Splits::default();
        splits.add(2, Spot { of: 1, whole: false, with: None, side: Side::Right, share: 0.5 }).unwrap();
        let windows = Windows::of(&panes, &splits);
        assert_eq!(windows.sessions(), ["a", "b"]);
        assert_eq!(["a", "b", "c"].map(|name| windows.is_plain(name)), [true, false, false]);
        assert_eq!([1, 2, 9].map(|number| windows.pane(number).map(|pane| pane.number)), [Some(1), Some(2), None]);
        let entry = |name, awake: &[u32]| windows.entry(name, |pane| awake.contains(&pane)).map(|pane| pane.number);
        assert_eq!(entry("a", &[1, 2]), Some(2), "where somebody was last");
        assert_eq!(entry("a", &[1]), Some(1), "the one that is awake, in the same window");
        assert_eq!((entry("a", &[]), entry("b", &[3]), entry("c", &[])), (Some(2), Some(3), None));

        panes[1].name = "logs".into();
        assert!(!Windows::of(&panes, &splits).is_plain("a"), "somebody gave it a name");
    }
}
