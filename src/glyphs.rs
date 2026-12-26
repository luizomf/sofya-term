//! Characters drawn once each into a texture that the painter copies from.

use std::collections::HashMap;

use iced::advanced::graphics::text::{
    cosmic_text::{
        Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent, SwashImage, Weight,
        fontdb::Query,
    },
    font_system,
};

/// The first one installed wins; after them, whatever the system calls monospace.
const FAMILIES: [&str; 5] = ["FiraCode Nerd Font", "Menlo", "DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono"];

/// The side of the texture, in pixels: 4 MB, about 1500 characters at 13 points on a
/// high density screen.
pub const ATLAS: u32 = 1024;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    text: String,
    bold: bool,
    italic: bool,
    wide: bool,
}

/// Where a character is in the atlas. It's as tall as a cell, and one or two wide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub at: [u16; 2],
    pub width: u16,
    /// It brings its own colors, as an emoji does.
    pub colored: bool,
}

/// A character that isn't in the texture yet, as premultiplied RGBA.
pub struct Upload {
    pub glyph: Glyph,
    pub pixels: Vec<u8>,
}

pub struct Glyphs {
    family: Family<'static>,
    size: f32,
    baseline: f32,
    cell: [u16; 2],
    known: HashMap<Key, Glyph>,
    /// The next free place, filled left to right and top to bottom.
    free: [u16; 2],
    cache: SwashCache,
}

impl Glyphs {
    /// `size` is the font's, in physical pixels.
    pub fn new(size: f32) -> Self {
        with_fonts(|fonts| Self::with(fonts, size))
    }

    fn with(fonts: &mut FontSystem, size: f32) -> Self {
        let family = FAMILIES
            .into_iter()
            .map(Family::Name)
            .find(|family| fonts.db().query(&Query { families: &[*family], ..Query::default() }).is_some())
            .unwrap_or(Family::Monospace);
        let (cell, baseline) = measure(fonts, family, size);
        Self { family, size, baseline, cell, known: HashMap::new(), free: [0, 0], cache: SwashCache::new() }
    }

    pub const fn size(&self) -> f32 {
        self.size
    }

    pub const fn cell(&self) -> [u16; 2] {
        self.cell
    }

    /// None when the atlas is full: `clear` it and draw the frame again.
    pub fn find(
        &mut self,
        text: &str,
        bold: bool,
        italic: bool,
        wide: bool,
        uploads: &mut Vec<Upload>,
    ) -> Option<Glyph> {
        let key = Key { text: text.to_owned(), bold, italic, wide };
        if let Some(glyph) = self.known.get(&key) {
            return Some(*glyph);
        }
        let width = self.cell[0] * if wide { 2 } else { 1 };
        let at = self.reserve(width)?;
        let (pixels, colored) = self.draw(&key, width);
        let glyph = Glyph { at, width, colored };
        uploads.push(Upload { glyph, pixels });
        self.known.insert(key, glyph);
        Some(glyph)
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.free = [0, 0];
    }

    fn reserve(&mut self, width: u16) -> Option<[u16; 2]> {
        let [mut x, mut y] = self.free;
        if u32::from(x + width) > ATLAS {
            [x, y] = [0, y + self.cell[1]];
        }
        if u32::from(y + self.cell[1]) > ATLAS {
            return None;
        }
        self.free = [x + width, y];
        Some([x, y])
    }

    fn draw(&mut self, key: &Key, width: u16) -> (Vec<u8>, bool) {
        let mut canvas = Canvas::new(width, self.cell[1]);
        if let Some(shape) = Shape::of(&key.text) {
            shape.draw(&mut canvas);
            return (canvas.pixels, false);
        }
        let attributes = Attrs::new()
            .family(self.family)
            .weight(if key.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if key.italic { Style::Italic } else { Style::Normal });
        let mut buffer = Buffer::new_empty(Metrics::new(self.size, self.cell[1].into()));
        let mut colored = false;
        with_fonts(|fonts| {
            buffer.set_text(fonts, &key.text, &attributes, Shaping::Advanced, None);
            buffer.shape_until_scroll(fonts, false);
            for glyph in buffer.layout_runs().flat_map(|run| run.glyphs) {
                let glyph = glyph.physical((0.0, self.baseline), 1.0);
                if let Some(image) = self.cache.get_image_uncached(fonts, glyph.cache_key) {
                    colored |= image.content == SwashContent::Color;
                    canvas.stamp(&image, glyph.x + image.placement.left, glyph.y - image.placement.top);
                }
            }
        });
        (canvas.pixels, colored)
    }
}

