//! What the screen looks like at one moment: plain data, copied out of the terminal
//! on its own thread and read by the painter on the window's.

use std::time::Duration;

use libghostty_vt::{
    RenderState, Terminal,
    error::Result,
    render::{CellIteration, CellIterator, Colors, Dirty, RowIterator},
    screen::CellWide,
    style::Underline,
    terminal::CursorStyle,
};

pub type Rgb = [u8; 3];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    /// Usually one character, more for an accent or an emoji built from parts.
    pub text: String,
    pub look: Look,
    pub fg: Rgb,
    /// None is the terminal's own background, which needs no painting.
    pub bg: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each one is an independent attribute")]
pub struct Look {
    pub wide: bool,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    pub style: CursorStyle,
    pub blinking: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub cols: u16,
    pub cells: Vec<Cell>,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Option<Cursor>,
    /// What the bytes behind it took to parse.
    pub parsing: Duration,
}

impl Frame {
    pub fn rows(&self) -> impl Iterator<Item = &[Cell]> {
        self.cells.chunks(usize::from(self.cols).max(1))
    }
}

/// Keeps what reading a screen needs between frames, so that only the rows that
/// changed are read again.
pub struct Camera {
    state: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
}

impl Camera {
    pub fn new() -> Result<Self> {
        Ok(Self { state: RenderState::new()?, rows: RowIterator::new()?, cells: CellIterator::new()? })
    }

    pub fn shoot(&mut self, terminal: &Terminal<'_>, frame: &mut Frame) -> Result<()> {
        let snapshot = self.state.update(terminal)?;
        let colors = snapshot.colors()?;
        let cursor = snapshot.cursor()?;
        frame.cursor = cursor.viewport.filter(|_| cursor.visible).map(|at| Cursor {
            col: at.x - u16::from(at.at_wide_tail),
            row: at.y,
            style: cursor.visual_style,
            blinking: cursor.blinking,
        });
        frame.background = rgb(colors.background);
        frame.foreground = rgb(colors.foreground);

        let cols = snapshot.cols()?;
        let width = usize::from(cols);
        let area = width * usize::from(snapshot.rows()?);
        let everything = snapshot.dirty()? == Dirty::Full || frame.cells.len() != area || frame.cols != cols;
        frame.cols = cols;
        frame.cells.resize_with(area, Cell::default);

        let mut rows = self.rows.update(&snapshot)?;
        for line in frame.cells.chunks_mut(width) {
            let Some(row) = rows.next() else { break };
            if !everything && !row.dirty()? {
                continue;
            }
            let mut cells = self.cells.update(row)?;
            for cell in line {
                let Some(source) = cells.next() else { break };
                read_cell(source, &colors, cell)?;
            }
        }
        snapshot.clean()
    }
}

fn read_cell(source: &CellIteration<'_, '_>, colors: &Colors, cell: &mut Cell) -> Result<()> {
    let style = source.style()?;
    source.graphemes_utf8(&mut cell.text)?;
    if style.invisible {
        cell.text.clear();
    }
    let fg = source.fg_color()?.map_or_else(|| rgb(colors.foreground), rgb);
    let bg = source.bg_color()?.map(rgb);
    (cell.fg, cell.bg) =
        if style.inverse { (bg.unwrap_or_else(|| rgb(colors.background)), Some(fg)) } else { (fg, bg) };
    if style.faint {
        let behind = cell.bg.unwrap_or_else(|| rgb(colors.background));
        cell.fg = std::array::from_fn(|i| cell.fg[i].midpoint(behind[i]));
    }
    cell.look = Look {
        wide: source.raw_cell()?.wide()? == CellWide::Wide,
        bold: style.bold,
        italic: style.italic,
        underline: style.underline != Underline::None,
        strikethrough: style.strikethrough,
    };
    Ok(())
}

const fn rgb(color: libghostty_vt::color::Rgb) -> Rgb {
    [color.r, color.g, color.b]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film(cols: u16, rows: u16, output: &[u8]) -> (Terminal<'static>, Camera, Frame) {
        let mut terminal = Terminal::new(cols, rows).unwrap();
        terminal.vt_write(output);
        let mut camera = Camera::new().unwrap();
        let mut frame = Frame::default();
        camera.shoot(&terminal, &mut frame).unwrap();
        (terminal, camera, frame)
    }

    fn text(frame: &Frame) -> Vec<String> {
        frame.rows().map(|row| row.iter().map(|cell| cell.text.as_str()).collect()).collect()
    }

    #[test]
    fn colors_reach_the_cell_that_asked_for_them() {
        let (_, _, frame) = film(4, 1, b"\x1b[38;2;1;2;3;48;2;4;5;6ma\x1b[7mb\x1b[0mc");
        assert_eq!((frame.cells[0].fg, frame.cells[0].bg), ([1, 2, 3], Some([4, 5, 6])));
        assert_eq!((frame.cells[1].fg, frame.cells[1].bg), ([4, 5, 6], Some([1, 2, 3])));
        assert_eq!((frame.cells[2].fg, frame.cells[2].bg), (frame.foreground, None));
    }

    #[test]
    fn a_wide_character_takes_two_cells_and_an_accent_none() {
        let (_, _, frame) = film(4, 1, "日e\u{301}".as_bytes());
        assert!(frame.cells[0].look.wide);
        assert_eq!(frame.cells[1].text, "");
        assert_eq!(frame.cells[2].text, "e\u{301}");
    }

    #[test]
    fn a_second_shot_picks_up_only_what_changed() {
        let (mut terminal, mut camera, mut frame) = film(3, 2, b"one\r\ntwo");
        frame.cells[0].text = "untouched".into();
        terminal.vt_write(b"\rTWO");
        camera.shoot(&terminal, &mut frame).unwrap();
        assert_eq!(text(&frame), ["untouchedne", "TWO"]);
    }

    #[test]
    fn a_narrower_screen_reflows_what_was_written() {
        let (mut terminal, mut camera, mut frame) = film(6, 2, b"abcdef");
        terminal.resize(3, 2, 10, 20).unwrap();
        camera.shoot(&terminal, &mut frame).unwrap();
        assert_eq!((frame.cols, frame.cells.len()), (3, 6));
        assert_eq!(text(&frame), ["abc", "def"]);
    }
}
