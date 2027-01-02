//! How the card in the middle of the terminal looks: the rows of the panel beside the terminal, and nothing around them.

use super::{Field, Frame, Look, MARGIN, Plan, SURFACE, Shown, clip, list_marks};
use crate::{
    block,
    painter::Mark,
    panel::rows::Rows,
    row::{rounded, tint},
};

/// In logical pixels: the width, and the most that it's high. That's eight rows and a half, so that one that is cut
/// tells of more.
const WIDE: f32 = 440.0;
const MOST: f32 = 500.0;

/// The card for these rows, in the middle of this part of the window.
pub fn place(rows: &Rows, [left, top, room, high]: [i32; 4], look: &Look) -> (Plan, Frame) {
    let margin = look.px(MARGIN);
    let width = look.px(WIDE).min(room - 2 * margin).max(0);
    let plan = Plan::new(rows, width, look);
    let height = plan.whole(look).min(look.px(MOST)).min(high - 2 * margin).max(0);
    let area = [left + (room - width) / 2, top + (high - height) / 2, width, height];
    let bottom = area[1] + height;
    let frame =
        Frame { area, search: [area[1]; 2], list: [area[1], bottom], fold: [bottom; 2], foot: [bottom; 2], pin: false };
    (plan, frame)
}

/// It's always lit: whoever holds a key for it has the keyboard here. Only one row is lit, whether a key or the mouse
/// chose it.
pub fn marks(rows: &Rows, (plan, frame): (&Plan, &Frame), scroll: i32, now: u64, look: &mut Look) -> Vec<Mark> {
    let [left, top, width, height] = frame.area;
    if width == 0 || height == 0 {
        return vec![];
    }
    let field = Field { typing: true, ..Field::default() };
    let shown = Shown {
        rows,
        field: &field,
        hover: None,
        says: None,
        is_lit: true,
        is_pinned: false,
        scroll,
        place: None,
        looked: "",
        now,
        ends: false,
        menu: None,
    };
    let mut marks = rounded([left, top], [width, height], &look.discs[0], tint(SURFACE[1]));
    list_marks(&shown, plan, frame, look, &mut marks);
    marks.extend(look.block.border(frame.area, block::edge(true)));
    marks.into_iter().filter_map(|mark| clip(mark, top..top + height)).collect()
}
