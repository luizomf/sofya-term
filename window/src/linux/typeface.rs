//! What Pango and Cairo do for the letters, as every desktop on Linux has them: which fonts there are, how text
//! becomes glyphs, and how those become pixels. `../typeface.rs` has the same names, for a Mac.

use std::{
    cell::RefCell,
    collections::HashMap,
    env,
    rc::Rc,
    sync::{Mutex, PoisonError},
};

use cairo::{Antialias, FontOptions, Format, HintMetrics, HintStyle, ImageSurface};
use pango::{
    AttrFontFeatures, AttrList, FontDescription, FontMask, GlyphString, Language, SCALE, Weight,
    prelude::{FontExt as _, FontFaceExt as _, FontFamilyExt as _, FontMapExt as _},
};

use crate::{
    fit::{Area, Design},
    label::Cut,
};

/// After the one in the settings. The first one installed wins, and the last is whatever the desktop has for that.
pub const FAMILIES: [&str; 4] = ["FiraCode Nerd Font", "JetBrainsMono Nerd Font", "JetBrains Mono", "monospace"];
/// For what it doesn't have, before anything the system may suggest: these keep to a grid. Only
/// the first is asked for a bold or an italic.
pub const STYLED_FALLBACK: &str = "JetBrains Mono";
pub const FALLBACKS: [&str; 3] = ["JuliaMono", "DejaVu Sans Mono", "Noto Sans Symbols 2"];
/// By what name the system knows its font for emoji.
const EMOJI: [&str; 2] = ["Noto Color Emoji", "emoji"];
/// That any of those has.
const FACE: char = '😀';
/// The name of the system's own font: for Pango `system-ui` is another one than for the other programs of a desktop.
const OWN: &str = "sans";
/// How many threads draw. More would only wait for each other, as `alone` has them do: a thousand new characters took seven
/// of them ten times as long.
pub const AT_ONCE: usize = 1;
/// Digits that are all as wide as each other.
const DIGITS: &str = "tnum";
const MOST_KNOWN: usize = 200;
/// Pango has some numbers of its own for a glyph that isn't there, or that shows nothing.
const EMPTY: u32 = 0x0fff_ffff;
const UNKNOWN: u32 = 0x1000_0000;

thread_local! {
    /// Pango knows its fonts by thread.
    static FONTS: pango::Context = fonts();
    /// What Pango chose so far.
    static KNOWN: RefCell<HashMap<pango::Font, Typeface>> = RefCell::default();
    /// Whether a font has colors, by name.
    static COLORED: RefCell<HashMap<String, bool>> = RefCell::default();
}

/// Does this while no other thread does something like it. Each has fonts of its own, and yet Cairo gives threads that read
/// one font at the same time the outlines of each other, or none.
fn alone<T>(ask: impl FnOnce() -> T) -> T {
    static ONE: Mutex<()> = Mutex::new(());
    let _turn = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    ask()
}

/// Letters go exactly where they are told, and are drawn as their font has them.
fn fonts() -> pango::Context {
    let context = pangocairo::FontMap::default().create_context();
    if let Ok(mut options) = FontOptions::new() {
        options.set_antialias(Antialias::Gray);
        options.set_hint_style(HintStyle::None);
        options.set_hint_metrics(HintMetrics::Off);
        pangocairo::functions::context_set_font_options(&context, Some(&options));
    }
    context.set_round_glyph_positions(false);
    let locale =
        ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().find_map(|name| env::var(name).ok().filter(|it| !it.is_empty()));
    context.set_language(Some(&Language::from_string(language(locale.as_deref().unwrap_or_default()))));
    context
}

