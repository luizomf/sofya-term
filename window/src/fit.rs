//! Fits a glyph to the grid, by the rules Ghostty uses and in its order, so that an icon ends up
//! the size and in the place it has there.
//!
//! Translated from Ghostty 1.4.0's `font/Glyph.zig` and `font/Metrics.zig`. Copyright (c) 2024
//! Mitchell Hashimoto, Ghostty contributors; MIT, in licenses/ghostty.txt.

/// What a font says about itself, in pixels, with up as positive.
#[derive(Clone, Copy, Debug)]
pub struct Design {
    pub advance: f64,
    pub ascent: f64,
    /// Below the baseline, so negative.
    pub descent: f64,
    pub gap: f64,
    pub cap_height: f64,
    /// Where the top of the line is, and how thick it is.
    pub underline: [f64; 2],
    pub strikethrough: [f64; 2],
}

/// The grid that comes out of it, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub cell: [u16; 2],
    /// From the bottom of the cell.
    pub baseline: f64,
    /// From the top of the cell to the top of the line, and how thick it is.
    pub underline: [u16; 2],
    pub strikethrough: [u16; 2],
    /// The cell before it was rounded to whole pixels, and how far up its bottom is.
    face: [f64; 2],
    face_y: f64,
    /// How tall an icon in a single cell may be.
    single_icon: f64,
    cap_height: f64,
}

impl Metrics {
    pub fn new(design: Design) -> Self {
        let Design { advance, ascent, descent, gap, .. } = design;
        let height = ascent - descent + gap;
        let cell_height = height.round().max(1.0);
        let wanted = gap / 2.0 - descent;
        let baseline = (wanted - (cell_height - height) / 2.0).round();
        let line = |[top, thickness]: [f64; 2]| {
            // A font may say anything, and two of them have to fit.
            let thickness = thickness.ceil().min((cell_height / 2.0).floor()).max(1.0);
            [pixels((cell_height - baseline - top).round()), pixels(thickness)]
        };
        Self {
            cell: [pixels(advance.round().max(1.0)), pixels(cell_height)],
            baseline,
            underline: line(design.underline),
            strikethrough: line(design.strikethrough),
            face: [advance, height],
            face_y: baseline - wanted,
            single_icon: 2.0f64.mul_add(design.cap_height, height) / 3.0,
            cap_height: design.cap_height,
        }
    }

    /// Where a capital starts and ends, from the top of its cell.
    #[expect(clippy::cast_possible_truncation, reason = "a cell is a few dozen pixels")]
    pub fn capital(&self) -> [i32; 2] {
        let bottom = f64::from(self.cell[1]) - self.baseline;
        [bottom - self.cap_height, bottom].map(|at| at.round() as i32)
    }

    /// Where a glyph goes when it sits in the middle of a cell that was rounded.
    pub fn centering(&self) -> f64 {
        let shift = (f64::from(self.cell[0]) - self.face[0]) / 2.0;
        if shift < 0.0 { shift.fract() } else { shift }
    }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a cell is a few dozen pixels")]
const fn pixels(length: f64) -> u16 {
    length as u16
}

/// A rectangle whose origin is the lower left corner of the cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sizing {
    /// Smaller if it doesn't fit.
    Fit,
    /// As large as fits.
    Cover,
    /// Smaller if it doesn't fit, and at least as large as one cell allows.
    FitCover1,
    /// The size of the cell, whatever that does to its proportions.
    Stretch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// Where the font put it, if that's inside.
    Keep,
    Start,
    End,
    Center,
    /// In the center of the first cell, even with two to use.
    Center1,
}

/// How a glyph adapts to its cells.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub sizing: Sizing,
    pub align: [Align; 2],
    /// Left, right, top and bottom, as fractions of a cell.
    pub pad: [f64; 4],
    /// Which part it is of the group of glyphs that has to scale together: width, height, x, y.
    pub part: [f64; 4],
    /// Width over height, at most.
    pub ratio: f64,
    pub cells: u8,
    /// Its height is that of an icon, which in a single cell is less than the cell's.
    pub icon: bool,
}

impl Fit {
    /// Symbols that nobody has a better rule for.
    pub const SYMBOL: Self = Self {
        sizing: Sizing::Fit,
        align: [Align::Keep; 2],
        pad: [0.0; 4],
        part: [1.0, 1.0, 0.0, 0.0],
        ratio: f64::INFINITY,
        cells: 2,
        icon: false,
    };
    pub const EMOJI: Self =
        Self { sizing: Sizing::Cover, align: [Align::Center; 2], pad: [0.025, 0.025, 0.0, 0.0], ..Self::SYMBOL };

    /// Where `glyph` goes when there are `cells` cells for it.
    pub fn place(&self, glyph: Area, metrics: &Metrics, cells: u8) -> Area {
        let mut fit = *self;
        let mut metrics = *metrics;
        let mut cells = cells.min(self.cells);
        if self.sizing == Sizing::Stretch {
            // These touch the next cell, so they follow the grid and not the font.
            metrics.face = metrics.cell.map(f64::from);
            metrics.face_y = 0.0;
            fit.pad = self.pad.map(|pad| pad.max(0.0));
            // A font this wide never needs the second one.
            if metrics.face[0] > 0.9 * metrics.face[1] {
                cells = 1;
            }
        }
        fit.place_in(glyph, &metrics, cells)
    }

