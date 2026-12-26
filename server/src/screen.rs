//! Pictures of the terminal's screen, as the plain data that a window gets.

use libghostty_vt::{
    RenderState, Terminal,
    error::Result,
    render::{CellIteration, CellIterator, Colors, Dirty, RowIterator},
    screen::CellWide,
    style::{self, StyleColor},
    terminal::CursorStyle,
};
use sofya_wire::{Cell, Cursor, Extras, Line, Look, Rgb, Shape, Underline, Update};

/// Keeps what reading a screen needs between frames, so that only the rows that
/// changed are read again.
pub struct Camera {
    state: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    /// The text of one cell.
    text: String,
}

impl Camera {
    pub fn new() -> Result<Self> {
        Ok(Self {
            state: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
            text: String::new(),
        })
    }

    /// What changed since the last time, or `everything`.
    pub fn shoot(&mut self, terminal: &Terminal<'_>, everything: bool) -> Result<(Update, Extras)> {
        let snapshot = self.state.update(terminal)?;
        let colors = snapshot.colors()?;
        let cursor = snapshot.cursor()?;
        let (cols, rows) = (snapshot.cols()?, snapshot.rows()?);
        let everything = everything || snapshot.dirty()? == Dirty::Full;
        let caret = cursor.viewport.map(|at| [at.x - u16::from(at.at_wide_tail), at.y]);
        let mut update = Update {
            cols,
            rows,
            background: rgb(colors.background),
            foreground: rgb(colors.foreground),
            cursor: caret.filter(|_| cursor.visible).map(|[col, row]| Cursor {
                col,
                row,
                shape: shape(cursor.visual_style),
                blinking: cursor.blinking,
                color: rgb(colors.cursor.unwrap_or(colors.foreground)),
            }),
            title: String::from_utf8_lossy(terminal.title()?).into_owned(),
            ..Update::default()
        };
        let mut found = self.rows.update(&snapshot)?;
        for row in 0..rows {
            let Some(source) = found.next() else { break };
            if everything || source.dirty()? {
                let mut cells = Vec::with_capacity(cols.into());
                let mut sources = self.cells.update(source)?;
                while let Some(source) = sources.next() {
                    cells.push(read_cell(source, &colors, &mut self.text)?);
                }
                let selected = source.selection()?.map(|columns| [columns.start_x, columns.end_x]);
                update.lines.push(Line { row, selected, cells });
            }
        }
        snapshot.clean()?;
        Ok((update, Extras { caret, ..Extras::default() }))
    }
}

fn read_cell(source: &CellIteration<'_, '_>, colors: &Colors, text: &mut String) -> Result<Cell> {
    let style = source.style()?;
    let mut cell = Cell::default();
    if !style.invisible {
        source.graphemes_utf8(text)?;
        cell.text = text.as_str().into();
    }
    let fg = source.fg_color()?.map_or_else(|| rgb(colors.foreground), rgb);
    let bg = source.bg_color()?.map(rgb);
    (cell.fg, cell.bg) =
        if style.inverse { (bg.unwrap_or_else(|| rgb(colors.background)), Some(fg)) } else { (fg, bg) };
    if style.faint {
        let behind = cell.bg.unwrap_or_else(|| rgb(colors.background));
        for (own, behind) in cell.fg.iter_mut().zip(behind) {
            *own = own.midpoint(behind);
        }
    }
    cell.look = Look {
        wide: source.raw_cell()?.wide()? == CellWide::Wide,
        bold: style.bold,
        italic: style.italic,
        strikethrough: style.strikethrough,
    };
    cell.underline = underline(style.underline).map(|line| {
        let own = match style.underline_color {
            StyleColor::None => None,
            StyleColor::Palette(index) => colors.palette.get(usize::from(index.0)).copied().map(rgb),
            StyleColor::Rgb(color) => Some(rgb(color)),
        };
        (line, own.unwrap_or(cell.fg))
    });
    Ok(cell)
}

const fn underline(style: style::Underline) -> Option<Underline> {
    match style {
        style::Underline::Double => Some(Underline::Double),
        style::Underline::Curly => Some(Underline::Curly),
        style::Underline::Dotted => Some(Underline::Dotted),
        style::Underline::Dashed => Some(Underline::Dashed),
        style::Underline::None => None,
        _ => Some(Underline::Single),
    }
}

const fn shape(style: CursorStyle) -> Shape {
    match style {
        CursorStyle::Bar => Shape::Bar,
        CursorStyle::Underline => Shape::Underline,
        CursorStyle::BlockHollow => Shape::HollowBlock,
        _ => Shape::Block,
    }
}

const fn rgb(color: libghostty_vt::color::Rgb) -> Rgb {
    [color.r, color.g, color.b]
}

#[cfg(test)]
mod tests {
    use sofya_wire::Frame;

    use super::*;

    fn film(cols: u16, rows: u16, output: &[u8]) -> (Terminal<'static>, Camera, Frame) {
        let mut terminal = Terminal::new(cols, rows).unwrap();
        terminal.vt_write(output);
        let mut camera = Camera::new().unwrap();
        let mut frame = Frame::default();
        frame.apply(camera.shoot(&terminal, true).unwrap().0);
        (terminal, camera, frame)
    }

