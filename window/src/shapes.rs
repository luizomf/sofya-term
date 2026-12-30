//! Characters that are shapes and not letters: lines, blocks, dots and the arrows of a prompt.
//! They have to meet the next cell, which a font can't promise, so they are drawn to the pixel.
//!
//! The rules for lines, dashes and arrows are translated from Ghostty 1.4.0's `font/sprite/draw`.
//! Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors; MIT, in licenses/ghostty.txt.

use std::f64::consts::{FRAC_1_SQRT_2, PI, SQRT_2};

use sofya_wire::Underline;

use crate::font::Canvas;

/// U+2500 to U+257F, 16 a row: the arm that goes up, right, down and left, each one light,
/// heavy, double or absent. The blank ones are dashes, arcs and diagonals.
const BOXES: [&[u8; 79]; 8] = [
    b".l.l .h.h l.l. h.h.                                         .ll. .hl. .lh. .hh.",
    b"..ll ..lh ..hl ..hh ll.. lh.. hl.. hh.. l..l l..h h..l h..h lll. lhl. hll. llh.",
    b"hlh. hhl. lhh. hhh. l.ll l.lh h.ll l.hl h.hl h.lh l.hh h.hh .lll .llh .hll .hlh",
    b".lhl .lhh .hhl .hhh ll.l ll.h lh.l lh.h hl.l hl.h hh.l hh.h llll lllh lhll lhlh",
    b"hlll llhl hlhl hllh hhll llhh lhhl hhlh lhhh hlhh hhhl hhhh                    ",
    b".d.d d.d. .dl. .ld. .dd. ..ld ..dl ..dd ld.. dl.. dd.. l..d d..l d..d ldl. dld.",
    b"ddd. l.ld d.dl d.dd .dld .ldl .ddd ld.d dl.l dd.d ldld dldl dddd               ",
    b"                    ...l l... .l.. ..l. ...h h... .h.. ..h. .h.l l.h. .l.h h.l.",
];

/// The pixels of `text` in a cell of `size`, with lines `line` thick. None if it's not one of these.
pub fn draw(text: &str, size: [u16; 2], line: u16) -> Option<Vec<u8>> {
    let mut characters = text.chars();
    let (character, None) = (characters.next()?, characters.next()) else { return None };
    let (shape, code): (fn(&Pen, u16), u16) = match u32::from(character) {
        code @ 0x2500..=0x257f => (Pen::box_drawing, low(code)),
        code @ 0x2580..=0x259f => (Pen::block, low(code) - 0x80),
        code @ 0x2800..=0x28ff => (Pen::braille, low(code)),
        code @ 0x25e2..=0x25e5 => (Pen::corner, low(code) - 0xe2),
        code @ (0xe0b0..=0xe0bf | 0xe0d2 | 0xe0d4) => (Pen::powerline, low(code)),
        code @ 0x1fb00..=0x1fb3b => (Pen::sextant, low(code)),
        _ => return None,
    };
    let pen = Pen { canvas: Canvas::upside_down(size), size, line };
    shape(&pen, code);
    Some(pen.canvas.pixels())
}

