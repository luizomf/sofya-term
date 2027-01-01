//! A screen at one moment, as plain data.

use std::{
    collections::{HashMap, HashSet},
    io,
    time::Duration,
};

use compact_str::CompactString;
use serde::{Deserialize, Serialize};

use crate::{IMAGES, Pixels, Rgb};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// Usually one character, but more for an accent or a composed emoji. Kept in the cell, without an allocation: a
    /// screen has thousands of them, sixty times a second.
    pub text: CompactString,
    pub look: Look,
    pub fg: Rgb,
    /// None is the terminal's own background, which needs no painting.
    pub bg: Option<Rgb>,
    /// With its color, which is usually that of the text.
    pub underline: Option<(Underline, Rgb)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Underline {
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(clippy::struct_excessive_bools, reason = "each one is an independent attribute")]
pub struct Look {
    pub wide: bool,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
}

/// The cursor, when it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub shape: Shape,
    pub blinking: bool,
    pub color: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shape {
    Block,
    HollowBlock,
    Bar,
    Underline,
}

/// What changed since the last screen: `lines` has only the rows that did, and everything else is always there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Screen {
    pub cols: u16,
    pub rows: u16,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Cursor>,
    /// The column and row where text goes, even while the program hides the cursor. None when that isn't in view.
    pub caret: Option<[u16; 2]>,
    pub title: String,
    pub progress: Option<Progress>,
    pub lines: Vec<Line>,
    /// In the order to draw them.
    pub placements: Vec<Placement>,
    /// None when nothing is searched for, or there are too many matches.
    pub matches: Option<Matches>,
    /// The server gave up the search, since there are too many matches.
    pub too_many: bool,
    /// How long the output behind this screen took to parse.
    pub parsing: Duration,
}

/// How many rows are out of sight, above and below the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scrolled {
    pub above: u32,
    /// 0 at the end, where new output shows.
    pub below: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub picture: u64,
    pub layer: Layer,
    /// Its corner, in pixels from the first cell. It may be outside of the screen.
    pub at: [i32; 2],
    pub size: [u32; 2],
    /// The part of the picture that it shows: the corner and the size, in pixels.
    pub from: [[u32; 2]; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Layer {
    /// Even below the background of the cells.
    Back,
    BelowText,
    AboveText,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Matches {
    pub total: u32,
    /// The match that the user went to, counted from the newest, which is 0.
    pub current: Option<u32>,
    pub spans: Vec<Span>,
    /// The search hasn't been through everything yet.
    pub looking: bool,
}

/// A match, or the part of it in one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub row: u16,
    pub cols: [u16; 2],
    /// The match that the user went to.
    pub current: bool,
}

/// The most bytes of pictures that a window holds: what a server keeps for both of its screens, where a pixel may have
/// only three bytes.
const MOST: usize = 2 * (IMAGES / 3 * 4);

fn whole(size: [u32; 2]) -> Option<usize> {
    let bytes = size.iter().try_fold(4_usize, |all, side| all.checked_mul(usize::try_from(*side).ok()?));
    bytes.filter(|bytes| *bytes <= IMAGES)
}

/// The most cells of a screen: a thousand columns and as many rows.
const MOST_CELLS: usize = 1 << 20;
/// The most bytes of text in a cell. A character with all its accents has far less.
const LONGEST_TEXT: usize = 128;
/// The most bytes of a title.
const LONGEST_TITLE: usize = 1 << 16;
/// The most pictures of a screen, and of those that wait for one.
const MOST_PICTURES: usize = 1 << 12;
/// The most matches in sight.
const MOST_SPANS: usize = 1 << 16;

/// An image, with four bytes for each pixel: red, green, blue and alpha.
#[derive(Debug, Default)]
pub struct Picture {
    pub size: [u32; 2],
    pub pixels: Pixels,
}

impl Picture {
    /// A complete picture.
    ///
    /// # Errors
    ///
    /// When the system has no memory for it.
    pub fn new(size: [u32; 2], pixels: &[u8]) -> io::Result<Self> {
        let mut picture = Self { size, pixels: Pixels::with_room(pixels.len())? };
        picture.pixels.extend(pixels);
        Ok(picture)
    }
}

/// A progress report (OSC 9;4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub state: State,
    /// None when the program doesn't know.
    pub percent: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Going,
    Failed,
    Paused,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub row: u16,
    /// The first and the last selected column.
    pub selected: Option<[u16; 2]>,
    /// The first and the last column of each overline, which has the color of the text below it.
    pub overlines: Vec<[u16; 2]>,
    pub cells: Vec<Cell>,
}

impl Line {
    /// Keeps only what a row of a real screen can have, since a server on another machine may have been taken over.
    #[must_use]
    pub fn tidy(mut self, width: usize) -> Self {
        for cell in &mut self.cells {
            shorten(&mut cell.text);
        }
        self.overlines = apart(self.overlines, width);
        self
    }
}

