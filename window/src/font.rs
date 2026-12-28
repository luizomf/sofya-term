//! The system's fonts, drawn by the system: Core Text decides which font has a character and how
//! its outline becomes pixels.
//!
//! The way glyphs are measured and drawn, and which fonts stand in for the first, follow Ghostty
//! 1.4.0's `font/face/coretext.zig` and `font/Collection.zig`, so that the pixels are the same.
//! Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors; MIT, in licenses/ghostty.txt.

use std::{cell::RefCell, collections::HashMap, slice};

use core_foundation::{
    attributed_string::CFMutableAttributedString,
    base::{CFRange, TCFType},
    data::CFData,
    string::CFString,
};
use core_graphics::{
    color_space::CGColorSpace,
    context::{CGContext, CGTextDrawingMode},
    geometry::{CGAffineTransform, CGPoint, CGRect, CGSize},
};
use core_text::{
    font::{self as system, CTFont},
    font_descriptor::{
        SymbolicTraitAccessors, kCTFontBoldTrait, kCTFontColorGlyphsTrait, kCTFontHorizontalOrientation,
        kCTFontItalicTrait,
    },
    line::CTLine,
};

use read_fonts::{FontData, FontRead, tables::cmap::Cmap, types::GlyphId};
use sofya_wire::Underline;

use crate::{
    fit::{Area, Design, Fit, Metrics, Sizing},
    icons, settings, shapes,
};

/// After the one in the settings. The first one installed wins.
const FAMILIES: [&str; 2] = ["FiraCode Nerd Font", "Menlo"];
/// For what it doesn't have, before anything the system may suggest: these keep to a grid. Only
/// the first is asked for a bold or an italic, as in Ghostty, which brings its own copy of it.
const STYLED_FALLBACK: &str = "JetBrains Mono";
/// Ghostty asks every font that has the character, and takes the one with the most glyphs among
/// those that keep to a grid: that's `JuliaMono` where it's installed. The last one doesn't, and is
/// where Ghostty finds ⏺, ⎿ and ℹ on a Mac with no more fonts than it came with.
const FALLBACKS: [&str; 3] = ["JuliaMono", "Menlo", "STIX Two Math"];
const EMOJI: &str = "Apple Color Emoji";

/// How far an upright letter leans when the font has no italic: 15 degrees.
const SLANT: f64 = 0.267_949;

/// An image in one of the atlas's formats, and where it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    /// From the upper left corner of the cell. It may start before it.
    pub offset: [i16; 2],
    pub size: [u16; 2],
    /// It brings its own colors, as an emoji does.
    pub colored: bool,
    /// Premultiplied RGBA when it's colored, and otherwise a byte each: how much ink there is.
    pub pixels: Vec<u8>,
}

/// What to draw, and in how much room.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub room: Room,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Room {
    Cell,
    /// The next cell is blank, and it may use that one too.
    Spare,
    /// The character takes two cells.
    Wide,
}

/// A font, and what is missing from it that has to be made up.
struct Face {
    font: CTFont,
    characters: Characters,
    slanted: bool,
    /// How thick a line around the letters makes them bold.
    outline: Option<f64>,
}

/// Glyphs of one font, each with its place on the line.
pub struct Run {
    pub font: CTFont,
    pub glyphs: Vec<u16>,
    pub places: Vec<CGPoint>,
    /// Where the text of each glyph starts, in UTF-16 units.
    pub starts: Vec<usize>,
}

pub struct Font {
    metrics: Metrics,
    /// How many ems a letter x is tall, and an ideograph wide, in the first font.
    x_height: f64,
    ideograph: f64,
    /// By style, regular, bold, italic and both: the first font, and those that stand in for it in
    /// the order they are asked.
    faces: [Vec<Face>; 4],
    emoji: CTFont,
    emoji_characters: Characters,
    /// Those that the system picked, by name, once they agree with the first on what a size is.
    matched: RefCell<HashMap<String, CTFont>>,
}

