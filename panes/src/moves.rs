//! What changes which panes are one window, and where the windows are in their row.
//!
//! Each of these writes more than one file. A program may be ended between two of them, so the order matters: after
//! each single write every pane is in one window, no window has lost its name, and all others are in the place that they
//! had or in the one that they get. That's why a change is first a `Draft`, a row of writes, and only then done.

use std::{collections::HashSet, io};

use crate::{
    List, Pane, Shape, Splits, Spot, Window, Windows, free_session,
    list::{compare, session},
    name_after,
    plain::automatic,
};

#[derive(Clone, Debug)]
enum Write {
    Pane(Box<Pane>),
    Splits(Splits),
    /// This pane has nothing to do any more with the change of a session's name that isn't finished.
    Renamed(u32),
}

/// The list as it will be after these writes.
#[derive(Debug, Default)]
struct Draft {
    /// In order, without those that can't be read.
    panes: Vec<Pane>,
    /// Their shells are over, and their files are about to go. But if the machine is going down they stay, and then
    /// they are in their windows again. So they get a new place with the others.
    over: Vec<Pane>,
    /// The numbers of those that can't be read.
    unread: HashSet<u32>,
    splits: Splits,
    /// Numbers in the splits that have no file any more.
    gone: HashSet<u32>,
    /// Those of a session whose change of name isn't finished.
    renaming: HashSet<u32>,
    writes: Vec<Write>,
}