    #[test]
    fn colors_reach_the_cell_that_asked_for_them() {
        let (_, _, frame) = film(4, 1, b"\x1b[38;2;1;2;3;48;2;4;5;6ma\x1b[7mb\x1b[0mc");
        assert_eq!((frame.cells[0].fg, frame.cells[0].bg), ([1, 2, 3], Some([4, 5, 6])));
        assert_eq!((frame.cells[1].fg, frame.cells[1].bg), ([4, 5, 6], Some([1, 2, 3])));
        assert_eq!((frame.cells[2].fg, frame.cells[2].bg), (frame.foreground, None));
    }

    #[test]
    fn an_underline_has_the_color_of_the_text_or_its_own() {
        let (_, _, frame) = film(4, 1, b"\x1b[38;2;1;2;3;4ma\x1b[4:3;58:2::4:5:6mb\x1b[0mc");
        let lines: Vec<_> = frame.cells.iter().map(|cell| cell.underline).collect();
        assert_eq!(lines[..3], [Some((Underline::Single, [1, 2, 3])), Some((Underline::Curly, [4, 5, 6])), None]);
    }

    #[test]
    fn a_wide_character_takes_two_cells_and_an_accent_none() {
        let (_, _, frame) = film(4, 1, "日e\u{301}".as_bytes());
        assert!(frame.cells[0].look.wide);
        assert_eq!(frame.cells[1].text, "");
        assert_eq!(frame.cells[2].text, "e\u{301}");
    }

    #[test]
    fn a_second_shot_brings_only_what_changed() {
        let (mut terminal, mut camera, mut frame) = film(3, 2, b"one\r\ntwo");
        terminal.vt_write(b"\rTWO");
        let update = camera.shoot(&terminal, false).unwrap().0;
        assert_eq!(update.lines.iter().map(|line| line.row).collect::<Vec<_>>(), [1]);
        frame.apply(update);
        assert_eq!(frame.text(), "one\nTWO");
        assert_eq!(camera.shoot(&terminal, true).unwrap().0.lines.len(), 2, "a window that just came needs it all");
    }

    /// As editors do, and what is being typed has to go somewhere all the same.
    #[test]
    fn a_hidden_cursor_is_still_somewhere() {
        let (mut terminal, mut camera, _) = film(5, 2, b"one\r\ntwo\x1b[?25l");
        let (update, extras) = camera.shoot(&terminal, false).unwrap();
        assert_eq!((update.cursor, extras.caret), (None, Some([3, 1])));
        terminal.vt_write("\x1b[?25h\r日\x1b[D".as_bytes());
        let (update, extras) = camera.shoot(&terminal, false).unwrap();
        assert_eq!(extras.caret, Some([0, 1]), "in the first of its two cells");
        assert_eq!(update.cursor.map(|cursor| [cursor.col, cursor.row]), extras.caret);
    }

    #[test]
    fn a_selection_alone_is_a_change_too() {
        let (terminal, mut camera, mut frame) = film(5, 2, b"one\r\ntwo");
        terminal.set_selection(terminal.select_all().unwrap()).unwrap();
        frame.apply(camera.shoot(&terminal, false).unwrap().0);
        assert_eq!(frame.selected, [Some([0, 4]), Some([0, 2])]);
        terminal.set_selection(None).unwrap();
        frame.apply(camera.shoot(&terminal, false).unwrap().0);
        assert_eq!(frame.selected, [None, None]);
    }

    #[test]
    fn a_narrower_screen_reflows_what_was_written() {
        let (mut terminal, mut camera, mut frame) = film(6, 2, b"abcdef");
        terminal.resize(3, 2, 10, 20).unwrap();
        frame.apply(camera.shoot(&terminal, false).unwrap().0);
        assert_eq!((frame.cols, frame.cells.len()), (3, 6));
        assert_eq!(frame.text(), "abc\ndef");
    }

    #[test]
    fn a_line_that_got_room_to_go_on_is_copied_as_one() {
        let (mut terminal, _, _) = film(5, 3, b"aaaaa");
        terminal.resize(6, 3, 10, 20).unwrap();
        terminal.vt_write(b"b");
        terminal.set_selection(terminal.select_all().unwrap()).unwrap();
        assert_eq!(crate::words::selected(&terminal).unwrap().unwrap(), "aaaaab");
    }

    #[test]
    fn a_heart_that_asks_for_colors_takes_two_cells() {
        let (_, _, frame) = film(4, 1, "\x1b[?2027h❤\u{fe0f}|".as_bytes());
        assert!(frame.cells[0].look.wide);
        assert_eq!(frame.cells[2].text, "|");
    }

    #[test]
    fn bold_leaves_the_color_alone() {
        let (_, _, frame) = film(2, 1, b"\x1b[31ma\x1b[1mb");
        assert!(frame.cells[1].look.bold);
        assert_eq!(frame.cells[1].fg, frame.cells[0].fg);
    }
}
