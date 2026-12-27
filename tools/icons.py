"""Turn Ghostty's table of Nerd Font icons into window/src/icons.rs.

curl -O https://raw.githubusercontent.com/ghostty-org/ghostty/v1.4.0/src/font/nerd_font_tables.zig
python3 tools/icons.py nerd_font_tables.zig > window/src/icons.rs
"""

import re
import sys
from pathlib import Path

HEAD = """\
//! How each icon of a Nerd Font fits its cells. Made by tools/icons.py; don't edit.
//!
//! From Ghostty 1.4.0's `font/nerd_font_tables.zig`. Copyright (c) 2024 Mitchell Hashimoto,
//! Ghostty contributors; MIT, in licenses/ghostty.txt. Ghostty makes it from the `font-patcher` of
//! Nerd Fonts; MIT as well, in licenses/nerd-fonts.txt.

use crate::fit::{
    Align::{Center1, End, Keep, Start},
    Fit,
    Sizing::{Cover, FitCover1, Stretch},
};

/// The rule for `icon`, if it has one.
pub fn rule(icon: char) -> Option<&'static Fit> {
    let code = u32::from(icon);
    let after = ICONS.partition_point(|(first, ..)| *first <= code);
    let (_, last, fit) = ICONS.get(after.checked_sub(1)?)?;
    (code <= *last).then_some(fit)
}

const ICON: Fit = Fit { align: [Center1; 2], ..Fit::SYMBOL };

#[rustfmt::skip]
#[expect(clippy::unreadable_literal, reason = "a program writes them, and nobody edits them")]
"""


def numbers(source: str, name: str) -> list[int]:
    body = re.search(rf"{name}: \[\d+\]\w+ = \.\{{(.*?)\}};", source, re.DOTALL)
    if body is None:
        sys.exit(f"no {name} in that file: did Ghostty change it?")
    return [int(number) for number in re.findall(r"\d+", body[1])]


def rule(body: str) -> str:
    given = dict(re.findall(r"\.(\w+) = \.?([-\w.]+),", body))
    name = "".join(word.capitalize() for word in given.pop("size").split("_"))
    parts = [f"sizing: {name}"]
    align = [given.pop(f"align_{axis}", "keep").capitalize() for axis in ("horizontal", "vertical")]
    if align != ["Center1", "Center1"]:
        parts.append(f"align: [{', '.join(align)}]")
    for field, keys, default in (
        ("pad", ("pad_left", "pad_right", "pad_top", "pad_bottom"), ("0.0",) * 4),
        ("part", ("relative_width", "relative_height", "relative_x", "relative_y"), ("1.0", "1.0", "0.0", "0.0")),
    ):
        values = tuple(str(float(given.pop(key, other))) for key, other in zip(keys, default, strict=True))
        if values != default:
            parts.append(f"{field}: [{', '.join(values)}]")
    for field, key in (("ratio", "max_xy_ratio"), ("cells", "max_constraint_width")):
        if key in given:
            parts.append(f"{field}: {given.pop(key)}")
    if given.pop("height", None):
        parts.append("icon: true")
    if given:
        sys.exit(f"what is {given}?")
    return f"Fit {{ {', '.join(parts)}, ..ICON }}"


def main() -> None:
    source = Path(sys.argv[1]).read_text()
    pages, blocks = numbers(source, "stage1"), numbers(source, "stage2")
    rules = [rule(body) for body in re.findall(r"\n            \.\{(.*?)\n            \}", source, re.DOTALL)]
    ranges: list[list[int]] = []
    for code in range(0x110000):
        index = blocks[pages[code >> 8] + (code & 0xFF)]
        if index and ranges and ranges[-1][1:] == [code - 1, index]:
            ranges[-1][1] = code
        elif index:
            ranges.append([code, code, index])
    print(HEAD + f"static ICONS: [(u32, u32, Fit); {len(ranges)}] = [")
    for first, last, index in ranges:
        print(f"    ({first:#x}, {last:#x}, {rules[index - 1]}),")
    print("];")


if __name__ == "__main__":
    main()