impl Font {
    /// `size` is in pixels.
    pub fn new(size: f64) -> Self {
        let chosen = &settings::now().family;
        let mut families = chosen.iter().map(String::as_str).chain(FAMILIES);
        let regular = families.find_map(|family| find(family, size)).expect("a Mac, which has Menlo");
        let design = measure(&regular);
        let tallest = (' '..='~').map(|letter| ink(&shape(&letter.to_string(), &regular)));
        let tallest = tallest.reduce(|a, b| around(&a, &b)).map_or(0.0, |ink| ink.size.height);
        let emoji = system::new_from_name(EMOJI, size).expect("the system names some font");
        let mut font = Self {
            metrics: Metrics::new(design),
            x_height: regular.x_height() / size,
            ideograph: tallest.min(2.0 * design.advance) / size,
            faces: [const { vec![] }; 4],
            emoji_characters: Characters::of(&emoji),
            emoji,
            matched: RefCell::default(),
        };
        let stand_in = |family, bold, italic| {
            let mut face = Face::new(&find(family, size)?, bold, italic);
            face.font = font.match_size(&face.font);
            Some(face)
        };
        let faces = [(false, false), (true, false), (false, true), (true, true)].map(|(bold, italic)| {
            let mut faces = vec![Face::new(&regular, bold, italic)];
            faces.extend(stand_in(STYLED_FALLBACK, bold, italic));
            if bold || italic {
                // The plain sign from a font we know is better than a fake bold from another.
                faces.push(Face::new(&regular, false, false));
                faces.extend(stand_in(STYLED_FALLBACK, false, false));
            }
            faces.extend(FALLBACKS.iter().filter_map(|family| stand_in(family, false, false)));
            faces
        });
        font.faces = faces;
        font
    }

    pub const fn metrics(&self) -> &Metrics {
        &self.metrics
    }

    /// Fonts disagree on how large a letter of the same size is. This makes `other` agree.
    fn match_size(&self, other: &CTFont) -> CTFont {
        let size = other.pt_size();
        let ideograph = shape("水", other);
        let own = written_in(other, &ideograph) && ink(&ideograph).size.width <= advance("水", other);
        let factor = if own {
            self.ideograph * size / advance("水", other)
        } else if other.x_height() > 0.0 {
            self.x_height * size / other.x_height()
        } else {
            1.0
        };
        other.clone_with_font_size(size * factor)
    }

    /// The plainest style in which `text` looks the same as in `style`: no font has an ideograph in
    /// bold, and there are thousands of them to draw.
    pub fn simplest(&self, text: &str, style: Style) -> Style {
        let plain = Style { bold: false, italic: false, room: style.room };
        let styled = |character| self.faces(style).iter().any(|face| face.characters.has(character));
        if lone(text, style).is_some_and(|character| !styled(character)) { plain } else { style }
    }

    pub fn draw(&self, text: &str, style: Style) -> Image {
        let [width, height] = self.metrics.cell;
        if let Some(pixels) = shapes::draw(text, self.metrics.cell, self.metrics.underline[1]) {
            return Image { offset: [0, 0], size: [width, height], colored: false, pixels };
        }
        let (runs, face) = self.find(text, style);
        let colored = runs.iter().any(|run| run.font.symbolic_traits() & kCTFontColorGlyphsTrait != 0);
        let slant = if face.slanted && !colored { SLANT } else { 0.0 };
        let outline = face.outline.filter(|_| !colored);
        let mut from = lean(ink(&runs), slant);
        if let Some(line) = outline {
            from = from.inset(&CGSize::new(-line / 2.0, -line / 2.0));
        }
        if from.size.width < 0.25 || from.size.height < 0.25 {
            return Image::default();
        }
        let foreign = [self.faces(style), &self.faces[0]].iter().all(|faces| !written_in(&faces[0].font, &runs));
        let to = self.place(text, style, &from, colored, foreign);

        let [left, bottom] = [to.x.floor(), to.y.floor()];
        let size = [to.width + to.x - left, to.height + to.y - bottom].map(|length| whole(length.ceil()));
        let canvas = Canvas::new(size.map(i16::unsigned_abs), colored);
        let context = &canvas.context;
        if let Some(line) = outline {
            context.set_text_drawing_mode(CGTextDrawingMode::CGTextFillStroke);
            context.set_line_width(line);
        }
        context.translate(to.x - left, to.y - bottom);
        context.scale(to.width / from.size.width, to.height / from.size.height);
        context.translate(-from.origin.x, -from.origin.y);
        context.concat_ctm(CGAffineTransform::new(1.0, 0.0, slant, 1.0, 0.0, 0.0));
        for run in &runs {
            run.font.draw_glyphs(&run.glyphs, &run.places, context.clone());
        }
        let top = i16::try_from(height).unwrap_or(i16::MAX) - whole(bottom) - size[1];
        Image { offset: [whole(left), top], size: size.map(i16::unsigned_abs), colored, pixels: canvas.pixels() }
    }

