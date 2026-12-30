//! From a frame to what changes the terminal's screen into it, in as few bytes as we know how: the link may be a phone's.
//!
//! What a program printed never gets there. A cell has a text and a look, and what's written is made of these: text without a
//! single control code, and sequences that are all in this file.

use std::{
    collections::HashMap,
    fmt::Write as _,
    hash::{DefaultHasher, Hash, Hasher},
    mem,
};

use compact_str::CompactString;
use sofya_wire::{Cell, Colors, Cursor, Frame, Rgb, Shape, Underline};

/// What the terminal can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Abilities {
    pub depth: Depth,
    /// Lines of other shapes, and in other colors.
    pub lines: bool,
    /// It counts what is drawn as one character as one (mode 2027), as we do.
    pub clusters: bool,
    /// It shows nothing of a frame before its end (mode 2026).
    pub whole_frames: bool,
}

/// How many colors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth {
    Sixteen,
    #[default]
    Palette,
    Full,
}

/// A color, in the way that the terminal has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Ink {
    #[default]
    Default,
    Index(u8),
    Full(Rgb),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(clippy::struct_excessive_bools, reason = "each one is an independent attribute")]
struct Pen {
    fg: Ink,
    bg: Ink,
    bold: bool,
    italic: bool,
    strikethrough: bool,
    overline: bool,
    inverse: bool,
    /// Its place in `LINES`, with a color if it's not that of the text.
    line: Option<(u8, Option<Ink>)>,
    /// The number of its link.
    link: Option<u32>,
}

const LINES: [Underline; 5] =
    [Underline::Single, Underline::Double, Underline::Curly, Underline::Dotted, Underline::Dashed];

/// What a cell of the terminal shows.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Spot {
    Text(CompactString, Pen),
    /// It goes on in the next cell, which is a `Rest`.
    Wide(CompactString, Pen),
    Rest,
}

impl Spot {
    fn blank() -> Self {
        Self::Text(CompactString::const_new(" "), Pen::default())
    }

    fn is_blank(&self) -> bool {
        matches!(self, Self::Text(text, pen) if text == " " && *pen == Pen::default())
    }
}

/// Of a character, in code points. A program may pile up as many as it wants.
const LONGEST: usize = 16;
/// Of a title and of an address.
const LONGEST_TITLE: usize = 200;
const LONGEST_ADDRESS: usize = 2000;
/// A smaller change is on the screen at once anyway, and to say where it begins and ends costs as much as itself.
const SMALL: usize = 100;

/// A link, and the cells that show it: from the first one on, row after row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Link {
    number: u32,
    address: String,
    start: [u16; 2],
    cells: u16,
}

/// How the cursor is in the terminal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// Nobody knows.
    Unknown,
    Hidden,
    /// And whether it blinks.
    Shown(Shape, bool),
}

pub struct Painter {
    pub abilities: Abilities,
    /// The terminal's own, which the server has from us.
    pub colors: Colors,
    size: [usize; 2],
    shown: Vec<Spot>,
    /// Where it writes next. None when that's not certain.
    at: Option<[usize; 2]>,
    /// None when nobody knows.
    pen: Option<Pen>,
    cursor: Look,
    /// The color that it was given.
    cursor_color: Option<Rgb>,
    title: Option<String>,
    link: Option<Link>,
    links: u32,
}

impl Painter {
    pub const fn new(abilities: Abilities, colors: Colors) -> Self {
        Self {
            abilities,
            colors,
            size: [0; 2],
            shown: vec![],
            at: None,
            pen: None,
            cursor: Look::Unknown,
            cursor_color: None,
            title: None,
            link: None,
            links: 0,
        }
    }

    /// Somebody else may have written there: all of it goes again.
    pub fn forget(&mut self) {
        self.shown.clear();
        (self.at, self.pen, self.cursor, self.title) = (None, None, Look::Unknown, None);
    }