impl Draft {
    fn windows(&self) -> Windows<'_> {
        Windows::of(&self.panes, &self.splits)
    }

    fn pane(&self, number: u32) -> Result<&Pane, String> {
        let pane = self.panes.iter().find(|pane| pane.number == number);
        pane.ok_or_else(|| {
            let is_there = self.unread.contains(&number);
            if is_there { format!("%{number} can't be read") } else { format!("there's no window %{number}") }
        })
    }

    fn edit(&mut self, number: u32, change: impl FnOnce(&mut Pane)) {
        let Some(pane) = self.panes.iter_mut().chain(&mut self.over).find(|pane| pane.number == number) else {
            return;
        };
        let before = pane.clone();
        change(pane);
        if *pane != before {
            self.writes.push(Write::Pane(Box::new(pane.clone())));
        }
    }

    /// Changes which panes are one window. That also takes out what is in none any more.
    fn reshape(&mut self, change: impl FnOnce(&mut Splits) -> Result<(), String>) -> Result<(), String> {
        if let Some(why) = self.splits.damage() {
            let kept = "a person who splits one begins another file, and this one is kept as panes/splits.unread";
            return Err(format!("panes/splits, which says what windows are split, can't be read: {why}; {kept}"));
        }
        let mut splits = self.splits.clone();
        let windows = self.windows();
        // Those of another session have a window of their own already.
        let mut strays = HashSet::new();
        for shape in splits.shapes() {
            let panes = shape.panes();
            let together = panes.iter().find_map(|number| windows.of_pane(*number));
            let is_stray = |number: &u32| {
                windows.of_pane(*number).is_some() && together.is_some_and(|window| !window.has(*number))
            };
            strays.extend(panes.iter().copied().filter(is_stray));
        }
        splits.retain(|number| !self.gone.contains(&number) && !strays.contains(&number));
        change(&mut splits)?;
        splits.forget_those_alone();
        if splits != self.splits {
            self.splits = splits.clone();
            self.writes.push(Write::Splits(splits));
        }
        Ok(())
    }

    /// The panes of each window of a session, in the order of the row, and the place of that window.
    fn row(&self, name: &str) -> Vec<(Vec<u32>, u32)> {
        let windows = self.windows();
        let row = windows.session(name).map(|window| {
            let mut panes: Vec<_> = window.panes().map(|pane| pane.number).collect();
            let its = self.splits.shapes().find(|shape| shape.has(window.first().number));
            let over = self.over.iter().filter(|pane| pane.session == name);
            panes.extend(over.map(|pane| pane.number).filter(|number| its.is_some_and(|its| its.has(*number))));
            (panes, window.lowest().order)
        });
        row.collect()
    }

    /// Gives all panes of a window the same place. With the first of them the window is there, or still before it.
    fn move_to(&mut self, panes: &[u32], order: u32) {
        for number in panes {
            self.edit(*number, |pane| pane.order = order);
        }
    }

    /// Gives each window of a session a place that no other has, and all its panes the same place and name. An older
    /// version changes only one of them, and a move that was stopped may leave two windows in the same place.
    fn settle(&mut self, name: &str) {
        let mut free = 0;
        let mut row = self.row(name);
        for (_, order) in &mut row {
            *order = (*order).max(free);
            free = order.saturating_add(1);
        }
        // From the last one, so that none passes by another.
        for (panes, order) in row.iter().rev() {
            self.move_to(panes, *order);
            let Some(first) = panes.first().and_then(|first| self.pane(*first).ok()) else { continue };
            let name = first.name.clone();
            for number in panes {
                self.edit(*number, |pane| pane.name.clone_from(&name));
            }
        }
    }

    /// A pane that is the way of an ssh is out of sight, and so would be whatever shows with it. Once the user of that
    /// ssh is gone it's a window as any other, and from now on it stays one.
    fn uncover(&mut self, number: u32) -> Result<(), String> {
        let pane = self.pane(number)?;
        if pane.was_covered() && pane.is_held() {
            return Err(format!("%{number} is out of sight, since an ssh went from it to another machine"));
        }
        self.edit(number, |pane| (pane.covered, pane.holder) = (false, None));
        Ok(())
    }

    /// Adds a pane beside another. Its file comes last, or it would be a window by itself for a moment.
    fn split(&mut self, new: Pane, spot: Spot) -> Result<Pane, String> {
        self.uncover(spot.of)?;
        let name = self.pane(spot.of)?.session.clone();
        self.settle(&name);
        let beside = self.pane(spot.of)?;
        let pane = Pane {
            session: name.clone(),
            name: beside.name.clone(),
            order: beside.order,
            automatic: automatic(&self.panes, &name),
            // Whoever makes it may begin with a copy of the one beside it, and these are of that shell alone.
            conversation: None,
            ended: None,
            visited: 0,
            covered: false,
            way: false,
            holder: None,
            ..new
        };
        self.reshape(|splits| splits.add(pane.number, spot))?;
        self.panes.push(pane.clone());
        self.writes.push(Write::Pane(Box::new(pane.clone())));
        Ok(pane)
    }

    /// Makes a pane a window by itself, at the end of the row, so that no other changes its place. It has the name of
    /// its window until it's out of it, or that would lose its name with the first of its panes.
    fn break_off(&mut self, number: u32) -> Result<(), String> {
        let name = self.pane(number)?.session.clone();
        if !self.windows().of_pane(number).is_some_and(Window::is_split) {
            return Err(format!("%{number} is alone in its window"));
        }
        self.settle(&name);
        let last = session(&self.panes, &name).map(|pane| pane.order).max().unwrap_or(0);
        self.edit(number, |pane| pane.order = last.saturating_add(1));
        self.reshape(|splits| {
            splits.retain(|one| one != number);
            Ok(())
        })?;
        self.edit(number, |pane| pane.name.clear());
        Ok(())
    }

    /// Takes a pane to a place beside another, in the same window or in another of the session.
    fn join(&mut self, number: u32, spot: Spot) -> Result<(), String> {
        if number == spot.of {
            return Err(format!("%{number} can't go beside itself"));
        }
        let (from, name) = (self.pane(number)?.session.clone(), self.pane(spot.of)?.session.clone());
        self.uncover(number)?;
        self.uncover(spot.of)?;
        if from != name {
            // Somebody gave a name to what it was in. That goes with the last one, and the shell still isn't to end as one
            // that nobody named.
            if !self.pane(number)?.is_unnamed() && session(&self.panes, &from).nth(1).is_none() {
                self.edit(number, |pane| pane.kept = true);
            }
            self.leave(number)?;
            self.enter(number, &name, automatic(&self.panes, &name));
        }
        let windows = self.windows();
        let from = windows.of_pane(number).filter(|window| window.is_split());
        let (is_split, is_there) = (from.is_some(), from.is_some_and(|window| window.has(spot.of)));
        if is_split && !is_there {
            self.break_off(number)?;
        } else {
            self.settle(&name);
        }
        if !is_there {
            let Pane { name, order, .. } = self.pane(spot.of)?.clone();
            // If it comes from before that window, it first goes beside it, or the window would come to its place.
            self.edit(number, |pane| pane.order = pane.order.max(order));
            self.edit(number, |pane| pane.name = name);
        }
        self.reshape(|splits| {
            splits.retain(|one| one != number);
            splits.add(number, spot)
        })?;
        if !is_there {
            let order = self.pane(spot.of)?.order;
            self.edit(number, |pane| pane.order = order);
        }
        Ok(())
    }

    /// Makes a pane the only one of a session of its own, named after its folder.
    fn alone(&mut self, number: u32) -> Result<(), String> {
        let pane = self.pane(number)?;
        if session(&self.panes, &pane.session).nth(1).is_none() {
            return Err(format!("%{number} is alone in its session"));
        }
        let name = free_session(&name_after(pane.folder.as_deref()), &self.panes);
        self.uncover(number)?;
        self.leave(number)?;
        self.enter(number, &name, Some(name.clone()));
        Ok(())
    }

    /// Makes a pane a window by itself, if it isn't one, before it goes to another session.
    fn leave(&mut self, number: u32) -> Result<(), String> {
        if self.windows().of_pane(number).is_some_and(Window::is_split) {
            return self.break_off(number);
        }
        // It may still be written beside some that are over.
        self.reshape(|splits| {
            splits.retain(|one| one != number);
            Ok(())
        })
    }

    /// Takes a window of one pane to another session, as the last one there. All of it is a single write, so it's always in
    /// one of both. The name was that of the window that it left.
    fn enter(&mut self, number: u32, name: &str, automatic: Option<String>) {
        if self.renaming.remove(&number)
            && let Ok(pane) = self.pane(number).cloned()
        {
            // With the name that its session has now, and then nobody takes the one that it gets for the old one.
            self.writes.extend([Write::Pane(Box::new(pane)), Write::Renamed(number)]);
        }
        let all = self.panes.iter().chain(&self.over).filter(|pane| pane.session == name);
        let order = all.map(|pane| pane.order.saturating_add(1)).max().unwrap_or(0);
        self.edit(number, |pane| {
            (pane.session, pane.automatic, pane.order) = (name.into(), automatic, order);
            pane.name.clear();
        });
        self.panes.sort_by(compare);
    }

    /// Two panes of a window change places.
    fn exchange(&mut self, one: u32, other: u32) -> Result<(), String> {
        let is_there = self.windows().of_pane(one).is_some_and(|window| window.has(other));
        if !is_there {
            return Err(format!("%{one} and %{other} aren't in the same window"));
        }
        // The name is that of the first, and another may come to be that.
        let name = self.pane(one)?.session.clone();
        self.settle(&name);
        self.reshape(|splits| {
            splits.exchange(one, other);
            Ok(())
        })
    }

    /// Puts the windows of a session in the order in which `change` leaves them. It has to keep all of them. If this is
    /// stopped half way, some are still where they were.
    fn arrange(&mut self, number: u32, change: impl FnOnce(&mut Vec<Vec<u32>>) -> bool) -> bool {
        let Ok(Pane { session: name, .. }) = self.pane(number).cloned() else { return false };
        let mut row: Vec<_> = self.row(&name).into_iter().map(|(panes, _)| panes).collect();
        let before = row.clone();
        let changed = change(&mut row);
        if row == before {
            return changed; // and nothing to write
        }
        // The same places are used again, so that one that can't be read now keeps its own.
        self.settle(&name);
        let orders: Vec<_> = self.row(&name).into_iter().map(|(_, order)| order).collect();
        for (panes, order) in row.into_iter().zip(orders) {
            self.move_to(&panes, order);
        }
        changed
    }
}

