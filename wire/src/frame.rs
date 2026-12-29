//! A screen at one moment, as plain data.

use std::{collections::HashMap, time::Duration};

use compact_str::CompactString;
use serde::{Deserialize, Serialize};

use crate::Rgb;

/// A cell of the grid: its text and how it looks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// Usually one character, more for an accent or an emoji built from parts. It's
    /// kept in the cell itself: a screen has thousands of them, sixty times a second.
    pub text: CompactString,
    pub look: Look,
    pub fg: Rgb,
    /// None is the terminal's own background, which needs no painting.
    pub bg: Option<Rgb>,
    /// The line has its own color, usually that of the text.
    pub underline: Option<(Underline, Rgb)>,
}

/// The style of an underline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Underline {
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// The attributes of a cell's text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools, reason = "each one is an independent attribute")]
pub struct Look {
    pub wide: bool,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
}

/// The cursor, where it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub shape: Shape,
    pub blinking: bool,
    pub color: Rgb,
}

/// The shape of the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Block,
    HollowBlock,
    Bar,
    Underline,
}

/// The screen. Of its lines, only those that changed since the last one; the rest is always there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub cols: u16,
    pub rows: u16,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Cursor>,
    /// The column and row where text goes, even while the program hides the cursor. None when that's
    /// out of sight.
    pub caret: Option<[u16; 2]>,
    /// What the program calls itself. Empty when it doesn't say.
    pub title: String,
    pub progress: Option<Progress>,
    pub lines: Vec<Line>,
    /// In the order to draw them.
    pub placements: Vec<Placement>,
    /// None when nobody looks for anything, or what they look for is in too many places.
    pub matches: Option<Matches>,
    /// What the user looks for is in so many places that the server gave up.
    pub too_many: bool,
    /// What the output behind it took to parse.
    pub parsing: Duration,
}

/// How many rows there are out of sight, on each side of a screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scrolled {
    pub above: u32,
    /// At the end, where what's printed next shows, there are none.
    pub below: u32,
}

/// A picture on the screen, or a part of one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub picture: u64,
    pub layer: Layer,
    /// Its corner, in pixels from the first cell. It may be out of the screen.
    pub at: [i32; 2],
    pub size: [u32; 2],
    /// The corner and the size of what it shows, in pixels of the picture.
    pub from: [[u32; 2]; 2],
}

/// Where a picture goes, beside the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Layer {
    /// Even below the background of the cells.
    Back,
    BelowText,
    AboveText,
}

/// The matches that a search has found so far.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matches {
    pub total: u32,
    /// Which one the user went to, the newest being 0.
    pub current: Option<u32>,
    /// Those in sight.
    pub spans: Vec<Span>,
    /// It has yet to look through all that there was when it was asked.
    pub looking: bool,
}

/// A match, or the part of it that's in one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub row: u16,
    /// The first and the last.
    pub cols: [u16; 2],
    /// It's the one that the user went to.
    pub current: bool,
}

/// More than the server keeps, in bytes.
const LARGEST: usize = 1 << 28;

/// Of a screen.
const MOST_CELLS: usize = 1 << 22;

/// An image, with four bytes for each pixel: red, green, blue and how opaque it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Picture {
    pub size: [u32; 2],
    pub pixels: Vec<u8>,
}

/// A progress report (OSC 9;4): how far a program says that it is in what it's doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub state: State,
    /// Of a hundred. None when it doesn't know.
    pub percent: Option<u8>,
}

/// The state of what the progress is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Going,
    Failed,
    Paused,
}

/// A row of the screen, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub row: u16,
    /// The first and the last column of what's selected in it.
    pub selected: Option<[u16; 2]>,
    /// The first and the last columns of each line above its cells, in the color of their text.
    pub overlines: Vec<[u16; 2]>,
    pub cells: Vec<Cell>,
}

/// The window's copy of the screen, as those that came leave it.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub cols: u16,
    pub cells: Vec<Cell>,
    /// For each row, the first and the last column of what's selected in it.
    pub selected: Vec<Option<[u16; 2]>>,
    pub title: String,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Cursor>,
    pub parsing: Duration,
    pub caret: Option<[u16; 2]>,
    pub progress: Option<Progress>,
    pub placements: Vec<Placement>,
    pub matches: Option<Matches>,
    pub too_many: bool,
    /// Nothing for as long as the server doesn't tell, as one from before `SCROLLED`.
    pub scrolled: Scrolled,
    /// For each row, the first and the last columns of each line above its cells.
    pub overlines: Vec<Vec<[u16; 2]>>,
    /// Those that it shows, and pieces of those that the next one will.
    pub pictures: HashMap<u64, Picture>,
}

impl Frame {
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[Cell]> {
        self.cells.chunks(usize::from(self.cols).max(1))
    }

