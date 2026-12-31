//! A screen at one moment, as plain data.

use std::{
    collections::{HashMap, HashSet},
    io,
    time::Duration,
};

use compact_str::CompactString;
use serde::{Deserialize, Serialize};

use crate::{IMAGES, Pixels, Rgb};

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

/// Of all the pictures that a window holds for one screen, in bytes: what a server keeps for both of its own, where each pixel may
/// have three bytes.
const MOST: usize = 2 * (IMAGES / 3 * 4);

/// How many bytes a picture of this size has. None if it's larger than any that a server keeps.
fn whole(size: [u32; 2]) -> Option<usize> {
    let bytes = size.iter().try_fold(4_usize, |all, side| all.checked_mul(usize::try_from(*side).ok()?));
    bytes.filter(|bytes| *bytes <= IMAGES)
}

/// Of a screen: a thousand columns and as many rows.
const MOST_CELLS: usize = 1 << 20;
/// Of the text of a cell, in bytes. A character with all that may go over and around it has far less.
const LONGEST_TEXT: usize = 128;
/// Of the title of a screen, in bytes: as much as a server of another machine may say in a message of its own.
const LONGEST_TITLE: usize = 1 << 16;
/// Of a screen, and of those that wait for one.
const MOST_PICTURES: usize = 1 << 12;
/// Of what a search found, in sight.
const MOST_SPANS: usize = 1 << 16;

/// An image, with four bytes for each pixel: red, green, blue and how opaque it is.
#[derive(Debug, Default)]
pub struct Picture {
    pub size: [u32; 2],
    pub pixels: Pixels,
}

impl Picture {
    /// One that's all there.
    ///
    /// # Errors
    /// When the system has no room for it.
    pub fn new(size: [u32; 2], pixels: &[u8]) -> io::Result<Self> {
        let mut picture = Self { size, pixels: Pixels::with_room(pixels.len())? };
        picture.pixels.extend(pixels);
        Ok(picture)
    }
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

/// Cuts a text that no cell has room for.
fn shorten(text: &mut CompactString) {
    if text.len() > LONGEST_TEXT {
        let end = (0..=LONGEST_TEXT).rev().find(|end| text.is_char_boundary(*end)).unwrap_or(0);
        text.truncate(end);
    }
}

/// The lines over a row as a server makes them: each after the one before, and inside the row. Any other would be drawn over and
/// over.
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

/// The window's copy of the screen, as those that came leave it.
#[derive(Debug, Default)]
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

    /// A copy with no images: those may have hundreds of megabytes.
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

    /// Takes in the next one. The server sends every line of a screen whose size changed. A picture that
    /// it doesn't show is forgotten: the server knows that, and sends it again if it comes back.
    ///
    /// A server of another machine may be anybody's by now, and what it sends is drawn as it is. So only what a screen can have
    /// is kept: who draws it counts on that, and would stop for good on the rest, with all the tabs.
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
            // Whoever draws a row looks for its own among them, and not at all of them for each row.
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
                for (old, mut new) in cells.iter_mut().zip(line.cells) {
                    shorten(&mut new.text);
                    *old = new;
                }
                *selected = line.selected;
                *overlines = apart(line.overlines, width);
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

    /// Takes in more of a picture. The first piece begins it. A server here sends what it keeps, and one on another machine
    /// may send anything: a picture gets no more than its size says, and those that wait for a screen no more than `MOST` together.
    pub fn collect(&mut self, picture: u64, size: [u32; 2], pixels: &[u8]) {
        if !self.pictures.contains_key(&picture) {
            if self.pictures.len() >= MOST_PICTURES {
                return;
            }
            let held: usize = self.pictures.values().map(|known| known.pixels.room()).sum();
            let Some(room) = whole(size).filter(|room| held.saturating_add(*room) <= MOST) else { return };
            let Ok(pixels) = Pixels::with_room(room) else { return }; // there's no more: it isn't shown
            self.pictures.insert(picture, Picture { size, pixels });
        }
        if let Some(known) = self.pictures.get_mut(&picture) {
            known.pixels.extend(pixels);
        }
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
        // Each says that it's large, and brings four bytes: the room for them is taken at once.
        for picture in 10..1000 {
            frame.collect(picture, [4096, 4096], &[1; 4]);
        }
        let held: usize = frame.pictures.values().map(|picture| picture.pixels.room()).sum();
        assert!(held <= MOST && frame.pictures.len() == 1 + MOST / (4 * 4096 * 4096), "{held}");
    }

    /// The server doesn't send again what it sent once.
    #[test]
    fn the_photos_of_the_next_screen_have_room_beside_those_of_this_one() {
        const SIZE: [u32; 2] = [4000, 3000];
        let bytes = SIZE.iter().map(|side| *side as usize).product::<usize>() * 3;
        let count = (IMAGES / bytes) as u64; // as many as a server keeps, sent with three bytes for each pixel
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