/// Of this locale. Pango asks the C library, which knows none in a program that never told it to look, and with none any
/// font will do for a script: Korean came in the parts of its letters.
fn language(locale: &str) -> &str {
    let language = locale.split(['.', '@']).next().unwrap_or_default();
    if ["", "C", "POSIX"].contains(&language) { "en" } else { language }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// A font with its size.
#[derive(Clone)]
pub struct Typeface {
    font: pango::Font,
    /// What finds it again. A size there is in units of Pango's.
    description: FontDescription,
    /// See `name`.
    name: Rc<str>,
    digits: bool,
}

impl Typeface {
    /// The nearest that there is.
    fn load(mut description: FontDescription, size: f64) -> Option<Self> {
        description.set_absolute_size(size * f64::from(SCALE));
        let font = FONTS.with(|fonts| alone(|| fonts.load_font(&description)))?;
        Some(Self { name: named(&font), font, description, digits: false })
    }

    /// Of one that Pango chose. It gives the same one each time, and to describe it takes longer than to set a word in it.
    fn of(font: pango::Font) -> Self {
        let describe = |font: &pango::Font| Self {
            description: font.describe_with_absolute_size(),
            name: named(font),
            font: font.clone(),
            digits: false,
        };
        KNOWN.with_borrow_mut(|known| {
            if known.len() > MOST_KNOWN {
                known.clear(); // each size has its own, and those of before are of no use
            }
            known.entry(font).or_insert_with_key(describe).clone()
        })
    }

    fn family(&self) -> String {
        self.font.describe().family().unwrap_or_default().into()
    }
}

/// Glyphs of one font, each with its place on the line.
pub struct Run {
    pub font: Typeface,
    pub glyphs: Vec<u16>,
    pub places: Vec<Point>,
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

/// Which characters a font has.
pub struct Characters(pango::Font);

impl Characters {
    pub fn of(font: &Typeface) -> Self {
        Self(font.font.clone())
    }

    pub fn has(&self, character: char) -> bool {
        alone(|| self.0.has_char(character))
    }
}

/// This family, and after it what the desktop has for `monospace`. What a font lacks comes from the ones after it, and the
/// system's order for one that it knows nothing of doesn't begin with those that keep to a grid.
fn followed(family: &str) -> String {
    format!("{family},monospace")
}

/// None when it's not installed: the system answers with another one.
pub fn find(family: &str, size: f64) -> Option<Typeface> {
    let is_it = |found: &pango::FontFamily| found.name().eq_ignore_ascii_case(family);
    if !FONTS.with(|fonts| alone(|| fonts.list_families().iter().any(is_it))) {
        return None;
    }
    let mut description = FontDescription::new();
    description.set_family(&followed(family));
    Typeface::load(description, size)
}

pub fn emoji(size: f64) -> Option<Typeface> {
    let named = EMOJI.iter().find_map(|family| find(family, size));
    named.or_else(|| Typeface::load(FontDescription::from_string(EMOJI[1]), size))
}

/// The system's own font, so large in pixels.
pub fn system_font(cut: Cut, size: f64) -> Typeface {
    let mut description = FontDescription::from_string(OWN);
    if cut == Cut::Medium {
        description.set_weight(Weight::Medium);
    }
    let font = Typeface::load(description, size).expect("the system has a font");
    Typeface { digits: cut == Cut::Digits, ..font }
}

/// The one of the same family with this weight and this slant. None if it has none: Pango would slant or fatten another.
pub fn styled(base: &Typeface, bold: bool, italic: bool) -> Option<Typeface> {
    let own = base.font.describe();
    let family = base.family();
    let faces = FONTS.with(|fonts| {
        alone(|| Some(fonts.list_families().iter().find(|one| one.name() == family.as_str())?.list_faces()))
    })?;
    let is_it = |found: &FontDescription| {
        (found.weight() >= Weight::Semibold) == bold
            && (found.style() != pango::Style::Normal) == italic
            && found.stretch() == own.stretch()
    };
    let far = |found: &FontDescription| {
        let wanted = if bold { Weight::Bold } else { own.weight() };
        number(found.weight()).abs_diff(number(wanted))
    };
    let real = faces.iter().filter(|face| !face.is_synthesized()).map(pango::prelude::FontFaceExt::describe);
    let mut found = real.filter(is_it).min_by_key(far)?;
    found.set_family(&followed(&family));
    Typeface::load(found, size(base))
}

/// The same with another size, in pixels.
pub fn sized(font: &Typeface, size: f64) -> Typeface {
    let other = Typeface::load(font.description.clone(), size);
    other.map_or_else(|| font.clone(), |other| Typeface { digits: font.digits, ..other })
}

pub fn size(font: &Typeface) -> f64 {
    pixels(font.description.size())
}

/// It tells a font from all others, but for the size.
pub fn name(font: &Typeface) -> String {
    font.name.as_ref().into()
}

fn named(font: &pango::Font) -> Rc<str> {
    let mut description = font.describe();
    description.unset_fields(FontMask::SIZE | FontMask::VARIATIONS); // a font may have a cut for each size
    description.to_string().into()
}

pub fn x_height(font: &Typeface) -> f64 {
    height("x", font)
}

pub fn cap_height(font: &Typeface) -> f64 {
    height("H", font)
}

/// Of a letter, from the line that it stands on.
fn height(letter: &str, font: &Typeface) -> f64 {
    let runs = shape(letter, font);
    let ink = runs.first().and_then(|run| Some(bounds(&run.font, *run.glyphs.first()?)));
    ink.map_or(0.0, |ink| ink.y + ink.height)
}

/// Whether its glyphs bring their own colors: those that have none take the color that they're painted with.
pub fn is_colored(font: &Typeface) -> bool {
    let look = || {
        let runs = shape(&FACE.to_string(), font);
        let own = runs.iter().all(|run| name(&run.font) == name(font));
        if !own || !Characters::of(font).has(FACE) {
            return false;
        }
        let side = 32.0;
        let small = runs.into_iter().map(|run| Run { font: sized(&run.font, side), ..run }).collect::<Vec<_>>();
        let canvas = Canvas::new([64, 64], true);
        canvas.draw(&small, &Placed { at: [8.0, 16.0], scale: [1.0; 2], from: [0.0; 2], slant: 0.0, outline: None });
        // Painted in white, they'd have as much of each color as they cover.
        canvas.pixels().as_chunks().0.iter().any(|[r, g, b, a]: &[u8; 4]| r != a || g != a || b != a)
    };
    let key = name(font);
    if let Some(known) = COLORED.with_borrow(|known| known.get(&key).copied()) {
        return known;
    }
    let colored = look();
    COLORED.with_borrow_mut(|known| known.insert(key, colored));
    colored
}

/// The rectangle that a glyph covers, from its origin.
pub fn bounds(font: &Typeface, glyph: u16) -> Area {
    let (ink, _) = alone(|| font.font.glyph_extents(glyph.into()));
    let [x, y, width, height] = [ink.x(), ink.y(), ink.width(), ink.height()].map(pixels);
    Area { x, y: -(y + height), width, height }
}

fn typeset(text: &str, font: &Typeface) -> pango::Layout {
    let layout = FONTS.with(pango::Layout::new);
    layout.set_font_description(Some(&font.description));
    layout.set_single_paragraph_mode(true);
    if font.digits {
        let attributes = AttrList::new();
        attributes.insert(AttrFontFeatures::new(DIGITS));
        layout.set_attributes(Some(&attributes));
    }
    layout.set_text(text);
    layout
}

/// Turns text into glyphs. Those that `font` doesn't have come from fonts that the system picks.
pub fn shape(text: &str, font: &Typeface) -> Vec<Run> {
    let Some(items) = alone(|| Some(typeset(text, font).line_readonly(0)?.runs())) else { return vec![] };
    let mut pen = 0;
    let mut runs = vec![];
    for item in items {
        let start = usize::try_from(item.item().offset()).unwrap_or(0);
        let shaped = item.glyph_string();
        let mut run =
            Run { font: Typeface::of(item.item().analysis().font()), glyphs: vec![], places: vec![], starts: vec![] };
        for (glyph, cluster) in shaped.glyph_info().iter().zip(shaped.log_clusters()) {
            let geometry = glyph.geometry();
            if glyph.glyph() != EMPTY {
                // One that no font has is drawn as the first of this one, which stands for that.
                let known = if glyph.glyph() & UNKNOWN == 0 { glyph.glyph() } else { 0 };
                run.glyphs.push(u16::try_from(known).unwrap_or(0));
                run.places.push(Point::new(pixels(pen + geometry.x_offset()), -pixels(geometry.y_offset())));
                let before = text.get(..start + usize::try_from(*cluster).unwrap_or(0)).unwrap_or(text);
                run.starts.push(before.encode_utf16().count());
            }
            pen += geometry.width();
        }
        runs.push(run);
    }
    runs
}

/// How far `text` moves the pen.
pub fn advance(text: &str, font: &Typeface) -> f64 {
    pixels(alone(|| typeset(text, font).extents().1.width()))
}

/// What it says about itself.
pub fn measure(font: &Typeface) -> Design {
    let said = alone(|| font.font.metrics(None));
    let [ascent, descent, height] = [said.ascent(), said.descent(), said.height()].map(pixels);
    let [underline, strikethrough] = [
        [said.underline_position(), said.underline_thickness()],
        [said.strikethrough_position(), said.strikethrough_thickness()],
    ];
    Design {
        advance: advance("M", font),
        ascent,
        descent: -descent,
        gap: (height - ascent - descent).max(0.0),
        cap_height: cap_height(font),
        underline: underline.map(pixels),
        strikethrough: strikethrough.map(pixels),
    }
}

/// From units of Pango's.
fn pixels(length: i32) -> f64 {
    f64::from(length) / f64::from(SCALE)
}

/// As CSS has it: 400 is regular, and 700 is bold.
const fn number(weight: Weight) -> i32 {
    match weight {
        Weight::Thin => 100,
        Weight::Ultralight => 200,
        Weight::Light => 300,
        Weight::Semilight => 350,
        Weight::Book => 380,
        Weight::Medium => 500,
        Weight::Semibold => 600,
        Weight::Bold => 700,
        Weight::Ultrabold => 800,
        Weight::Heavy => 900,
        Weight::Ultraheavy => 1000,
        Weight::__Unknown(weight) => weight,
        _ => 400,
    }
}

/// Somewhere to draw. Coordinates are pixels, from the lower left corner and up.
pub struct Canvas {
    context: cairo::Context,
    size: [u16; 2],
    colored: bool,
}

impl Canvas {
    pub fn new(size: [u16; 2], colored: bool) -> Self {
        let canvas = Self::upright(size, colored);
        canvas.context.translate(0.0, size[1].into());
        canvas.context.scale(1.0, -1.0);
        canvas
    }

    /// One that counts from the upper left corner and down, as the screen does.
    pub fn upside_down(size: [u16; 2]) -> Self {
        Self::upright(size, false)
    }

    fn upright(size: [u16; 2], colored: bool) -> Self {
        let [width, height] = size.map(i32::from);
        let format = if colored { Format::ARgb32 } else { Format::A8 };
        // It fails only with no memory left.
        let surface = ImageSurface::create(format, width, height).expect("a character is small");
        let context = cairo::Context::new(&surface).expect("the surface is there");
        context.set_antialias(Antialias::Best);
        context.set_source_rgba(1.0, 1.0, 1.0, 1.0);
        Self { context, size, colored }
    }

    pub fn draw(&self, runs: &[Run], Placed { at, scale, from, slant, outline }: &Placed) {
        let context = &self.context;
        context.translate(at[0], at[1]);
        context.scale(scale[0], scale[1]);
        context.translate(-from[0], -from[1]);
        context.transform(cairo::Matrix::new(1.0, 0.0, *slant, 1.0, 0.0, 0.0));
        alone(|| {
            for run in runs {
                for (glyph, place) in run.glyphs.iter().zip(&run.places) {
                    self.within(|| self.put(&run.font.font, *glyph, *place));
                }
            }
        });
        if !self.colored {
            done(context.fill_preserve());
            if let Some(line) = outline {
                context.set_line_width(*line);
                done(context.stroke_preserve());
            }
            context.new_path();
        }
    }

    /// Draws a glyph with colors, or has the outline of one that has none for whoever fills it. Not its picture: Cairo keeps
    /// those only for some places in a pixel.
    fn put(&self, font: &pango::Font, glyph: u16, Point { x, y }: Point) {
        let mut one = GlyphString::new();
        one.set_size(1);
        let info = &mut one.glyph_info_mut()[0];
        info.set_glyph(glyph.into());
        // Pango leaves in there what the memory had before, and the letter would go that far away.
        let geometry = info.geometry_mut();
        geometry.set_x_offset(0);
        geometry.set_y_offset(0);
        geometry.set_width(0);
        self.context.translate(x, y);
        self.context.scale(1.0, -1.0); // letters go down from their top
        if self.colored {
            pangocairo::functions::show_glyph_string(&self.context, font, &mut one);
        } else {
            pangocairo::functions::glyph_string_path(&self.context, font, &mut one);
        }
    }

    /// Does this, and has the coordinates as they were.
    fn within(&self, draw: impl FnOnce()) {
        done(self.context.save());
        draw();
        done(self.context.restore());
    }

    pub fn fill(&self, [left, right]: [f64; 2], [top, bottom]: [f64; 2], shade: f64) {
        self.context.set_source_rgba(1.0, 1.0, 1.0, shade);
        self.context.rectangle(left, top, right - left, bottom - top);
        done(self.context.fill());
        self.context.set_source_rgba(1.0, 1.0, 1.0, 1.0);
    }

    pub fn start(&self, [x, y]: [f64; 2]) {
        self.context.new_path();
        self.context.move_to(x, y);
    }

    pub fn line(&self, [x, y]: [f64; 2]) {
        self.context.line_to(x, y);
    }

    pub fn curve(&self, [x1, y1]: [f64; 2], [x2, y2]: [f64; 2], [x, y]: [f64; 2]) {
        self.context.curve_to(x1, y1, x2, y2, x, y);
    }

    pub fn fill_path(&self) {
        done(self.context.fill());
    }

    pub fn dot(&self, [x, y]: [f64; 2], radius: f64) {
        self.context.new_path();
        self.context.arc(x, y, radius, 0.0, std::f64::consts::TAU);
        done(self.context.fill());
    }

    pub fn stroke(&self, thickness: f64) {
        self.context.set_line_width(thickness);
        done(self.context.stroke());
    }

    /// As an [`Image`](crate::font::Image) has them, from the upper left corner.
    pub fn pixels(self) -> Vec<u8> {
        let Self { context, size, colored } = self;
        let surface = ImageSurface::try_from(context.target()).expect("it was made as one");
        drop(context); // it has the pixels until then
        let [width, height] = size.map(usize::from);
        let row = width * if colored { 4 } else { 1 };
        let stride = usize::try_from(surface.stride()).unwrap_or(row).max(1);
        let bytes = surface.take_data().expect("nobody else has it");
        let mut pixels: Vec<u8> =
            bytes.chunks(stride).take(height).flat_map(|line| &line[..row.min(line.len())]).copied().collect();
        if colored {
            // Each is a number with the alpha highest.
            for pixel in pixels.as_chunks_mut().0 {
                let [alpha, red, green, blue] = u32::from_ne_bytes(*pixel).to_be_bytes();
                *pixel = [red, green, blue, alpha];
            }
        }
        pixels
    }
}

/// Cairo says nothing more once something failed, which takes a mistake of ours or no memory at all: what's missing is a
/// part of a letter.
fn done(drawn: Result<(), cairo::Error>) {
    if let Err(error) = drawn {
        eprintln!("a letter isn't whole: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locale_has_a_language_and_no_locale_is_english() {
        let said = ["pt_BR.UTF-8", "sr_RS@latin", "ko", "C.UTF-8", "POSIX", ""].map(language);
        assert_eq!(said, ["pt_BR", "sr_RS", "ko", "en", "en", "en"]);
    }

    /// Now and then a letter was missing, and only when something else had just let go of its memory.
    #[test]
    fn a_letter_is_there_whatever_its_memory_had_before() {
        let font = find("monospace", 26.0).or_else(|| Typeface::load(FontDescription::from_string("monospace"), 26.0));
        let runs = shape("H", &font.unwrap());
        let placed = Placed { at: [8.0, 8.0], scale: [1.0; 2], from: [0.0; 2], slant: 0.0, outline: None };
        for _ in 0..50 {
            let canvas = Canvas::new([64, 64], false);
            drop((1..=8).flat_map(|words| (0..8).map(move |_| vec![0x55_u8; words * 8])).collect::<Vec<_>>());
            canvas.draw(&runs, &placed);
            assert!(canvas.pixels().iter().any(|pixel| *pixel > 0), "it went somewhere else");
        }
    }
}
