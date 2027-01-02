//! Which panes show together. `panes/splits` has a tree for each window with more than one:
//!
//! ```json
//! {"windows": [{"shape": {"across": 0.5, "first": 17, "second": {"down": 0.6, "first": 19, "second": 23}}}]}
//! ```
//!
//! A window of one isn't there, and without any split there's no such file. The panes are the truth and this is a hint:
//! it says what shows together, and never that a pane exists or is gone. So whoever reads skips what it can't show,
//! and a pane that no tree names is a window by itself. Only a number whose own file is gone leaves the tree: when the
//! machine is turned off all shells end at once, and the splits have to be there the next time.
//!
//! A file that can't be understood is never written over by itself, since a newer version may have left it. Then every
//! pane is a window by itself. See `List::set_splits_aside`.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{self, ErrorKind},
    iter,
    path::PathBuf,
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::{
    Damage, List, Pane,
    list::{is_of_this_file, replace},
};

const FILE: &str = "splits";

/// How many splits can be inside each other. JSON with more than 128 levels can't be read back.
const DEEPEST: usize = 64;

/// How little of the room one side can have. The window that draws it has limits of its own, in columns and rows.
const LEAST: f64 = 0.02;

/// Where something new goes beside what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
    Up,
    Down,
}

/// The place for a pane that comes into a window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// The pane that it goes beside.
    pub of: u32,
    /// Beside all the panes of that window, and not that one alone.
    pub whole: bool,
    /// Beside the smallest part of that window that has this pane too. If it isn't there any more, beside `of` alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<u32>,
    pub side: Side,
    /// How much of the room it takes there, from 0 to 1.
    pub share: f64,
}

impl Spot {
    /// The same place, where the panes have other numbers.
    #[must_use]
    pub fn renumbered(self, number: impl Fn(u32) -> u32) -> Self {
        Self { of: number(self.of), with: self.with.map(number), ..self }
    }
}

/// What a window shows: one pane, or two parts with a line between them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Value", into = "Value")]
pub enum Shape {
    One(u32),
    Two(Box<Two>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Two {
    /// The second is below the first, and not at its right.
    pub down: bool,
    /// How much of the room the first has, from 0 to 1.
    pub share: f64,
    pub first: Shape,
    pub second: Shape,
    /// Fields of a later version.
    rest: Map<String, Value>,
}

/// Where something begins, and how much room it has.
type Span = (f64, f64);

/// A line between two parts of a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    /// A pane at each side, which tell it from the others: see `List::share`.
    pub between: [u32; 2],
    /// How much of the room is before it.
    pub share: f64,
    /// How much of the whole window its two parts have together.
    pub room: f64,
    /// Whether it comes after the pane that was asked about.
    pub is_after: bool,
}

impl TryFrom<Value> for Shape {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, String> {
        Self::read(value, 0)
    }
}

impl From<Shape> for Value {
    fn from(shape: Shape) -> Self {
        shape.write()
    }
}

impl Default for Shape {
    fn default() -> Self {
        Self::One(0)
    }
}

/// A split window that is gone, for somebody who wants it again as it was.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Former {
    pub shape: Shape,
    /// The folder of each shell, by the number that it had.
    pub folders: BTreeMap<u32, String>,
}

impl Shape {
    /// Where to put this pane back once it's gone: beside what shares a line with it now. None if it's alone, or isn't
    /// here.
    #[must_use]
    pub fn spot_of(&self, number: u32) -> Option<Spot> {
        self.spot_in(number, true)
    }

    fn spot_in(&self, number: u32, is_all: bool) -> Option<Spot> {
        let Self::Two(two) = self else { return None };
        let is_it = |part: &Self| matches!(part, Self::One(one) if *one == number);
        let (beside, side, share) = match (is_it(&two.first), is_it(&two.second)) {
            (true, _) => (&two.second, if two.down { Side::Up } else { Side::Left }, two.share),
            (_, true) => (&two.first, if two.down { Side::Down } else { Side::Right }, 1.0 - two.share),
            _ => return two.first.spot_in(number, false).or_else(|| two.second.spot_in(number, false)),
        };
        let of = beside.nearest(side);
        // The smallest part with one pane of each half is all of it.
        let with = match beside {
            Self::Two(two) if !is_all => Some(if two.first.has(of) { &two.second } else { &two.first }.nearest(side)),
            _ => None,
        };
        Some(Spot { of, whole: is_all && matches!(beside, Self::Two(_)), with, side, share })
    }