    /// Has the terminal know that this is a link, so that it opens it as it does any other. True if that's news.
    pub fn show_link(&mut self, link: Option<&sofya_wire::Link>) -> bool {
        let link = link.filter(|link| is_safe(&link.address));
        let same = match (&self.link, link) {
            (None, None) => true,
            (Some(old), Some(new)) => (&old.address, old.start, old.cells) == (&new.address, new.start, new.cells),
            _ => false,
        };
        if !same {
            self.links += 1;
            self.link = link.map(|link| Link {
                number: self.links,
                address: link.address.clone(),
                start: link.start,
                cells: link.cells,
            });
        }
        !same
    }

    pub fn show_title(&mut self, title: &str, out: &mut Vec<u8>) {
        let title: String = title.chars().filter(|letter| is_shown(*letter)).take(LONGEST_TITLE).collect();
        if self.title.as_ref() != Some(&title) {
            write(out, format_args!("\x1b]2;{title}\x1b\\"));
            self.title = Some(title);
        }
    }

    /// Whether the cursor got a color of its own, which somebody has to take back.
    pub const fn has_colored_cursor(&self) -> bool {
        self.cursor_color.is_some()
    }

    /// What changes the screen into this frame, with something to say over it, and a mark in its corner. Nothing at all if it's
    /// there already.
    pub fn paint(&mut self, frame: &Frame, notice: Option<&str>, mark: Option<&str>) -> Vec<u8> {
        let size = [usize::from(frame.cols), frame.rows().len()];
        let mut out = vec![];
        if size[0] == 0 || size[1] == 0 {
            return out;
        }
        if self.size != size || self.shown.is_empty() {
            self.size = size;
            // What the terminal made of the old one when its size changed is its own business.
            self.shown = vec![Spot::blank(); size[0] * size[1]];
            out.extend_from_slice(b"\x1b[0m\x1b[H\x1b[2J");
            (self.at, self.pen) = (Some([0, 0]), Some(Pen::default()));
        }
        let mut wanted = self.look(frame);
        if let Some(notice) = notice {
            lay(&mut wanted, size, &fold(notice, size));
        }
        if let Some(mark) = mark.filter(|mark| mark.len() < size[0]) {
            write_over(&mut wanted[..size[0]], size[0] - mark.len(), mark);
        }
        self.scroll(&wanted, &mut out);
        for (row, line) in wanted.chunks(size[0]).enumerate() {
            self.draw_row(row, line, &mut out);
        }
        // An escape sequence that ends the link belongs to whatever comes next otherwise.
        if self.pen.is_some_and(|pen| pen.link.is_some()) {
            self.take_pen(Pen { link: None, ..self.pen.unwrap_or_default() }, &mut out);
        }
        if out.len() <= SMALL {
            self.place_cursor(frame, notice.is_some(), &mut out);
        } else if self.abilities.whole_frames {
            self.place_cursor(frame, notice.is_some(), &mut out);
            out.splice(..0, *b"\x1b[?2026h");
            out.extend_from_slice(b"\x1b[?2026l");
        } else {
            // Or it would be seen all over the screen.
            if self.cursor != Look::Hidden {
                out.splice(..0, *b"\x1b[?25l");
                self.cursor = Look::Hidden;
            }
            self.place_cursor(frame, notice.is_some(), &mut out);
        }
        out
    }

    /// How each cell of the frame looks in this terminal.
    fn look(&self, frame: &Frame) -> Vec<Spot> {
        let mut spots = Vec::with_capacity(frame.cells.len());
        let within = |span: [u16; 2], col: usize| (usize::from(span[0])..=usize::from(span[1])).contains(&col);
        for (row, cells) in frame.rows().enumerate() {
            let selected = frame.selected.get(row).copied().flatten();
            let overlines = frame.overlines.get(row).map_or_default(Vec::as_slice);
            let mut is_rest = false;
            for (col, cell) in cells.iter().enumerate() {
                if is_rest {
                    is_rest = false;
                    spots.push(Spot::Rest);
                    continue;
                }
                is_rest = cell.look.wide && col + 1 < cells.len();
                let mut pen = self.pen_of(cell, frame);
                pen.inverse ^= selected.is_some_and(|span| within(span, col));
                pen.overline = overlines.iter().any(|span| within(*span, col));
                pen.link = self.link.as_ref().filter(|link| link.has([col, row], cells.len())).map(|link| link.number);
                let text = clean(&cell.text);
                if text == " " && !is_rest {
                    pen = pen.of_a_blank();
                }
                spots.push(if is_rest { Spot::Wide(text, pen) } else { Spot::Text(text, pen) });
            }
        }
        spots
    }