    pub fn underline(&self, kind: Underline) -> Image {
        let (size, pixels) = shapes::underline(kind, self.metrics.cell, self.metrics.underline);
        Image { offset: [0, 0], size, colored: false, pixels }
    }

    /// The first font in this style, and those that stand in for it.
    fn faces(&self, style: Style) -> &[Face] {
        &self.faces[usize::from(style.bold) + 2 * usize::from(style.italic)]
    }

    /// The glyphs for `text`, from the first font that has them all.
    fn find(&self, text: &str, style: Style) -> (Vec<Run>, &Face) {
        let faces = self.faces(style);
        // Asking a font to set a character that it doesn't have is slow, since the system looks for
        // another one that does. So look in its table first.
        let lacks = |characters: &Characters| lone(text, style).is_some_and(|character| !characters.has(character));
        if style.room == Room::Wide && !is_text(text) && !lacks(&self.emoji_characters) {
            let runs = shape(text, &self.emoji);
            if written_in(&self.emoji, &runs) {
                return (runs, &self.faces[0][0]);
            }
        }
        for face in faces.iter().filter(|face| !lacks(&face.characters)) {
            let runs = shape(text, &face.font);
            if written_in(&face.font, &runs) {
                return (runs, face);
            }
        }
        // The system's choice, which knows every font there is.
        let regular = &self.faces[0][0];
        let mut runs = shape(text, &regular.font);
        for run in &mut runs {
            if !same(&run.font, &regular.font) {
                let name = run.font.postscript_name();
                let matched =
                    self.matched.borrow_mut().entry(name).or_insert_with(|| self.match_size(&run.font)).clone();
                let factor = matched.pt_size() / run.font.pt_size();
                run.places.iter_mut().for_each(|place| *place = CGPoint::new(place.x * factor, place.y * factor));
                run.font = matched;
            }
        }
        (runs, regular)
    }

    /// Where in the cell the glyph goes.
    fn place(&self, text: &str, style: Style, from: &CGRect, colored: bool, foreign: bool) -> Area {
        let glyph = Area {
            x: from.origin.x,
            y: from.origin.y + self.metrics.baseline,
            width: from.size.width,
            height: from.size.height,
        };
        let first = text.chars().next().unwrap_or(' ');
        let cells = if style.room == Room::Cell { 1 } else { 2 };
        // Another font may draw the same sign larger. Ghostty lets it into the next cell.
        let spills = foreign && glyph.x + glyph.width > f64::from(self.metrics.cell[0] * u16::from(cells));
        let fit = if colored {
            Some(&Fit::EMOJI)
        } else {
            icons::rule(first).or_else(|| (spills || is_symbol(first)).then_some(&Fit::SYMBOL))
        };
        let mut to = fit.map_or(glyph, |fit| fit.place(glyph, &self.metrics, cells));
        if fit.is_none_or(|fit| fit.sizing != Sizing::Stretch) {
            to.x += self.metrics.centering();
        }
        if colored {
            // It's a picture already, and stays sharp only in whole pixels.
            let [left, bottom] = [to.x.round(), to.y.round()];
            to.width = (to.x + to.width).round() - left;
            to.height = (to.y + to.height).round() - bottom;
            [to.x, to.y] = [left, bottom];
        }
        to
    }
}

/// The table that says which characters a font has.
struct Characters(Option<CFData>);

impl Characters {
    fn of(font: &CTFont) -> Self {
        Self(font.get_font_table(u32::from_be_bytes(*b"cmap")))
    }

    /// True as well when the table makes no sense, and only trying can tell.
    fn has(&self, character: char) -> bool {
        let table = self.0.as_ref().and_then(|table| Cmap::read(FontData::new(table.bytes())).ok());
        let glyph = |table: Cmap<'_>| table.best_subtable()?.2.map_codepoint(character);
        // The first glyph of a font is what it shows for what it doesn't have.
        table.is_none_or(|table| glyph(table).is_some_and(|glyph| glyph != GlyphId::NOTDEF))
    }
}

