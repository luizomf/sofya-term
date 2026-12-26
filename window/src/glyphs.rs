//! Characters drawn once each into a texture that the painter copies from.

use std::collections::HashMap;

use toyterm_wire::Underline;

use crate::{
    fit::Metrics,
    font::{Font, Image, Style},
};

/// How wide the texture is, in pixels, and how tall at first: 4 MB, about 1500 characters at 13
/// points on a high density screen.
pub const ATLAS: u32 = 1024;
/// A place in it has 16 bits, and the last ones are taken.
const TALLEST: u32 = 32 * ATLAS;

/// Where a character is in the atlas, and where it goes from the corner of its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub at: [u16; 2],
    pub size: [u16; 2],
    pub offset: [i16; 2],
    pub colored: bool,
}

/// A character that isn't in the texture yet, as premultiplied RGBA.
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
        Self { font: Font::new(size.into()), size, known: HashMap::new(), free: [0, 0], row: 0, height: ATLAS }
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

    /// None when the atlas is full: `clear` it, or make it `grow`, and draw the frame again.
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
        let Image { offset, size, colored, pixels } = match &key {
            Key::Text(text, style) => self.font.draw(text, *style),
            Key::Underline(kind) => self.font.underline(*kind),
        };
        let glyph = Glyph { at: self.reserve(size)?, size, offset, colored };
        uploads.push(Upload { glyph, pixels });
        self.known.insert(key, glyph);
        Some(glyph)
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.free = [0, 0];
        self.row = 0;
    }

    /// For a screen with more characters than fit. False when it can't.
    pub const fn grow(&mut self) -> bool {
        let grows = self.height < TALLEST;
        if grows {
            self.height *= 2;
        }
        grows
    }

    fn reserve(&mut self, [width, height]: [u16; 2]) -> Option<[u16; 2]> {
        let [mut x, mut y] = self.free;
        if u32::from(x + width) > ATLAS {
            [x, y] = [0, y + self.row];
            self.row = 0;
        }
        if u32::from(x + width) > ATLAS || u32::from(y) + u32::from(height) > self.height {
            return None;
        }
        self.row = self.row.max(height);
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
