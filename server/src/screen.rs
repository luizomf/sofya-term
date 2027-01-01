//! Reads the terminal's screen into the plain data that goes to a window.

use std::process;

use libghostty_vt::{
    RenderState, Terminal,
    error::Result,
    render::{
        CellIteration, CellIterator, Colors, Dirty, ImageIterator, ImageLayer, ImageProtocol, RowIterator, Snapshot,
    },
    screen::CellWide,
    style::{self, StyleColor},
    terminal::CursorStyle,
};
use sofya_wire::{Cell, Cursor, Layer, Line, Look, Placement, Rgb, Screen, Shape, Underline};

/// Keeps what it needs between frames, so that only the rows that changed are read again.
pub struct GridReader {
    state: RenderState<'static>,
    rows: RowIterator<'static>,
    cells: CellIterator<'static>,
    images: ImageIterator<'static>,
    text: String,
}

/// The most images on one screen: more than anybody can tell apart, and still few enough to send.
const MOST_PLACEMENTS: usize = 4096;

/// What changed since the last read, ready to send.
pub struct GridChanges {
    pub screen: Screen,
    /// For each placement, the number that the terminal has for its image.
    pub images: Vec<u32>,
}

/// Stands for a part of an image, which its colors choose. It's text, so programs such as tmux can move it around
/// without knowing what it is.
const PLACEHOLDER: char = '\u{10eeee}';

impl GridReader {
    pub fn new() -> Result<Self> {
        Ok(Self {
            state: RenderState::new()?,
            rows: RowIterator::new()?,
            cells: CellIterator::new()?,
            images: ImageIterator::new()?,
            text: String::new(),
        })
    }

    /// The colors that the last read went by.
    pub fn colors(&mut self, terminal: &Terminal<'_>) -> Result<Colors> {
        self.state.update(terminal)?.colors()
    }

    /// Reads what changed since the last time, or `everything`. `cell` is the size of a cell in pixels.
    pub fn read(&mut self, terminal: &Terminal<'_>, cell: [u16; 2], everything: bool) -> Result<GridChanges> {
        let snapshot = self.state.update(terminal)?;
        let colors = snapshot.colors()?;
        let cursor = snapshot.cursor()?;
        let (cols, rows) = (snapshot.cols()?, snapshot.rows()?);
        let everything = everything || snapshot.dirty()? == Dirty::Full;
        let caret = cursor.viewport.map(|at| [at.x - u16::from(at.at_wide_tail), at.y]);
        let mut screen = Screen {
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
            caret,
            title: String::from_utf8_lossy(terminal.title()?).into_owned(),
            ..Screen::default()
        };
        let mut found = self.rows.update(&snapshot)?;
        for row in 0..rows {
            let Some(source) = found.next() else { break };
            if everything || source.dirty()? {
                let (mut cells, mut overlines) = (Vec::with_capacity(cols.into()), vec![]);
                let mut sources = self.cells.update(source)?;
                while let Some(source) = sources.next() {
                    let (cell, overline) = read_cell(source, &colors, &mut self.text)?;
                    if overline {
                        extend(&mut overlines, u16::try_from(cells.len()).unwrap_or(u16::MAX));
                    }
                    cells.push(cell);
                }
                let selected = source.selection()?.map(|columns| [columns.start_x, columns.end_x]);
                screen.lines.push(Line { row, selected, overlines, cells });
            }
        }
        let images;
        (images, screen.placements) = placements(&mut self.images, &snapshot, cell)?;
        snapshot.clean()?;
        Ok(GridChanges { screen, images })
    }
}

/// Adds a cell to the last overline, or begins another.
fn extend(overlines: &mut Vec<[u16; 2]>, col: u16) {
    match overlines.last_mut() {
        Some([_, last]) if *last + 1 == col => *last = col,
        _ => overlines.push([col, col]),
    }
}

/// A number that no other picture on this machine has. The terminal only counts the images of its own process, and the
/// tabs of a window belong to different ones.
fn number(generation: u64) -> u64 {
    u64::from(process::id()) << 40 | generation
}