/// Whether text that takes two cells isn't an emoji, though it could be one: it says so, or it's
/// one of the six that Unicode has as text unless they say otherwise. All the others are emoji even
/// when a font for text has them, as Fira Code has 🌐 and ⚡. Ghostty takes the font's, and this is
/// where we differ on purpose.
fn is_text(text: &str) -> bool {
    text.ends_with('\u{fe0e}') || ["〰", "〽", "㊗", "㊙", "🈂", "🈷"].contains(&text)
}

/// The wide character that `text` is, if it's one. A narrow one may be drawn as a letter and its
/// accent, by a font whose table doesn't have the two together.
fn lone(text: &str, style: Style) -> Option<char> {
    let mut characters = text.chars();
    characters.next().filter(|_| style.room == Room::Wide && characters.next().is_none())
}

impl Face {
    fn new(base: &CTFont, bold: bool, italic: bool) -> Self {
        let wanted = |bold: bool, italic: bool| {
            let traits = if bold { kCTFontBoldTrait } else { 0 } | if italic { kCTFontItalicTrait } else { 0 };
            let font = base.clone_with_symbolic_traits(traits, traits)?;
            let has = font.symbolic_traits();
            (font.family_name() == base.family_name() && has.is_bold() >= bold && has.is_italic() >= italic)
                .then_some(font)
        };
        let outline = Some((base.pt_size() / 28.0).max(1.0));
        let (font, slanted, outline) = if !bold && !italic {
            (base.clone(), false, None)
        } else if let Some(font) = wanted(bold, italic) {
            (font, false, None)
        } else if let Some(font) = wanted(bold, false) {
            (font, italic, None)
        } else if let Some(font) = wanted(false, italic) {
            (font, false, outline)
        } else {
            (base.clone(), italic, outline)
        };
        Self { characters: Characters::of(&font), font, slanted, outline }
    }
}

pub fn is_installed(family: &str) -> bool {
    find(family, 1.0).is_some()
}

/// None when it's not installed: the system answers with another one.
fn find(family: &str, size: f64) -> Option<CTFont> {
    system::new_from_name(family, size).ok().filter(|font| font.family_name() == family)
}

/// Whether two fonts are the same but for the size.
fn same(one: &CTFont, other: &CTFont) -> bool {
    one.postscript_name() == other.postscript_name()
}

fn written_in(font: &CTFont, runs: &[Run]) -> bool {
    runs.iter().all(|run| same(&run.font, font))
}

/// The value of `kCTFontAttributeName`, which is not safe to read.
const FONT: &str = "NSFont";

fn typeset(text: &str, font: &CTFont) -> CTLine {
    let mut string = CFMutableAttributedString::new();
    string.replace_str(&CFString::new(text), CFRange::init(0, 0));
    let whole = CFRange::init(0, string.char_len());
    string.set_attribute(whole, CFString::from_static_string(FONT).as_concrete_TypeRef(), font);
    CTLine::new_with_attributed_string(string.as_concrete_TypeRef().cast_const().cast())
}

/// Turns text into glyphs. Those that `font` doesn't have come from fonts that the system picks.
pub fn shape(text: &str, font: &CTFont) -> Vec<Run> {
    let attribute = CFString::from_static_string(FONT);
    let runs = typeset(text, font).glyph_runs();
    let runs = runs.iter().filter_map(|run| {
        let font = run.attributes()?.find(&attribute)?.downcast::<CTFont>()?;
        let starts = run.string_indices().iter().map(|start| usize::try_from(*start).unwrap_or(0)).collect();
        Some(Run { font, glyphs: run.glyphs().into_owned(), places: run.positions().into_owned(), starts })
    });
    runs.collect()
}

/// Draws glyphs as they are, for no cell in particular. The offset is from the start of the line's
/// baseline.
pub fn draw_run(run: &Run) -> Image {
    let ink = ink(slice::from_ref(run));
    if ink.size.width <= 0.0 || ink.size.height <= 0.0 {
        return Image::default();
    }
    let [left, bottom] = [ink.origin.x.floor(), ink.origin.y.floor()];
    let far = [ink.origin.x + ink.size.width - left, ink.origin.y + ink.size.height - bottom];
    let size = far.map(|length| whole(length.ceil()));
    let colored = run.font.symbolic_traits() & kCTFontColorGlyphsTrait != 0;
    let canvas = Canvas::new(size.map(i16::unsigned_abs), colored);
    canvas.context.translate(-left, -bottom);
    run.font.draw_glyphs(&run.glyphs, &run.places, canvas.context.clone());
    let offset = [whole(left), -whole(bottom) - size[1]];
    Image { offset, size: size.map(i16::unsigned_abs), colored, pixels: canvas.pixels() }
}