impl List {
    /// Opens a pane beside another, as a part of its window. `make` gets to see that one. It isn't said here that its
    /// user goes there.
    ///
    ///  # Errors
    ///  When the list can't be read or changed. Inside of that, why it can't be split.
    pub fn split(&self, spot: Spot, make: impl FnOnce(&Pane) -> Pane) -> io::Result<Result<Pane, String>> {
        self.rearrange(|draft| {
            let beside = match draft.pane(spot.of) {
                Ok(beside) => beside,
                Err(why) => return Ok(Err(why)),
            };
            let new = Pane { number: self.next()?, ..make(beside) };
            Ok(draft.split(new, spot))
        })
    }

    /// Makes a pane of a split window a window of its own, the last of the session.
    ///
    ///  # Errors
    ///  As above.
    pub fn break_off(&self, number: u32) -> io::Result<Result<(), String>> {
        self.rearrange(|draft| Ok(draft.break_off(number)))
    }

    /// Takes a pane to a place beside another of its session, in the same window or not.
    ///
    ///  # Errors
    ///  As above.
    pub fn join(&self, number: u32, spot: Spot) -> io::Result<Result<(), String>> {
        self.rearrange(|draft| Ok(draft.join(number, spot)))
    }

    /// Makes a pane a session of its own, which nobody gave a name.
    ///
    ///  # Errors
    ///  As above.
    pub fn alone(&self, number: u32) -> io::Result<Result<(), String>> {
        self.rearrange(|draft| Ok(draft.alone(number)))
    }