/// Lines under the text that are more than a rectangle. They may go below the cell, by a quarter
/// of its height at most: that's how tall the image is.
pub fn underline(kind: Underline, size: [u16; 2], [top, line]: [u16; 2]) -> ([u16; 2], Vec<u8>) {
    let tall = [size[0], size[1] + size[1] / 4];
    let canvas = Canvas::upside_down(tall);
    let [width, height] = tall.map(f64::from);
    let thickness = f64::from(line);
    let fill = |x: [u16; 2], top: u16| canvas.fill(x.map(f64::from), [top, top + line].map(f64::from), 1.0);
    match kind {
        Underline::Single => fill([0, size[0]], top.min(tall[1].saturating_sub(line))),
        Underline::Double => {
            let top = top.min(tall[1].saturating_sub(2 * line));
            fill([0, size[0]], top.saturating_sub(line));
            fill([0, size[0]], top + line);
        }
        Underline::Dashed => {
            let dash = size[0] / 3 + 1;
            fill([0, dash], top.min(tall[1].saturating_sub(line)));
            fill([2 * dash, size[0]], top.min(tall[1].saturating_sub(line)));
        }
        Underline::Dotted => {
            let radius = FRAC_1_SQRT_2 * thickness;
            let y = (f64::from(top) + thickness / 2.0).min(height - radius.ceil());
            let most = (width / (3.0 * radius)).floor().min((width / 2.0f64.mul_add(radius, 1.0)).floor());
            let count = (width / (4.0 * radius)).ceil().min(most).max(1.0);
            for dot in (0..size[0]).map(f64::from).take_while(|dot| *dot < count) {
                canvas.dot([(dot + 0.5) * width / count, y], radius);
            }
        }
        Underline::Curly => {
            // One wave a cell, with its crest in the middle.
            let tallness = width / PI;
            let top = f64::from(top).min(height - tallness - thickness);
            let bottom = top + tallness;
            let [near, middle] = [0.2 * width, width / 2.0];
            canvas.start([0.0, bottom]);
            canvas.curve([near, bottom], [middle - near, top], [middle, top]);
            canvas.curve([middle + near, top], [width - near, bottom], [width, bottom]);
            canvas.stroke(thickness);
        }
    }
    (tall, canvas.pixels())
}

#[expect(clippy::cast_possible_truncation, reason = "the lowest byte is the part that matters")]
const fn low(code: u32) -> u16 {
    code as u16 & 0xff
}

struct Pen {
    canvas: Canvas,
    size: [u16; 2],
    line: u16,
}

/// Where a line that crosses the cell starts and ends across its thickness.
type Band = [u16; 2];

/// A line `thickness` wide in the middle of `length`.
const fn middle(length: u16, thickness: u16) -> Band {
    let start = length.saturating_sub(thickness) / 2;
    [start, start + thickness]
}

impl Pen {
    fn far(&self) -> [f64; 2] {
        self.size.map(f64::from)
    }

    /// The bands of a light line, a heavy one and a double one, in a cell of `length`.
    const fn bands(&self, length: u16) -> [Band; 3] {
        let light = middle(length, self.line);
        let double = [light[0].saturating_sub(self.line), light[1] + self.line];
        [light, middle(length, 2 * self.line), double]
    }

    fn box_drawing(&self, code: u16) {
        match code {
            0x04..=0x07 => self.dashes(code, 3, self.line.max(4)),
            0x08..=0x0b => self.dashes(code, 4, self.line.max(4)),
            0x4c | 0x4d => self.dashes(code, 2, self.line),
            0x4e | 0x4f => self.dashes(code, 2, 2 * self.line),
            0x6d => self.arc(1.0, 1.0),
            0x6e => self.arc(-1.0, 1.0),
            0x6f => self.arc(-1.0, -1.0),
            0x70 => self.arc(1.0, -1.0),
            0x71 => self.diagonal(false),
            0x72 => self.diagonal(true),
            0x73 => {
                self.diagonal(false);
                self.diagonal(true);
            }
            _ => {
                let at = usize::from(code % 16) * 5;
                let [up, right, down, left] = [0, 1, 2, 3].map(|arm| BOXES[usize::from(code / 16)][at + arm]);
                self.arm(true, false, [up, down], [left, right]);
                self.arm(true, true, [down, up], [left, right]);
                self.arm(false, false, [left, right], [up, down]);
                self.arm(false, true, [right, left], [up, down]);
            }
        }
    }

    /// One arm, from the edge of the cell to the middle. How far it goes there depends on the
    /// opposite arm and on the two at its sides, so that they join without a gap or a bump.
    fn arm(&self, vertical: bool, from_end: bool, [this, opposite]: [u8; 2], sides: [u8; 2]) {
        let [width, height] = self.size;
        let (along, across) = if vertical { (height, width) } else { (width, height) };
        let [light, heavy, double] = self.bands(along);
        let far = usize::from(!from_end);
        let end = if sides.contains(&b'h') {
            heavy[far]
        } else if sides[0] != sides[1] || this == opposite {
            if sides.contains(&b'd') { double[far] } else { light[far] }
        } else if sides[0] == b'.' {
            light[far]
        } else {
            light[1 - far]
        };
        let fill = |band: Band, end: u16| {
            let span = if from_end { [end, along] } else { [0, end] };
            let [x, y] = if vertical { [band, span] } else { [span, band] };
            self.fill(x, y);
        };
        let [single, thick, pair] = self.bands(across);
        match this {
            b'l' => fill(single, end),
            b'h' => fill(thick, end),
            b'd' => {
                let until = |side: u8| if side == b'd' { light[1 - far] } else { end };
                fill([pair[0], single[0]], until(sides[0]));
                fill([single[1], pair[1]], until(sides[1]));
            }
            _ => {}
        }
    }