/// The rectangle that the glyphs cover, from the start of the line's baseline.
fn ink(runs: &[Run]) -> CGRect {
    let boxes = runs.iter().flat_map(|run| {
        run.glyphs.iter().zip(&run.places).map(|(glyph, place)| {
            let mut ink = run.font.get_bounding_rects_for_glyphs(kCTFontHorizontalOrientation, &[*glyph]);
            ink.origin.x += place.x;
            ink.origin.y += place.y;
            ink
        })
    });
    let boxes = boxes.filter(|ink| ink.size.width > 0.0 && ink.size.height > 0.0);
    boxes.reduce(|a, b| around(&a, &b)).unwrap_or_else(|| rectangle([0.0; 2], [0.0; 2]))
}

fn around(a: &CGRect, b: &CGRect) -> CGRect {
    let [a, b] = [a, b].map(|r| (r.origin.x, r.origin.y, r.origin.x + r.size.width, r.origin.y + r.size.height));
    rectangle([a.0.min(b.0), a.1.min(b.1)], [a.2.max(b.2), a.3.max(b.3)])
}

fn rectangle([left, bottom]: [f64; 2], [right, top]: [f64; 2]) -> CGRect {
    CGRect::new(&CGPoint::new(left, bottom), &CGSize::new(right - left, top - bottom))
}

/// The box around `ink` once it leans.
fn lean(ink: CGRect, slant: f64) -> CGRect {
    let [bottom, top] = [ink.origin.y, ink.origin.y + ink.size.height];
    let [left, right] = [slant.mul_add(bottom, ink.origin.x), slant.mul_add(top, ink.origin.x + ink.size.width)];
    rectangle([left, bottom], [right, top])
}

/// How far `text` moves the pen.
pub fn advance(text: &str, font: &CTFont) -> f64 {
    typeset(text, font).get_typographic_bounds().width
}

fn measure(font: &CTFont) -> Design {
    let unit = font.pt_size() / f64::from(font.units_per_em());
    let table = |tag: &[u8; 4]| font.get_font_table(u32::from_be_bytes(*tag)).map(|data| data.bytes().to_vec());
    let [across, windows, lines] = [b"hhea", b"OS/2", b"post"].map(|tag| table(tag).unwrap_or_default());
    // The numbers in a font are two bytes, the highest first. A font without the table says zero.
    let raw =
        |table: &[u8], at: usize| table.get(at..at + 2).map_or(0, |bytes| i16::from_be_bytes([bytes[0], bytes[1]]));
    let number = |table: &[u8], at: usize| f64::from(raw(table, at)) * unit;
    // A bit in OS/2 says to trust its own ascent, descent and gap, in the same order as in hhea.
    let (table, at) = if raw(&windows, 62) & 1 << 7 == 0 { (&across, 4) } else { (&windows, 68) };
    let [ascent, descent, gap] = [0, 2, 4].map(|next| number(table, at + next));
    // Without a thickness, a line is a little thinner than a letter's, and in the usual place.
    let usual = 0.15 * font.x_height();
    let line = |[top, thickness]: [f64; 2], place: f64| {
        if thickness > 0.0 { [top, thickness] } else { [if top == 0.0 { place } else { top }, usual] }
    };
    Design {
        advance: advance("M", font),
        ascent,
        descent,
        gap,
        cap_height: font.cap_height(),
        underline: line([8, 10].map(|at| number(&lines, at)), -usual),
        strikethrough: line([28, 26].map(|at| number(&windows, at)), f64::midpoint(font.x_height(), usual)),
    }
}