    /// Two panes of a window change places.
    ///
    ///  # Errors
    ///  As above.
    pub fn exchange(&self, one: u32, other: u32) -> io::Result<Result<(), String>> {
        self.rearrange(|draft| Ok(draft.exchange(one, other)))
    }

    /// Moves the line between two panes of a window: how much of the room is at its left, or above it.
    ///
    ///  # Errors
    ///  As above.
    pub fn share(&self, one: u32, other: u32, share: f64) -> io::Result<Result<(), String>> {
        let move_line = |splits: &mut Splits| {
            splits
                .share(one, other, share)
                .then_some(())
                .ok_or_else(|| format!("no line is between %{one} and %{other}"))
        };
        self.rearrange(|draft| Ok(draft.reshape(move_line)))
    }

    /// Names a window, all its panes. An empty name is none. False if it's gone.
    ///
    ///  # Errors
    ///  When the list, or that pane, can't be read or changed.
    pub fn name_window(&self, number: u32, name: &str) -> io::Result<bool> {
        self.rearrange(|draft| {
            let session = match draft.pane(number) {
                Ok(pane) => pane.session.clone(),
                Err(why) if draft.unread.contains(&number) => return Err(io::Error::other(why)),
                Err(_) => return Ok(Ok(false)),
            };
            // The first comes first here too, and it's the one that counts.
            let window = draft.row(&session).into_iter().find(|(panes, _)| panes.contains(&number));
            let panes = window.map_or_default(|(panes, _)| panes);
            for one in panes {
                draft.edit(one, |pane| pane.name = name.into());
            }
            Ok(Ok(true))
        })
        .map(|named| named == Ok(true))
    }

    /// Two windows of a session change places. False if one of them is gone, or is in another session. Any pane of a
    /// window stands for it.
    pub fn swap(&self, one: u32, other: u32) -> io::Result<bool> {
        self.arrange(one, |row| {
            let place = |number| row.iter().position(|one| one.contains(&number));
            let places = place(one).zip(place(other));
            places.inspect(|(one, other)| row.swap(*one, *other)).is_some()
        })
    }