    /// The pane of these that is the closest to whatever is at this side of them.
    fn nearest(&self, side: Side) -> u32 {
        match self {
            Self::One(number) => *number,
            Self::Two(two) => {
                let is_along = two.down == matches!(side, Side::Up | Side::Down);
                let is_second = is_along && matches!(side, Side::Right | Side::Down);
                if is_second { two.second.nearest(side) } else { two.first.nearest(side) }
            }
        }
    }

    /// Where each pane is in a window that is 1 wide and 1 high: where it begins from the left and its width, and the
    /// same from the top with its height.
    #[must_use]
    pub fn places(&self) -> Vec<(u32, [Span; 2])> {
        let mut places = vec![];
        self.place([(0.0, 1.0), (0.0, 1.0)], &mut places);
        places
    }

    fn place(&self, [across, down]: [Span; 2], places: &mut Vec<(u32, [Span; 2])>) {
        match self {
            Self::One(number) => places.push((*number, [across, down])),
            Self::Two(two) => {
                let cut = |(begins, room): Span| {
                    let first = room * two.share;
                    [(begins, first), (begins + first, room - first)]
                };
                let parts =
                    if two.down { cut(down).map(|down| [across, down]) } else { cut(across).map(|it| [it, down]) };
                for (part, place) in [&two.first, &two.second].into_iter().zip(parts) {
                    part.place(place, places);
                }
            }
        }
    }

    /// The panes at this side of one, that have a part of their edge in common with it.
    #[must_use]
    pub fn toward(&self, number: u32, side: Side) -> Vec<u32> {
        // Less than a cell. Lines that look like one may have been cut a little apart.
        const NEAR: f64 = 0.004;
        // The way that the side goes comes first.
        let turn = |[across, down]: [Span; 2]| {
            if matches!(side, Side::Left | Side::Right) { [across, down] } else { [down, across] }
        };
        let places: Vec<_> = self.places().into_iter().map(|(one, place)| (one, turn(place))).collect();
        let Some((_, [own, edge])) = places.iter().find(|(one, _)| *one == number) else { return vec![] };
        let is_beside = |[place, other]: &[Span; 2]| {
            let (before, after) = if matches!(side, Side::Left | Side::Up) { (place, own) } else { (own, place) };
            let touches = (before.0 + before.1 - after.0).abs() < NEAR;
            touches && (other.0 + other.1).min(edge.0 + edge.1) - other.0.max(edge.0) > NEAR
        };
        places.iter().filter(|(_, place)| is_beside(place)).map(|(one, _)| *one).collect()
    }

    /// The line that gives this pane more room or less: the one after it if it has one, and else the one before it, in a
    /// window cut `down` or across. None if its window isn't cut like that around it.
    #[must_use]
    pub fn line_of(&self, number: u32, down: bool) -> Option<Line> {
        self.lines(number, down, 1.0).into_iter().max_by_key(|line| line.is_after)
    }

    /// All of them, from the outer ones to the closest.
    fn lines(&self, number: u32, down: bool, room: f64) -> Vec<Line> {
        let Self::Two(two) = self else { return vec![] };
        if !self.has(number) {
            return vec![];
        }
        let is_first = two.first.has(number);
        let (part, share) = if is_first { (&two.first, two.share) } else { (&two.second, 1.0 - two.share) };
        let is_along = two.down == down;
        let between = Self::beside_line(&two.first, &two.second);
        let own = is_along.then_some(Line { between, share: two.share, room, is_after: is_first });
        own.into_iter().chain(part.lines(number, down, if is_along { room * share } else { room })).collect()
    }

    /// Where each line would be with the same room for all the panes along it, and a pane at each side of it.
    #[must_use]
    pub fn evened(&self) -> Vec<([u32; 2], f64)> {
        let Self::Two(two) = self else { return vec![] };
        let [first, second] = [&two.first, &two.second].map(|part| part.along(two.down));
        let own = (Self::beside_line(&two.first, &two.second), first / (first + second));
        iter::once(own).chain(two.first.evened()).chain(two.second.evened()).collect()
    }