/// Characters that may use the blank cell after them, as a sign or an icon does.
pub const fn is_symbol(character: char) -> bool {
    matches!(
        character,
        '\u{2190}'..='\u{21ff}' // arrows
            | '\u{2460}'..='\u{24ff}' // letters and numbers in circles
            | '\u{2600}'..='\u{27bf}' // miscellaneous, and dingbats
            | '\u{e000}'..='\u{f8ff}' // for private use, as icons are
            | '\u{1f100}'..='\u{1f64f}' // more circles, pictographs and faces
            | '\u{1f680}'..='\u{1f6ff}' // transport
            | '\u{f0000}'..='\u{10fffd}'
    )
}

#[expect(clippy::cast_possible_truncation, reason = "a character is a few dozen pixels")]
const fn whole(length: f64) -> i16 {
    length as i16
}

/// Somewhere to draw. Coordinates are pixels, from the lower left corner and up.
pub struct Canvas {
    /// It draws in `bytes`, so it comes first here, to go first.
    context: CGContext,
    /// Memory of ours: what the system would give is a mapping for each canvas, and threads that
    /// draw at the same time wait for each other to make and undo theirs.
    bytes: Vec<u8>,
    colored: bool,
}

impl Canvas {
    /// Four bytes a pixel, blue first and alpha last.
    const COLORS: u32 = 2 | 2 << 12;
    /// One byte, the alpha.
    const ALPHA: u32 = 7;

    fn new(size: [u16; 2], colored: bool) -> Self {
        let [width, height] = size.map(usize::from);
        let name = if colored { "kCGColorSpaceSRGB" } else { "kCGColorSpaceLinearGray" };
        let name = CFString::from_static_string(name);
        let space = CGColorSpace::create_with_name(name.as_concrete_TypeRef()).expect("every Mac has it");
        let (depth, format) = if colored { (4, Self::COLORS) } else { (1, Self::ALPHA) };
        let mut bytes = vec![0; width * height * depth];
        // Core Graphics keeps this pointer, and its crate asks for no unsafe code to take it. It holds
        // because `bytes` never grows, and outlives `context` in `Canvas` and in `pixels`.
        let memory = Some(bytes.as_mut_ptr().cast());
        let context = CGContext::create_bitmap_context(memory, width, height, 8, width * depth, &space, format);
        context.set_allows_antialiasing(true);
        context.set_should_antialias(true);
        // Letters go exactly where they are told, and no bolder than they are.
        context.set_should_smooth_fonts(false);
        context.set_allows_font_subpixel_positioning(true);
        context.set_should_subpixel_position_fonts(true);
        context.set_allows_font_subpixel_quantization(false);
        context.set_should_subpixel_quantize_fonts(false);
        if colored {
            context.set_rgb_fill_color(1.0, 1.0, 1.0, 1.0);
        } else {
            context.set_gray_fill_color(1.0, 1.0);
            context.set_rgb_stroke_color(1.0, 1.0, 1.0, 1.0);
        }
        Self { context, bytes, colored }
    }

    /// One that counts from the upper left corner and down, as the screen does.
    pub fn upside_down(size: [u16; 2]) -> Self {
        let canvas = Self::new(size, false);
        canvas.context.translate(0.0, size[1].into());
        canvas.context.scale(1.0, -1.0);
        canvas
    }

    pub fn fill(&self, [left, right]: [f64; 2], [top, bottom]: [f64; 2], shade: f64) {
        self.context.set_gray_fill_color(1.0, shade);
        self.context.fill_rect(rectangle([left, top], [right, bottom]));
        self.context.set_gray_fill_color(1.0, 1.0);
    }

    pub fn start(&self, [x, y]: [f64; 2]) {
        self.context.begin_path();
        self.context.move_to_point(x, y);
    }

    pub fn line(&self, [x, y]: [f64; 2]) {
        self.context.add_line_to_point(x, y);
    }

    pub fn curve(&self, [x1, y1]: [f64; 2], [x2, y2]: [f64; 2], [x, y]: [f64; 2]) {
        self.context.add_curve_to_point(x1, y1, x2, y2, x, y);
    }

    pub fn fill_path(&self) {
        self.context.fill_path();
    }

    pub fn dot(&self, [x, y]: [f64; 2], radius: f64) {
        self.context.fill_ellipse_in_rect(rectangle([x - radius, y - radius], [x + radius, y + radius]));
    }

    pub fn stroke(&self, thickness: f64) {
        self.context.set_line_width(thickness);
        self.context.stroke_path();
    }

