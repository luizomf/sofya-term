//! The colors, all of them, and nowhere else.

use sofya_wire::{Colors, Rgb};

/// What's selected, whatever color it had.
pub const SELECTED: Pair = Pair { foreground: rgb(0xf0_f0_ff), background: rgb(0x0050_5064) };
/// What a search found, and the one that the user went to. As in Ghostty.
pub const FOUND: Pair = Pair { foreground: rgb(0x00_00_00), background: rgb(0xff_e0_82) };
pub const CURRENT: Pair = Pair { foreground: rgb(0x00_00_00), background: rgb(0xf2_a5_7e) };

pub struct Pair {
    pub foreground: Rgb,
    pub background: Rgb,
}

/// The only one, for now.
pub const THEME: Colors = Colors {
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
};

const fn rgb(hex: u32) -> Rgb {
    let [_, r, g, b] = hex.to_be_bytes();
    [r, g, b]
}