    /// How many panes are one after another in this direction, where what is cut in the other one counts as one.
    fn along(&self, down: bool) -> f64 {
        match self {
            Self::Two(two) if two.down == down => two.first.along(down) + two.second.along(down),
            _ => 1.0,
        }
    }

    /// How this grows out of one of its panes: each of the others, and its place beside one that is there by then.
    fn growth(&self, of: u32) -> Vec<(u32, Spot)> {
        let Self::Two(two) = self else { return vec![] };
        let (other, side, share) = if two.first.has(of) {
            (&two.second, if two.down { Side::Down } else { Side::Right }, 1.0 - two.share)
        } else {
            (&two.first, if two.down { Side::Up } else { Side::Left }, two.share)
        };
        let new = other.nearest(Side::Left);
        let begins = vec![(new, Spot { of, whole: false, with: None, side, share })];
        let inside = |part: &Self| part.growth(if part.has(of) { of } else { new });
        [begins, inside(&two.first), inside(&two.second)].concat()
    }

    /// The panes, from the first to the last: at the left before the right, and above before below.
    #[must_use]
    pub fn panes(&self) -> Vec<u32> {
        match self {
            Self::One(number) => vec![*number],
            Self::Two(two) => [two.first.panes(), two.second.panes()].concat(),
        }
    }

    #[must_use]
    pub fn has(&self, number: u32) -> bool {
        match self {
            Self::One(one) => *one == number,
            Self::Two(two) => two.first.has(number) || two.second.has(number),
        }
    }

    /// What is left with only the panes that stay. What was beside one that goes gets its room.
    #[must_use]
    pub fn with_only(self, stays: &mut impl FnMut(u32) -> bool) -> Option<Self> {
        match self {
            Self::One(number) => stays(number).then_some(self),
            Self::Two(two) => {
                let Two { down, share, first, second, rest } = *two;
                match (first.with_only(stays), second.with_only(stays)) {
                    (Some(first), Some(second)) => Some(Self::Two(Box::new(Two { down, share, first, second, rest }))),
                    (first, second) => first.or(second),
                }
            }
        }
    }

    /// This with one more pane. None if the one that it goes beside isn't here.
    #[must_use]
    pub fn with(&self, number: u32, spot: Spot) -> Option<Self> {
        let mut shape = self.clone();
        shape.add(number, spot).then_some(shape)
    }

    /// This with two of its panes in the place of each other.
    #[must_use]
    pub fn exchanged(&self, one: u32, other: u32) -> Self {
        let mut shape = self.clone();
        shape.exchange(one, other);
        shape
    }

    /// Adds a pane. False if the one that it goes beside isn't here.
    fn add(&mut self, number: u32, spot: Spot) -> bool {
        if !self.has(spot.of) {
            return false;
        }
        let is_split_here = |two: &Two, with| {
            two.first.has(with) && two.second.has(spot.of) || two.second.has(with) && two.first.has(spot.of)
        };
        if let Self::Two(two) = self
            && !spot.whole
            && !spot.with.is_some_and(|with| is_split_here(two, with))
        {
            return two.first.add(number, spot) || two.second.add(number, spot);
        }
        let (there, new) = (self.clone(), Self::One(number));
        let (first, second, share) = match spot.side {
            Side::Left | Side::Up => (new, there, spot.share),
            Side::Right | Side::Down => (there, new, 1.0 - spot.share),
        };
        let down = matches!(spot.side, Side::Up | Side::Down);
        *self = Self::Two(Box::new(Two { down, share: within(share), first, second, rest: Map::new() }));
        true
    }

    /// Moves the line between these two panes: how much of the room is at its left, or above it. False if there's none.
    pub fn move_line(&mut self, one: u32, other: u32, share: f64) -> bool {
        self.between(one, other).map(|two| two.share = within(share)).is_some()
    }

    /// The panes that touch the line between these two parts: one of each.
    #[must_use]
    pub fn beside_line(first: &Self, second: &Self) -> [u32; 2] {
        [first.panes().last(), second.panes().first()].map(|pane| pane.copied().unwrap_or_default())
    }