    fn fill(&self, x: [u16; 2], y: [u16; 2]) {
        self.canvas.fill(x.map(f64::from), y.map(f64::from), 1.0);
    }

    /// Odd codes are heavy; of each four, the last two are vertical.
    fn dashes(&self, code: u16, count: u16, gap: u16) {
        let thickness = if code % 2 == 1 { 2 * self.line } else { self.line };
        let vertical = code % 4 >= 2;
        let [width, height] = self.size;
        let (along, across) = if vertical { (height, width) } else { (width, height) };
        let band = middle(across, thickness);
        let gap = gap.min(along / (2 * count)).max(1);
        let ink = along.saturating_sub(count * gap);
        // Side by side, the halves of a gap at both ends make a whole one. Vertical lines have it
        // at the bottom, to join what's above.
        let mut start = if vertical { 0 } else { gap / 2 };
        for dash in 0..count {
            let end = start + ink / count + u16::from(dash < ink % count);
            let [x, y] = if vertical { [band, [start, end]] } else { [[start, end], band] };
            self.fill(x, y);
            start = end + gap;
        }
    }

    /// A rounded corner that opens to the right or the left, and down or up.
    fn arc(&self, right: f64, down: f64) {
        let [width, height] = self.far();
        let line = f64::from(self.line);
        let [x, y] = self.size.map(|length| f64::from(middle(length, self.line)[0]) + line / 2.0);
        let radius = width.min(height) / 2.0;
        let near = radius / 4.0;
        self.canvas.start([x, if down > 0.0 { height } else { 0.0 }]);
        self.canvas.line([x, down.mul_add(radius, y)]);
        self.canvas.curve([x, down.mul_add(near, y)], [right.mul_add(near, x), y], [right.mul_add(radius, x), y]);
        self.canvas.line([if right > 0.0 { width } else { 0.0 }, y]);
        self.canvas.stroke(line);
    }

    fn diagonal(&self, falling: bool) {
        let [width, height] = self.far();
        // A little past the corners, at the same angle.
        let [x, y] = [0.5 * (width / height).min(1.0), 0.5 * (height / width).min(1.0)];
        let [left, right] = if falling { [-y, height + y] } else { [height + y, -y] };
        self.canvas.start([-x, left]);
        self.canvas.line([width + x, right]);
        self.canvas.stroke(self.line.into());
    }

    fn polygon(&self, corners: &[[f64; 2]]) {
        self.canvas.start(corners[0]);
        for corner in &corners[1..] {
            self.canvas.line(*corner);
        }
        self.canvas.fill_path();
    }

    /// Half of the cell, cut from corner to corner: lower right, lower left, upper left, upper right.
    fn corner(&self, which: u16) {
        let [width, height] = self.far();
        let corners = [[width, height], [0.0, height], [0.0, 0.0], [width, 0.0]];
        let at = |step: u16| corners[usize::from((which + step) % 4)];
        self.polygon(&[at(3), at(0), at(1)]);
    }