    fn pen_of(&self, cell: &Cell, frame: &Frame) -> Pen {
        let Colors { foreground, background, .. } = self.colors;
        // A program may change the background of the whole terminal, and this one stays as it is.
        let behind = cell.bg.or_else(|| (frame.background != background).then_some(frame.background));
        // Nobody knows the terminal's own colors for sure, but it can always change one for the other.
        let inverse = behind == Some(foreground) || cell.fg == background && behind.is_some();
        let behind = behind.unwrap_or(background);
        let (fg, bg) = if inverse { (behind, cell.fg) } else { (cell.fg, behind) };
        Pen {
            fg: if fg == foreground { Ink::Default } else { self.ink(fg) },
            bg: if bg == background { Ink::Default } else { self.ink(bg) },
            bold: cell.look.bold,
            italic: cell.look.italic,
            strikethrough: cell.look.strikethrough,
            overline: false,
            inverse,
            line: cell.underline.map(|(line, color)| {
                if !self.abilities.lines {
                    return (0, None);
                }
                let place = LINES.iter().position(|one| *one == line).and_then(|place| u8::try_from(place).ok());
                (place.unwrap_or(0), (color != cell.fg).then(|| self.ink(color)))
            }),
            link: None,
        }
    }

    /// By its name if it's one of the 16, which every terminal has and takes the fewest bytes, or by the nearest that there is.
    fn ink(&self, color: Rgb) -> Ink {
        let place = |place: usize| u8::try_from(place).map_or(Ink::Default, Ink::Index);
        if let Some(named) = self.colors.palette.iter().position(|one| *one == color) {
            return place(named);
        }
        match self.abilities.depth {
            Depth::Full => Ink::Full(color),
            Depth::Palette => Ink::Index(nearest(color)),
            Depth::Sixteen => {
                let near = (0..16).min_by_key(|index| distance(self.colors.palette[*index], color));
                place(near.unwrap_or(0))
            }
        }
    }

    /// When rows only went up or down, as in any program that prints, the terminal moves them by itself.
    fn scroll(&mut self, wanted: &[Spot], out: &mut Vec<u8>) {
        let [cols, rows] = self.size;
        let number = |row: &[Spot]| {
            let mut hasher = DefaultHasher::new();
            row.hash(&mut hasher);
            hasher.finish()
        };
        let before: Vec<_> = self.shown.chunks(cols).map(number).collect();
        let after: Vec<_> = wanted.chunks(cols).map(number).collect();
        let differs = |row: &usize| before[*row] != after[*row];
        let (Some(top), Some(last)) = ((0..rows).find(differs), (0..rows).rfind(differs)) else { return };
        let end = last + 1;
        if end - top < 3 {
            return;
        }
        // How many bytes each row would take, more or less.
        let weight = |row: usize| wanted[row * cols..(row + 1) * cols].iter().filter(|spot| !spot.is_blank()).count();
        let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
        for (row, number) in before.iter().enumerate().take(end).skip(top) {
            places.entry(*number).or_default().push(row);
        }
        let mut gains: HashMap<isize, usize> = HashMap::new();
        for row in (top..end).filter(differs) {
            let weight = weight(row);
            // Blank rows, and those that are everywhere, tell nothing.
            for old in places.get(&after[row]).filter(|places| weight > 0 && places.len() <= 4).into_iter().flatten() {
                *gains.entry(old.cast_signed() - row.cast_signed()).or_default() += weight;
            }
        }
        // What was right where it was, and won't be any more, is a loss.
        let loss = |by: isize| {
            let stays = (top..end).filter(|row| !differs(row));
            let moves = |row: &usize| {
                let from = row.checked_add_signed(by).filter(|from| (top..end).contains(from));
                from.is_none_or(|from| before[from] != after[*row])
            };
            stays.filter(moves).map(weight).sum::<usize>()
        };
        let best = gains.into_iter().map(|(by, gain)| (gain.saturating_sub(loss(by)), by)).max();
        let Some((_, by)) = best.filter(|(gain, _)| *gain > 20) else { return };
        let count = by.unsigned_abs();
        self.take_pen(Pen::default(), out); // or the new rows would have its background
        let whole = top == 0 && end == rows;
        if !whole {
            write(out, format_args!("\x1b[{};{end}r", top + 1));
        }
        self.at = None;
        self.move_to([0, top], out);
        // Rows go away at the top, or come there. Every terminal knows these two, and not all of them the ones that scroll.
        let what = if by > 0 { 'M' } else { 'L' };
        write(out, format_args!("\x1b[{count}{what}"));
        if !whole {
            out.extend_from_slice(b"\x1b[r");
            self.at = None; // it goes to the corner, or not
        }
        let region = &mut self.shown[top * cols..end * cols];
        if by > 0 {
            region.rotate_left(count * cols);
            let start = region.len() - count * cols;
            region[start..].fill(Spot::blank());
        } else {
            region.rotate_right(count * cols);
            region[..count * cols].fill(Spot::blank());
        }
    }