    /// What has the line between these two panes, if they are in this shape.
    fn between(&mut self, one: u32, other: u32) -> Option<&mut Two> {
        let Self::Two(two) = self else { return None };
        let is_here = |first: u32, second: u32| two.first.has(first) && two.second.has(second);
        if is_here(one, other) || is_here(other, one) {
            return Some(two);
        }
        let Two { first, second, .. } = &mut **two;
        first.between(one, other).or_else(|| second.between(one, other))
    }

    fn exchange(&mut self, one: u32, other: u32) {
        match self {
            Self::One(number) if *number == one => *number = other,
            Self::One(number) if *number == other => *number = one,
            Self::One(_) => {}
            Self::Two(two) => {
                two.first.exchange(one, other);
                two.second.exchange(one, other);
            }
        }
    }

    fn renumber(&mut self, number: &impl Fn(u32) -> u32) {
        match self {
            Self::One(one) => *one = number(*one),
            Self::Two(two) => {
                two.first.renumber(number);
                two.second.renumber(number);
            }
        }
    }

    fn depth(&self) -> usize {
        match self {
            Self::One(_) => 0,
            Self::Two(two) => 1 + two.first.depth().max(two.second.depth()),
        }
    }

    fn forget_the_rest(&mut self) {
        if let Self::Two(two) = self {
            two.rest.clear();
            two.first.forget_the_rest();
            two.second.forget_the_rest();
        }
    }

    fn read(value: Value, depth: usize) -> Result<Self, String> {
        let mut two = match value {
            Value::Number(number) => {
                let pane = number.as_u64().and_then(|number| u32::try_from(number).ok());
                return pane.map(Self::One).ok_or_else(|| format!("{number} is no pane"));
            }
            Value::Object(two) if depth < DEEPEST => two,
            Value::Object(_) => return Err("there are too many splits inside each other".into()),
            _ => return Err("there's something that is neither a pane nor a split".into()),
        };
        let (down, share) = match (two.remove("across"), two.remove("down")) {
            (Some(share), None) => (false, share),
            (None, Some(share)) => (true, share),
            _ => return Err("there's a split of an unknown kind".into()),
        };
        let share = within(share.as_f64().ok_or("the share of a split is no number")?);
        let mut part = |name| Self::read(two.remove(name).ok_or("half of a split is missing")?, depth + 1);
        Ok(Self::Two(Box::new(Two { down, share, first: part("first")?, second: part("second")?, rest: two })))
    }

    fn write(&self) -> Value {
        match self {
            Self::One(number) => json!(number),
            Self::Two(two) => {
                let mut all = two.rest.clone();
                all.insert(if two.down { "down" } else { "across" }.into(), json!(two.share));
                all.insert("first".into(), two.first.write());
                all.insert("second".into(), two.second.write());
                all.into()
            }
        }
    }
}

/// No room at all divided by none is no number, which the file can't have.
const fn within(share: f64) -> f64 {
    if share.is_nan() { 0.5 } else { share.clamp(LEAST, 1.0 - LEAST) }
}

#[derive(Clone, Debug, PartialEq)]
struct Split {
    shape: Shape,
    /// Fields of a later version.
    rest: Map<String, Value>,
}

/// All that `panes/splits` says. No pane is in it twice.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Value", into = "Value")]
pub struct Splits {
    windows: Vec<Split>,
    /// Fields of a later version.
    rest: Map<String, Value>,
    /// Why nothing is known of them.
    damage: Option<Damage>,
}

impl TryFrom<Value> for Splits {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, String> {
        let Value::Object(mut rest) = value else { return Err("these are no splits".into()) };
        let Some(Value::Array(all)) = rest.remove("windows") else { return Err("there are no windows in it".into()) };
        let mut seen = HashSet::new();
        let mut windows = vec![];
        for window in all {
            let Value::Object(mut rest) = window else { return Err("one of the windows is none".into()) };
            let shape = Shape::read(rest.remove("shape").ok_or("one of the windows has no shape")?, 0)?;
            let shape = shape.with_only(&mut |number| seen.insert(number));
            windows.extend(shape.map(|shape| Split { shape, rest }));
        }
        Ok(Self { windows, rest, damage: None })
    }
}

