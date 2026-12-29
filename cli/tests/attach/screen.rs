//! The emulator, and what's on a screen, from it or from a frame, in the same words.

use std::fmt;

use libghostty_vt::{
    RenderState, Terminal,
    color::{PaletteIndex, Rgb as VtRgb},
    effect::OnPtyWrite,
    mode::Mode,
    render::{CellIterator, RowIterator},
    screen::{CellWide, Screen},
    style::{StyleColor, Underline as VtUnderline},
    terminal::CursorStyle,
};
use sofya_wire::{Frame, Rgb, Shape, Underline};

use super::{BACKGROUND, CURSOR, FOREGROUND, colors};

#[derive(Default)]
struct Answers(Vec<u8>);

impl OnPtyWrite for Answers {
    fn on_pty_write(&mut self, _: &Terminal<'_>, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

pub struct Emulator {
    pub terminal: Terminal<'static>,
    pub size: [u16; 2],
}

impl Emulator {
    pub fn new(size: [u16; 2]) -> Self {
        let mut terminal = Terminal::new(size[0], size[1]).unwrap();
        terminal.resize(size[0], size[1], 8, 16).unwrap();
        let vt = |[r, g, b]: Rgb| VtRgb { r, g, b };
        let mut palette = terminal.default_color_palette().unwrap();
        for (index, color) in (0..).zip(colors().palette) {
            palette.set(PaletteIndex(index), vt(color));
        }
        terminal
            .set_default_fg_color(Some(vt(FOREGROUND)))
            .unwrap()
            .set_default_bg_color(Some(vt(BACKGROUND)))
            .unwrap()
            .set_default_cursor_color(Some(vt(CURSOR)))
            .unwrap()
            .set_default_color_palette(Some(palette))
            .unwrap();
        terminal.register_effects(Answers::default()).unwrap().with_on_pty_write().unwrap();
        terminal.vt_write(b"an older command\r\n% ");
        Self { terminal, size }
    }

    /// Draws this, and gives what it answers.
    pub fn take(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.terminal.vt_write(bytes);
        std::mem::take(&mut self.terminal.effect_handler_mut::<Answers>().unwrap().0)
    }

    pub fn resize(&mut self, size: [u16; 2]) {
        self.size = size;
        self.terminal.resize(size[0], size[1], 8, 16).unwrap();
    }

    /// Whether the shell that comes next finds it as it was.
    /// What the shell that comes next wouldn't find as it was.
    pub fn is_left(&self) -> Vec<String> {
        let mut left = vec![];
        let mut check = |what: &str, is_fine: bool| {
            if !is_fine {
                left.push(what.to_owned());
            }
        };
        for (mode, is_on) in [
            (Mode::FOCUS_EVENT, false),
            (Mode::BRACKETED_PASTE, false),
            (Mode::SYNC_OUTPUT, false),
            (Mode::COLOR_SCHEME_REPORT, false),
            (Mode::GRAPHEME_CLUSTER, false),
            (Mode::WRAPAROUND, true),
        ] {
            check(&format!("{mode:?}"), self.terminal.mode(mode).unwrap() == is_on);
        }
        check("screen", self.terminal.active_screen().unwrap() == Screen::Primary);
        check("mouse", !self.terminal.is_mouse_tracking().unwrap());
        check("cursor", self.terminal.is_cursor_visible().unwrap());
        check("keyboard", self.terminal.kitty_keyboard_flags().unwrap().is_empty());
        check("text", self.see().to_string().starts_with("an older command\n%"));
        left
    }

    pub fn see(&self) -> Seen {
        let mut state = RenderState::new().unwrap();
        let snapshot = state.update(&self.terminal).unwrap();
        let colors = snapshot.colors().unwrap();
        let cursor = snapshot.cursor().unwrap();
        let (mut rows, mut cells) = (RowIterator::new().unwrap(), CellIterator::new().unwrap());
        let mut found = rows.update(&snapshot).unwrap();
        let (mut seen, mut text) = (vec![], String::new());
        while let Some(row) = found.next() {
            let mut line = vec![];
            let mut sources = cells.update(row).unwrap();
            while let Some(source) = sources.next() {
                let style = source.style().unwrap();
                source.graphemes_utf8(&mut text).unwrap();
                let fg = source.fg_color().unwrap().map_or(FOREGROUND, rgb);
                let bg = source.bg_color().unwrap().map_or(BACKGROUND, rgb);
                let (fg, bg) = if style.inverse { (bg, fg) } else { (fg, bg) };
                let kind = match style.underline {
                    VtUnderline::None => None,
                    VtUnderline::Double => Some(Underline::Double),
                    VtUnderline::Curly => Some(Underline::Curly),
                    VtUnderline::Dotted => Some(Underline::Dotted),
                    VtUnderline::Dashed => Some(Underline::Dashed),
                    _ => Some(Underline::Single),
                };
                let own = match style.underline_color {
                    StyleColor::None => fg,
                    StyleColor::Palette(index) => rgb(colors.palette[usize::from(index.0)]),
                    StyleColor::Rgb(color) => rgb(color),
                };
                line.push(
                    SeenCell {
                        text: text.clone(),
                        wide: source.raw_cell().unwrap().wide().unwrap() == CellWide::Wide,
                        fg,
                        bg,
                        bold: style.bold,
                        italic: style.italic,
                        strikethrough: style.strikethrough,
                        underline: kind.map(|kind| (kind, own)),
                        overline: style.overline,
                    }
                    .plain(),
                );
            }
            seen.push(line);
        }
        let shape = match cursor.visual_style {
            CursorStyle::Bar => Shape::Bar,
            CursorStyle::Underline => Shape::Underline,
            _ => Shape::Block,
        };
        let place = cursor.viewport.filter(|_| cursor.visible).map(|at| ([at.x, at.y], shape));
        Seen { cells: seen, cursor: place }
    }
}

const fn rgb(color: VtRgb) -> Rgb {
    [color.r, color.g, color.b]
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each one is an independent attribute")]
pub struct SeenCell {
    text: String,
    wide: bool,
    fg: Rgb,
    bg: Rgb,
    bold: bool,
    italic: bool,
    strikethrough: bool,
    underline: Option<(Underline, Rgb)>,
    overline: bool,
}

impl SeenCell {
    /// Without what nobody can see: the color of a letter that isn't there.
    fn plain(mut self) -> Self {
        if self.text.is_empty() {
            self.text.push(' ');
        }
        if self.text == " " && self.underline.is_none() && !self.strikethrough && !self.overline {
            (self.fg, self.bold, self.italic) = ([0; 3], false, false);
        }
        self
    }
}

/// A screen, whoever draws it.
pub struct Seen {
    pub cells: Vec<Vec<SeenCell>>,
    pub cursor: Option<([u16; 2], Shape)>,
}

impl Seen {
    /// What a frame of the server has to look like.
    pub fn of(frame: &Frame) -> Self {
        let cell = |row: usize, col: usize, cell: &sofya_wire::Cell| {
            let overline =
                frame.overlines[row].iter().any(|[from, to]| (*from..=*to).contains(&u16::try_from(col).unwrap()));
            SeenCell {
                text: cell.text.to_string(),
                wide: cell.look.wide,
                fg: cell.fg,
                bg: cell.bg.unwrap_or(frame.background),
                bold: cell.look.bold,
                italic: cell.look.italic,
                strikethrough: cell.look.strikethrough,
                underline: cell.underline,
                overline,
            }
            .plain()
        };
        let line = |(row, cells): (usize, &[sofya_wire::Cell])| {
            let mut line: Vec<_> = cells.iter().enumerate().map(|(col, one)| cell(row, col, one)).collect();
            // The second cell of a wide one has no look of its own.
            for col in 1..line.len() {
                if line[col - 1].wide {
                    line[col] = SeenCell { text: " ".into(), wide: false, ..line[col - 1].clone() }.plain();
                }
            }
            line
        };
        let shape = |shape| if shape == Shape::HollowBlock { Shape::Block } else { shape };
        let cursor = frame.cursor.map(|cursor| ([cursor.col, cursor.row], shape(cursor.shape)));
        Self { cells: frame.rows().enumerate().map(line).collect(), cursor }
    }

    /// Where the two aren't the same.
    pub fn compare(&self, wanted: &Self) -> Vec<String> {
        let mut found = vec![];
        if self.cursor != wanted.cursor {
            found.push(format!("the cursor is {:?}, and not {:?}", self.cursor, wanted.cursor));
        }
        if self.cells.len() != wanted.cells.len() {
            found.push(format!("{} rows, and not {}", self.cells.len(), wanted.cells.len()));
        }
        for (row, (seen, wanted)) in self.cells.iter().zip(&wanted.cells).enumerate() {
            for (col, (seen, wanted)) in seen.iter().zip(wanted).enumerate() {
                if seen != wanted {
                    found.push(format!("{row}:{col}: {seen:?}\n    and not {wanted:?}"));
                }
            }
        }
        found
    }
}

impl fmt::Display for Seen {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for row in &self.cells {
            let mut after_wide = false;
            let line: String = row
                .iter()
                .filter(|cell| !std::mem::replace(&mut after_wide, cell.wide))
                .map(|cell| cell.text.as_str())
                .collect();
            writeln!(out, "{}", line.trim_end())?;
        }
        Ok(())
    }
}
