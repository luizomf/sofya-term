//! Titles: a line of text in the system's own font, set by Core Text, which knows how letters go
//! together and which font has the ones that this one doesn't.

use std::{collections::HashMap, sync::Arc};

use core_foundation::{
    array::CFArray,
    base::{CFType, TCFType as _},
    dictionary::CFDictionary,
    number::CFNumber,
    string::CFString,
};
use core_graphics::geometry::CGPoint;
use core_text::{
    font::{self as system, CTFont, kCTFontSystemFontType},
    font_descriptor::new_from_attributes,
};

use sofya_wire::Rgb;

use crate::{
    font::{Image, Run, advance, draw_run, shape},
    painter::{Mark, Part},
};

/// What stands for the end of a title that doesn't fit.
const MORE: &str = "…";
/// How many places there are in a pixel for a letter to be. Rounded to whole ones, the space
/// between letters would vary.
const PLACES: f64 = 4.0;

/// How letters look, besides their size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Regular,
    /// A little bolder.
    Medium,
    /// With digits that are all as wide as each other, for a column of numbers.
    Digits,
}

/// The names of the attributes of a font, as the system's constants have them: those are not safe to read.
const USAGE: &str = "NSCTFontUIUsageAttribute";
const FEATURES: &str = "NSCTFontFeatureSettingsAttribute";
/// The usage that the system's own font of medium weight has.
const MEDIUM: &str = "CTFontMediumUsage";
/// `kNumberSpacingType` and `kMonospacedNumbersSelector`.
const DIGITS: [(&str, i32); 2] = [("CTFeatureTypeIdentifier", 6), ("CTFeatureSelectorIdentifier", 0)];

impl Cut {
    /// The system's own font, so large in pixels.
    fn font(self, size: f64) -> CTFont {
        let regular = system::new_ui_font_for_language(kCTFontSystemFontType, size, None);
        let with = |name: &'static str, value: CFType| CFDictionary::from_CFType_pairs(&[(CFString::new(name), value)]);
        match self {
            Self::Regular => regular,
            Self::Medium => {
                let usage = with(USAGE, CFString::new(MEDIUM).as_CFType());
                system::new_from_descriptor(&new_from_attributes(&usage), size)
            }
            Self::Digits => {
                let feature = DIGITS.map(|(name, value)| (CFString::new(name), CFNumber::from(value)));
                let features = CFArray::from_CFTypes(&[CFDictionary::from_CFType_pairs(&feature)]);
                let digits = with(FEATURES, features.as_CFType()).to_untyped();
                regular
                    .copy_descriptor()
                    .create_copy_with_attributes(digits)
                    .map_or(regular, |descriptor| system::new_from_descriptor(&descriptor, size))
            }
        }
    }
}

/// Which font, which glyph of it, and how many of those places it's from the start of a pixel.
type Key = (String, u16, u8);

pub struct Labels {
    font: CTFont,
    /// Each letter is drawn once, whatever titles come: programs change them all the time.
    drawn: HashMap<Key, Arc<Image>>,
}

/// A glyph, and where it starts and ends on its line.
struct Letter {
    font: CTFont,
    glyph: u16,
    /// Where its text starts, in UTF-16 units.
    start: usize,
    from: f64,
    to: f64,
}

impl Labels {
    /// `size` is in pixels.
    pub fn new(size: f32) -> Self {
        Self::cut(size, Cut::Regular)
    }

    pub fn cut(size: f32, cut: Cut) -> Self {
        Self { font: cut.font(size.into()), drawn: HashMap::new() }
    }

    /// Where to write in a box, for the capitals to be halfway down.
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    pub fn baseline(&self, top: i32, height: i32) -> i16 {
        (f64::from(top) + f64::midpoint(height.into(), self.font.cap_height())).round() as i16
    }

    /// Writes `text` between these two, in the middle, or as much of it as fits.
    pub fn center(&mut self, text: &str, [left, right]: [f64; 2], baseline: i16, color: Rgb) -> Vec<Mark> {
        let line = self.shorten(text, right - left);
        let end = line.last().map_or(0.0, |letter| letter.to);
        self.write(line, left + (right - left - end) / 2.0, baseline, color)
    }

    /// The same, from the left.
    pub fn start(&mut self, text: &str, [left, right]: [f64; 2], baseline: i16, color: Rgb) -> Vec<Mark> {
        let line = self.shorten(text, right - left);
        self.write(line, left, baseline, color)
    }

