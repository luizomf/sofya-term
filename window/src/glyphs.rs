//! Characters are drawn once each into a texture, the atlas, and the painter copies them from there.

use std::{
    collections::{HashMap, HashSet},
    hash::{Hash, Hasher},
    sync::Arc,
};

use compact_str::CompactString;
use sofya_wire::Underline;

use crate::{
    drawing_threads::DrawingThreads,
    fit::Metrics,
    font::{Font, Image, Style},
};

/// The width of the atlas in bytes. A pixel is one byte, or four in a colored character.
pub const ATLAS: u32 = 4096;
/// In pixels, at first: 2 MB, which hold about 5000 letters at 13 points on a high density screen.
const HEIGHT: u32 = 512;
/// 64 MB, enough for every ideograph at 24 points.
const TALLEST: u32 = 32 * HEIGHT;
/// With more new characters than this in a frame, which take 5 ms, the threads help.
const FEW: usize = 32;

/// Where a character is in the atlas, and where it goes from the corner of its cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    pub at: [u16; 2],
    pub size: [u16; 2],
    pub offset: [i16; 2],
    pub colored: bool,
}

/// A character to copy into the atlas. Its pixels are those of an [`Image`].
pub struct Upload {
    pub glyph: Glyph,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    /// The atlas is full: `grow` it, or `clear` it.
    Full,
    /// Many characters are new: `prepare` them all.
    Crowded,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Text(CompactString, Style),
    Underline(Underline),
    Other(Same),
}

/// An image that was drawn elsewhere. It's found by its address, which stays its own while this is kept.
#[derive(Clone, Debug)]
struct Same(Arc<Image>);

impl PartialEq for Same {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Same {}

impl Hash for Same {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

pub struct Glyphs {
    font: Font,
    size: f32,
    known: HashMap<Key, Glyph>,
    /// Drawn ahead. They go into the atlas when a frame needs them.
    drawn: HashMap<(CompactString, Style), Image>,
    /// How many this frame has drawn by itself.
    alone: usize,
    threads: Option<DrawingThreads>,
    /// The next free place. Rows are filled from left to right, and from top to bottom.
    free: [u16; 2],
    row: u16,
    height: u32,
}

impl Glyphs {
    pub fn new(size: f32) -> Self {
        Self {
            font: Font::new(size.into()),
            size,
            known: HashMap::new(),
            drawn: HashMap::new(),
            alone: 0,
            threads: None,
            free: [0, 0],
            row: 0,
            height: HEIGHT,
        }
    }

    pub const fn size(&self) -> f32 {
        self.size
    }

    pub const fn metrics(&self) -> &Metrics {
        self.font.metrics()
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub fn begin(&mut self) {
        self.alone = 0;
        self.drawn.clear();
    }

    /// Draws those that are new, all at once.
    pub fn prepare<'a>(&mut self, texts: impl Iterator<Item = (&'a str, Style)>) {
        let plain = texts.map(|(text, style)| (CompactString::from(text), self.font.simplest(text, style)));
        let new: HashSet<_> =
            plain.filter(|(text, style)| !self.known.contains_key(&Key::Text(text.clone(), *style))).collect();
        let threads = self.threads.get_or_insert_with(|| DrawingThreads::new(self.size.into()));
        self.drawn = threads.draw(&new.into_iter().collect::<Vec<_>>()).into_iter().collect();
        self.alone = 0;
    }

    /// After a `Pause`, compose the frame again.
    pub fn find(&mut self, text: &str, style: Style, uploads: &mut Vec<Upload>) -> Result<Glyph, Pause> {
        self.keep(Key::Text(text.into(), style), uploads)
    }

    pub fn underline(&mut self, kind: Underline, uploads: &mut Vec<Upload>) -> Result<Glyph, Pause> {
        self.keep(Key::Underline(kind), uploads)
    }

    /// Finds the place of an image that isn't a character.
    pub fn place(&mut self, image: &Arc<Image>, uploads: &mut Vec<Upload>) -> Result<Glyph, Pause> {
        self.keep(Key::Other(Same(Arc::clone(image))), uploads)
    }