impl From<Splits> for Value {
    fn from(splits: Splits) -> Self {
        let windows = splits.windows.into_iter().map(|Split { shape, mut rest }| {
            rest.insert("shape".into(), shape.write());
            Self::from(rest)
        });
        let windows = windows.collect();
        let mut all = splits.rest;
        all.insert("windows".into(), windows);
        all.into()
    }
}

impl Splits {
    /// For what another machine says of its windows, when this build can't read it: then each pane is alone.
    #[must_use]
    pub fn unknown(why: impl Into<String>) -> Self {
        Self { damage: Some(Damage::Broken(why.into())), ..Self::default() }
    }

    /// Why it isn't known which panes are one window.
    #[must_use]
    pub const fn damage(&self) -> Option<&Damage> {
        self.damage.as_ref()
    }

    pub fn shapes(&self) -> impl Iterator<Item = &Shape> {
        self.windows.iter().map(|window| &window.shape)
    }

    /// The same, with only what this build knows. For what another machine says: the rest is of no use here, and that
    /// machine chose it, as deep and as large as it liked.
    #[must_use]
    pub fn known(mut self) -> Self {
        self.rest.clear();
        for window in &mut self.windows {
            window.rest.clear();
            window.shape.forget_the_rest();
        }
        self
    }

    /// Adds those of another machine, whose panes have other numbers here. One with none is left out. If either can't
    /// tell which of its panes are one window, the other still does.
    pub fn take_in(&mut self, theirs: &Self, number: impl Fn(u32) -> Option<u32>) {
        let mut seen: HashSet<_> = self.shapes().flat_map(Shape::panes).collect();
        for Split { shape, rest } in theirs.windows.iter().cloned() {
            let shape = shape.with_only(&mut |one| number(one).is_some_and(|one| seen.insert(one)));
            self.windows.extend(shape.map(|mut shape| {
                shape.renumber(&|one| number(one).unwrap_or(one));
                Split { shape, rest }
            }));
        }
    }

    /// Keeps only the panes that stay.
    pub(crate) fn retain(&mut self, mut stays: impl FnMut(u32) -> bool) {
        let all = std::mem::take(&mut self.windows).into_iter();
        self.windows =
            all.filter_map(|Split { shape, rest }| Some(Split { shape: shape.with_only(&mut stays)?, rest })).collect();
    }

    /// A window of one needs no shape.
    pub(crate) fn forget_those_alone(&mut self) {
        self.windows.retain(|window| matches!(window.shape, Shape::Two(_)));
    }

    /// Puts a pane that is in none of these beside another, which may be alone until now.
    pub(crate) fn add(&mut self, number: u32, spot: Spot) -> Result<(), String> {
        if !self.windows.iter_mut().any(|window| window.shape.add(number, spot)) {
            let mut shape = Shape::One(spot.of);
            shape.add(number, spot);
            self.windows.push(Split { shape, rest: Map::new() });
        }
        if self.shapes().any(|shape| shape.depth() > DEEPEST) {
            return Err("that window has too many splits inside each other".into());
        }
        Ok(())
    }

    /// Moves the line between two panes. False if there's none.
    pub(crate) fn share(&mut self, one: u32, other: u32, share: f64) -> bool {
        let line = self.windows.iter_mut().find_map(|window| window.shape.between(one, other));
        line.map(|line| line.share = within(share)).is_some()
    }

    /// Two panes of a window change places.
    pub(crate) fn exchange(&mut self, one: u32, other: u32) {
        if let Some(window) = self.windows.iter_mut().find(|window| window.shape.has(one) && window.shape.has(other)) {
            window.shape.exchange(one, other);
        }
    }
}