/// Cuts a text that is too long for a cell.
fn shorten(text: &mut CompactString) {
    if text.len() > LONGEST_TEXT {
        let end = (0..=LONGEST_TEXT).rev().find(|end| text.is_char_boundary(*end)).unwrap_or(0);
        text.truncate(end);
    }
}

/// Keeps the overlines that a server would make: in order, apart from each other and inside the row. Others could be
/// drawn over and over.
fn apart(mut overlines: Vec<[u16; 2]>, width: usize) -> Vec<[u16; 2]> {
    let mut free = 0;
    overlines.retain(|[first, last]| {
        let fits = usize::from(*first) >= free && first <= last && usize::from(*last) < width;
        if fits {
            free = usize::from(*last) + 1;
        }
        fits
    });
    overlines
}

/// A window's copy of the screen, kept up to date by `apply`.
#[derive(Debug, Default)]
pub struct Frame {
    pub cols: u16,
    pub cells: Vec<Cell>,
    /// For each row, the first and the last selected column.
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
    /// All zero with a server that is older than `SCROLLED`.
    pub scrolled: Scrolled,
    /// For each row, the first and the last column of each overline.
    pub overlines: Vec<Vec<[u16; 2]>>,
    /// The pictures on the screen, and pieces of those of the next one.
    pub pictures: HashMap<u64, Picture>,
}

impl Frame {
    pub fn rows(&self) -> impl ExactSizeIterator<Item = &[Cell]> {
        self.cells.chunks(usize::from(self.cols).max(1))
    }

    /// A copy without the pictures, which may take hundreds of megabytes.
    #[must_use]
    pub fn without_pictures(&self) -> Self {
        Self {
            cols: self.cols,
            cells: self.cells.clone(),
            selected: self.selected.clone(),
            title: self.title.clone(),
            background: self.background,
            foreground: self.foreground,
            cursor: self.cursor,
            parsing: self.parsing,
            caret: self.caret,
            progress: self.progress,
            matches: self.matches.clone(),
            too_many: self.too_many,
            scrolled: self.scrolled,
            overlines: self.overlines.clone(),
            placements: vec![],
            pictures: HashMap::new(),
        }
    }