    fn powerline(&self, code: u16) {
        let [width, height] = self.far();
        let line = f64::from(self.line);
        // Those that point left are the others in a mirror.
        let mirrored = matches!(code, 0xb2 | 0xb3 | 0xb6 | 0xb7 | 0xd4);
        let x = |x: f64| if mirrored { width - x } else { x };
        match code {
            0xb0 | 0xb2 => self.polygon(&[[x(0.0), 0.0], [x(width), height / 2.0], [x(0.0), height]]),
            0xb1 | 0xb3 => {
                self.canvas.start([x(0.0), 0.0]);
                self.canvas.line([x(width), height / 2.0]);
                self.canvas.line([x(0.0), height]);
                self.canvas.stroke(line);
            }
            0xb4..=0xb7 => {
                let filled = matches!(code, 0xb4 | 0xb6);
                let inset = if filled { 0.0 } else { line / 2.0 };
                let radius = width.min(height / 2.0) - inset;
                // What makes a curve pass for an arc of a circle.
                let near = radius * (SQRT_2 - 1.0) * 4.0 / 3.0;
                let bottom = height - inset;
                self.canvas.start([x(0.0), inset]);
                let side = inset + radius;
                self.canvas.curve([x(near), inset], [x(radius), side - near], [x(radius), side]);
                self.canvas.line([x(radius), bottom - radius]);
                self.canvas.curve([x(radius), bottom - radius + near], [x(near), bottom], [x(0.0), bottom]);
                if filled { self.canvas.fill_path() } else { self.canvas.stroke(line) }
            }
            0xb8 => self.corner(1),
            0xba => self.corner(0),
            0xbc => self.corner(2),
            0xbe => self.corner(3),
            0xb9 | 0xbf => self.diagonal(true),
            0xbb | 0xbd => self.diagonal(false),
            _ => {
                for (edge, middle) in [(0.0, height / 2.0 - line / 2.0), (height, height / 2.0 + line / 2.0)] {
                    self.polygon(&[[x(0.0), edge], [x(width), edge], [x(width / 2.0), middle], [x(0.0), middle]]);
                }
            }
        }
    }

    /// A rectangle in fractions of the cell, `of` how many.
    fn part(&self, x: [u16; 2], y: [u16; 2], of: [u16; 2], shade: f64) {
        let edge = |part: u16, of: u16, length: u16| f64::from((part * length + of / 2) / of);
        self.canvas.fill(x.map(|x| edge(x, of[0], self.size[0])), y.map(|y| edge(y, of[1], self.size[1])), shade);
    }

    fn block(&self, code: u16) {
        const ALL: [u16; 2] = [0, 8];
        let fill = |x, y| self.part(x, y, [8, 8], 1.0);
        match code {
            0x00 => fill(ALL, [0, 4]),
            0x01..=0x08 => fill(ALL, [8 - code, 8]),
            0x09..=0x0f => fill([0, 16 - code], ALL),
            0x10 => fill([4, 8], ALL),
            0x11..=0x13 => self.part(ALL, ALL, [8, 8], f64::from(code - 0x10) / 4.0),
            0x14 => fill(ALL, [0, 1]),
            0x15 => fill([7, 8], ALL),
            _ => {
                // U+2596 on: which quarters are full, from the lowest bit: upper left, upper right,
                // lower left, lower right.
                const QUARTERS: [u16; 10] =
                    [0b0100, 0b1000, 0b0001, 0b1101, 0b1001, 0b0111, 0b1011, 0b0010, 0b0110, 0b1110];
                self.mosaic(QUARTERS[usize::from(code) - 0x16], 2);
            }
        }
    }

    fn sextant(&self, code: u16) {
        // All the ways to fill six parts, but for the four that are blocks already.
        let parts = code + 1;
        let parts = parts + u16::from(parts >= 0b01_0101);
        self.mosaic(parts + u16::from(parts >= 0b10_1010), 3);
    }

    /// Two columns of `rows` parts, one bit each, left to right and then down.
    fn mosaic(&self, parts: u16, rows: u16) {
        for part in (0..2 * rows).filter(|part| parts >> part & 1 == 1) {
            let (column, row) = (part % 2, part / 2);
            self.part([column, column + 1], [row, row + 1], [2, rows], 1.0);
        }
    }

