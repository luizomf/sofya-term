//! What Core Text and Core Graphics do for the letters: which fonts there are, how text becomes glyphs, and
//! how those become pixels. `linux/typeface.rs` has the same names.

use core_foundation::{
    array::CFArray,
    attributed_string::CFMutableAttributedString,
    base::{CFRange, CFType, TCFType},
    data::CFData,
    dictionary::CFDictionary,
    number::CFNumber,
    string::CFString,
};
pub use core_graphics::geometry::CGPoint as Point;
use core_graphics::{
    color_space::CGColorSpace,
    context::{CGContext, CGTextDrawingMode},
    geometry::{CGAffineTransform, CGPoint, CGRect, CGSize},
};
pub use core_text::font::CTFont as Typeface;
use core_text::{
    font::{self as system, CTFont, kCTFontSystemFontType},
    font_descriptor::{
        SymbolicTraitAccessors, kCTFontBoldTrait, kCTFontColorGlyphsTrait, kCTFontHorizontalOrientation,
        kCTFontItalicTrait, new_from_attributes,
    },
    line::CTLine,
};
use read_fonts::{FontData, FontRead, tables::cmap::Cmap, types::GlyphId};

use crate::{
    fit::{Area, Design},
    label::Cut,
};

/// After the one in the settings. The first one installed wins.
pub const FAMILIES: [&str; 2] = ["FiraCode Nerd Font", "Menlo"];
/// For what it doesn't have, before anything the system may suggest: these keep to a grid. Only
/// the first is asked for a bold or an italic, as in Ghostty, which brings its own copy of it.
pub const STYLED_FALLBACK: &str = "JetBrains Mono";
/// Ghostty asks every font that has the character, and takes the one with the most glyphs among
/// those that keep to a grid: that's `JuliaMono` where it's installed. The last one doesn't, and is
/// where Ghostty finds ⏺, ⎿ and ℹ on a Mac with no more fonts than it came with.
pub const FALLBACKS: [&str; 3] = ["JuliaMono", "Menlo", "STIX Two Math"];
const EMOJI: &str = "Apple Color Emoji";
/// How many threads draw, if there are cores for so many.
pub const AT_ONCE: usize = 8;

/// Glyphs of one font, each with its place on the line.
pub struct Run {
    pub font: CTFont,
    pub glyphs: Vec<u16>,
    pub places: Vec<CGPoint>,
    /// Where the text of each glyph starts, in UTF-16 units.
    pub starts: Vec<usize>,
}

/// How to draw glyphs that take a rectangle, in this order: the corner `from` where it begins goes to `at`, and it takes
/// another size on the way.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub at: [f64; 2],
    pub scale: [f64; 2],
    pub from: [f64; 2],
    /// How far each pixel up goes to the right.
    pub slant: f64,
    /// How thick a line around the letters makes them bold.
    pub outline: Option<f64>,
}

/// The table that says which characters a font has.
pub struct Characters(Option<CFData>);

impl Characters {
    pub fn of(font: &CTFont) -> Self {
        Self(font.get_font_table(u32::from_be_bytes(*b"cmap")))
    }

    /// True as well when the table makes no sense, and only trying can tell.
    pub fn has(&self, character: char) -> bool {
        let table = self.0.as_ref().and_then(|table| Cmap::read(FontData::new(table.bytes())).ok());
        let glyph = |table: Cmap<'_>| table.best_subtable()?.2.map_codepoint(character);
        // The first glyph of a font is what it shows for what it doesn't have.
        table.is_none_or(|table| glyph(table).is_some_and(|glyph| glyph != GlyphId::NOTDEF))
    }
}

/// None when it's not installed: the system answers with another one.
pub fn find(family: &str, size: f64) -> Option<CTFont> {
    system::new_from_name(family, size).ok().filter(|font| font.family_name() == family)
}

pub fn emoji(size: f64) -> Option<Typeface> {
    system::new_from_name(EMOJI, size).ok()
}