impl List {
    /// Puts beside this pane what showed with it before, when it was `old` and all of that window ended. `make` gets
    /// the folder that each had. Returns the old and the new number of each. If one can't be added, the others stay.
    ///
    ///  # Errors
    ///  When the list can't be read or changed, or that one can't be split.
    pub fn regrow(
        &self,
        number: u32,
        old: u32,
        former: &Former,
        make: impl Fn(Option<&str>) -> Pane,
    ) -> io::Result<Vec<(u32, u32)>> {
        let mut new = HashMap::from([(old, number)]);
        let mut begun = vec![];
        for (one, spot) in if former.shape.has(old) { former.shape.growth(old) } else { vec![] } {
            let of = new.get(&spot.of).copied().unwrap_or(number);
            let pane = self.split(Spot { of, ..spot }, |_| make(former.folders.get(&one).map(String::as_str)))?;
            let pane = pane.map_err(io::Error::other)?.number;
            new.insert(one, pane);
            begun.push((one, pane));
        }
        Ok(begun)
    }

    fn splits_file(&self) -> PathBuf {
        self.folder().join(FILE)
    }

    /// Which panes are one window now. Only if there's no such file there are no splits.
    pub(crate) fn splits(&self) -> io::Result<Splits> {
        let read = match fs::read(self.splits_file()) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Splits::default()),
            Err(error) if is_of_this_file(&error) => Err(Damage::Unread(error.to_string())),
            read => serde_json::from_slice(&read?).map_err(|error| Damage::Broken(error.to_string())),
        };
        Ok(read.unwrap_or_else(|damage| Splits { damage: Some(damage), ..Splits::default() }))
    }

    /// For a caller with the lock.
    pub(crate) fn write_splits(&self, splits: &Splits) -> io::Result<()> {
        replace(&self.splits_file(), &serde_json::to_vec(splits)?)
    }

    /// Lets a person split windows again after the file that says which are split became unreadable. It's kept as
    /// `splits.unread`. Nothing happens if it can be read.
    ///
    ///  # Errors
    ///  When it can't be read for another reason, or not be moved.
    pub fn set_splits_aside(&self) -> io::Result<()> {
        let _turn = self.lock()?;
        if self.splits()?.damage.is_some() {
            fs::rename(self.splits_file(), self.splits_file().with_extension("unread"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Splits, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    #[test]
    fn what_a_newer_version_wrote_stays_at_every_level() {
        let text = r##"{"windows":[{"shape":{"across":0.5,"first":17,"second":{"down":0.6,"first":19,"second":23,"tint":"#fff"},
            "lit":true},"zoomed":19}],"since":[3]}"##;
        let mut splits = read(text).unwrap();
        let as_written = |splits: &Splits| serde_json::to_value(splits).unwrap();
        assert_eq!(as_written(&splits), serde_json::from_str::<Value>(text).unwrap());
        splits.add(29, Spot { of: 23, whole: false, with: None, side: Side::Left, share: 0.25 }).unwrap();
        assert!(splits.share(17, 23, 0.3));
        splits.exchange(17, 19);
        let second =
            json!({"down": 0.6, "first": 17, "second": {"across": 0.25, "first": 29, "second": 23}, "tint": "#fff"});
        let shape = json!({"across": 0.3, "first": 19, "second": second, "lit": true});
        assert_eq!(as_written(&splits), json!({"windows": [{"shape": shape, "zoomed": 19}], "since": [3]}));
    }

    #[test]
    fn what_makes_no_sense_is_damage_and_nothing_panics() {
        let deep = |depth| {
            (0..depth)
                .fold("1".to_owned(), |inner, turn| format!(r#"{{"down":0.5,"first":{},"second":{inner}}}"#, turn + 2))
        };
        let with = |shape: &str| format!(r#"{{"windows":[{{"shape":{shape}}}]}}"#);
        for text in [
            "",
            "{}",
            "[]",
            "7",
            "null",
            r#"{"windows":7}"#,
            r#"{"windows":[7]}"#,
            r#"{"windows":[{}]}"#,
            &with(r#"{"tabs":0.5,"first":1,"second":2}"#),
            &with(r#"{"across":0.5,"down":0.5,"first":1,"second":2}"#),
            &with(r#"{"across":"half","first":1,"second":2}"#),
            &with(r#"{"across":0.5,"first":1}"#),
            &with(r#"{"across":0.5,"first":1,"second":-2}"#),
            &with(r#"{"across":0.5,"first":1,"second":4294967296}"#),
            &with("\"1\""),
            &with(&deep(DEEPEST + 1)),
            &with(&deep(100_000)),
        ] {
            assert!(read(text).is_err(), "{text:.99}");
        }
        assert_eq!(read(&with(&deep(DEEPEST))).unwrap().shapes().next().unwrap().panes().len(), DEEPEST + 1);
    }

    fn shape(text: &str) -> Shape {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_pane_goes_back_to_where_it_was() {
        for (before, pane, is_same) in [
            (r#"{"across":0.3,"first":1,"second":2}"#, 1, true),
            (r#"{"across":0.3,"first":1,"second":2}"#, 2, true),
            (r#"{"down":0.3,"first":{"across":0.5,"first":1,"second":2},"second":3}"#, 3, true),
            (r#"{"down":0.3,"first":{"across":0.5,"first":1,"second":2},"second":3}"#, 1, true),
            (
                r#"{"down":0.3,"first":1,"second":{"down":0.6,"first":{"across":0.5,"first":2,"second":4},"second":3}}"#,
                3,
                true,
            ),
            (
                r#"{"down":0.3,"first":1,"second":{"across":0.6,"first":3,"second":{"down":0.5,"first":2,"second":4}}}"#,
                3,
                true,
            ),
        ] {
            let before = shape(before);
            let spot = before.spot_of(pane).unwrap();
            let mut after = before.clone().with_only(&mut |one| one != pane).unwrap();
            assert!(after.add(pane, spot));
            let [same, panes] = [format!("{after:.3?}") == format!("{before:.3?}"), after.has(pane)];
            assert_eq!([same, panes], [is_same, true], "{after:?}");
            assert_eq!(after.panes().len(), before.panes().len());
        }
        let inner = shape(r#"{"down":0.3,"first":{"across":0.5,"first":1,"second":2},"second":3}"#);
        assert_eq!(inner.spot_of(3), Some(Spot { of: 1, whole: true, with: None, side: Side::Down, share: 0.7 }));
        assert_eq!((inner.spot_of(4), Shape::One(1).spot_of(1)), (None, None));
    }

    #[test]
    fn a_place_beside_a_group_that_lost_a_pane_is_beside_the_closest_one() {
        let before = shape(
            r#"{"down":0.3,"first":1,"second":{"across":0.6,"first":3,"second":{"down":0.5,"first":2,"second":4}}}"#,
        );
        let spot = before.spot_of(3).unwrap();
        assert_eq!((spot.of, spot.with), (2, Some(4)));
        let after = before.with_only(&mut |one| ![3, 4].contains(&one)).unwrap().with(3, spot).unwrap();
        let wanted = shape(r#"{"down":0.3,"first":1,"second":{"across":0.6,"first":3,"second":2}}"#);
        assert_eq!(format!("{after:.3?}"), format!("{wanted:.3?}"));
        assert_eq!(spot.renumbered(|one| one + 10).with, Some(14));
    }

    #[test]
    fn lines_give_all_the_panes_along_them_the_same() {
        let mut uneven = shape(
            r#"{"across":0.8,"first":1,"second":{"across":0.1,"first":{"down":0.9,"first":2,"second":3},"second":4}}"#,
        );
        for ([one, other], share) in uneven.evened() {
            assert!(uneven.move_line(one, other, share));
        }
        let wanted = shape(
            r#"{"across":0.3333333333333333,"first":1,"second":{"across":0.5,"first":{"down":0.5,"first":2,"second":3},"second":4}}"#,
        );
        assert_eq!(uneven, wanted);
        assert_eq!(Shape::One(1).evened(), []);
    }

    #[test]
    fn a_pane_knows_what_is_around_it() {
        let text = r#"{"across":0.5,"first":{"down":0.25,"first":1,"second":2},
            "second":{"down":0.5,"first":3,"second":{"across":0.5,"first":4,"second":5}}}"#;
        let shape = shape(text);
        let around = |of| [Side::Left, Side::Right, Side::Up, Side::Down].map(|side| shape.toward(of, side));
        assert_eq!(around(1), [vec![], vec![3], vec![], vec![2]]);
        assert_eq!(around(2), [vec![], vec![3, 4], vec![1], vec![]]);
        assert_eq!(around(4), [vec![2], vec![5], vec![3], vec![]]);
        assert!(around(9).iter().all(Vec::is_empty));

        let line = |of, down| shape.line_of(of, down).map(|line| (line.between, line.share, line.room, line.is_after));
        assert_eq!(line(1, false), Some(([2, 3], 0.5, 1.0, true)));
        assert_eq!(line(1, true), Some(([1, 2], 0.25, 1.0, true)));
        assert_eq!(line(2, true), Some(([1, 2], 0.25, 1.0, false)), "nothing is below it");
        assert_eq!(line(4, false), Some(([4, 5], 0.5, 0.5, true)));
        assert_eq!(line(5, false), Some(([4, 5], 0.5, 0.5, false)), "the closest of two before it");
        assert_eq!((line(9, false), Shape::One(1).line_of(1, true)), (None, None));
    }

    #[test]
    fn a_shape_grows_again_out_of_any_of_its_panes() {
        let text = r#"{"across":0.3,"first":{"down":0.2,"first":1,"second":2},
            "second":{"down":0.6,"first":{"across":0.5,"first":3,"second":4},"second":5}}"#;
        let whole = shape(text);
        for of in 1..=5 {
            let mut grown = Shape::One(of);
            for (number, spot) in whole.growth(of) {
                assert!(grown.add(number, spot), "{number} beside {}", spot.of);
            }
            let [grown, whole] = [&grown, &whole].map(|shape| format!("{shape:.3?}"));
            assert_eq!(grown, whole, "from %{of}");
        }
    }

    #[test]
    fn a_pane_that_is_there_twice_counts_once_and_a_share_leaves_room_for_both() {
        let text = r#"{"windows":[{"shape":{"across":-3,"first":1,"second":{"down":9,"first":2,"second":1}}},
            {"shape":{"down":0.5,"first":2,"second":3}},{"shape":{"down":0.5,"first":2,"second":3}}]}"#;
        let splits = read(text).unwrap();
        assert_eq!(splits.shapes().map(Shape::panes).collect::<Vec<_>>(), [vec![1, 2], vec![3]]);
        let Some(Shape::Two(two)) = splits.shapes().next() else { panic!("{splits:?}") };
        assert!((0.0..0.1).contains(&two.share) && two.share > 0.0, "{two:?}");
    }

    #[test]
    fn two_machines_share_neither_their_numbers_nor_their_damage() {
        let of = |text: &str| read(text).unwrap();
        let here = of(r#"{"windows":[{"shape":{"across":0.5,"first":1,"second":2}}]}"#);
        let there =
            of(r#"{"windows":[{"shape":{"down":0.3,"first":1,"second":{"across":0.5,"first":2,"second":900}}}]}"#);
        let number = |one: u32| (one < 100).then_some(one + 100);
        let panes = |splits: &Splits| splits.shapes().map(Shape::panes).collect::<Vec<_>>();
        for (ours, theirs, all) in [
            (here.clone(), &there, vec![vec![1, 2], vec![101, 102]]),
            (Splits::unknown("?"), &there, vec![vec![101, 102]]),
            (here, &Splits::unknown("?"), vec![vec![1, 2]]),
        ] {
            let mut both = ours.clone();
            both.take_in(theirs, number);
            assert_eq!((panes(&both), both.damage()), (all, ours.damage()));
        }
        // Whatever it says, no pane is in two windows.
        let mut both = of(r#"{"windows":[{"shape":{"across":0.5,"first":101,"second":2}}]}"#);
        both.take_in(&there, number);
        assert_eq!(panes(&both), [vec![101, 2], vec![102]]);
    }

    #[test]
    fn a_window_takes_no_more_than_can_be_read_back() {
        let mut splits = Splits::default();
        let spot = |of| Spot { of, whole: false, with: None, side: Side::Right, share: 0.5 };
        let most = (1..=1000).take_while(|of| splits.add(of + 1, spot(*of)).is_ok()).count();
        assert_eq!(most, DEEPEST);
        splits.retain(|number| number <= 65);
        assert_eq!(read(&serde_json::to_string(&splits).unwrap()).unwrap(), splits);
    }
}