    fn braille(&self, dots: u16) {
        // The order of the bits: down the left column, down the right one, then the last row.
        const PLACES: [[u16; 2]; 8] = [[0, 0], [0, 1], [0, 2], [1, 0], [1, 1], [1, 2], [0, 3], [1, 3]];
        let [width, height] = self.size;
        let side = (width / 4).min(height / 8).max(1);
        for (_, [column, row]) in PLACES.into_iter().enumerate().filter(|(bit, _)| dots >> bit & 1 == 1) {
            let left = (2 * column + 1) * width / 4 - side / 2;
            let top = (2 * row + 1) * height / 8 - side / 2;
            self.fill([left, left + side], [top, top + side]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::{Design, Metrics};

    /// What `text` looks like in a cell of `size`, with lines one pixel thick.
    fn picture(text: &str, size: [u16; 2]) -> Vec<String> {
        let pixels = draw(text, size, 1).expect("a shape");
        let ink: Vec<char> = pixels.iter().map(|ink| if *ink == 255 { '#' } else { '.' }).collect();
        ink.chunks(size[0].into()).map(|row| row.iter().collect()).collect()
    }

    /// A font may say that a line is thicker than its letters are tall.
    #[test]
    fn a_line_as_thick_as_a_font_says_fits_its_cell() {
        for (height, thickness) in [(20.0, 1e9), (20.0, 15.0), (1.0, 1e9), (1.0, 1.0)] {
            let metrics = Metrics::new(Design {
                advance: height / 2.0,
                ascent: height,
                descent: 0.0,
                gap: 0.0,
                cap_height: height,
                underline: [-1.0, thickness],
                strikethrough: [1.0, thickness],
            });
            for kind in [Underline::Single, Underline::Double, Underline::Dashed, Underline::Dotted, Underline::Curly] {
                let (size, pixels) = underline(kind, metrics.cell, metrics.underline);
                assert_eq!(pixels.len(), size.map(usize::from).iter().product::<usize>());
            }
            for code in 0x2500..=0x257f {
                assert!(draw(&char::from_u32(code).unwrap().to_string(), metrics.cell, metrics.underline[1]).is_some());
            }
        }
    }

    #[test]
    fn letters_are_not_shapes() {
        assert_eq!(draw("a", [8, 8], 1), None);
        assert_eq!(draw("──", [8, 8], 1), None);
    }

    #[test]
    fn blocks_fill_the_part_of_the_cell_they_are_named_after() {
        let block = |text| picture(text, [8, 8]);
        assert_eq!(block("▀"), [["########"; 4], ["........"; 4]].concat());
        assert_eq!(block("▂"), [vec!["........"; 6], vec!["########"; 2]].concat());
        assert_eq!(block("▎"), ["##......"; 8]);
        assert_eq!(block("▐"), ["....####"; 8]);
        assert_eq!(block("▚"), [["####...."; 4], ["....####"; 4]].concat());
        assert_eq!(block("▙"), [["####...."; 4], ["########"; 4]].concat());
    }

    #[test]
    fn braille_dots_are_where_the_bits_say() {
        // Dots 1 and 8: the first and the last.
        assert_eq!(
            picture("⢁", [8, 8]),
            ["........", "..#.....", "........", "........", "........", "........", "........", "......#."]
        );
    }

    #[test]
    fn lines_reach_the_edges_and_join_in_the_middle() {
        assert_eq!(picture("┌", [5, 5]), [".....", ".....", "..###", "..#..", "..#.."]);
        assert_eq!(picture("┼", [5, 5]), ["..#..", "..#..", "#####", "..#..", "..#.."]);
        assert_eq!(picture("╣", [5, 5]), [".#.#.", "##.#.", "...#.", "##.#.", ".#.#."]);
        assert_eq!(picture("╒", [5, 5]), [".....", "..###", "..#..", "..###", "..#.."]);
        assert_eq!(picture("┅", [12, 3]), [".##..##..##.", ".##..##..##.", "............"]);
    }

    #[test]
    fn sextants_skip_the_ones_that_are_blocks() {
        assert_eq!(picture("\u{1fb00}", [2, 3]), ["#.", "..", ".."]);
        assert_eq!(picture("\u{1fb14}", [2, 3]), [".#", "#.", "#."]);
        assert_eq!(picture("\u{1fb3b}", [2, 3]), [".#", "##", "##"]);
    }

    #[test]
    fn an_arrow_and_its_mirror_meet() {
        let width = |text| draw(text, [10, 20], 1).unwrap().into_iter().map(u32::from).sum::<u32>();
        assert_eq!(width("\u{e0b0}").abs_diff(width("\u{e0b2}")) / 255, 0);
        assert!(width("\u{e0b0}").abs_diff(255 * 100) < 255 * 3, "half of the cell");
    }
}