/// The one of the same family with this weight and this slant. None if it has none.
pub fn styled(base: &Typeface, bold: bool, italic: bool) -> Option<Typeface> {
    let traits = if bold { kCTFontBoldTrait } else { 0 } | if italic { kCTFontItalicTrait } else { 0 };
    let font = base.clone_with_symbolic_traits(traits, traits)?;
    let has = font.symbolic_traits();
    (font.family_name() == base.family_name() && has.is_bold() >= bold && has.is_italic() >= italic).then_some(font)
}

/// The same with another size, in pixels.
pub fn sized(font: &Typeface, size: f64) -> Typeface {
    font.clone_with_font_size(size)
}

pub fn size(font: &Typeface) -> f64 {
    font.pt_size()
}

/// It tells a font from all others, but for the size.
pub fn name(font: &Typeface) -> String {
    font.postscript_name()
}

pub fn x_height(font: &Typeface) -> f64 {
    font.x_height()
}

pub fn cap_height(font: &Typeface) -> f64 {
    font.cap_height()
}

/// Whether its glyphs bring their own colors.
pub fn is_colored(font: &Typeface) -> bool {
    font.symbolic_traits() & kCTFontColorGlyphsTrait != 0
}

/// The rectangle that a glyph covers, from its origin.
pub fn bounds(font: &Typeface, glyph: u16) -> Area {
    let CGRect { origin, size } = font.get_bounding_rects_for_glyphs(kCTFontHorizontalOrientation, &[glyph]);
    Area { x: origin.x, y: origin.y, width: size.width, height: size.height }
}

/// The names of the attributes of a font, as the system's constants have them: those are not safe to read.
const USAGE: &str = "NSCTFontUIUsageAttribute";
const FEATURES: &str = "NSCTFontFeatureSettingsAttribute";
/// The usage that the system's own font of medium weight has.
const MEDIUM: &str = "CTFontMediumUsage";
/// `kNumberSpacingType` and `kMonospacedNumbersSelector`.
const DIGITS: [(&str, i32); 2] = [("CTFeatureTypeIdentifier", 6), ("CTFeatureSelectorIdentifier", 0)];

/// The system's own font, so large in pixels.
pub fn system_font(cut: Cut, size: f64) -> Typeface {
    let regular = system::new_ui_font_for_language(kCTFontSystemFontType, size, None);
    let with = |name: &'static str, value: CFType| CFDictionary::from_CFType_pairs(&[(CFString::new(name), value)]);
    match cut {
        Cut::Regular => regular,
        Cut::Medium => {
            let usage = with(USAGE, CFString::new(MEDIUM).as_CFType());
            system::new_from_descriptor(&new_from_attributes(&usage), size)
        }
        Cut::Digits => {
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

/// How far `text` moves the pen.
pub fn advance(text: &str, font: &CTFont) -> f64 {
    typeset(text, font).get_typographic_bounds().width
}

/// What it says about itself.
pub fn measure(font: &CTFont) -> Design {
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

    pub fn new(size: [u16; 2], colored: bool) -> Self {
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

    pub fn draw(&self, runs: &[Run], Placed { at, scale, from, slant, outline }: &Placed) {
        let context = &self.context;
        if let Some(line) = outline {
            context.set_text_drawing_mode(CGTextDrawingMode::CGTextFillStroke);
            context.set_line_width(*line);
        }
        context.translate(at[0], at[1]);
        context.scale(scale[0], scale[1]);
        context.translate(-from[0], -from[1]);
        context.concat_ctm(CGAffineTransform::new(1.0, 0.0, *slant, 1.0, 0.0, 0.0));
        for run in runs {
            run.font.draw_glyphs(&run.glyphs, &run.places, context.clone());
        }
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

    /// As an [`Image`](crate::font::Image) has them, from the upper left corner.
    pub fn pixels(self) -> Vec<u8> {
        let Self { context, mut bytes, colored } = self;
        drop(context);
        if colored {
            bytes.as_chunks_mut().0.iter_mut().for_each(|[b, _, r, _]: &mut [u8; 4]| std::mem::swap(b, r));
        }
        bytes
    }
}

fn rectangle([left, bottom]: [f64; 2], [right, top]: [f64; 2]) -> CGRect {
    CGRect::new(&CGPoint::new(left, bottom), &CGSize::new(right - left, top - bottom))
}