/// The placements in sight, in the order to draw them, with their images.
fn placements(
    images: &mut ImageIterator<'static>,
    snapshot: &Snapshot<'static, '_>,
    cell: [u16; 2],
) -> Result<(Vec<u32>, Vec<Placement>)> {
    let mut found = vec![];
    let mut all = images.update(snapshot)?;
    while let Some(one) = all.next() {
        if !matches!(one.protocol(), Ok(ImageProtocol::Kitty)) {
            continue;
        }
        let layer = match one.layer()? {
            ImageLayer::BelowBackground => Layer::Back,
            ImageLayer::BelowText => Layer::BelowText,
            ImageLayer::AboveText => Layer::AboveText,
        };
        let along =
            |cells: i32, step: u16, offset: u32| cells.saturating_mul(step.into()).saturating_add_unsigned(offset);
        let placement = Placement {
            picture: number(one.image_generation()?),
            layer,
            at: [
                along(one.viewport_col()?, cell[0], one.cell_offset_x()?),
                along(one.viewport_row()?, cell[1], one.cell_offset_y()?),
            ],
            size: [one.pixel_width()?, one.pixel_height()?],
            from: [[one.source_x()?, one.source_y()?], [one.source_width()?, one.source_height()?]],
        };
        found.push(((layer, one.z()?, one.image_id()?), placement));
    }
    found.sort_by_key(|(order, _)| *order);
    found.truncate(MOST_PLACEMENTS);
    Ok(found.into_iter().map(|((_, _, image), placement)| (image, placement)).unzip())
}