/// The fonts are iced's, already loaded: a second set would only cost memory.
fn with_fonts<T>(work: impl FnOnce(&mut FontSystem) -> T) -> T {
    work(font_system().write().expect("nobody panics holding the fonts").raw())
}

/// The size of a cell and where in it the text stands, from the font itself.
fn measure(fonts: &mut FontSystem, family: Family<'_>, size: f32) -> ([u16; 2], f32) {
    let regular = fonts.db().query(&Query { families: &[family], ..Query::default() });
    let font = regular.and_then(|id| fonts.get_font(id, Weight::NORMAL)).expect("a system with a monospace font");
    let font = font.as_swash();
    let metrics = font.metrics(&[]).scale(size);
    let advance = font.glyph_metrics(&[]).scale(size).advance_width(font.charmap().map('M'));
    let height = (metrics.ascent + metrics.descent + metrics.leading).ceil();
    ([pixels(advance).max(1), pixels(height).max(1)], metrics.ascent.round())
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a cell is a few dozen pixels")]
const fn pixels(length: f32) -> u16 {
    length.round() as u16
}

struct Canvas {
    width: u16,
    height: u16,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u16, height: u16) -> Self {
        Self { width, height, pixels: vec![0; usize::from(width) * usize::from(height) * 4] }
    }

    /// Copies a glyph; what falls outside the cell is cut.
    fn stamp(&mut self, image: &SwashImage, left: i32, top: i32) {
        let bytes = if image.content == SwashContent::Mask { 1 } else { 4 };
        let width = image.placement.width as usize;
        for (index, source) in image.data.chunks_exact(bytes).enumerate() {
            let (Ok(dx), Ok(dy)) = (i32::try_from(index % width), i32::try_from(index / width)) else { return };
            let (Ok(x), Ok(y)) = (u16::try_from(left + dx), u16::try_from(top + dy)) else { continue };
            if let [r, g, b, a] = *source {
                self.put(x, y, [r, g, b].map(|channel| scale(channel, a)), a);
            } else {
                self.put(x, y, [source[0]; 3], source[0]);
            }
        }
    }

    fn put(&mut self, x: u16, y: u16, color: [u8; 3], alpha: u8) {
        if x < self.width && y < self.height {
            let at = (usize::from(y) * usize::from(self.width) + usize::from(x)) * 4;
            for (pixel, new) in self.pixels[at..at + 4].iter_mut().zip(color.into_iter().chain([alpha])) {
                *pixel = new.saturating_add(scale(*pixel, 255 - alpha));
            }
        }
    }

    /// Fills a rectangle given in eighths of the canvas.
    fn fill(&mut self, x: [u16; 2], y: [u16; 2], shade: u8) {
        let [left, right] = x.map(|x| (x * self.width + 4) / 8);
        let [top, bottom] = y.map(|y| (y * self.height + 4) / 8);
        for y in top..bottom {
            for x in left..right {
                self.put(x, y, [shade; 3], shade);
            }
        }
    }
}

#[expect(clippy::cast_possible_truncation, reason = "a product of two bytes over 255 is a byte")]
const fn scale(value: u8, by: u8) -> u8 {
    ((value as u16 * by as u16 + 127) / 255) as u8
}

/// Characters that are pictures made of rectangles. A font leaves seams between them,
/// so they are drawn to the pixel instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// U+2580 to U+259F.
    Block(u32),
    /// U+2800 to U+28FF, one bit per dot.
    Braille(u32),
}

impl Shape {
    fn of(text: &str) -> Option<Self> {
        let mut characters = text.chars();
        let (character, None) = (characters.next()?, characters.next()) else { return None };
        match u32::from(character) {
            code @ 0x2580..=0x259f => Some(Self::Block(code - 0x2580)),
            code @ 0x2800..=0x28ff => Some(Self::Braille(code - 0x2800)),
            _ => None,
        }
    }