    /// Moves a window of a session: after the last of these that is there, or to the beginning. Any pane of a window
    /// stands for it.
    pub fn move_after(&self, number: u32, left: &[u32]) -> io::Result<bool> {
        self.arrange(number, |row| {
            let Some(index) = row.iter().position(|window| window.contains(&number)) else { return false };
            let window = row.remove(index);
            let is_left = |window: &Vec<u32>| window.iter().any(|one| left.contains(one));
            row.insert(row.iter().rposition(is_left).map_or(0, |index| index + 1), window);
            true
        })
    }

    fn arrange(&self, number: u32, change: impl FnOnce(&mut Vec<Vec<u32>>) -> bool) -> io::Result<bool> {
        self.rearrange(|draft| Ok(Ok(draft.arrange(number, change)))).map(|changed| changed == Ok(true))
    }

    /// Plans a change with the lock, and then does it, one write after the other. If it's refused, nothing is written.
    fn rearrange<T>(
        &self,
        plan: impl FnOnce(&mut Draft) -> io::Result<Result<T, String>>,
    ) -> io::Result<Result<T, String>> {
        let _turn = self.lock()?;
        let (panes, over, unread) = self.settle()?;
        let splits = self.splits()?;
        let is_gone = |number: &u32| is_gone(&self.has(*number));
        let gone = splits.shapes().flat_map(Shape::panes).filter(is_gone).collect();
        let renaming = self.still_renamed()?;
        let mut draft = Draft { panes, over, unread, splits, gone, renaming, writes: vec![] };
        let planned = plan(&mut draft)?;
        for write in draft.writes.iter().filter(|_| planned.is_ok()) {
            match write {
                Write::Pane(pane) => self.write(pane)?,
                Write::Splits(splits) => self.write_splits(splits)?,
                Write::Renamed(number) => self.leave_renaming(*number)?,
            }
        }
        Ok(planned)
    }
}

