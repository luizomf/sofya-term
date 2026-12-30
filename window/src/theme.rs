//! The colors, all of them, and nowhere else.

use sofya_wire::{Colors, Rgb};

/// What a search found, and the one that the user went to. As in Ghostty.
pub const FOUND: Pair = Pair { foreground: rgb(0x00_00_00), background: rgb(0xff_e0_82) };
pub const CURRENT: Pair = Pair { foreground: rgb(0x00_00_00), background: rgb(0xf2_a5_7e) };

/// Instead of the colors that a cell has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub foreground: Rgb,
    pub background: Rgb,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub colors: Colors,
    /// What's selected, whatever color it had.
    pub selected: Pair,
}

/// Until somebody chooses another.
pub const OWN: Theme = Theme {
    colors: Colors {
        foreground: rgb(0xf0_f0_ff),
        background: rgb(0x00_00_00),
        cursor: rgb(0xf0_f0_ff),
        palette: [
            rgb(0x00_00_00),
            rgb(0xff_80_aa),
            rgb(0x00_ff_bf),
            rgb(0xff_d4_80),
            rgb(0x80_aa_ff),
            rgb(0xe2_a1_f7),
            rgb(0x80_d4_ff),
            rgb(0xf0_f0_ff),
            rgb(0x50_50_68),
            rgb(0xff_99_bb),
            rgb(0x66_ff_d9),
            rgb(0xfe_e5_9a),
            rgb(0x99_bb_ff),
            rgb(0xeb_b4_fd),
            rgb(0x99_dd_ff),
            rgb(0xff_ff_ff),
        ],
    },
    selected: Pair { foreground: rgb(0xf0_f0_ff), background: rgb(0x0050_5064) },
};

/// What the 16 are called in the file of a theme.
const PALETTE: [&str; 16] = [
    "black",
    "red",
    "green",
    "yellow",
    "blue",
    "magenta",
    "cyan",
    "white",
    "brightBlack",
    "brightRed",
    "brightGreen",
    "brightYellow",
    "brightBlue",
    "brightMagenta",
    "brightCyan",
    "brightWhite",
];

impl Theme {
    /// With each color that `find` knows by its name.
    pub fn with(mut self, mut find: impl FnMut(&str) -> Option<Rgb>) -> Self {
        let Self { colors, selected } = &mut self;
        let others = [
            ("background", &mut colors.background),
            ("foreground", &mut colors.foreground),
            ("cursor", &mut colors.cursor),
            ("selectionBackground", &mut selected.background),
            ("selectionForeground", &mut selected.foreground),
        ];
        for (name, color) in others.into_iter().chain(PALETTE.into_iter().zip(&mut colors.palette)) {
            *color = find(name).unwrap_or(*color);
        }
        self
    }
}

/// So much of a color over the other.
pub fn mix(from: Rgb, to: Rgb, share: f32) -> Rgb {
    let level = |axis: usize| {
        let [from, to] = [from, to].map(|color| f32::from(color[axis]));
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's between two of them")]
        let level = share.mul_add(to - from, from).round() as u8;
        level
    };
    [level(0), level(1), level(2)]
}

/// This color on a surface, with as much of the text's as it takes to tell it from that: the lighter of the two `least`
/// times as light as the other, as those who measure what can be read do.
pub fn readable(color: Rgb, text: Rgb, surface: Rgb, least: f32) -> Rgb {
    const STEPS: u8 = 20;
    let mixed = (0..=STEPS).map(|step| mix(color, text, f32::from(step) / f32::from(STEPS)));
    mixed.into_iter().find(|mixed| contrast(*mixed, surface) >= least).unwrap_or(text)
}

/// By WCAG 2.
fn contrast(one: Rgb, other: Rgb) -> f32 {
    let light = |color: Rgb| {
        let [r, g, b] = color.map(|level| {
            let level = f32::from(level) / 255.0;
            if level <= 0.040_45 { level / 12.92 } else { ((level + 0.055) / 1.055).powf(2.4) }
        });
        0.2126f32.mul_add(r, 0.7152f32.mul_add(g, 0.0722 * b)) + 0.05
    };
    let [one, other] = [light(one), light(other)];
    one.max(other) / one.min(other)
}

const fn rgb(hex: u32) -> Rgb {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_is_told_as_others_tell_it() {
        for (one, other, wanted) in
            [(0x00_00_00, 0xff_ff_ff, 21.0), (0x77_77_77, 0xff_ff_ff, 4.48), (0x12_34_56, 0x12_34_56, 1.0)]
        {
            let told = contrast(rgb(one), rgb(other));
            assert!((told - wanted).abs() < 0.01, "{told} and not {wanted}");
            assert!((contrast(rgb(other), rgb(one)) - told).abs() < f32::EPSILON);
        }
    }

    #[test]
    fn a_color_that_can_be_read_stays_and_another_takes_no_more_of_the_text_than_it_needs() {
        let [blue, text, surface] = [OWN.colors.palette[4], OWN.colors.foreground, rgb(0x23_23_25)];
        assert_eq!(readable(blue, text, surface, 4.5), blue);
        // A dark blue of a theme that is out there, on its panel.
        let [blue, text, surface] = [0x78_57_fe, 0xff_ff_ff, 0x3f_3f_5b].map(rgb);
        let lighter = readable(blue, text, surface, 4.5);
        assert!(contrast(blue, surface) < 4.5 && contrast(lighter, surface) >= 4.5);
        assert!(lighter[2] > lighter[0] && lighter[0] < 0xd0, "it's blue still: {lighter:?}");
        assert_eq!(readable(surface, surface, surface, 3.0), surface, "there's nothing better to write with");
    }
}