    fn draw_row(&mut self, row: usize, wanted: &[Spot], out: &mut Vec<u8>) {
        let cols = wanted.len();
        let start = row * cols;
        // From where on there's nothing.
        let tail = wanted.iter().rposition(|spot| !spot.is_blank()).map_or(0, |last| last + 1);
        // Up to where the terminal may have something else than what we think.
        let mut unsure = 0;
        for col in 0..cols {
            if self.shown[start + col] == wanted[col] && col >= unsure {
                continue;
            }
            let left = || (col..cols).filter(|col| self.shown[start + col] != wanted[*col]).count();
            if col >= tail && (unsure > col || left() > 3) {
                self.move_to([col, row], out);
                self.take_pen(Pen::default(), out);
                out.extend_from_slice(b"\x1b[K");
                self.shown[start + col..start + cols].fill(Spot::blank());
                return;
            }
            let (text, pen, width) = match &wanted[col] {
                Spot::Text(text, pen) => (text, *pen, 1),
                Spot::Wide(text, pen) => (text, *pen, 2),
                // Written with the one before, or what was there broke it: then it's written again.
                Spot::Rest => {
                    if self.shown[start + col] == Spot::Rest {
                        continue;
                    }
                    let Some(Spot::Wide(text, pen)) = col.checked_sub(1).map(|before| &wanted[before]) else {
                        continue;
                    };
                    let (text, pen) = (text.clone(), *pen);
                    unsure = self.write([col - 1, row], &text, pen, 2, out).max(unsure);
                    self.shown[start + col] = Spot::Rest;
                    continue;
                }
            };
            unsure = self.write([col, row], text, pen, width, out).max(unsure);
            self.shown[start + col] = wanted[col].clone();
            if width == 2 {
                self.shown[start + col + 1] = Spot::Rest;
            }
        }
    }

    /// Writes one, and says up to which column it may have changed others: terminals don't agree on how wide some are.
    fn write(&mut self, at: [usize; 2], text: &str, pen: Pen, width: usize, out: &mut Vec<u8>) -> usize {
        let [cols, _] = self.size;
        let end = at[0] + width;
        self.move_to(at, out);
        self.take_pen(pen, out);
        let trust = trust(text, width);
        if trust != Trust::Sure && width == 2 {
            out.extend_from_slice(b"  "); // if it takes one there, the other isn't what was there before
            if end < cols {
                out.extend_from_slice(b"\x08\x08");
            } else {
                self.at = None; // at the edge the cursor stays on the last one, and a step back is another in each terminal
                self.move_to(at, out);
            }
        }
        // With no wrap, Ghostty puts what goes on top of a letter in the last column, if the cursor came to rest there after it.
        let is_near = end + 1 >= cols && text.chars().nth(1).is_some();
        if is_near && (trust == Trust::Unsure || self.abilities.clusters) {
            write(out, format_args!("\x1b[?7h{text}\x1b[?7l"));
        } else {
            out.extend_from_slice(text.as_bytes());
        }
        // At the edge the cursor stays on the last one, in its own way in each terminal.
        self.at = (trust == Trust::Sure && end < cols).then_some([end, at[1]]);
        match trust {
            Trust::Sure => 0,
            Trust::Cluster if !self.abilities.clusters => cols,
            Trust::Cluster | Trust::Unsure => end + 1,
        }
    }

