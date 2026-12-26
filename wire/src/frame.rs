//! A screen at one moment, as plain data.

use std::time::Duration;

use compact_str::CompactString;
use serde::{Deserialize, Serialize};

use crate::Rgb;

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

/// What changed since the last one: everything but the lines is always there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    pub cols: u16,
    pub rows: u16,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Cursor>,
    /// What the program calls itself. Empty when it doesn't say.
    pub title: String,
    pub lines: Vec<Line>,
    /// What the output behind it took to parse.
    pub parsing: Duration,
}

/// What else there is to know about a screen, since version 3. All of it comes each time.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extras {
    /// The column and row where text goes, even while the program hides the cursor. None when that's
    /// out of sight.
    pub caret: Option<[u16; 2]>,
    pub progress: Option<Progress>,
}

/// How far a program says that it is in what it's doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub state: State,
    /// Of a hundred. None when it doesn't know.
    pub percent: Option<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Going,
    Failed,
    Paused,
}

/// The whole of one line.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    pub row: u16,
    /// The first and the last column of what's selected in it.
    pub selected: Option<[u16; 2]>,
    pub cells: Vec<Cell>,
}

/// The screen as the updates so far leave it.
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
    pub extras: Extras,
}

impl Frame {
    pub fn rows(&self) -> impl Iterator<Item = &[Cell]> {
        self.cells.chunks(usize::from(self.cols).max(1))
    }

    /// The server sends every line of a screen whose size changed. The extras are only what can be
    /// told without them, as when the server is too old to send any.
    pub fn apply(&mut self, update: Update) {
        let width = usize::from(update.cols);
        self.cols = update.cols;
        self.cells.resize_with(width * usize::from(update.rows), Cell::default);
        self.selected.resize(update.rows.into(), None);
        for line in update.lines {
            let start = usize::from(line.row) * width;
            if line.cells.len() == width
                && let Some(cells) = self.cells.get_mut(start..start + width)
                && let Some(selected) = self.selected.get_mut(usize::from(line.row))
            {
                for (old, new) in cells.iter_mut().zip(line.cells) {
                    *old = new;
                }
                *selected = line.selected;
            }
        }
        self.background = update.background;
        self.foreground = update.foreground;
        self.cursor = update.cursor;
        self.extras = Extras { caret: update.cursor.map(|cursor| [cursor.col, cursor.row]), ..Extras::default() };
        self.title = update.title;
        self.parsing = update.parsing;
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
        Line { row, selected: None, cells: text.chars().map(cell).collect() }
    }

    #[test]
    fn an_update_changes_only_the_lines_it_brings() {
        let mut frame = Frame::default();
        let whole = Update { cols: 3, rows: 2, lines: vec![line(0, "one"), line(1, "two")], ..Update::default() };
        frame.apply(whole);
        frame.apply(Update { cols: 3, rows: 2, lines: vec![line(1, "TWO")], ..Update::default() });
        assert_eq!(frame.text(), "one\nTWO");
    }

    #[test]
    fn a_line_that_does_not_belong_is_left_out() {
        let mut frame = Frame::default();
        frame.apply(Update { cols: 3, rows: 1, lines: vec![line(7, "far"), line(0, "long")], ..Update::default() });
        assert_eq!(frame.text(), "");
    }

    #[test]
    fn a_wide_character_reads_as_one() {
        let mut cells = line(0, "a日 b").cells;
        cells[1].look.wide = true;
        cells[2].text.clear();
        let mut frame = Frame::default();
        frame.apply(Update {
            cols: 4,
            rows: 1,
            lines: vec![Line { row: 0, selected: None, cells }],
            ..Update::default()
        });
        assert_eq!(frame.text(), "a日b");
    }
}
