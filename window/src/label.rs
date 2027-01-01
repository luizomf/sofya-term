//! A line of text in a font of the system, which knows how to combine letters and which other font has a missing one.

use std::{collections::HashMap, sync::Arc};

use sofya_wire::Rgb;

use crate::{
    font::{Image, Point, Run, Typeface, advance, cap_height, draw_run, name, shape, system_font},
    painter::{Mark, Part},
};

const MORE: &str = "…";
/// A letter can start at this many places in a pixel. At whole pixels only, the space between letters would vary.
const PLACES: f64 = 4.0;
/// The line under what a search found: its distance below the letters and its thickness, relative to a capital.
const UNDER: f64 = 0.26;
const THICK: f64 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cut {
    Regular,
    Medium,
    /// With digits of equal width, for a column of numbers.
    Digits,
}

/// The font, the glyph, and at which of the `PLACES` of a pixel it starts.
type Key = (String, u16, u8);

pub struct Labels {
    font: Typeface,
    /// Each letter is drawn once, since programs change their titles all the time.
    drawn: HashMap<Key, Arc<Image>>,
}

/// A glyph, and where it starts and ends in its line.
struct Letter {
    font: Typeface,
    glyph: u16,
    /// The start of its text, in UTF-16 units.
    start: usize,
    from: f64,
    to: f64,
}

impl Labels {
    pub fn new(size: f32) -> Self {
        Self::cut(size, Cut::Regular)
    }

    pub fn cut(size: f32, cut: Cut) -> Self {
        Self { font: system_font(cut, size.into()), drawn: HashMap::new() }
    }

    /// The baseline that puts capitals in the middle of a box.
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    pub fn baseline(&self, top: i32, height: i32) -> i16 {
        (f64::from(top) + f64::midpoint(height.into(), cap_height(&self.font))).round() as i16
    }

    /// Writes `text` in the middle between these two, or as much of it as fits.
    pub fn center(&mut self, text: &str, [left, right]: [f64; 2], baseline: i16, color: Rgb) -> Vec<Mark> {
        let line = self.shorten(text, right - left);
        let end = line.last().map_or(0.0, |letter| letter.to);
        self.write(line, left + (right - left - end) / 2.0, baseline, color)
    }

    /// Writes `text` and right after it `known`, both in the middle between these two. What doesn't fit goes from the
    /// end of `text`, and never from `known`: that is what Sofya knows of a tab, such as its machine, and `text` may be
    /// anything that a program or another machine said. With no room even for `known` its end is written, since a
    /// machine that was reached through another has the name that was typed here last.
    pub fn center_with(
        &mut self,
        text: &str,
        known: &str,
        [left, right]: [f64; 2],
        baseline: i16,
        color: Rgb,
    ) -> Vec<Mark> {
        let whole = self.set(known).len();
        let known = self.shorten_start(known, right - left);
        let wide = known.last().map_or(0.0, |letter| letter.to);
        // Nothing of the text where `known` is cut itself, or the dots of both would stand for one piece.
        let mut line = if known.len() == whole { self.shorten(text, right - left - wide) } else { vec![] };
        let from = line.last().map_or(0.0, |letter| letter.to);
        line.extend(known.into_iter().map(|letter| Letter {
            from: letter.from + from,
            to: letter.to + from,
            ..letter
        }));
        let start = left + (right - left - from - wide) / 2.0;
        self.write(line, start, baseline, color)
    }

    pub fn start(&mut self, text: &str, [left, right]: [f64; 2], baseline: i16, color: Rgb) -> Vec<Mark> {
        let line = self.shorten(text, right - left);
        self.write(line, left, baseline, color)
    }

