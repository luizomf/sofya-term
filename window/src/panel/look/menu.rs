//! How the menu of a pane looks, and where its lines are.

use super::{Frame, Look, NAME_STANDS_OUT, SURFACE, border, solid};
use crate::{
    block,
    painter::Mark,
    panel::menu::{Line, Menu},
    row::{rounded, tint},
    settings,
    theme::readable,
};

/// In logical pixels: a line, the space around them all and around the line across, and the space at both sides of the
/// text.
const LINE: f32 = 24.0;
const AROUND: f32 = 5.0;
const ACROSS: f32 = 9.0;
const SIDE: f32 = 10.0;
/// The least space between the text and its key.
const BETWEEN: f32 = 24.0;
/// How much of the text's color goes into its surface, more than into that of the panel.
const RAISED: f32 = SURFACE[1] + 0.05;
const KEYS: f32 = 0.62;
/// The same for a line that does nothing here, and for its key.
const IDLE: f32 = 0.36;

/// The corner and the size of each line, and of all of the menu. It goes down and right from the mouse, unless the panel
/// ends there.
fn plan(menu: &Menu, frame: &Frame, look: &Look) -> ([i32; 4], Vec<[i32; 4]>) {
    let around = look.px(AROUND);
    let long = |line: &Line| {
        let key = if line.key.is_empty() { 0.0 } else { look.small.width(line.key) + look.far(BETWEEN) };
        look.words.width(&line.text) + key
    };
    let [left, top, wide, high] = frame.area;
    let margin = look.px(super::MARGIN);
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let width = menu.lines.iter().map(long).fold(0.0, f64::max).ceil() as i32 + 2 * (look.px(SIDE) + around);
    let width = width.min(wide - 2 * margin).max(0);
    let across = |line: &Line| if line.is_apart { look.px(ACROSS) } else { 0 };
    let height = menu.lines.iter().map(|line| look.px(LINE) + across(line)).sum::<i32>() + 2 * around;
    let x = menu.at[0].min(left + wide - margin - width).max(left + margin);
    let y = menu.at[1].min(top + high - margin - height).max(top + margin);
    let mut down = y + around;
    let place = |line: &Line| {
        down += across(line);
        let area = [x + around, down, width - 2 * around, look.px(LINE)];
        down += look.px(LINE);
        area
    };
    ([x, y, width, height], menu.lines.iter().map(place).collect())
}

/// The line of the menu that is there.
pub fn find(menu: &Menu, [x, y]: [i32; 2], frame: &Frame, look: &Look) -> Option<usize> {
    let is_there =
        |[left, top, wide, high]: &[i32; 4]| (*left..left + wide).contains(&x) && (*top..top + high).contains(&y);
    plan(menu, frame, look).1.iter().position(is_there)
}

pub fn marks(menu: &Menu, frame: &Frame, look: &mut Look) -> Vec<Mark> {
    let ([x, y, width, height], lines) = plan(menu, frame, look);
    let mut marks = rounded([x, y], [width, height], &look.discs[0], tint(RAISED));
    marks.extend(look.block.border([x, y, width, height], block::edge(true)));
    let colors = &settings::now().theme.colors;
    let blue = colors.palette[4];
    let on_blue = readable(colors.foreground, colors.background, blue, NAME_STANDS_OUT);
    for (at, (line, [left, top, wide, high])) in menu.lines.iter().zip(lines).enumerate() {
        if line.is_apart {
            let across = top - look.px(ACROSS) / 2;
            marks.push(solid([left, across], [wide, border(look.scale)], tint(RAISED + super::LINES)));
        }
        let is_lit = menu.lit == Some(at) && !line.is_dim;
        if is_lit {
            marks.extend(rounded([left, top], [wide, high], &look.discs[1], blue));
        }
        let [text, key] = match (is_lit, line.is_dim) {
            (true, _) => [on_blue; 2],
            (_, true) => [tint(IDLE); 2],
            _ => [tint(1.0), tint(KEYS)],
        };
        let baseline = look.words.baseline(top, high);
        let end = f64::from(left + wide) - look.far(SIDE);
        let start = end - look.small.width(line.key);
        marks.extend(look.small.start(line.key, [start, end + 1.0], baseline, key));
        let end = if line.key.is_empty() { end } else { start - look.far(AROUND) };
        marks.extend(look.words.start(&line.text, [f64::from(left) + look.far(SIDE), end + 1.0], baseline, text));
    }
    marks
}