/// Reads a cell, and whether it has an overline.
fn read_cell(source: &CellIteration<'_, '_>, colors: &Colors, text: &mut String) -> Result<(Cell, bool)> {
    let style = source.style()?;
    let mut cell = Cell::default();
    if !style.invisible {
        source.graphemes_utf8(text)?;
        if !text.starts_with(PLACEHOLDER) {
            cell.text = text.as_str().into();
        }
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
    Ok((cell, style.overline))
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

    const CELL: [u16; 2] = [10, 20];

    fn film(cols: u16, rows: u16, output: &[u8]) -> (Terminal<'static>, GridReader, Frame) {
        let mut terminal = Terminal::new(cols, rows).unwrap();
        terminal.vt_write(output);
        let mut reader = GridReader::new().unwrap();
        let mut frame = Frame::default();
        frame.apply(reader.read(&terminal, CELL, true).unwrap().screen);
        (terminal, reader, frame)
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
        let (mut terminal, mut reader, mut frame) = film(3, 2, b"one\r\ntwo");
        terminal.vt_write(b"\rTWO");
        let screen = reader.read(&terminal, CELL, false).unwrap().screen;
        assert_eq!(screen.lines.iter().map(|line| line.row).collect::<Vec<_>>(), [1]);
        frame.apply(screen);
        assert_eq!(frame.text(), "one\nTWO");
        assert_eq!(
            reader.read(&terminal, CELL, true).unwrap().screen.lines.len(),
            2,
            "a window that just came needs it all"
        );
    }

    /// Editors hide the cursor, and an input method still has to know where the text goes.
    #[test]
    fn a_hidden_cursor_is_still_somewhere() {
        let (mut terminal, mut reader, _) = film(5, 2, b"one\r\ntwo\x1b[?25l");
        let GridChanges { screen, .. } = reader.read(&terminal, CELL, false).unwrap();
        assert_eq!((screen.cursor, screen.caret), (None, Some([3, 1])));
        terminal.vt_write("\x1b[?25h\r日\x1b[D".as_bytes());
        let GridChanges { screen, .. } = reader.read(&terminal, CELL, false).unwrap();
        assert_eq!(screen.caret, Some([0, 1]), "in the first of its two cells");
        assert_eq!(screen.cursor.map(|cursor| [cursor.col, cursor.row]), screen.caret);
    }

    #[test]
    fn a_selection_alone_is_a_change_too() {
        let (terminal, mut reader, mut frame) = film(5, 2, b"one\r\ntwo");
        terminal.set_selection(terminal.select_all().unwrap()).unwrap();
        frame.apply(reader.read(&terminal, CELL, false).unwrap().screen);
        assert_eq!(frame.selected, [Some([0, 4]), Some([0, 2])]);
        terminal.set_selection(None).unwrap();
        frame.apply(reader.read(&terminal, CELL, false).unwrap().screen);
        assert_eq!(frame.selected, [None, None]);
    }

    #[test]
    fn a_narrower_screen_reflows_what_was_written() {
        let (mut terminal, mut reader, mut frame) = film(6, 2, b"abcdef");
        terminal.resize(3, 2, 10, 20).unwrap();
        frame.apply(reader.read(&terminal, CELL, false).unwrap().screen);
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

    /// What a window has to draw after a terminal of 20 columns got this output.
    fn draw(output: &str) -> (Terminal<'static>, Vec<Placement>) {
        let mut terminal = Terminal::new(20, 5).unwrap();
        terminal.resize(20, 5, CELL[0].into(), CELL[1].into()).unwrap();
        terminal.set_kitty_image_storage_limit(Some(1_000_000)).unwrap();
        terminal.vt_write(output.as_bytes());
        let changes = GridReader::new().unwrap().read(&terminal, CELL, true).unwrap();
        assert_eq!(changes.images.len(), changes.screen.placements.len());
        (terminal, changes.screen.placements)
    }

    /// Four red pixels, in two rows of two.
    const RED: &str = "f=24,s=2,v=2;/wAA/wAA/wAA/wAA";

    #[test]
    fn an_image_is_where_it_was_printed_and_goes_out_of_sight_with_the_text() {
        let (mut terminal, placements) = draw(&format!("ab\x1b_Ga=T,c=3,r=2,q=2,{RED}\x1b\\"));
        let [placement] = placements[..] else { panic!("one image, not {placements:?}") };
        assert_eq!((placement.at, placement.size), ([20, 0], [30, 40]));
        assert_eq!((placement.from, placement.layer), ([[0, 0], [2, 2]], Layer::AboveText));
        terminal.vt_write(b"\x1b[5;1H\n");
        let mut reader = GridReader::new().unwrap();
        let changes = reader.read(&terminal, CELL, true).unwrap();
        assert_eq!(changes.screen.placements[0].at, [20, -20], "half of it still shows");
        terminal.vt_write(b"\n");
        assert_eq!(reader.read(&terminal, CELL, false).unwrap().images, Vec::<u32>::new());
    }

    #[test]
    fn images_come_from_the_back_to_the_front() {
        let image = |id: u32, z: i32| format!("\x1b_Ga=T,i={id},z={z},q=2,{RED}\x1b\\");
        let (_, placements) = draw(&[image(1, 5), image(2, -1), image(3, i32::MIN), image(4, 1)].concat());
        let layers: Vec<_> = placements.iter().map(|placement| placement.layer).collect();
        assert_eq!(layers, [Layer::Back, Layer::BelowText, Layer::AboveText, Layer::AboveText]);
        assert!(placements[2].picture > placements[3].picture, "the later one is behind, by its z");
    }

    /// How images get through tmux: the picture is sent past it, and this text shows where it goes.
    #[test]
    fn placeholders_show_their_image_and_no_text() {
        let row = |row: char| format!("\u{10eeee}{row}\u{305}\u{10eeee}{row}\u{30d}");
        let text = format!("\x1b[38;5;7m{}\r\n{}\x1b[0m", row('\u{305}'), row('\u{30d}'));
        let (terminal, placements) = draw(&format!("\x1b_Ga=T,U=1,i=7,c=2,r=2,q=2,{RED}\x1b\\{text}"));
        let bottom = placements.iter().map(|one| one.at[1] + i32::try_from(one.size[1]).unwrap()).max();
        assert_eq!((placements[0].at, bottom), ([0, 10], Some(30)), "a square in the middle of a tall box");
        let mut frame = Frame::default();
        frame.apply(GridReader::new().unwrap().read(&terminal, CELL, true).unwrap().screen);
        assert_eq!(frame.text(), "");
    }
}