    fn keep(&mut self, key: Key, uploads: &mut Vec<Upload>) -> Result<Glyph, Pause> {
        if let Some(glyph) = self.known.get(&key) {
            return Ok(*glyph);
        }
        if let Key::Text(text, style) = &key
            && let plain = self.font.simplest(text, *style)
            && plain != *style
        {
            let glyph = self.keep(Key::Text(text.clone(), plain), uploads)?;
            self.known.insert(key, glyph);
            return Ok(glyph);
        }
        let Image { offset, size, colored, pixels } = match &key {
            Key::Text(text, style) => match self.drawn.remove(&(text.clone(), *style)) {
                Some(image) => image,
                None if self.alone == FEW => return Err(Pause::Crowded),
                None => {
                    self.alone += 1;
                    self.font.draw(text, *style)
                }
            },
            Key::Underline(kind) => self.font.underline(*kind),
            Key::Other(Same(image)) => Image::clone(image),
        };
        let width = if colored { size[0].saturating_mul(4) } else { size[0] };
        // An image that is too large for the largest atlas is drawn as nothing. Otherwise no frame would ever be
        // complete.
        let fits = u32::from(width.saturating_add(3)) <= ATLAS && u32::from(size[1]) <= TALLEST;
        let (size, width, pixels) = if fits { (size, width, pixels) } else { ([0, 0], 0, vec![]) };
        let glyph = Glyph { at: self.reserve([width, size[1]]).ok_or(Pause::Full)?, size, offset, colored };
        uploads.push(Upload { glyph, pixels });
        self.known.insert(key, glyph);
        Ok(glyph)
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.free = [0, 0];
        self.row = 0;
    }

    /// Makes the atlas larger, with what is in it. False if it can't grow.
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
            glyphs.begin();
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
    fn a_crowd_draws_what_one_would() {
        let (mut together, mut alone) = (Glyphs::new(26.0), Glyphs::new(26.0));
        let (mut uploads, mut expected) = (vec![], vec![]);
        let texts: Vec<_> = ('!'..='~').chain('ぁ'..='ん').map(String::from).collect();
        let mut styled = texts.iter().map(|text| (text.as_str(), PLAIN));
        assert!(styled.clone().any(|(text, style)| together.find(text, style, &mut uploads) == Err(Pause::Crowded)));
        together.prepare(styled.clone());
        assert!(styled.all(|(text, style)| together.find(text, style, &mut uploads).is_ok()));
        for text in &texts {
            alone.begin();
            alone.find(text, PLAIN, &mut expected).expect("room for them");
        }
        let images = |uploads: Vec<Upload>| uploads.into_iter().map(|it| (it.glyph, it.pixels)).collect::<Vec<_>>();
        assert!(images(uploads) == images(expected), "the same pixels in the same places");
    }

    #[test]
    fn the_image_of_another_has_a_place_of_its_own() {
        let (mut glyphs, mut uploads) = (Glyphs::new(26.0), vec![]);
        let image = |level| Arc::new(Image { size: [4, 1], pixels: vec![level; 4], ..Image::default() });
        let (one, same) = (image(9), image(9));
        let first = glyphs.place(&one, &mut uploads);
        assert_eq!(glyphs.place(&one, &mut uploads), first);
        assert_ne!(glyphs.place(&same, &mut uploads), first, "nobody compares the pixels");
        assert_eq!(uploads.len(), 2);
    }

    #[test]
    fn a_full_atlas_says_so_and_can_be_emptied() {
        let mut glyphs = Glyphs::new(200.0);
        let mut characters = ('!'..='~').map(String::from);
        let mut uploads = vec![];
        assert!(characters.any(|text| {
            glyphs.begin();
            glyphs.find(&text, PLAIN, &mut uploads) == Err(Pause::Full)
        }));
        glyphs.clear();
        assert!(glyphs.find("a", PLAIN, &mut uploads).is_ok());
        assert!(glyphs.grow());
        for text in ('!'..='~').map(String::from) {
            glyphs.begin();
            assert!(glyphs.find(&text, PLAIN, &mut uploads).is_ok(), "twice as tall, all of them fit");
        }
    }
}