/// If it can't be found out, it's there.
const fn is_gone(has: &io::Result<bool>) -> bool {
    matches!(has, Ok(false))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::Side;

    #[test]
    fn a_pane_that_nobody_could_look_for_is_still_there() {
        assert!(!is_gone(&Err(io::ErrorKind::PermissionDenied.into())) && !is_gone(&Ok(true)) && is_gone(&Ok(false)));
    }

    /// Always the same numbers for the same seed.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, limit: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % limit.max(1) as u64).unwrap()
        }

        fn pane(&mut self, draft: &Draft) -> u32 {
            draft.panes.get(self.below(draft.panes.len())).map_or(0, |pane| pane.number)
        }

        fn spot(&mut self, draft: &Draft) -> Spot {
            let side = [Side::Left, Side::Right, Side::Up, Side::Down][self.below(4)];
            let with = (self.below(4) == 0).then(|| self.pane(draft));
            Spot { of: self.pane(draft), whole: self.below(4) == 0, with, side, share: 0.5 }
        }
    }

    /// The panes of each window, its name, its session and its place.
    type Seen = Vec<(BTreeSet<u32>, String, String, usize)>;

    fn seen(draft: &Draft) -> Seen {
        let windows = draft.windows();
        let each = windows.iter().map(|window| {
            let panes = window.panes().map(|pane| pane.number).collect();
            (panes, window.first().name.clone(), window.session().into(), windows.index(window))
        });
        each.collect()
    }

    fn copy(draft: &Draft) -> Draft {
        let Draft { panes, over, unread, splits, gone, renaming, .. } = draft;
        let (panes, over, unread) = (panes.clone(), over.clone(), unread.clone());
        let (splits, gone, renaming) = (splits.clone(), gone.clone(), renaming.clone());
        Draft { panes, over, unread, splits, gone, renaming, writes: vec![] }
    }

    /// What is there after each single write.
    fn steps(before: &Draft, writes: &[Write]) -> Vec<Draft> {
        let mut now = copy(before);
        let steps = writes.iter().map(|write| {
            match write {
                Write::Splits(splits) => now.splits = splits.clone(),
                Write::Renamed(number) => drop(now.renaming.remove(number)),
                Write::Pane(pane) => {
                    let all = now.panes.iter_mut().chain(&mut now.over);
                    match all.into_iter().find(|one| one.number == pane.number) {
                        Some(one) => one.clone_from(pane),
                        None => now.panes.push((**pane).clone()),
                    }
                }
            }
            now.panes.sort_by(compare);
            copy(&now)
        });
        steps.collect()
    }

    /// What an older version does, which knows of no splits.
    fn older(dice: &mut Dice, now: &mut Draft, number: u32, what: usize) {
        match what {
            14 => now.edit(number, |pane| pane.name = format!("old{number}")),
            // A new name for the session, that only one of them got.
            15 => {
                let other = dice.pane(now);
                let session = now.pane(other).map_or_else(|_| "a".into(), |pane| pane.session.clone());
                now.edit(number, |pane| pane.session = session);
            }
            _ => {
                let count = now.panes.len();
                let orders: Vec<_> = (0..count).map(|_| u32::try_from(dice.below(count)).unwrap()).collect();
                now.panes.iter_mut().zip(orders).for_each(|(pane, order)| pane.order = order);
            }
        }
    }

    /// Whether this takes a pane from where it was.
    fn moves(what: usize) -> bool {
        (5..=10).contains(&what) || what == 17
    }

    /// Where each window is after a move, all of it, and that its session is settled.
    fn check_places(before: &Draft, now: &Draft, what: usize, number: u32, why: &str) {
        let (first, last) = (seen(before), seen(now));
        let moved = moves(what).then_some(number);
        let from = first.iter().find(|window| window.0.contains(&number)).unwrap();
        // One that was a window by itself and joins another leaves its place to the next ones.
        let leaves = (8..=10).contains(&what) || what == 17;
        let leaves = leaves && from.0.len() == 1;
        for (panes, _, session, place) in &first {
            let stays: BTreeSet<_> = panes.iter().copied().filter(|one| Some(*one) != moved).collect();
            if !stays.is_empty() {
                let is_later = leaves && from.2 == *session && from.3 < *place;
                let after = last.iter().find(|window| stays.is_subset(&window.0)).unwrap();
                assert_eq!(after.3, place - usize::from(is_later), "{stays:?}: {why}\nafter {last:?}");
            }
        }
        // A split is of any pane, and its new one says which.
        let changed =
            if (2..=4).contains(&what) { now.panes.iter().map(|pane| pane.number).max() } else { Some(number) };
        let changed = &now.pane(changed.unwrap()).unwrap().session;
        let windows = now.windows();
        let row: Vec<_> = windows.session(changed).collect();
        assert!(row.is_sorted_by(|one, next| one.lowest().order < next.lowest().order), "two in one place: {why}");
        for window in row {
            let (order, name) = (window.lowest().order, &window.first().name);
            let shape = now.splits.shapes().find(|shape| shape.has(window.first().number));
            let is_of = |pane: &&Pane| pane.session == *changed && shape.is_some_and(|shape| shape.has(pane.number));
            for pane in window.panes().chain(now.over.iter().filter(is_of)) {
                assert_eq!((pane.order, &pane.name), (order, name), "%{}: {why}", pane.number);
            }
        }
    }

    /// Whatever the list went through before, with all that an older version does to it, which knows of no splits.
    #[test]
    fn after_each_write_every_pane_is_in_one_window_and_no_other_window_is_anywhere_else() {
        let mut count = 0;
        for seed in 1..=120 {
            let mut dice = Dice(seed * 7919);
            let mut now = Draft::default();
            let mut next = 1;
            for turn in 0..80 {
                let (before, number, other) = (copy(&now), dice.pane(&now), dice.pane(&now));
                let what = dice.below(18);
                let done = match what {
                    0 | 1 => {
                        let session = ["a", "b"][usize::from(dice.below(4) == 0)];
                        let order = self::session(&now.panes, session).map(|pane| pane.order + 1).max().unwrap_or(0);
                        let name = if dice.below(2) == 0 { format!("w{next}") } else { String::new() };
                        now.panes.push(Pane { number: next, session: session.into(), name, order, ..Pane::default() });
                        next += 1;
                        Ok(false)
                    }
                    2..=4 => {
                        next += 1;
                        let spot = dice.spot(&now);
                        now.split(Pane { number: next - 1, ..Pane::default() }, spot).map(|_| true)
                    }
                    5..=7 => now.break_off(number).map(|()| true),
                    8..=10 => {
                        let spot = dice.spot(&now);
                        now.join(number, spot).map(|()| true)
                    }
                    11 => now.exchange(number, other).map(|()| true),
                    17 => now.alone(number).map(|()| true),
                    12 => {
                        now.arrange(number, |row| {
                            let last = row.len() - 1;
                            row.swap(0, last);
                            true
                        });
                        Ok(false)
                    }
                    // Its shell ends, and maybe the file never goes, as the machine is turned off.
                    13 if dice.below(2) == 0 => {
                        now.panes.retain(|pane| pane.number != number);
                        now.gone.insert(number);
                        Ok(false)
                    }
                    13 => {
                        let (over, panes) = now.panes.drain(..).partition(|pane| pane.number == number);
                        now.panes = panes;
                        let back = std::mem::replace(&mut now.over, over);
                        now.panes.extend(back);
                        Ok(false)
                    }
                    _ => {
                        older(&mut dice, &mut now, number, what);
                        Ok(false)
                    }
                };
                now.panes.sort_by(compare);
                let writes = std::mem::take(&mut now.writes);
                let Ok(is_move) = done else {
                    now = before; // refused
                    continue;
                };
                if !is_move {
                    continue;
                }
                count += 1;
                let steps = steps(&before, &writes);
                let (first, last) = (seen(&before), seen(&now));
                assert_eq!(seen(steps.last().unwrap_or(&before)), last, "seed {seed}, turn {turn}");
                let why = format!("seed {seed}, turn {turn}, move {what} of %{number}\nbefore {first:?}");
                check_places(&before, &now, what, number, &why);
                for (index, step) in steps.iter().enumerate() {
                    let here = seen(step);
                    let why = || {
                        format!(
                            "seed {seed}, turn {turn}, move {what}, write {index} of {writes:?}\nbefore {first:?}\nhere {here:?}\nafter {last:?}"
                        )
                    };
                    let all: Vec<_> = here.iter().flat_map(|(panes, ..)| panes).collect();
                    assert_eq!(all.len(), step.panes.len(), "{}", why());
                    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len(), "{}", why());
                    // What stays of each window, when one leaves or comes, has its name and its place.
                    let moved = moves(what).then_some(number);
                    for (panes, name, session, place) in &first {
                        let stays: BTreeSet<_> = panes.iter().copied().filter(|one| Some(*one) != moved).collect();
                        let of = |seen: &Seen| {
                            let window = seen.iter().find(|window| stays.is_subset(&window.0));
                            window.unwrap_or_else(|| panic!("{stays:?} fell apart: {}", why())).clone()
                        };
                        if stays.is_empty() {
                            continue;
                        }
                        let (now, after) = (of(&here), of(&last));
                        assert_eq!((&now.1, &now.2), (name, session), "{stays:?}: {}", why());
                        assert!(now.3 == *place || now.3 == after.3, "{stays:?}: {}", why());
                    }
                }
            }
        }
        assert!(count > 2000, "only {count} of them did anything");
    }
}