    fn move_to(&mut self, to: [usize; 2], out: &mut Vec<u8>) {
        let from = self.at.replace(to);
        let [col, row] = to;
        match from {
            Some(from) if from == to => {}
            Some([from, same]) if same == row && col > 0 => {
                let (code, count) = if col > from { ('C', col - from) } else { ('D', from - col) };
                match count {
                    1..=3 if code == 'D' => out.extend(std::iter::repeat_n(8, count)),
                    1 => write(out, format_args!("\x1b[{code}")),
                    _ => write(out, format_args!("\x1b[{count}{code}")),
                }
            }
            Some([_, same]) if same == row => out.push(b'\r'),
            Some([_, above]) if col == 0 && above + 1 == row => out.extend_from_slice(b"\r\n"),
            _ => match [col + 1, row + 1] {
                [1, 1] => out.extend_from_slice(b"\x1b[H"),
                [1, row] => write(out, format_args!("\x1b[{row}H")),
                [col, row] => write(out, format_args!("\x1b[{row};{col}H")),
            },
        }
    }

    fn take_pen(&mut self, new: Pen, out: &mut Vec<u8>) {
        let old = self.pen.replace(new);
        if old == Some(new) {
            return;
        }
        let known = old.unwrap_or_default();
        if known.link != new.link || old.is_none() {
            let address = self.link.as_ref().filter(|link| new.link == Some(link.number));
            match address {
                Some(Link { number, address, .. }) => {
                    write(out, format_args!("\x1b]8;id=sofya{number};{address}\x1b\\"));
                }
                None => out.extend_from_slice(b"\x1b]8;;\x1b\\"),
            }
        }
        // From nothing, or from what it was: whichever is shorter.
        let (mut whole, mut change) = (String::from("0"), String::new());
        new.say(&Pen::default(), &mut whole);
        new.say(&known, &mut change);
        if old.is_none() || whole.len() < change.len() {
            write(out, format_args!("\x1b[{}m", if whole == "0" { "" } else { &whole }));
        } else if !change.is_empty() {
            write(out, format_args!("\x1b[{}m", &change[1..]));
        }
    }

    /// Where the frame has it, or where text goes though it doesn't show: a phone's keyboard may look there.
    fn place_cursor(&mut self, frame: &Frame, hides: bool, out: &mut Vec<u8>) {
        let cursor = frame.cursor.filter(|_| !hides);
        let cell = |[col, row]: [u16; 2]| [usize::from(col), usize::from(row)];
        let place = cursor.map(|cursor| [cursor.col, cursor.row]).or(frame.caret).map(cell);
        if let Some(place) = place.filter(|place| place[0] < self.size[0] && place[1] < self.size[1]) {
            self.move_to(place, out);
        }
        let look = cursor.map_or(Look::Hidden, |Cursor { shape, blinking, .. }| Look::Shown(shape, blinking));
        let before = mem::replace(&mut self.cursor, look);
        let Some(Cursor { shape, blinking, color, .. }) = cursor else {
            if before != Look::Hidden {
                out.extend_from_slice(b"\x1b[?25l");
            }
            return;
        };
        if before != look {
            // What nobody asked for is what its user has.
            let number = match (shape, blinking) {
                (Shape::Block, true) => 0,
                (Shape::Block | Shape::HollowBlock, _) => 2,
                (Shape::Underline, true) => 3,
                (Shape::Underline, false) => 4,
                (Shape::Bar, true) => 5,
                (Shape::Bar, false) => 6,
            };
            write(out, format_args!("\x1b[{number} q"));
        }
        let color = (color != self.colors.cursor).then_some(color);
        if color != self.cursor_color {
            match color {
                Some([r, g, b]) => write(out, format_args!("\x1b]12;rgb:{r:02x}/{g:02x}/{b:02x}\x1b\\")),
                None => out.extend_from_slice(b"\x1b]112\x1b\\"),
            }
            self.cursor_color = color;
        }
        if !matches!(before, Look::Shown(..)) {
            out.extend_from_slice(b"\x1b[?25h");
        }
    }
}

