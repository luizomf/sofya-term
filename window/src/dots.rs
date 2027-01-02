//! Three dots: in the middle of the top of the window they are what one holds to move it, and each of several
//! terminals has its own, in blue where the keyboard is. They go yellow when somebody needs the user there. Where one
//! terminal has all the room, a number beside them counts those that it hides.

use sofya_wire::{Colors, Rgb};

use crate::{
    label::{Cut, Labels},
    painter::Mark,
    row::{self, whole},
    settings,
    signs::State,
    theme::readable,
};

/// The size of a dot, and from one to the next.
const DOT: u16 = 3;
const STEP: i16 = 7;
/// In logical pixels: from the border of a terminal to its dots, which are above the first row, so that they never
/// cover a letter.
const DROP: f32 = 6.0;
/// The number: from the middle of the dots to it, the size of its letters, and the top and the height of its line.
const ASIDE: f32 = 14.0;
const FONT_SIZE: f32 = 10.0;
const LINE: [f32; 2] = [1.0, 13.0];
/// How much of the text's color the dots have, those of the window where it has several terminals, and the number.
const REST: f32 = 0.7;
const ABOVE: f32 = 1.0;
const COUNT: f32 = 0.5;
/// The least contrast of the blue ones to the background.
const STANDS_OUT: f32 = 4.5;

/// What the dots of a terminal say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub calls: bool,
    /// How many it hides, and whether one of them calls.
    pub hides: usize,
    pub hidden_call: bool,
}

impl Said {
    /// Of a terminal that shows, and of the others of its window that don't.
    pub fn new(state: Option<State>, hidden: &[Option<State>]) -> Self {
        let calls = |state: &Option<State>| state.is_some_and(State::calls);
        Self { calls: calls(&state), hides: hidden.len(), hidden_call: hidden.iter().any(calls) }
    }

    /// With the header of their terminal under them: the number has no room beside what is written there.
    pub const fn over_header(self) -> Self {
        Self { hides: 0, hidden_call: false, ..self }
    }
}

pub struct Look {
    pub scale: f32,
    labels: Labels,
}

impl Look {
    pub fn new(scale: f32) -> Self {
        Self { scale, labels: Labels::cut(FONT_SIZE * scale, Cut::Medium) }
    }

    /// Those of a terminal with this border, which is `lit` if it has the keyboard. None if there's no room for them.
    pub fn marks(&mut self, [left, top, width, height]: [i32; 4], said: Said, lit: bool) -> Vec<Mark> {
        let long = |length: f32| i32::from(whole(length * self.scale));
        if width < 4 * i32::from(STEP * step(self.scale)) || height < 2 * long(DROP) + long(f32::from(DOT)) {
            return vec![];
        }
        let middle = left + width / 2;
        let at = [middle, top + long(DROP)].map(|at| i16::try_from(at).unwrap_or(i16::MAX));
        let own = if lit && !said.calls { here(&settings::now().theme.colors) } else { color(said.calls, REST) };
        let mut marks = dots(at, self.scale, own).to_vec();
        if said.hides > 0 {
            let [start, line] = [middle + long(ASIDE), top + long(LINE[0])];
            let baseline = self.labels.baseline(line, long(LINE[1]));
            let room = [start, left + width].map(f64::from);
            marks.extend(self.labels.start(
                &format!("+{}", said.hides),
                room,
                baseline,
                color(said.hidden_call, COUNT),
            ));
        }
        marks
    }
}

/// Those of the window. `is_above` is for one with several terminals below, whose dots are like these.
pub fn of_window(at: [i16; 2], scale: f32, calls: bool, is_above: bool) -> [Mark; 6] {
    dots(at, scale, color(calls, if is_above { ABOVE } else { REST }))
}

/// The pixels of a dot's parts on this screen: 1 or 2 for each.
pub fn step(scale: f32) -> i16 {
    if scale < 1.5 { 1 } else { 2 }
}

/// The blue of the name of the window in front, in the row below. Lighter in a theme where it would hardly be seen.
fn here(colors: &Colors) -> Rgb {
    readable(colors.palette[4], colors.foreground, colors.background, STANDS_OUT)
}