    /// As an [`Image`] has them, from the upper left corner.
    pub fn pixels(self) -> Vec<u8> {
        let Self { context, mut bytes, colored } = self;
        drop(context);
        if colored {
            bytes.as_chunks_mut().0.iter_mut().for_each(|[b, _, r, _]: &mut [u8; 4]| std::mem::swap(b, r));
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Style = Style { bold: false, italic: false, room: Room::Cell };

    /// What a good font on a screen of twice the density makes of 24 points.
    fn font() -> Font {
        Font::new(48.0)
    }

    /// Where the image starts and ends, from the left of its cell.
    fn span(image: &Image) -> [i32; 2] {
        let left = i32::from(image.offset[0]);
        [left, left + i32::from(image.size[0])]
    }

    fn ink(image: &Image) -> u32 {
        let step = if image.colored { 4 } else { 1 };
        image.pixels.iter().skip(step - 1).step_by(step).map(|alpha| u32::from(*alpha)).sum::<u32>() / 255
    }

    #[test]
    fn a_sign_that_could_be_an_emoji_stays_in_its_cell_as_text() {
        let font = font();
        let cell = i32::from(font.metrics().cell[0]);
        for text in ["⏺", "⏸", "⏹", "⏵", "✔", "⚠", "✳", "●"] {
            let image = font.draw(text, PLAIN);
            assert!(!image.colored, "{text} has the color of the text");
            let [left, right] = span(&image);
            assert!(left >= -1 && right <= cell + 1, "{text} goes from {left} to {right} in a cell of {cell}");
        }
    }

    #[test]
    fn a_letter_and_its_accent_look_the_same_together_and_apart() {
        let font = font();
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let draw = |text| font.draw(text, Style { bold, italic, ..PLAIN });
            for (whole, parts) in [("á", "a\u{301}"), ("ç", "c\u{327}"), ("ã", "a\u{303}"), ("ô", "o\u{302}")] {
                assert!(ink(&draw(whole)) > ink(&draw(&parts[..1])), "{whole} has more to it than its letter");
                assert_eq!(draw(whole), draw(parts), "{whole}");
            }
        }
    }

    #[test]
    fn an_emoji_brings_its_colors_and_fills_two_cells() {
        let font = font();
        let image = font.draw("👋", Style { room: Room::Wide, ..PLAIN });
        let cell = i32::from(font.metrics().cell[0]);
        assert!(image.colored);
        let [left, right] = span(&image);
        assert!(left >= 0 && right <= 2 * cell && right - left > cell * 3 / 2, "from {left} to {right}");
    }

    #[test]
    fn a_character_comes_from_the_font_that_ghostty_takes_it_from() {
        let font = font();
        let or = |family| if find("JuliaMono", 26.0).is_some() { "JuliaMono" } else { family };
        // From `ghostty +show-face`, one character at a time, with JuliaMono and without it.
        for (family, text, room) in [
            ("FiraCode Nerd Font", "⌘", Room::Cell),
            ("JetBrains Mono", "⚠", Room::Cell),
            ("JetBrains Mono", "✶", Room::Cell),
            (or("Menlo"), "✻", Room::Cell),
            (or("Menlo"), "✽", Room::Cell),
            (or("Menlo"), "✳", Room::Cell),
            (or("Menlo"), "✢", Room::Cell),
            (or("STIX Two Math"), "⏺", Room::Cell),
            (or("STIX Two Math"), "⏸", Room::Cell),
            (or("STIX Two Math"), "⏹", Room::Cell),
            (or("STIX Two Math"), "⎿", Room::Cell),
            (or("STIX Two Math"), "ℹ", Room::Cell),
            ("Apple Color Emoji", "☕", Room::Wide),
            ("Apple Color Emoji", "⚡\u{fe0f}", Room::Wide),
        ] {
            let (runs, _) = font.find(text, Style { room, ..PLAIN });
            assert_eq!(runs[0].font.family_name(), family, "{text}");
        }
    }

    #[test]
    fn an_emoji_has_colors_unless_it_is_text_by_default_or_says_so() {
        let font = font();
        for (bold, italic) in [(false, false), (true, false), (false, true), (true, true)] {
            let colored = |text, room| font.draw(text, Style { bold, italic, room }).colored;
            for text in
                ["🌐", "⚡", "✅", "💀", "🇧🇷", "❤\u{fe0f}", "㊗\u{fe0f}", "✳\u{fe0f}", "❇\u{fe0f}", "*\u{fe0f}\u{20e3}"]
            {
                assert!(colored(text, Room::Wide), "{text}, bold {bold}, italic {italic}");
            }
            for text in ["🌐\u{fe0e}", "⚡\u{fe0e}", "〰", "〽", "㊗", "㊙", "🈂", "🈷", "水"] {
                assert!(!colored(text, Room::Wide), "{text}, bold {bold}, italic {italic}");
            }
            // The last six are what Claude Code shows while it works.
            for text in ["❤", "☀", "✔", "❇", "⏺", "⏸", "⏹", "·", "✢", "✳", "✶", "✻", "✽"] {
                for room in [Room::Cell, Room::Spare] {
                    assert!(!colored(text, room), "{text}, bold {bold}, italic {italic}");
                }
            }
        }
    }

    #[test]
    fn a_wide_icon_uses_the_blank_cell_or_shrinks_but_is_never_cut() {
        let font = font();
        let cell = i32::from(font.metrics().cell[0]);
        let folder = |room| font.draw("\u{f07c}", Style { room, ..PLAIN });
        let [left, right] = span(&folder(Room::Spare));
        assert!(left >= 0 && right > cell && right <= 2 * cell, "from {left} to {right}");
        let [left, right] = span(&folder(Room::Cell));
        assert!(left >= -1 && right <= cell + 1, "from {left} to {right}");
        // Nothing touches the border of the image with all its strength: it ends there by itself.
        let image = folder(Room::Spare);
        let row = usize::from(image.size[0]);
        assert!(image.pixels.chunks(row).any(|row| row[row.len() - 1] < 255));
    }

    #[test]
    fn a_bold_icon_is_not_fattened() {
        let font = font();
        if font.faces[1][0].font.postscript_name() == font.faces[0][0].font.postscript_name() {
            return; // no bold to compare with on this Mac
        }
        for icon in ["\u{f09b}", "\u{e7a8}", "\u{f489}"] {
            let [plain, bold] = [false, true].map(|bold| ink(&font.draw(icon, Style { bold, ..PLAIN })));
            assert!(bold.abs_diff(plain) * 20 <= plain, "{plain} pixels of ink became {bold}");
        }
        let [plain, bold] = [false, true].map(|bold| ink(&font.draw("a", Style { bold, ..PLAIN })));
        assert!(bold * 5 > plain * 6, "a bold letter is another matter: {plain} and {bold}");
    }

    #[test]
    fn a_sign_from_another_font_is_the_same_in_every_style() {
        let font = font();
        for text in ["⏺", "⎿", "✻"] {
            let plain = font.draw(text, PLAIN);
            assert_eq!(font.draw(text, Style { bold: true, ..PLAIN }), plain, "{text} in bold");
            assert_eq!(font.draw(text, Style { italic: true, ..PLAIN }), plain, "{text} in italic");
        }
    }

    #[test]
    fn an_italic_leans_in_a_straight_line() {
        let image = font().draw("|", Style { italic: true, ..PLAIN });
        let centers: Vec<f64> = image
            .pixels
            .chunks(usize::from(image.size[0]))
            .map(|row| {
                let ink = row.iter().map(|ink| f64::from(*ink));
                let weighed: f64 = (0..image.size[0]).map(f64::from).zip(ink.clone()).map(|(x, ink)| x * ink).sum();
                weighed / ink.sum::<f64>()
            })
            .collect();
        // Slanting the finished picture gives steps of a whole pixel, one each four rows.
        for rows in centers[2..centers.len() - 2].windows(2) {
            assert!((rows[0] - rows[1] - SLANT).abs() < 0.05, "a step of {} pixels", rows[0] - rows[1]);
        }
    }

    #[test]
    fn a_letter_the_font_lacks_comes_from_another() {
        let font = font();
        for text in ["日", "한", "👨‍👩‍👧"] {
            assert!(ink(&font.draw(text, Style { room: Room::Wide, ..PLAIN })) > 100, "{text}");
        }
        assert!(ink(&font.draw("⏵", PLAIN)) > 20);
        assert_eq!(font.draw(" ", PLAIN), Image::default());
    }
}