impl Pen {
    /// What shows of it where there's no letter.
    const fn of_a_blank(self) -> Self {
        let has_lines = self.line.is_some() || self.strikethrough || self.overline;
        let seen = if has_lines { self } else { Self { bold: false, italic: false, ..self } };
        match (has_lines, self.inverse) {
            (true, _) => seen,
            (_, true) => Self { bg: Ink::Default, ..seen },
            (_, false) => Self { fg: Ink::Default, ..seen },
        }
    }

    /// The parameters that change `from` into this, each after a semicolon.
    fn say(self, from: &Self, out: &mut String) {
        for (new, old, on, off) in [
            (self.bold, from.bold, 1, 22),
            (self.italic, from.italic, 3, 23),
            (self.inverse, from.inverse, 7, 27),
            (self.strikethrough, from.strikethrough, 9, 29),
            (self.overline, from.overline, 53, 55),
        ] {
            if new != old {
                push(out, format_args!(";{}", if new { on } else { off }));
            }
        }
        if self.line != from.line {
            match self.line {
                None => out.push_str(";24"),
                Some((0, _)) => out.push_str(";4"),
                Some((line, _)) => push(out, format_args!(";4:{}", line + 1)),
            }
            let color = |pen: &Self| pen.line.and_then(|(_, color)| color);
            if color(&self) != color(from) {
                match color(&self) {
                    None | Some(Ink::Default) => out.push_str(";59"),
                    Some(Ink::Index(index)) => push(out, format_args!(";58:5:{index}")),
                    Some(Ink::Full([r, g, b])) => push(out, format_args!(";58:2::{r}:{g}:{b}")),
                }
            }
        }
        for (new, old, base) in [(self.fg, from.fg, 30), (self.bg, from.bg, 40)] {
            if new != old {
                match new {
                    Ink::Default => push(out, format_args!(";{}", base + 9)),
                    Ink::Index(index @ 0..8) => push(out, format_args!(";{}", base + index)),
                    Ink::Index(index @ 8..16) => push(out, format_args!(";{}", base + 60 + index - 8)),
                    Ink::Index(index) => push(out, format_args!(";{};5;{index}", base + 8)),
                    Ink::Full([r, g, b]) => push(out, format_args!(";{};2;{r};{g};{b}", base + 8)),
                }
            }
        }
    }
}

impl Link {
    fn has(&self, [col, row]: [usize; 2], cols: usize) -> bool {
        let start = usize::from(self.start[1]) * cols + usize::from(self.start[0]);
        (start..start + usize::from(self.cells)).contains(&(row * cols + col))
    }
}

/// None of this fails: it's memory.
fn write(out: &mut Vec<u8>, what: std::fmt::Arguments<'_>) {
    let _ = std::io::Write::write_fmt(out, what);
}

fn push(out: &mut String, what: std::fmt::Arguments<'_>) {
    let _ = out.write_fmt(what); // the same
}

/// Whether it's drawn. What isn't may be an order to the terminal, as all the control codes are, or turn the text around
/// what is.
const fn is_shown(letter: char) -> bool {
    !letter.is_control()
        && !matches!(letter, '\u{ad}' | '\u{61c}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// Whether it only joins the character before it.
const fn is_joined(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}' | '\u{200c}' | '\u{200d}' | '\u{20d0}'..='\u{20f0}' | '\u{fe00}'..='\u{fe0f}'
        | '\u{e0000}'..='\u{e0fff}')
}