    /// Takes in the next one. The server sends every line of a screen whose size changed. A picture that
    /// it doesn't show is forgotten: the server knows that, and sends it again if it comes back.
    pub fn apply(&mut self, screen: Screen) {
        if usize::from(screen.cols) * usize::from(screen.rows) > MOST_CELLS {
            return; // no window has so many, and it may come from another machine
        }
        let width = usize::from(screen.cols);
        self.cols = screen.cols;
        self.cells.resize_with(width * usize::from(screen.rows), Cell::default);
        self.selected.resize(screen.rows.into(), None);
        self.overlines.resize(screen.rows.into(), vec![]);
        for line in screen.lines {
            let start = usize::from(line.row) * width;
            if line.cells.len() == width
                && let Some(cells) = self.cells.get_mut(start..start + width)
                && let Some(selected) = self.selected.get_mut(usize::from(line.row))
                && let Some(overlines) = self.overlines.get_mut(usize::from(line.row))
            {
                for (old, new) in cells.iter_mut().zip(line.cells) {
                    *old = new;
                }
                *selected = line.selected;
                *overlines = line.overlines;
            }
        }
        self.pictures.retain(|picture, _| screen.placements.iter().any(|placement| placement.picture == *picture));
        (self.background, self.foreground) = (screen.background, screen.foreground);
        (self.cursor, self.caret) = (screen.cursor, screen.caret);
        (self.title, self.progress) = (screen.title, screen.progress);
        (self.matches, self.too_many) = (screen.matches, screen.too_many);
        (self.placements, self.parsing) = (screen.placements, screen.parsing);
    }

    /// Takes in more of a picture. The first piece begins it.
    pub fn collect(&mut self, picture: u64, size: [u32; 2], pixels: &[u8]) {
        let known = self.pictures.entry(picture).or_insert_with(|| {
            // All the room at once. One that grows leaves behind a freed block of each size, and macOS
            // keeps them.
            let room = size.iter().try_fold(4_usize, |all, side| all.checked_mul(usize::try_from(*side).ok()?));
            Picture { size, pixels: Vec::with_capacity(room.unwrap_or(0).min(LARGEST)) }
        });
        known.pixels.extend_from_slice(pixels);
    }

    /// What a person would read, without the blanks at the end of a line or of the screen.
    #[must_use]
    pub fn text(&self) -> String {
        let line = |row: &[Cell]| {
            let blank = |index: usize| {
                index.checked_sub(1).and_then(|before| row.get(before)).is_some_and(|before| before.look.wide)
            };
            let text = |(index, cell): (usize, &Cell)| match cell.text.as_str() {
                "" if blank(index) => String::new(),
                "" => " ".into(),
                text => text.into(),
            };
            row.iter().enumerate().map(text).collect::<String>().trim_end().to_owned()
        };
        self.rows().map(line).collect::<Vec<_>>().join("\n").trim_end().to_owned()
    }
}

#[cfg(test)]
mod tests {
    use compact_str::ToCompactString;

    use super::*;

    fn line(row: u16, text: &str) -> Line {
        let cell = |character: char| Cell { text: character.to_compact_string(), ..Cell::default() };
        Line { row, selected: None, overlines: vec![], cells: text.chars().map(cell).collect() }
    }

    #[test]
    fn a_screen_changes_only_the_lines_it_brings() {
        let mut frame = Frame::default();
        let whole = Screen { cols: 3, rows: 2, lines: vec![line(0, "one"), line(1, "two")], ..Screen::default() };
        frame.apply(whole);
        frame.apply(Screen { cols: 3, rows: 2, lines: vec![line(1, "TWO")], ..Screen::default() });
        assert_eq!(frame.text(), "one\nTWO");
    }

    #[test]
    fn a_line_that_does_not_belong_is_left_out() {
        let mut frame = Frame::default();
        frame.apply(Screen { cols: 3, rows: 1, lines: vec![line(7, "far"), line(0, "long")], ..Screen::default() });
        assert_eq!(frame.text(), "");
    }

    #[test]
    fn a_frame_keeps_the_pictures_that_it_shows_and_no_other() {
        let placement =
            |picture| Placement { picture, layer: Layer::AboveText, at: [0, 0], size: [2, 1], from: [[0, 0], [2, 1]] };
        let with = |pictures: &[u64]| Screen {
            placements: pictures.iter().copied().map(placement).collect(),
            ..Screen::default()
        };
        let mut frame = Frame::default();
        for picture in [1, 2] {
            frame.collect(picture, [2, 1], &[1, 2, 3, 4]);
            frame.collect(picture, [2, 1], &[5, 6, 7, 8]);
        }
        frame.apply(with(&[1, 2, 2]));
        assert_eq!(frame.pictures[&1], Picture { size: [2, 1], pixels: vec![1, 2, 3, 4, 5, 6, 7, 8] });
        frame.apply(with(&[2]));
        assert_eq!(frame.pictures.keys().collect::<Vec<_>>(), [&2]);
        frame.apply(with(&[]));
        assert!(frame.pictures.is_empty());
    }

    #[test]
    fn a_wide_character_reads_as_one() {
        let mut cells = line(0, "a日 b").cells;
        cells[1].look.wide = true;
        cells[2].text.clear();
        let mut frame = Frame::default();
        frame.apply(Screen {
            cols: 4,
            rows: 1,
            lines: vec![Line { row: 0, selected: None, overlines: vec![], cells }],
            ..Screen::default()
        });
        assert_eq!(frame.text(), "a日b");
    }
}
