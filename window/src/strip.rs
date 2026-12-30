//! The row of the windows of a session, in the last line of the terminal, or under it when that's a block:
//! `notes:1   code:2`, close together, and the session at the right. With one window too if somebody gave a name to it or to the session, since the two make
//! the name that every command takes, `docs:2`. Without a name it's a terminal as any other, and has no row: only the
//! light of Control B comes over its last line.
//!
//! What sits on the terminal's black is written as the terminal is: in its font, a character to a cell, from the first
//! column to the last. So all but the corner of the line and the size of a cell is in cells here.
//!
//! What calls its user has its mark before its name, and the space between two names stays between it and the name before:
//! nobody has to ask whose it is. That takes room, as a new name does, so both wait for the mouse to be still: see
//! `Still`. What only printed something has a sign in that space, and moves nothing.

use std::{collections::HashMap, sync::Arc};

use sofya_wire::{Colors, Rgb};
use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

use crate::{
    font::{Font, Image, Room, Style},
    painter::{Mark, Part},
    panel::{NEEDS, needs},
    row::tint,
    settings,
    still::{Call, Rows, Target},
};

/// For a mark, with the air around it: that's also what is between a name and the next. One that calls has as much again
/// before its name.
const MARK: i32 = 3;
/// The longest that a window may be, with what's after it, and a session.
const LONGEST: i32 = 32;
const SESSION: i32 = 24;
/// How much of the text's color there is in a window that is awake, and in one that sleeps.
const AWAKE: f32 = 0.75;
const ASLEEP: f32 = 0.42;

/// What it says at the right while Control B waits for the next key.
const LIGHT: &str = "Ctrl+B";
/// What stands for the end of a name that doesn't fit.
const MORE: &str = "…";

/// A character, and how many cells it takes.
type Letter = (String, i32);

/// What its letters are drawn with: the terminal's font, in its size.
pub struct Look {
    font: Font,
    drawn: HashMap<Letter, Arc<Image>>,
}

impl Look {
    /// `size` is in pixels.
    pub fn new(size: f32) -> Self {
        Self { font: Font::new(size.into()), drawn: HashMap::new() }
    }

    /// Writes this from a corner on.
    fn write(&mut self, letters: &[Letter], [mut left, top]: [i32; 2], color: Rgb) -> Vec<Mark> {
        let width = i32::from(self.font.metrics().cell[0]);
        let mut marks = vec![];
        for letter in letters {
            let room = if letter.1 == 2 { Room::Wide } else { Room::Cell };
            let draw = || Arc::new(self.font.draw(&letter.0, Style { bold: false, italic: false, room }));
            let image = Arc::clone(self.drawn.entry(letter.clone()).or_insert_with(draw));
            if !image.pixels.is_empty() {
                let at = [left + i32::from(image.offset[0]), top + i32::from(image.offset[1])].map(near);
                marks.push(Mark { at, size: image.size, color, image: Some(Part { image, from: [0, 0] }) });
            }
            left += letter.1 * width;
        }
        marks
    }
}

/// How many cells each window takes with its mark, and the session.
pub fn lengths(rows: &Rows) -> Lengths {
    let window = |(index, window): (usize, &Target)| {
        let name = length(&set(&window.text)) + length(&set(&number(index)));
        (name + MARK).min(LONGEST) + before(window)
    };
    Lengths { windows: rows.windows.iter().enumerate().map(window).collect(), session: length(&set(&rows.session)) }
}

/// How many cells a window has before its name.
const fn before(window: &Target) -> i32 {
    if window.call.is_some() { MARK } else { 0 }
}

/// The characters of a line, as the terminal has them.
fn set(text: &str) -> Vec<Letter> {
    let letters = text.graphemes(true).filter(|letter| letter.width() > 0);
    letters.map(|letter| (letter.into(), if letter.width() > 1 { 2 } else { 1 })).collect()
}

fn number(index: usize) -> String {
    format!(":{}", index + 1)
}

fn length(letters: &[Letter]) -> i32 {
    letters.iter().map(|letter| letter.1).sum()
}

/// As much of it as fits in so many cells, and an ellipsis if that isn't all.
fn shorten(mut letters: Vec<Letter>, room: i32) -> Vec<Letter> {
    if length(&letters) <= room {
        return letters;
    }
    while length(&letters) >= room.max(1) {
        letters.pop();
    }
    if room > 0 {
        letters.push((MORE.into(), 1));
    }
    letters
}

