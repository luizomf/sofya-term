//! Characters drawn once each into a texture that the painter copies from.

use std::collections::HashMap;

use toyterm_wire::Underline;

use crate::{
    fit::Metrics,
    font::{Font, Image, Style},
};

/// How many bytes the texture has from side to side. A character is a byte for each pixel, and a
/// colored one is four.
pub const ATLAS: u32 = 4096;
/// In pixels, at first: 2 MB, about 5000 letters at 13 points on a high density screen.
const HEIGHT: u32 = 512;
/// 64 MB, which is every ideograph at 24 points.
const TALLEST: u32 = 32 * HEIGHT;

/// Where a character is in the atlas, and where it goes from the corner of its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// In bytes from the left, and in pixels from the top.
    pub at: [u16; 2],
    pub size: [u16; 2],
    pub offset: [i16; 2],
    pub colored: bool,
}

/// A character that isn't in the texture yet. Its pixels are those of an [`Image`].
pub struct Upload {
    pub glyph: Glyph,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Text(String, Style),
    Underline(Underline),
}

pub struct Glyphs {
    font: Font,
    size: f32,
    known: HashMap<Key, Glyph>,
    /// The next free place, filled left to right and top to bottom.
    free: [u16; 2],
    /// The tallest character in the current row.
    row: u16,
    height: u32,
}

impl Glyphs {
    /// `size` is the font's, in physical pixels.
    pub fn new(size: f32) -> Self {
        Self { font: Font::new(size.into()), size, known: HashMap::new(), free: [0, 0], row: 0, height: HEIGHT }
    }

    pub const fn size(&self) -> f32 {
        self.size
    }

    pub const fn metrics(&self) -> &Metrics {
        self.font.metrics()
    }

    /// How tall the atlas has to be.
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// None when the atlas is full: make it `grow`, or `clear` it, and compose the frame again.
    pub fn find(&mut self, text: &str, style: Style, uploads: &mut Vec<Upload>) -> Option<Glyph> {
        self.keep(Key::Text(text.to_owned(), style), uploads)
    }

    pub fn underline(&mut self, kind: Underline, uploads: &mut Vec<Upload>) -> Option<Glyph> {
        self.keep(Key::Underline(kind), uploads)
    }

    fn keep(&mut self, key: Key, uploads: &mut Vec<Upload>) -> Option<Glyph> {
        if let Some(glyph) = self.known.get(&key) {
            return Some(*glyph);
        }
        if let Key::Text(text, style) = &key
            && let plain = self.font.simplest(text, *style)
            && plain != *style
        {
            let glyph = self.keep(Key::Text(text.clone(), plain), uploads)?;
            self.known.insert(key, glyph);
            return Some(glyph);
        }
        let Image { offset, size, colored, pixels } = match &key {
            Key::Text(text, style) => self.font.draw(text, *style),
            Key::Underline(kind) => self.font.underline(*kind),
        };
        let width = if colored { 4 * size[0] } else { size[0] };
        let glyph = Glyph { at: self.reserve([width, size[1]])?, size, offset, colored };
        uploads.push(Upload { glyph, pixels });
        self.known.insert(key, glyph);
        Some(glyph)
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.free = [0, 0];
        self.row = 0;
    }

    /// Makes room for more, and keeps what there is. False when it can't.
    pub const fn grow(&mut self) -> bool {
        let grows = self.height < TALLEST;
        if grows {
            self.height *= 2;
        }
        grows
    }

    fn reserve(&mut self, [width, height]: [u16; 2]) -> Option<[u16; 2]> {
        // The GPU reads four bytes at a time, and a colored pixel can't be split.
        let width = width.next_multiple_of(4);
        let ([mut x, mut y], mut row) = (self.free, self.row);
        if u32::from(x + width) > ATLAS {
            [x, y] = [0, y + row];
            row = 0;
        }
        if u32::from(x + width) > ATLAS || u32::from(y) + u32::from(height) > self.height {
            return None;
        }
        self.row = row.max(height);
        self.free = [x + width, y];
        Some([x, y])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::Room;

    const PLAIN: Style = Style { bold: false, italic: false, room: Room::Cell };

    #[test]
    fn a_character_is_drawn_once() {
        let mut glyphs = Glyphs::new(26.0);
        let mut uploads = vec![];
        let first = glyphs.find("a", PLAIN, &mut uploads);
        assert_eq!(glyphs.find("a", PLAIN, &mut uploads), first);
        assert_ne!(glyphs.find("a", Style { bold: true, ..PLAIN }, &mut uploads), first);
        assert_eq!(uploads.len(), 2);
    }

    #[test]
    fn an_ideograph_that_no_font_has_in_bold_is_drawn_once() {
        let (mut glyphs, mut uploads) = (Glyphs::new(26.0), vec![]);
        let wide = Style { room: Room::Wide, ..PLAIN };
        let plain = glyphs.find("水", wide, &mut uploads);
        assert_eq!(glyphs.find("水", Style { bold: true, ..wide }, &mut uploads), plain);
        assert_eq!(uploads.len(), 1);
    }

    #[test]
    fn characters_do_not_overlap_in_the_atlas() {
        let mut glyphs = Glyphs::new(60.0);
        let mut uploads = vec![];
        for text in ('!'..='~').map(String::from) {
            glyphs.find(&text, PLAIN, &mut uploads).expect("room for the letters");
        }
        let mut used = vec![false; (ATLAS * ATLAS) as usize];
        for Upload { glyph: Glyph { at: [x, y], size: [width, height], .. }, .. } in uploads {
            for (x, y) in (y..y + height).flat_map(|y| (x..x + width).map(move |x| (x, y))) {
                let pixel = &mut used[usize::from(y) * ATLAS as usize + usize::from(x)];
                assert!(!*pixel, "two characters at {x}, {y}");
                *pixel = true;
            }
        }
    }

    #[test]
    fn a_full_atlas_says_so_and_can_be_emptied() {
        let mut glyphs = Glyphs::new(200.0);
        let mut characters = ('!'..='~').map(String::from);
        let mut uploads = vec![];
        assert!(characters.any(|text| glyphs.find(&text, PLAIN, &mut uploads).is_none()));
        glyphs.clear();
        assert!(glyphs.find("a", PLAIN, &mut uploads).is_some());
        assert!(glyphs.grow());
        for text in ('!'..='~').map(String::from) {
            assert!(glyphs.find(&text, PLAIN, &mut uploads).is_some(), "twice as tall, all of them fit");
        }
    }
}