    /// Applies the next screen. After a change of size the server sends every line. A picture that isn't on this screen
    /// is dropped, and the server knows that and sends it again if it comes back.
    ///
    /// A server on another machine may have been taken over, so this keeps only what a real screen can have. Anything
    /// else could make the drawing panic, and take all the tabs with it.
    pub fn apply(&mut self, mut screen: Screen) {
        if usize::from(screen.cols) * usize::from(screen.rows) > MOST_CELLS {
            return; // no window has so many
        }
        if screen.title.len() > LONGEST_TITLE {
            screen.title.truncate(screen.title.floor_char_boundary(LONGEST_TITLE));
            screen.title.shrink_to_fit();
        }
        screen.placements.truncate(MOST_PICTURES);
        if let Some(matches) = &mut screen.matches {
            matches.spans.retain(|span| span.row < screen.rows);
            matches.spans.truncate(MOST_SPANS);
            // So that whoever draws a row finds its matches without going through all of them.
            matches.spans.sort_by_key(|span| span.row);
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
                let line = line.tidy(width);
                for (old, new) in cells.iter_mut().zip(line.cells) {
                    *old = new;
                }
                (*selected, *overlines) = (line.selected, line.overlines);
            }
        }
        let shown: HashSet<_> = screen.placements.iter().map(|placement| placement.picture).collect();
        self.pictures.retain(|picture, _| shown.contains(picture));
        (self.background, self.foreground) = (screen.background, screen.foreground);
        (self.cursor, self.caret) = (screen.cursor, screen.caret);
        (self.title, self.progress) = (screen.title, screen.progress);
        (self.matches, self.too_many) = (screen.matches, screen.too_many);
        (self.placements, self.parsing) = (screen.placements, screen.parsing);
    }

    /// Adds a piece to a picture, or begins one. A server on another machine may send anything, so a picture gets no
    /// more bytes than its size says, and all that wait for a screen no more than `MOST`.
    pub fn collect(&mut self, picture: u64, size: [u32; 2], pixels: &[u8]) {
        if !self.pictures.contains_key(&picture) {
            if self.pictures.len() >= MOST_PICTURES {
                return;
            }
            let held: usize = self.pictures.values().map(|known| known.pixels.room()).sum();
            let Some(room) = whole(size).filter(|room| held.saturating_add(*room) <= MOST) else { return };
            let Ok(pixels) = Pixels::with_room(room) else { return }; // no memory, so it isn't shown
            self.pictures.insert(picture, Picture { size, pixels });
        }
        if let Some(known) = self.pictures.get_mut(&picture) {
            known.pixels.extend(pixels);
        }
    }

    /// The text of the screen, without the blanks at the end of each line and of the screen.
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
        let known = &frame.pictures[&1];
        assert_eq!((known.size, &*known.pixels), ([2, 1], &[1, 2, 3, 4, 5, 6, 7, 8][..]));
        frame.apply(with(&[2]));
        assert_eq!(frame.pictures.keys().collect::<Vec<_>>(), [&2]);
        frame.apply(with(&[]));
        assert!(frame.pictures.is_empty());
    }

    #[test]
    fn a_picture_takes_what_its_size_says_and_all_of_them_no_more_than_a_server_keeps() {
        let mut frame = Frame::default();
        frame.collect(1, [2, 1], &[1; 8]);
        frame.collect(1, [2, 1], &[2; 8]);
        assert_eq!(*frame.pictures[&1].pixels, [1; 8], "what came after all of it is of no picture");
        frame.collect(2, [u32::MAX, u32::MAX], &[1; 4]);
        frame.collect(3, [1 << 14, 1 << 14], &[1; 4]);
        assert_eq!(frame.pictures.len(), 1, "no server keeps one of that size");
        // Each claims to be large and brings four bytes, but the memory for all of it is taken at once.
        for picture in 10..1000 {
            frame.collect(picture, [4096, 4096], &[1; 4]);
        }
        let held: usize = frame.pictures.values().map(|picture| picture.pixels.room()).sum();
        assert!(held <= MOST && frame.pictures.len() == 1 + MOST / (4 * 4096 * 4096), "{held}");
    }

    /// The server sends each picture only once.
    #[test]
    fn the_photos_of_the_next_screen_have_room_beside_those_of_this_one() {
        const SIZE: [u32; 2] = [4000, 3000];
        let bytes = SIZE.iter().map(|side| *side as usize).product::<usize>() * 3;
        let count = (IMAGES / bytes) as u64; // as many as a server keeps, with three bytes for each pixel
        let mut frame = Frame::default();
        for picture in 0..2 * count {
            frame.collect(picture, SIZE, &[1; 4]);
        }
        assert_eq!(frame.pictures.len() as u64, 2 * count);
    }

    #[test]
    fn a_screen_keeps_only_what_a_screen_can_have() {
        let placement =
            |picture| Placement { picture, layer: Layer::Back, at: [0, 0], size: [1, 1], from: [[0, 0], [1, 1]] };
        let span = |row| Span { row, cols: [0, 1], current: false };
        let mut cells = line(0, "abcd").cells;
        cells[0].text = "é".repeat(LONGEST_TEXT).into();
        let mut frame = Frame::default();
        for picture in 0..100_000 {
            frame.collect(picture, [1, 1], &[]);
        }
        assert_eq!(frame.pictures.len(), MOST_PICTURES);
        frame.apply(Screen {
            cols: 4,
            rows: 1,
            lines: vec![Line {
                row: 0,
                selected: None,
                overlines: [vec![[0, 1], [1, 2], [3, 2], [3, 3], [2, 9]], vec![[0, 3]; 100_000]].concat(),
                cells,
            }],
            title: "é".repeat(LONGEST_TITLE),
            placements: (0..100_000).map(placement).collect(),
            matches: Some(Matches { spans: [vec![span(9)], vec![span(0); 100_000]].concat(), ..Matches::default() }),
            ..Screen::default()
        });
        assert_eq!(frame.overlines, [[[0, 1], [3, 3]]], "each cell has one line over it at most");
        assert_eq!(frame.cells[0].text, "é".repeat(LONGEST_TEXT / 2));
        assert_eq!(frame.title, "é".repeat(LONGEST_TITLE / 2));
        assert!(frame.title.capacity() <= 2 * LONGEST_TITLE, "the rest of it isn't kept either");
        assert_eq!((frame.placements.len(), frame.pictures.len()), (MOST_PICTURES, MOST_PICTURES));
        let spans = frame.matches.take().unwrap().spans;
        assert!(spans.len() == MOST_SPANS && spans.iter().all(|span| span.row == 0));
        let found = |row, col| Span { row, cols: [col, col], current: false };
        let spans = vec![found(0, 2), found(1, 0), found(0, 1)];
        frame.apply(Screen {
            cols: 3,
            rows: 2,
            matches: Some(Matches { spans, ..Matches::default() }),
            ..Screen::default()
        });
        let spans = frame.matches.take().unwrap().spans;
        assert_eq!(spans, [found(0, 2), found(0, 1), found(1, 0)], "by their rows, for who draws one");
        frame.cells.clear();
        frame.apply(Screen { cols: 1025, rows: 1024, ..Screen::default() });
        assert!(frame.cells.is_empty(), "no window is so large");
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
