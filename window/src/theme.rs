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

    /// Whether what isn't text is lighter than the text.
    pub fn is_light(&self) -> bool {
        let level = |color: Rgb| color.map(u32::from).iter().sum::<u32>();
        level(self.colors.background) > level(self.colors.foreground)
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

const fn rgb(hex: u32) -> Rgb {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}