    fn draw(self, canvas: &mut Canvas) {
        const ALL: [u16; 2] = [0, 8];
        match self {
            Self::Braille(dots) => draw_braille(canvas, dots),
            Self::Block(0x00) => canvas.fill(ALL, [0, 4], 255),
            Self::Block(eighths @ 0x01..=0x08) => canvas.fill(ALL, [8 - low(eighths), 8], 255),
            Self::Block(code @ 0x09..=0x0f) => canvas.fill([0, 16 - low(code)], ALL, 255),
            Self::Block(0x10) => canvas.fill([4, 8], ALL, 255),
            Self::Block(0x11) => canvas.fill(ALL, ALL, 64),
            Self::Block(0x12) => canvas.fill(ALL, ALL, 128),
            Self::Block(0x13) => canvas.fill(ALL, ALL, 192),
            Self::Block(0x14) => canvas.fill(ALL, [0, 1], 255),
            Self::Block(0x15) => canvas.fill([7, 8], ALL, 255),
            Self::Block(code) => {
                // U+2596 on: which quarters are full, as upper left, upper right, lower left, lower right.
                const QUARTERS: [u8; 10] =
                    [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111];
                let quarters = QUARTERS[usize::from(low(code)) - 0x16];
                for (bit, x, y) in [(8, [0, 4], [0, 4]), (4, [4, 8], [0, 4]), (2, [0, 4], [4, 8]), (1, [4, 8], [4, 8])]
                {
                    if quarters & bit != 0 {
                        canvas.fill(x, y, 255);
                    }
                }
            }
        }
    }
}

#[expect(clippy::cast_possible_truncation, reason = "the caller matched a code below 0x20")]
const fn low(code: u32) -> u16 {
    code as u16
}

fn draw_braille(canvas: &mut Canvas, dots: u32) {
    // The order of the bits: down the left column, down the right one, then the last row.
    const PLACES: [[u16; 2]; 8] = [[0, 0], [0, 1], [0, 2], [1, 0], [1, 1], [1, 2], [0, 3], [1, 3]];
    let side = (canvas.width / 4).min(canvas.height / 8).max(1);
    for (_, [column, row]) in PLACES.into_iter().enumerate().filter(|(bit, _)| dots >> bit & 1 == 1) {
        let left = (2 * column + 1) * canvas.width / 4 - side / 2;
        let top = (2 * row + 1) * canvas.height / 8 - side / 2;
        for y in top..top + side {
            for x in left..left + side {
                canvas.put(x, y, [255; 3], 255);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The shape of `character` in a cell of 8 by 8 pixels.
    fn picture(character: &str) -> Vec<String> {
        let mut canvas = Canvas::new(8, 8);
        Shape::of(character).expect("a shape").draw(&mut canvas);
        let ink: Vec<char> = canvas.pixels.chunks(4).map(|pixel| if pixel[3] == 255 { '#' } else { '.' }).collect();
        ink.chunks(8).map(|row| row.iter().collect()).collect()
    }

    #[test]
    fn blocks_fill_the_part_of_the_cell_they_are_named_after() {
        assert_eq!(picture("▀"), [["########"; 4], ["........"; 4]].concat());
        assert_eq!(picture("▂"), [vec!["........"; 6], vec!["########"; 2]].concat());
        assert_eq!(picture("▌"), ["####...."; 8]);
        assert_eq!(picture("▎"), ["##......"; 8]);
        assert_eq!(picture("▐"), ["....####"; 8]);
        assert_eq!(picture("▚"), [["####...."; 4], ["....####"; 4]].concat());
        assert_eq!(picture("▙"), [["####...."; 4], ["########"; 4]].concat());
    }

    #[test]
    fn braille_dots_are_where_the_bits_say() {
        // Dots 1 and 8: the first and the last.
        assert_eq!(
            picture("⢁"),
            ["........", "..#.....", "........", "........", "........", "........", "........", "......#."]
        );
    }

    #[test]
    fn a_character_is_drawn_once() {
        let mut glyphs = Glyphs::new(26.0);
        let mut uploads = vec![];
        let first = glyphs.find("a", false, false, false, &mut uploads);
        assert_eq!(glyphs.find("a", false, false, false, &mut uploads), first);
        assert_ne!(glyphs.find("a", true, false, false, &mut uploads), first);
        assert_eq!(uploads.len(), 2);
        assert!(uploads[0].pixels.iter().any(|&byte| byte > 0), "nothing was drawn");
    }

    #[test]
    fn a_full_atlas_says_so_and_can_be_emptied() {
        let mut glyphs = Glyphs::new(200.0);
        let mut characters = ('!'..='~').map(String::from);
        let mut uploads = vec![];
        assert!(characters.any(|text| glyphs.find(&text, false, false, true, &mut uploads).is_none()));
        glyphs.clear();
        assert!(glyphs.find("a", false, false, true, &mut uploads).is_some());
    }
}