/// A window has a few thousand pixels.
fn near(pixels: i32) -> i16 {
    i16::try_from(pixels).unwrap_or(i16::MAX)
}

/// By `lengths`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lengths {
    pub windows: Vec<i32>,
    pub session: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct Strip<'a> {
    pub lengths: &'a Lengths,
    /// How far to the right the line goes, in pixels.
    pub right: i32,
    /// The corner of the line, and the size of a cell, in pixels.
    pub at: [i32; 2],
    pub cell: [i32; 2],
    pub columns: i32,
}

impl Strip<'_> {
    /// Which window is here.
    pub fn find(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let inside = x >= 0.0 && (f64::from(self.at[1])..f64::from(self.at[1] + self.cell[1])).contains(&y);
        self.edges().iter().position(|[_, right]| inside && x < f64::from(self.pixel(*right)))
    }

    /// How far from the left of a window this is.
    pub fn hold(&self, index: usize, x: f64) -> f64 {
        x - self.edges().get(index).map_or(0.0, |[left, _]| f64::from(self.pixel(*left)))
    }

    /// Which place a window goes to, when it's dragged so that its left would be here: where it moves the least.
    /// The others may be longer or shorter, and it never jumps back and forth between two of them.
    pub fn place(&self, index: usize, left: f64) -> usize {
        let edges = self.edges();
        let lengths = edges.iter().map(|[left, right]| right - left).enumerate();
        let mut lefts = vec![0];
        for (_, length) in lengths.filter(|(other, _)| *other != index) {
            lefts.push(lefts.last().map_or(0, |last| last + length));
        }
        let far = |place: &usize| (f64::from(self.pixel(lefts[*place])) - left).abs();
        (0..lefts.len()).min_by(|one, other| far(one).total_cmp(&far(other))).unwrap_or(index)
    }

    /// Where a column begins.
    const fn pixel(&self, column: i32) -> i32 {
        self.at[0] + column * self.cell[0]
    }

    /// For the session or the light, with a cell before it. Nothing else goes there. A session gives up its own before the
    /// numbers of the windows have no place for a mark, which may be of one that calls its user.
    fn room(&self) -> i32 {
        let light = i32::try_from(LIGHT.len()).unwrap_or(0) + 1;
        let numbers: i32 = (0..self.lengths.windows.len()).map(|index| length(&set(&number(index))) - 1 + MARK).sum();
        (self.lengths.session + 1).min(SESSION + 1).min(self.columns - numbers).max(light).min(self.columns / 3)
    }

    /// The first column of each window, and the one after its last. Without room for all of them the longest give up
    /// theirs.
    fn edges(&self) -> Vec<[i32; 2]> {
        let mut left = self.columns - self.room();
        let mut sorted = self.lengths.windows.clone();
        sorted.sort_unstable();
        let mut most = i32::MAX;
        for (length, count) in sorted.iter().zip((1..=i32::try_from(sorted.len()).unwrap_or(i32::MAX)).rev()) {
            if *length > left / count {
                most = left / count;
                break;
            }
            left -= length;
        }
        let mut end = 0;
        let edges = self.lengths.windows.iter().map(|length| {
            let start = end;
            end += length.min(&most);
            [start, end]
        });
        edges.collect()
    }

    /// The windows, the one in front being blue, and the session, or the light of Control B while that waits.
    pub fn marks(&self, rows: &Rows, waits: bool, look: &mut Look) -> Vec<Mark> {
        let Colors { background, palette: [_, _, _, _, blue, ..], .. } = settings::now().theme.colors;
        let top = self.at[1];
        if rows.windows.is_empty() {
            let light = set(LIGHT);
            let left = self.pixel(self.columns - length(&light));
            let under = self.under_from(left - self.cell[0], background);
            return if waits { [vec![under], look.write(&light, [left, top], blue)].concat() } else { vec![] };
        }
        let mut marks = vec![self.under_from(0, background)];
        for (index, (window, [left, right])) in rows.windows.iter().zip(self.edges()).enumerate() {
            let color = if window.id == rows.window { blue } else { tint(if window.asleep { ASLEEP } else { AWAKE }) };
            let end = right - MARK;
            // A name may lose its end, and the number is what a command takes.
            let number = set(&number(index));
            let digits = length(&number) - 1;
            let call = window.call.filter(|_| right - left >= MARK + digits);
            let start = if call.is_some() { left + MARK } else { left };
            let room = end - start - length(&number);
            let text = if room > 0 {
                [shorten(set(&window.text), room), number].concat()
            } else {
                shorten(number[1..].to_vec(), right - start)
            };
            marks.extend(look.write(&text, [self.pixel(start), top], color));
            if let Some(call) = call {
                let (sign, color) = if call == Call::Needs { (NEEDS, needs()) } else { ("🔔", tint(AWAKE)) };
                let sign = set(sign);
                // Of the wider one, so that nothing moves from one to the other. Where a number follows another closely, the
                // air is on the other side.
                let from = if room > 0 { left } else { left + 1 };
                let air = (MARK - 1 - length(&sign)) * self.cell[0] / 2;
                marks.extend(look.write(&sign, [self.pixel(from) + air, top], color));
            } else if window.printed && window.call.is_none() && end - left >= digits {
                let sign = set("✚");
                let air = (MARK - length(&sign)) * self.cell[0] / 2;
                marks.extend(look.write(&sign, [self.pixel(end) + air, top], tint(AWAKE)));
            }
        }
        let (text, color) = if waits { (LIGHT, blue) } else { (rows.session.as_str(), tint(ASLEEP)) };
        let text = shorten(set(text), self.room() - 1);
        marks.extend(look.write(&text, [self.pixel(self.columns - length(&text)), top], color));
        marks
    }

    /// All of the line from this pixel on.
    fn under_from(&self, left: i32, color: Rgb) -> Mark {
        let left = left.max(0);
        let size = [(self.right - left).max(0).unsigned_abs(), self.cell[1].unsigned_abs()];
        let size = size.map(|length| u16::try_from(length).unwrap_or(u16::MAX));
        Mark { at: [left, self.at[1]].map(near), size, color, image: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLUMNS: i32 = 100;
    /// Where the terminal is.
    const LEFT: i32 = 16;

    fn rows(names: &[&str]) -> Rows {
        let target = |(id, name): (u64, &&str)| Target { id, text: (*name).into(), ..Target::default() };
        let windows = (0..).zip(names).map(target).collect();
        Rows { windows, session: "docs".into(), ..Rows::default() }
    }

    fn long(windows: &[i32]) -> Lengths {
        Lengths { windows: windows.into(), session: 4 }
    }

    /// With cells of 10 by 20.
    const fn strip(lengths: &Lengths, columns: i32) -> Strip<'_> {
        Strip { lengths, right: 2000, at: [LEFT, 1000], cell: [10, 20], columns }
    }

    /// With those of the font.
    fn real<'a>(lengths: &'a Lengths, look: &Look, columns: i32) -> Strip<'a> {
        Strip { cell: look.font.metrics().cell.map(i32::from), ..strip(lengths, columns) }
    }

    #[test]
    fn a_click_finds_its_window_and_the_rest_of_the_line_is_nobodys() {
        let lengths = long(&[10, 6, 20]);
        let strip = strip(&lengths, COLUMNS);
        assert_eq!(strip.find([0.0, 1000.0]), Some(0), "the very corner");
        assert_eq!(strip.find([116.0, 1019.0]), Some(1));
        assert_eq!(strip.find([375.0, 1010.0]), Some(2));
        assert_eq!(strip.find([376.0, 1010.0]), None);
        assert_eq!(strip.find([20.0, 999.0]), None, "the terminal");
        assert_eq!(strip.find([20.0, 1020.0]), None, "the margin");
    }

    #[test]
    fn names_are_close_together_and_give_up_room_only_when_there_is_none() {
        let real = lengths(&rows(&["code", "a somewhat longer name", "x", &"long ".repeat(20), "日本"]));
        assert_eq!(real, Lengths { windows: vec![4 + 2 + 3, 22 + 2 + 3, 1 + 2 + 3, 32, 4 + 2 + 3], session: 4 });
        assert_eq!(strip(&real, COLUMNS).edges()[..3], [[0, 9], [9, 36], [36, 42]]);
        for (windows, columns) in [(vec![30; 9], 100), (vec![4, 32, 9], 40), (vec![5; 300], 80), (vec![9], 1)] {
            let lengths = long(&windows);
            let strip = strip(&lengths, columns);
            let last = strip.edges()[windows.len() - 1][1];
            assert!(last <= columns - strip.room(), "{windows:?} in {columns}: {last}");
        }
        let edges = strip(&long(&[4, 32, 9]), 40).edges();
        assert_eq!((edges[0], edges[2][1] - edges[2][0]), ([0, 4], 9), "only the long one gives");
    }

    #[test]
    fn a_character_has_a_cell_and_a_wide_one_two() {
        let said =
            |text: &str| set(text).into_iter().map(|letter| format!("{}{}", letter.0, letter.1)).collect::<Vec<_>>();
        assert_eq!(said("->✚"), ["-1", ">1", "✚1"], "signs that some fonts put together too");
        assert_eq!(said("e\u{301} 日한"), ["e\u{301}1", " 1", "日2", "한2"]);
        assert_eq!(said("👨\u{200d}👩\u{200d}👧👋🏽🇧🇷⚡"), ["👨\u{200d}👩\u{200d}👧2", "👋🏽2", "🇧🇷2", "⚡2"]);
    }

    #[test]
    fn a_name_loses_its_end_and_never_its_number() {
        let cut = |text: &str, room| shorten(set(text), room).into_iter().map(|letter| letter.0).collect::<String>();
        assert_eq!([4, 3, 2, 1, 0].map(|room| cut("docs", room)), ["docs", "do…", "d…", "…", ""]);
        assert_eq!([4, 3, 2].map(|room| cut("日本", room)), ["日本", "日…", "…"], "half of one is none");
    }

    #[test]
    fn what_printed_something_moves_nothing_and_the_number_stays_when_the_name_does_not_fit() {
        let mut look = Look::new(26.0);
        let mut rows = rows(&["dotfiles", "claude", &"a long name ".repeat(9)]);
        let quiet = lengths(&rows);
        let before = real(&quiet, &look, COLUMNS).marks(&rows, false, &mut look);
        rows.windows[0].printed = true;
        assert_eq!(lengths(&rows), quiet);
        let after = real(&quiet, &look, COLUMNS).marks(&rows, false, &mut look);
        assert_eq!(after.len(), before.len() + 1);
        assert!(before.iter().all(|mark| after.contains(mark)));

        (rows.windows[1].call, rows.windows[2].call) = (Some(Call::Rang), Some(Call::Needs));
        let lengths = lengths(&rows);
        for columns in [COLUMNS, 40, 30, 15] {
            let strip = real(&lengths, &look, columns);
            let marks = strip.marks(&rows, false, &mut look);
            for (index, [left, right]) in strip.edges().into_iter().enumerate() {
                let number = look.write(&set(&(index + 1).to_string()), [0; 2], [0; 3]).remove(0).image;
                let there = |mark: &&Mark| (strip.pixel(left)..strip.pixel(right)).contains(&mark.at[0].into());
                assert!(marks.iter().filter(there).any(|mark| mark.image == number), "{} of {columns}", index + 1);
            }
        }
    }

    /// The mark is before its own name, and nearer to it than to the name before.
    #[test]
    fn a_mark_that_calls_is_seen_to_be_of_the_window_after_it() {
        let mut look = Look::new(26.0);
        let cell = look.font.metrics().cell.map(i32::from);
        for call in [Call::Rang, Call::Needs] {
            for index in [0, 1] {
                let mut rows = rows(&["H", "H"]);
                rows.windows[index].call = Some(call);
                let lengths = lengths(&rows);
                let marks = real(&lengths, &look, COLUMNS).marks(&rows, false, &mut look);
                let image =
                    look.write(&set(if call == Call::Needs { NEEDS } else { "🔔" }), [0; 2], [0; 3]).remove(0).image;
                let sign = marks.iter().position(|mark| mark.image == image).unwrap();
                assert_eq!(marks.iter().filter(|mark| mark.image == image).count(), 1);
                assert_eq!(
                    marks[sign].color == needs(),
                    call == Call::Needs,
                    "a dot has the color that it has in the panel"
                );
                let left = |mark: &Mark| i32::from(mark.at[0]);
                let right = |mark: &Mark| left(mark) + i32::from(mark.size[0]);
                let letters = marks[1..].iter().filter(|mark| mark.image != image);
                let (over, after): (Vec<_>, Vec<_>) = letters.partition(|mark| left(mark) < left(&marks[sign]));
                let next = after.iter().map(|mark| left(mark)).min().unwrap() - right(&marks[sign]);
                assert!(next > 0 && next < 2 * cell[0], "{next} to its own name");
                if let Some(last) = over.iter().map(|mark| right(mark)).max() {
                    let far = left(&marks[sign]) - last;
                    assert!(far >= 2 * cell[0] && far > next, "{far} to the name before, and {next} to its own");
                }
                assert_eq!(over.is_empty(), index == 0);
            }
        }
    }

    /// As the text above it does.
    #[test]
    fn the_first_name_begins_in_the_first_column_and_the_session_ends_in_the_last() {
        for size in [9.0, 13.0, 26.0, 47.0] {
            let mut look = Look::new(size);
            let cell = look.font.metrics().cell.map(i32::from);
            let mut rows = rows(&["H"]);
            rows.session = "aH".into();
            let lengths = lengths(&rows);
            let marks = real(&lengths, &look, COLUMNS).marks(&rows, false, &mut look);
            let in_cell = look.font.draw("H", Style { bold: false, italic: false, room: Room::Cell });
            let left = |mark: &Mark| i32::from(mark.at[0]) - i32::from(in_cell.offset[0]);
            assert_eq!(left(&marks[1]), LEFT, "{size}");
            assert_eq!(left(&marks[marks.len() - 1]), LEFT + (COLUMNS - 1) * cell[0], "{size}");
            assert_eq!(i32::from(marks[1].at[1]), 1000 + i32::from(in_cell.offset[1]), "on the line of the terminal");
        }
    }

    /// In a narrow terminal it's by them that somebody sees which one calls.
    #[test]
    fn a_long_session_gives_its_room_to_the_marks() {
        let mut look = Look::new(26.0);
        let mut rows = rows(&["a name"; 9]);
        rows.session = "a session with a long name".into();
        rows.windows.iter_mut().for_each(|window| window.call = Some(Call::Rang));
        let lengths = lengths(&rows);
        let strip = real(&lengths, &look, 45);
        let bell = look.write(&set("🔔"), [0; 2], [0; 3]).remove(0).image;
        let marks = strip.marks(&rows, false, &mut look);
        assert_eq!(marks.iter().filter(|mark| mark.image == bell).count(), 9);
        assert_eq!(real(&lengths, &look, COLUMNS).room(), SESSION + 1, "but not where there's enough for both");
    }

    #[test]
    fn the_session_is_at_the_right_and_gives_its_place_to_the_light() {
        let mut look = Look::new(26.0);
        let rows = rows(&["a"]);
        let lengths = lengths(&rows);
        let strip = real(&lengths, &look, COLUMNS);
        let mut right = |waits| {
            let marks = strip.marks(&rows, waits, &mut look);
            marks.into_iter().filter(|mark| i32::from(mark.at[0]) > strip.pixel(COLUMNS / 2)).collect::<Vec<_>>()
        };
        assert_eq!((right(false).len(), right(true).len()), ("docs".len(), LIGHT.len()));
        assert_ne!(right(false)[0].color, right(true)[0].color);
    }

    #[test]
    fn a_plain_terminal_has_nothing_over_it_but_the_light_while_control_b_waits() {
        let mut look = Look::new(26.0);
        let rows = Rows::default();
        let lengths = lengths(&rows);
        assert_eq!(lengths, Lengths::default());
        let strip = real(&lengths, &look, COLUMNS);
        assert_eq!((strip.marks(&rows, false, &mut look), strip.find([20.0, 1010.0])), (vec![], None));
        let marks = strip.marks(&rows, true, &mut look);
        assert_eq!(marks.len(), 1 + LIGHT.len());
        let first = strip.pixel(COLUMNS - i32::try_from(LIGHT.len()).unwrap() - 1);
        assert!(marks.iter().all(|mark| i32::from(mark.at[0]) >= first), "the rest of the line is the terminal's");
        assert_eq!(i32::from(marks[0].at[0]) + i32::from(marks[0].size[0]), 2000);
    }

    #[test]
    fn a_dragged_window_goes_past_another_once_and_does_not_come_back_by_itself() {
        // A short one, a long one and a short one: under a mouse that stands still they would take turns.
        let mut lengths = long(&[5, 30, 6]);
        let mut at = 0;
        let hold = strip(&lengths, COLUMNS).hold(at, 40.0);
        let mut places = vec![];
        for x in (40..700).step_by(4) {
            for _ in 0..2 {
                let place = strip(&lengths, COLUMNS).place(at, f64::from(x) - hold);
                let own = lengths.windows.remove(at);
                lengths.windows.insert(place, own);
                at = place;
                places.push(at);
            }
        }
        assert!(places.is_sorted(), "{places:?}");
        assert_eq!((places[0], at), (0, 2));
        let strip = strip(&lengths, COLUMNS);
        for index in 0..3 {
            let left = strip.pixel(strip.edges()[index][0]);
            assert_eq!(strip.place(index, left.into()), index, "one that wasn't moved stays");
        }
        assert_eq!(strip.place(2, -500.0), 0, "the mouse left the window");
    }
}
