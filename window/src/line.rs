//! How the line between two terminals looks while the mouse is on it, and how much room each side says it has while
//! the line is dragged.

use sofya_wire::Size;

use crate::{
    layout::Line,
    painter::Mark,
    row::{Look, rounded, tint, whole},
};

/// In logical pixels: how thick the line is, and how far its ends are from those of the terminals.
const THICK: f32 = 2.0;
const ENDS: f32 = 8.0;
/// Of what it says: the height, the space around the words, and that to the line.
const HEIGHT: f32 = 22.0;
const PADDING: f32 = 9.0;
const ASIDE: f32 = 14.0;
/// How much of the text's color they have: the line, and what is behind the words.
const LIT: f32 = 0.62;
const PLATE: f32 = 0.21;

pub fn mark(line: &Line, scale: f32) -> Mark {
    let long = |length: f32| i32::from(whole(length * scale));
    let (along, across) = (usize::from(!line.down), usize::from(line.down));
    let (mut at, mut size) = ([line.area[0], line.area[1]], [line.area[2], line.area[3]]);
    at[across] += (size[across] - long(THICK)) / 2;
    size[across] = long(THICK);
    let ends = long(ENDS).min(size[along] / 4);
    at[along] += ends;
    size[along] -= 2 * ends;
    Mark {
        at: at.map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
        size: size.map(|length| u16::try_from(length).unwrap_or(0)),
        color: tint(LIT),
        image: None,
    }
}

/// What each side has, beside the mouse.
pub fn counts(line: &Line, grids: [Size; 2], mouse: [f64; 2], look: &mut Look) -> Vec<Mark> {
    let scale = look.scale;
    let long = |length: f32| i32::from(whole(length * scale));
    let [left, top, width, height] = line.area;
    let [high, aside] = [long(HEIGHT), long(ASIDE)];
    #[expect(clippy::cast_possible_truncation, reason = "a screen has a few thousand pixels")]
    let [x, y] = mouse.map(|at| at.round() as i32);
    let mut marks = vec![];
    for (is_first, grid) in [(true, grids[0]), (false, grids[1])] {
        let text = said(line.down, grid);
        #[expect(clippy::cast_possible_truncation, reason = "a few words are no wider than a screen")]
        let wide = look.labels.width(&text).ceil() as i32 + 2 * long(PADDING);
        let corner = match (line.down, is_first) {
            (false, true) => [left - aside - wide, within(y - high / 2, top, height - high)],
            (false, false) => [left + width + aside, within(y - high / 2, top, height - high)],
            (true, true) => [within(x - wide / 2, left, width - wide), top - aside - high],
            (true, false) => [within(x - wide / 2, left, width - wide), top + height + aside],
        };
        marks.extend(rounded(corner, [wide, high], &look.disc, tint(PLATE)));
        let baseline = look.labels.baseline(corner[1], high);
        let room = [corner[0], corner[0] + wide].map(f64::from);
        marks.extend(look.labels.center(&text, room, baseline, tint(1.0)));
    }
    marks
}

fn said(down: bool, grid: Size) -> String {
    let (count, what) = if down { (grid.rows, "row") } else { (grid.cols, "column") };
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// As near to `at` as this much room from `start` allows.
fn within(at: i32, start: i32, room: i32) -> i32 {
    at.clamp(start, start + room.max(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_is_shared_and_counts_as_people_do() {
        let grid = |cols, rows| Size { cols, rows, cell: [16, 34] };
        assert_eq!(said(false, grid(62, 1)), "62 columns");
        assert_eq!(said(true, grid(62, 1)), "1 row");
    }
}