fn color(calls: bool, rest: f32) -> Rgb {
    if calls { settings::now().theme.colors.palette[3] } else { row::tint(rest) }
}

/// Each dot is a square without its corners, which looks round at this size.
fn dots([middle, top]: [i16; 2], scale: f32, color: Rgb) -> [Mark; 6] {
    let scale = step(scale);
    let size = DOT * scale.unsigned_abs();
    let corner = |step| [middle - size.cast_signed() / 2 + step * scale, top];
    let across = |[x, y]: [i16; 2]| Mark { at: [x, y + 1], size: [size, size - 2], color, image: None };
    let down = |[x, y]: [i16; 2]| Mark { at: [x + 1, y], size: [size - 2, size], color, image: None };
    let [left, center, right] = [-STEP, 0, STEP].map(corner);
    [across(left), down(left), across(center), down(center), across(right), down(right)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{block::PADDING, painter::Mark};

    /// Where these are: left, top, right and bottom.
    fn around(marks: &[Mark]) -> [i32; 4] {
        let edge = |axis: usize, far: bool| {
            marks.iter().map(move |mark| i32::from(mark.at[axis]) + if far { i32::from(mark.size[axis]) } else { 0 })
        };
        [edge(0, false).min(), edge(1, false).min(), edge(0, true).max(), edge(1, true).max()].map(Option::unwrap)
    }

    #[test]
    fn the_dots_and_the_number_are_between_the_border_and_the_first_row() {
        for scale in [1.0, 2.0] {
            let mut look = Look::new(scale);
            let area = [100, 50, 800, 600];
            let said = Said { hides: 12, ..Said::default() };
            let (few, all) = (look.marks(area, Said::default(), false), look.marks(area, said, false));
            let [left, top, right, bottom] = around(&few);
            assert!((left + right - 2 * 500).abs() <= 2, "in the middle: {left} to {right}");
            let first_row = area[1] + i32::from(whole(PADDING * scale));
            assert!(top > area[1] && bottom <= first_row, "{top} to {bottom}");
            let [start, top, _, bottom] = around(&all[few.len()..]);
            assert!(start > right && top > area[1] && bottom <= first_row, "{start}, {top} to {bottom}");
        }
    }

    #[test]
    fn each_part_is_yellow_for_its_own() {
        let yellow = settings::now().theme.colors.palette[3];
        let mut look = Look::new(2.0);
        let mut of = |own, hidden: &[Option<State>]| {
            let marks = look.marks([0, 0, 800, 600], Said::new(own, hidden), true);
            [marks.first().unwrap().color == yellow, marks.last().unwrap().color == yellow]
        };
        assert_eq!(of(Some(State::Works), &[]), [false; 2]);
        assert_eq!(of(Some(State::Needs), &[None]), [true, false]);
        assert_eq!(of(None, &[None, Some(State::Needs)]), [false, true], "one that nobody sees needs them");
    }
    #[test]
    fn only_those_of_the_terminal_with_the_keyboard_are_blue() {
        let blue = settings::now().theme.colors.palette[4];
        let mut look = Look::new(2.0);
        let said = Said { hides: 1, ..Said::default() };
        let mut blues = |said, lit| {
            look.marks([0, 0, 800, 600], said, lit).iter().map(|mark| mark.color == blue).collect::<Vec<_>>()
        };
        assert!(blues(said, false).iter().all(|is_blue| !is_blue));
        let lit = blues(said, true);
        assert!(lit[..6].iter().all(|is_blue| *is_blue), "the three dots");
        assert!(lit.len() > 6 && lit[6..].iter().all(|is_blue| !is_blue), "the number is about the others");
        assert!(!blues(Said { calls: true, ..said }, true)[0], "one that needs them comes first");
        let mut colors = settings::now().theme.colors.clone();
        assert_eq!(here(&colors), blue);
        colors.palette[4] = [0, 0, 238];
        assert!(here(&colors)[0] > 80, "a dark one is lighter here: {:?}", here(&colors));
    }
}