    fn place_in(&self, glyph: Area, metrics: &Metrics, cells: u8) -> Area {
        let [part_width, part_height, part_x, part_y] = self.part;
        let (width, height) = (glyph.width / part_width, glyph.height / part_height);
        let mut group = Area { x: width.mul_add(-part_x, glyph.x), y: height.mul_add(-part_y, glyph.y), width, height };
        let [across, up] = self.scale(group, metrics, cells);
        let center = [group.x + width / 2.0, group.y + height / 2.0];
        group.width *= across;
        group.height *= up;
        group.x = center[0] - group.width / 2.0;
        group.y = center[1] - group.height / 2.0;

        let [face_width, face_height] = metrics.face;
        let [left, right, top, bottom] = self.pad;
        let start = face_height.mul_add(bottom, metrics.face_y);
        let end = face_height.mul_add(-top, metrics.face_y + face_height - group.height);
        group.y = align(self.align[1], group.y, start, end, f64::midpoint(start, end));
        let start = left * face_width;
        let last = |cells: u8| {
            face_width.mul_add(1.0 - right, f64::from((u16::from(cells) - 1) * metrics.cell[0])) - group.width
        };
        let end = last(cells);
        let center = f64::midpoint(start, if self.align[0] == Align::Center1 { last(1) } else { end });
        group.x = match self.align[0] {
            // Too wide even so: it starts at the start.
            Align::Keep => group.x.min(end).max(start),
            Align::End => end.max(start),
            Align::Center | Align::Center1 => center.max(start),
            Align::Start => start,
        };
        Area {
            x: group.width.mul_add(part_x, group.x),
            y: group.height.mul_add(part_y, group.y),
            width: across * glyph.width,
            height: up * glyph.height,
        }
    }

    /// How much wider and taller.
    fn scale(&self, group: Area, metrics: &Metrics, cells: u8) -> [f64; 2] {
        let [left, right, top, bottom] = self.pad;
        let height = if self.icon && cells == 1 { metrics.single_icon } else { metrics.face[1] };
        let across = (f64::from(cells) - left - right) * metrics.face[0] / group.width;
        let up = (1.0 - top - bottom) * height / group.height;
        let both = across.min(up);
        let [across, up] = match self.sizing {
            Sizing::Fit => [both.min(1.0); 2],
            // With two cells to use it's still no larger than with one.
            Sizing::FitCover1 if cells > 1 && both > 1.0 => [self.scale(group, metrics, 1)[1].max(1.0); 2],
            Sizing::Cover | Sizing::FitCover1 => [both; 2],
            Sizing::Stretch => [across, up],
        };
        [across.min(group.height * up * self.ratio / group.width), up]
    }
}

fn align(how: Align, kept: f64, start: f64, end: f64, center: f64) -> f64 {
    match how {
        Align::Keep if end < start => center,
        Align::Keep => kept.min(end).max(start),
        Align::Start => start,
        Align::End => end,
        Align::Center | Align::Center1 => center,
    }
}

#[cfg(test)]
mod tests {
    //! The cases are Ghostty's own, and so are the expected numbers.

    use super::*;
    use crate::icons;

    /// `JetBrains Mono` at 16 pixels.
    const METRICS: Metrics = Metrics {
        cell: [10, 22],
        baseline: 5.0,
        underline: [19, 1],
        strikethrough: [12, 1],
        face: [9.6, 21.12],
        face_y: 0.2,
        single_icon: 44.48 / 3.0,
        cap_height: 11.68,
    };

    const fn area(width: f64, height: f64, x: f64, y: f64) -> Area {
        Area { x, y, width, height }
    }

    #[track_caller]
    fn check(fit: &Fit, glyph: Area, cells: u8, expected: Area) {
        let placed = fit.place(glyph, &METRICS, cells);
        let numbers = |area: Area| [area.x, area.y, area.width, area.height];
        for (got, wanted) in numbers(placed).into_iter().zip(numbers(expected)) {
            assert!((got - wanted).abs() < 1e-9, "{placed:?} and not {expected:?}");
        }
    }

    #[test]
    fn a_symbol_shrinks_to_its_cell_unless_it_has_two() {
        let square = area(10.272, 10.272, 2.864, 5.304);
        check(&Fit::SYMBOL, square, 1, area(9.6, 9.6, 0.0, 5.64));
        check(&Fit::SYMBOL, square, 2, square);
    }

    #[test]
    fn an_emoji_fills_both_cells() {
        check(&Fit::EMOJI, area(20.0, 20.0, 0.46, 1.0), 2, area(18.72, 18.72, 0.44, 1.4));
    }

    #[test]
    fn an_icon_scales_with_its_group() {
        let fit = icons::rule('\u{ea61}').unwrap();
        let bulb = area(9.015_625, 13.015_625, 3.015_625, 3.765_25);
        check(fit, bulb, 1, area(7.2125, 10.4125, 0.8125, 5.950_695_224_719_102));
        check(fit, bulb, 2, area(9.015_625, 13.015_625, 1.015_625, 4.748_369_030_898_877));
    }

    #[test]
    fn a_flame_stretches_from_edge_to_edge() {
        let fit = icons::rule('\u{e0c0}').unwrap();
        let flame = area(16.796_875, 16.468_75, -0.796_875, 1.710_937_5);
        check(fit, flame, 1, area(10.0, 22.0, 0.0, 0.0));
        check(fit, flame, 2, area(20.0, 22.0, 0.0, 0.0));
    }

    #[test]
    fn only_icons_have_rules() {
        assert!(icons::rule('a').is_none());
        assert!(icons::rule('\u{10ffff}').is_none());
        assert!(icons::rule('\u{f09b}').is_some());
    }
}