    /// The same, with the characters at these places in another color. They're in order.
    pub fn start_lit(
        &mut self,
        text: &str,
        [left, right]: [f64; 2],
        baseline: i16,
        [color, lit]: [Rgb; 2],
        places: &[usize],
    ) -> Vec<Mark> {
        if places.is_empty() {
            return self.start(text, [left, right], baseline, color);
        }
        let mut starts = vec![0]; // of each character
        for character in text.chars() {
            starts.push(starts[starts.len() - 1] + character.len_utf16());
        }
        let is_lit = |start: usize| {
            let place = starts.partition_point(|one| *one <= start).saturating_sub(1);
            places.binary_search(&place).is_ok()
        };
        let line = self.shorten(text, right - left);
        let letters = line.into_iter().filter_map(|letter| {
            self.draw(&letter, left + letter.from, baseline, if is_lit(letter.start) { lit } else { color })
        });
        letters.collect()
    }

    /// As much of `text` as fits, and an ellipsis if that isn't all.
    fn shorten(&self, text: &str, width: f64) -> Vec<Letter> {
        let mut line = self.set(text);
        let end = |line: &[Letter]| line.last().map_or(0.0, |letter| letter.to);
        if end(&line) > width {
            let room = width - advance(MORE, &self.font);
            if room < 0.0 {
                return vec![];
            }
            line.truncate(line.iter().take_while(|letter| letter.to <= room).count());
            let start = end(&line);
            line.extend(self.set(MORE).into_iter().map(|letter| Letter {
                start: usize::MAX, // it's no part of the text
                from: letter.from + start,
                to: letter.to + start,
                ..letter
            }));
        }
        line
    }

    fn write(&mut self, line: Vec<Letter>, start: f64, baseline: i16, color: Rgb) -> Vec<Mark> {
        line.into_iter().filter_map(|letter| self.draw(&letter, start + letter.from, baseline, color)).collect()
    }

    /// Writes `text` from the left, or its end if it doesn't fit: whoever types is there. Returns where
    /// it ends too.
    pub fn tail(&mut self, text: &str, [left, right]: [f64; 2], baseline: i16, color: Rgb) -> (Vec<Mark>, f64) {
        let line = self.set(text);
        let end = line.last().map_or(0.0, |letter| letter.to);
        let hidden = (end - (right - left).max(0.0)).max(0.0);
        let start = left - hidden;
        let shown = line.into_iter().filter(|letter| letter.from >= hidden);
        (shown.filter_map(|letter| self.draw(&letter, start + letter.from, baseline, color)).collect(), start + end)
    }

    pub fn width(&self, text: &str) -> f64 {
        advance(text, &self.font)
    }

    #[cfg(test)]
    pub fn font_name(&self) -> String {
        self.font.postscript_name()
    }

    /// The glyphs drawn so far, each with the name of its font.
    #[cfg(test)]
    pub fn glyphs(&self) -> impl Iterator<Item = (&str, u16)> {
        self.drawn.keys().map(|(font, glyph, _)| (font.as_str(), *glyph))
    }

    fn set(&self, text: &str) -> Vec<Letter> {
        let runs = shape(text, &self.font);
        let mut letters: Vec<Letter> = vec![];
        for Run { font, glyphs, places, starts } in runs {
            for ((glyph, place), start) in glyphs.into_iter().zip(places).zip(starts) {
                if let Some(before) = letters.last_mut() {
                    before.to = place.x;
                }
                letters.push(Letter { font: font.clone(), glyph, start, from: place.x, to: place.x });
            }
        }
        if let Some(last) = letters.last_mut() {
            last.to = advance(text, &self.font);
        }
        letters
    }