/// The text of a cell, which is one character for whoever reads it. A space if nothing of it shows.
fn clean(text: &str) -> CompactString {
    let mut letters = text.chars();
    if let (Some(letter @ ' '..='~'), None) = (letters.next(), letters.next()) {
        let mut buffer = [0; 4];
        return CompactString::new(letter.encode_utf8(&mut buffer));
    }
    let clean: CompactString = text.chars().filter(|letter| is_shown(*letter)).take(LONGEST).collect();
    if clean.chars().next().is_none_or(is_joined) { CompactString::const_new(" ") } else { clean }
}

/// Whether the terminal makes of an address something to open. Those of other kinds may have an app do anything.
fn is_safe(address: &str) -> bool {
    let is_known = ["http://", "https://", "mailto:"]
        .iter()
        .any(|kind| address.get(..kind.len()).is_some_and(|start| start.eq_ignore_ascii_case(kind)));
    is_known && address.len() <= LONGEST_ADDRESS && address.bytes().all(|byte| byte.is_ascii_graphic())
}

/// Whether a terminal takes as many cells for it as we do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trust {
    Sure,
    /// One more, or one less.
    Unsure,
    /// Made of several characters, and some terminals show each by itself.
    Cluster,
}

fn trust(text: &str, width: usize) -> Trust {
    let mut letters = text.chars();
    let (first, second) = (letters.next().unwrap_or(' '), letters.next());
    if second.is_some() {
        let is_accent = text.chars().skip(1).all(|letter| matches!(letter, '\u{300}'..='\u{36f}'));
        return if is_accent && width == 1 { Trust::Unsure } else { Trust::Cluster };
    }
    let is_sure = match width {
        1 => is_plain(first),
        _ => matches!(first, '\u{3041}'..='\u{33ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
            | '\u{ac00}'..='\u{d7a3}' | '\u{ff01}'..='\u{ff60}'),
    };
    if is_sure { Trust::Sure } else { Trust::Unsure }
}

/// In lines that fit there. The last says how many don't.
fn fold(text: &str, [cols, rows]: [usize; 2]) -> Vec<String> {
    let width = cols.saturating_sub(2).clamp(1, 60);
    let mut lines: Vec<String> = vec![];
    for line in text.lines() {
        let mut folded = String::new();
        for word in line.split_whitespace() {
            let word: String =
                word.chars().map(|letter| if is_plain(letter) { letter } else { '?' }).take(width).collect();
            if !folded.is_empty() && folded.chars().count() + 1 + word.chars().count() > width {
                lines.push(mem::take(&mut folded));
            }
            if !folded.is_empty() {
                folded.push(' ');
            }
            folded.push_str(&word);
        }
        lines.push(folded);
    }
    if lines.len() > rows && rows > 1 {
        let left = lines.len() - rows + 1;
        lines.truncate(rows - 1);
        lines.push(format!("{left} more").chars().take(width).collect());
    }
    lines
}

/// Puts these over the middle of the screen.
fn lay(spots: &mut [Spot], [cols, rows]: [usize; 2], lines: &[String]) {
    let width = |line: &String| line.chars().count();
    let widest = (lines.iter().map(width).max().unwrap_or(0) + 2).min(cols);
    let top = rows.saturating_sub(lines.len()) / 2;
    let left = (cols - widest) / 2;
    for (row, line) in spots.chunks_mut(cols).skip(top).zip(lines) {
        let line: String = format!(" {line:<0$}", widest - 1).chars().take(widest).collect();
        write_over(row, left, &line);
    }
}

/// Writes this in a row, in the colors of the terminal but the other way around.
fn write_over(row: &mut [Spot], from: usize, text: &str) {
    let pen = Pen { inverse: true, ..Pen::default() };
    for (col, letter) in (from..row.len()).zip(text.chars()) {
        // Half of a wide one is nothing.
        if row[col] == Spot::Rest {
            row[col - 1] = Spot::blank();
        }
        if matches!(row[col], Spot::Wide(..)) {
            row[col + 1] = Spot::blank();
        }
        let mut buffer = [0; 4];
        row[col] = Spot::Text(CompactString::new(letter.encode_utf8(&mut buffer)), pen);
    }
}