    /// Writes it from the left, with a line under the characters at these places, which are in order. Not with a color,
    /// since those tell how a pane is.
    pub fn start_lit(
        &mut self,
        text: &str,
        [left, right]: [f64; 2],
        baseline: i16,
        color: Rgb,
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
        let mut under: Vec<[f64; 2]> = vec![];
        for letter in line.iter().filter(|letter| is_lit(letter.start)) {
            match under.last_mut() {
                Some([_, to]) if *to >= letter.from => *to = letter.to,
                _ => under.push([letter.from, letter.to]),
            }
        }
        let capital = cap_height(&self.font);
        let [down, thick] = [UNDER, THICK].map(|share| (capital * share).round().max(1.0));
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a window has a few thousand pixels"
        )]
        let line_under = |[from, to]: [f64; 2]| Mark {
            at: [(left + from).round() as i16, baseline.saturating_add(down as i16)],
            size: [(to - from).round() as u16, thick as u16],
            color,
            image: None,
        };
        let mut marks: Vec<_> = under.into_iter().map(line_under).collect();
        marks.extend(self.write(line, left, baseline, color)); // over the lines, for letters with a tail
        marks
    }

    /// As much of `text` as fits, with an ellipsis if something is cut.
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

    /// As much of the end of `text` as fits, after an ellipsis if something is cut.
    fn shorten_start(&self, text: &str, width: f64) -> Vec<Letter> {
        let line = self.set(text);
        let end = line.last().map_or(0.0, |letter| letter.to);
        if end <= width {
            return line;
        }
        let more = advance(MORE, &self.font);
        if more > width {
            return vec![];
        }
        let skipped = line.iter().take_while(|letter| more + end - letter.from > width).count();
        let from = line.get(skipped).map_or(end, |letter| letter.from) - more;
        let rest = line.into_iter().skip(skipped);
        let rest = rest.map(|letter| Letter { from: letter.from - from, to: letter.to - from, ..letter });
        let dots = self.set(MORE).into_iter().map(|letter| Letter { start: usize::MAX, ..letter });
        dots.chain(rest).collect()
    }

    fn write(&mut self, line: Vec<Letter>, start: f64, baseline: i16, color: Rgb) -> Vec<Mark> {
        line.into_iter().filter_map(|letter| self.draw(&letter, start + letter.from, baseline, color)).collect()
    }

    /// Writes `text` from the left, or its end if it doesn't fit, since that's where somebody types. Also returns where
    /// it ends.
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
        name(&self.font)
    }

    #[cfg(test)]
    pub fn glyphs(&self) -> impl Iterator<Item = (&str, u16)> {
        self.drawn.keys().map(|(font, glyph, _)| (font.as_str(), *glyph))
    }

    /// The font and the glyph of a letter that this wrote.
    #[cfg(test)]
    pub fn glyph(&self, mark: &Mark) -> Option<(&str, u16)> {
        let image = &mark.image.as_ref()?.image;
        let found = self.drawn.iter().find(|(_, drawn)| Arc::ptr_eq(drawn, image));
        found.map(|((font, glyph, _), _)| (font.as_str(), *glyph))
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

    /// None for a letter with no ink, such as a space.
    fn draw(&mut self, letter: &Letter, x: f64, baseline: i16, color: Rgb) -> Option<Mark> {
        let place = (x * PLACES).round() / PLACES;
        let (pixel, rest) = (place.floor(), place - place.floor());
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a window has a few thousand")]
        let (pixel, step) = (pixel as i16, (rest * PLACES) as u8);
        let key = (name(&letter.font), letter.glyph, step);
        let draw = || {
            Arc::new(draw_run(&Run {
                font: letter.font.clone(),
                glyphs: vec![letter.glyph],
                places: vec![Point::new(rest, 0.0)],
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
    fn what_is_known_of_a_name_is_written_whole_and_the_rest_is_cut_before_it() {
        let mut labels = Labels::new(25.0);
        let glyphs = |labels: &Labels, marks: &[Mark]| -> Vec<u16> {
            marks.iter().map(|mark| labels.glyph(mark).unwrap().1).collect()
        };
        let mut alone = |text: &str| {
            let marks = labels.center(text, [0.0, 5000.0], 40, WHITE);
            glyphs(&labels, &marks)
        };
        let (known, dots, typed) = (alone("· cave"), alone("…"), alone("cave"));
        let [wide, more] = [" · cave", "…"].map(|text| labels.width(text));
        for room in [wide + 1.0, wide + more - 1.0, wide + more + 1.0, wide + 100.0, 2.0 * wide, 5000.0] {
            for text in ["", "a title", &"a title of some length ".repeat(50), &"m".repeat(1000)] {
                let marks = labels.center_with(text, " · cave", [1000.0, 1000.0 + room], 40, WHITE);
                let (first, last) = (marks.first().unwrap(), marks.last().unwrap());
                let left = f64::from(first.at[0]) - 1000.0;
                let right = 1000.0 + room - f64::from(last.at[0]) - f64::from(last.size[0]);
                assert!(left >= -2.0 && right >= -2.0, "{left} and {right} with {room}");
                assert!(marks.windows(2).all(|two| two[0].at[0] < two[1].at[0]), "in the order they are read");
                let all = glyphs(&labels, &marks);
                assert!(all.ends_with(&known), "{room} for {} letters", text.len());
                let is_cut = labels.width(text) + wide > room;
                assert_eq!(all[..all.len() - known.len()].ends_with(&dots), is_cut && wide + more <= room, "{room}");
                assert_eq!(all.len() > known.len(), !text.is_empty() && wide + more <= room, "{room}");
            }
        }
        let whole = labels.center_with("a title", " · cave", [0.0, 5000.0], 40, WHITE);
        let joined = labels.center("a title · cave", [0.0, 5000.0], 40, WHITE);
        assert_eq!(glyphs(&labels, &whole), glyphs(&labels, &joined));
        let [first, last] = [&whole, &joined].map(|marks| (marks[0].at[0] - marks.last().unwrap().at[0]).abs());
        assert!((first - last).abs() <= 2, "as wide as in one piece, and so in the middle: {first} and {last}");
        assert!((whole[0].at[0] - joined[0].at[0]).abs() <= 2);
        assert_eq!(
            labels.center_with("a title", "", [0.0, 60.0], 40, WHITE),
            labels.center("a title", [0.0, 60.0], 40, WHITE)
        );
        assert_eq!(labels.center_with("", "", [0.0, 60.0], 40, WHITE), []);
        // With no room for what is known, its end is there: the name that was typed here.
        let led = " · a-name-from-there via cave";
        for room in [labels.width("…cave") + 2.0, labels.width("… via cave"), labels.width(led) - 1.0] {
            let marks = labels.center_with("a title", led, [0.0, room], 40, WHITE);
            let all = glyphs(&labels, &marks);
            assert!(all.starts_with(&dots) && !all[1..].starts_with(&dots) && all.ends_with(&typed), "{room}");
            let with_less = labels.center_with("i", led, [0.0, room], 40, WHITE);
            assert_eq!(glyphs(&labels, &with_less), all, "nothing of what was said, however short");
            let last = marks.last().unwrap();
            assert!(marks[0].at[0] >= -1 && f64::from(last.at[0]) + f64::from(last.size[0]) <= room + 2.0, "{room}");
        }
        for text in ["a title", "i", "."] {
            assert_eq!(labels.center_with(text, " · cave", [0.0, more - 1.0], 40, WHITE), [], "nor for the dots");
        }
    }

    /// `tab::one_line` leaves these in a title, as many as a program wants.
    #[test]
    fn what_joins_letters_or_chooses_their_shape_takes_no_room() {
        let labels = Labels::new(25.0);
        let alone = labels.width("work · cave");
        let kept: Vec<char> =
            (0..=0x10_ffff).filter_map(char::from_u32).filter(|one| crate::tab::shapes(*one)).collect();
        assert_eq!(kept.len(), 2 + 16 + 240);
        for kept in kept {
            let wide = labels.width(&format!("work{} · cave", kept.to_string().repeat(200)));
            assert!((wide - alone).abs() < 1.0, "{kept:?} takes {}", wide - alone);
        }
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
    fn some_letters_have_a_line_under_them_and_the_same_color_as_the_others() {
        let mut labels = Labels::new(25.0);
        let mut lit = |text: &str, places: &[usize], room: f64| {
            let marks = labels.start_lit(text, [0.0, room], 40, WHITE, places);
            assert!(marks.iter().all(|mark| mark.color == WHITE));
            let (lines, letters): (Vec<_>, Vec<_>) = marks.into_iter().partition(|mark| mark.image.is_none());
            let ends = |mark: &Mark| [mark.at[0], mark.at[0] + mark.size[0].cast_signed()];
            // Which letters have a line below their middle.
            let is_over = |letter: &Mark| {
                let [from, to] = ends(letter);
                lines.iter().any(|line| (ends(line)[0]..ends(line)[1]).contains(&i16::midpoint(from, to)))
            };
            assert!(lines.iter().all(|line| line.at[1] > 40), "below what they stand on");
            let over: String = letters.iter().map(|letter| if is_over(letter) { '_' } else { '.' }).collect();
            (over, lines.len())
        };
        assert_eq!(lit("garden", &[0, 2], 500.0), ("_._...".into(), 2));
        assert_eq!(lit("garden", &[0, 1, 2], 500.0), ("___...".into(), 1), "one line for those together");
        assert_eq!(
            lit("a 👋 b日", &[2, 5], 500.0),
            ("._._".into(), 2),
            "a space has no ink, and an emoji is two units"
        );
        assert_eq!(lit("garden", &[], 500.0), ("......".into(), 0));
        let (cut, _) = lit("a title of some length", &(0..22).collect::<Vec<_>>(), 100.0);
        assert!(cut.ends_with("_."), "but not the ellipsis: {cut}");
    }

    #[test]
    fn a_column_of_numbers_and_a_name_have_letters_of_their_own() {
        let width = |cut, text: &str| Labels::cut(28.0, cut).width(text);
        assert!((width(Cut::Digits, "1") - width(Cut::Digits, "4")).abs() < 0.01);
        // Many fonts of Linux have such digits by default.
        assert!((width(Cut::Regular, "1") - width(Cut::Regular, "4")).abs() > 0.5 || cfg!(target_os = "linux"));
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