    /// None for one that leaves no ink, as a space.
    fn draw(&mut self, letter: &Letter, x: f64, baseline: i16, color: Rgb) -> Option<Mark> {
        let place = (x * PLACES).round() / PLACES;
        let (pixel, rest) = (place.floor(), place - place.floor());
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a window has a few thousand")]
        let (pixel, step) = (pixel as i16, (rest * PLACES) as u8);
        let key = (letter.font.postscript_name(), letter.glyph, step);
        let draw = || {
            Arc::new(draw_run(&Run {
                font: letter.font.clone(),
                glyphs: vec![letter.glyph],
                places: vec![CGPoint::new(rest, 0.0)],
                starts: vec![],
            }))
        };
        let image = Arc::clone(self.drawn.entry(key).or_insert_with(draw));
        let at = [pixel.saturating_add(image.offset[0]), baseline.saturating_add(image.offset[1])];
        let size = image.size;
        (!image.pixels.is_empty()).then_some(Mark { at, size, color, image: Some(Part { image, from: [0, 0] }) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: Rgb = [255; 3];

    fn width(letters: &[Mark]) -> i32 {
        let last = letters.last().unwrap();
        i32::from(last.at[0]) + i32::from(last.size[0]) - i32::from(letters[0].at[0])
    }

    #[test]
    fn a_title_that_does_not_fit_ends_in_an_ellipsis() {
        let mut labels = Labels::new(25.0);
        let mut center = |text: &str, room: f64| labels.center(text, [0.0, room], 40, WHITE);
        let dots = center("…", 500.0);
        let whole = center("a title of some length", 500.0);
        assert_eq!(whole.len(), "atitleofsomelength".len());
        let cut = center("a title of some length", 100.0);
        assert!(cut.len() < whole.len() && width(&cut) <= 100);
        assert_eq!(cut.last().unwrap().size[1], dots[0].size[1], "three dots, as tall as those");
        assert_eq!(center("a title", 5.0), [], "no room even for that");
        assert_eq!(center("", 100.0), []);
    }

    #[test]
    fn whoever_types_more_than_fits_sees_the_end_of_it() {
        let mut labels = Labels::new(25.0);
        let (whole, end) = labels.tail("abc", [10.0, 500.0], 40, WHITE);
        assert_eq!((whole.len(), whole[0].at[0] >= 10, end < 100.0), (3, true, true));
        let (cut, end) = labels.tail(&"abc".repeat(100), [10.0, 110.0], 40, WHITE);
        assert!((end - 110.0).abs() < 1.0 && width(&cut) <= 100 && cut[0].at[0] >= 9, "{end}");
        assert_eq!(labels.tail("", [10.0, 110.0], 40, WHITE), (vec![], 10.0));
    }

    #[test]
    fn some_letters_have_another_color_whatever_is_around_them() {
        const YELLOW: Rgb = [255, 255, 0];
        let mut labels = Labels::new(25.0);
        let mut lit = |text: &str, places: &[usize], room: f64| {
            let letters = labels.start_lit(text, [0.0, room], 40, [WHITE, YELLOW], places);
            letters.iter().map(|letter| if letter.color == YELLOW { '*' } else { '.' }).collect::<String>()
        };
        assert_eq!(lit("garden", &[0, 2], 500.0), "*.*...");
        assert_eq!(lit("a 👋 b日", &[2, 5], 500.0), ".*.*", "a space has no ink, and an emoji is two units");
        assert_eq!(lit("garden", &[], 500.0), "......");
        let cut = lit("a title of some length", &(0..22).collect::<Vec<_>>(), 100.0);
        assert!(cut.ends_with("*."), "but not the ellipsis: {cut}");
    }

    #[test]
    fn a_column_of_numbers_and_a_name_have_letters_of_their_own() {
        let width = |cut, text: &str| Labels::cut(28.0, cut).width(text);
        assert!((width(Cut::Digits, "1") - width(Cut::Digits, "4")).abs() < 0.01);
        assert!((width(Cut::Regular, "1") - width(Cut::Regular, "4")).abs() > 0.5);
        let ink = |cut| {
            let letters = Labels::cut(28.0, cut).start("l", [0.0, 100.0], 40, WHITE);
            let pixels = &letters[0].image.as_ref().unwrap().image.pixels;
            pixels.iter().map(|level| u32::from(*level)).sum::<u32>()
        };
        assert!(ink(Cut::Medium) > ink(Cut::Regular) * 11 / 10, "a little bolder");
    }

    #[test]
    fn titles_that_change_do_not_draw_the_same_letters_again() {
        let mut labels = Labels::new(25.0);
        for number in 0..2000 {
            labels.center(&format!("building {number} of 2000 ⠋"), [0.0, 640.0], 40, WHITE);
        }
        assert!(labels.drawn.len() <= 25 * 4, "{} letters", labels.drawn.len());
    }

    #[test]
    fn what_the_font_does_not_have_comes_from_another() {
        let mut labels = Labels::new(25.0);
        for text in ["日本", "👋", "✳", "e\u{301}"] {
            let letters = labels.center(text, [0.0, 500.0], 40, WHITE);
            let images: Vec<_> = letters.iter().map(|letter| &letter.image.as_ref().unwrap().image).collect();
            assert!(images.iter().any(|image| image.pixels.iter().any(|level| *level > 100)), "{text}");
            assert_eq!(images[0].colored, text == "👋");
        }
    }
}