/// Whether every terminal shows it in one cell.
const fn is_plain(letter: char) -> bool {
    matches!(letter, ' '..='~' | '\u{a1}'..='\u{ac}' | '\u{ae}'..='\u{2ff}' | '\u{370}'..='\u{4ff}' | '\u{1e00}'..='\u{1eff}'
        | '\u{2010}'..='\u{2027}' | '\u{2500}'..='\u{259f}')
}

fn distance(one: Rgb, other: Rgb) -> u32 {
    one.iter().zip(other).map(|(one, other)| u32::from(one.abs_diff(other)).pow(2)).sum()
}

/// Of the 240 that all terminals with 256 have in the same places: a cube of colors, and greys.
fn nearest(color: Rgb) -> u8 {
    const STEPS: [u8; 6] = [0, 95, 135, 175, 215, 255];
    let cube = color.map(|part| (0..6).min_by_key(|step| STEPS[usize::from(*step)].abs_diff(part)).unwrap_or(0));
    let in_cube = cube.map(|step| STEPS[usize::from(step)]);
    let level = color.iter().map(|part| u16::from(*part)).sum::<u16>() / 3;
    let grey = u8::try_from((level.saturating_sub(3) / 10).min(23)).unwrap_or(23);
    let in_greys = [8 + 10 * grey; 3];
    if distance(in_greys, color) < distance(in_cube, color) {
        232 + grey
    } else {
        16 + 36 * cube[0] + 6 * cube[1] + cube[2]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_said_fits_in_any_terminal() {
        assert_eq!(fold("sessão 日本 a\n\nb", [80, 24]), ["sessão ?? a", "", "b"]);
        assert_eq!(fold("one two three", [9, 24]), ["one two", "three"]);
        assert_eq!(fold("longer than it", [6, 24]), ["long", "than", "it"]);
        assert_eq!(fold("a\nb\nc\nd", [80, 3]), ["a", "b", "2 more"]);
        assert_eq!(fold("a\nb", [1, 1]).len(), 2, "and there's no room to say so");
        for size in [[1, 1], [2, 1], [3, 2], [80, 24]] {
            let mut spots = vec![Spot::blank(); size[0] * size[1]];
            lay(&mut spots, size, &fold("some words\nof it", size));
            assert_eq!(spots.len(), size[0] * size[1]);
        }
    }

    /// The server lets none of this through, and this program doesn't count on it.
    #[test]
    fn nothing_that_a_terminal_obeys_is_written_as_text() {
        const ORDER: &str = "a\x1b]0;b\x07\u{9b}2J\u{202e}c";
        let cell = |text: &str| Cell { text: text.into(), ..Cell::default() };
        let frame = Frame { cols: 2, cells: vec![cell(ORDER), cell("\x1b")], ..Frame::default() };
        let mut painter = Painter::new(Abilities::default(), super::super::terminal::COLORS);
        let mut out = painter.paint(&frame, Some(ORDER), None);
        painter.show_title(ORDER, &mut out);
        let link = |address: &str| sofya_wire::Link { address: address.into(), start: [0, 0], cells: 1 };
        for address in ["http://a\x1b\\\x1b]0;b", "http://a b", "file:///etc/passwd", "javascript:a"] {
            assert!(!painter.show_link(Some(&link(address))), "{address}");
        }
        assert!(painter.show_link(Some(&link("https://a/?b=c;d"))));
        let out = String::from_utf8(out).unwrap();
        assert!(out.ends_with("\x1b]2;a]0;b2Jc\x1b\\"), "{}", out.escape_debug());
        for never in ["\x1b]0;", "\x07", "\u{9b}", "\u{202e}"] {
            assert!(!out.contains(never), "{}", out.escape_debug());
        }
    }

    #[test]
    fn words_over_half_of_a_wide_letter_take_all_of_it() {
        let wide = || Spot::Wide("日".into(), Pen::default());
        let mut row = vec![wide(), Spot::Rest, wide(), Spot::Rest];
        write_over(&mut row, 1, "ab");
        assert!(row[0].is_blank() && row[3].is_blank(), "{row:?}");
    }
}
