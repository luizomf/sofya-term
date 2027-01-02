//! The sign for each state of a pane, the same in the panel, on a tab and in the row of panes. They're drawn here, all
//! of one width, so that they don't depend on a font and nothing moves when one changes. Each also has its own shape,
//! for people who can't tell the colors apart.
//!
//! An agent that works for another one has the same shapes, smaller and dimmer. So whatever is large is the user's, among
//! many.

use std::{
    f32::consts::TAU,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use sofya_cli::paint::{DONE, NEEDS, WORKS};
use sofya_wire::Rgb;

use crate::{
    font::Image,
    painter::{Mark, Part},
    panel::on_panel,
    row::tint,
    system,
    theme::mix,
};

/// The size of the box that each is drawn in, in units of its own.
const BOX: f32 = 14.0;
/// How long the gap takes to go around the ring. Agents work for hours, so what that costs matters more than anything
/// else here. A Mac turns a picture over the window by itself, and the app paints nothing for it.
pub const TURN: Duration = Duration::from_millis(1500);
/// In how many steps, where the app paints each.
const STEPS: u16 = if system::TURNS { 1 } else { 36 };
/// The pictures of a ring are in rows of so many, since the atlas isn't wide enough for all of them side by side.
const ROW: u16 = 6;
/// How strong the ring is where its gap is.
const GAP: f32 = 0.28;
/// The least contrast between a colored sign and what is around it.
const STANDS_OUT: f32 = 3.0;
/// For an agent that works for another: the size of its sign, and how much of the color.
const SMALL: f32 = 0.8;
const DIMMER: f32 = 0.7;

/// The state of a pane, from the least to the most urgent. If several apply, the last one shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Asleep,
    /// Something was printed since somebody was there.
    Printed,
    /// An agent works there for another one, or for a script.
    OtherWorks,
    OtherAnswered,
    /// Its agent works.
    Works,
    /// The one that works for another stands still until somebody answers it, which nobody may have noticed.
    OtherAsks,
    Rang,
    /// Its agent has answered, and nobody has seen that yet.
    Answered,
    /// Its agent waits for its user.
    Needs,
}

impl State {
    pub fn calls(self) -> bool {
        self >= Self::Rang
    }

    pub fn color(self) -> Rgb {
        match self {
            // Where the lists of the commands take theirs.
            Self::Needs => on_panel(NEEDS.into(), STANDS_OUT),
            Self::Answered => on_panel(DONE.into(), STANDS_OUT),
            Self::Works => on_panel(WORKS.into(), STANDS_OUT),
            Self::OtherAsks => dimmer(Self::Needs),
            Self::OtherAnswered => dimmer(Self::Answered),
            Self::OtherWorks => dimmer(Self::Works),
            Self::Rang => tint(0.9),
            Self::Printed => tint(0.62),
            Self::Asleep => tint(0.5),
        }
    }
}

fn dimmer(state: State) -> Rgb {
    mix(tint(0.0), state.color(), DIMMER)
}

pub struct Signs {
    side: u16,
    /// A large and a small ring, with the gap in each place, and then no ring.
    rings: [Arc<Image>; 2],
    others: [Arc<Image>; 5],
    /// A check and a dot.
    small: [Arc<Image>; 2],
}

impl Signs {
    pub fn new(side: u16) -> Self {
        let one = |ink: fn([f32; 2]) -> f32| Arc::new(draw(side, 1, |_, at, scale| cover(ink(at), scale)));
        let others = [moon, plus, bell, check, dot].map(one);
        let larger = |at: [f32; 2], small: f32| at.map(|at| (at - BOX / 2.0) / small + BOX / 2.0);
        let small = [check, dot].map(|ink: fn([f32; 2]) -> f32| {
            Arc::new(draw(side, 1, |_, at, scale| cover(ink(larger(at, SMALL)), scale * SMALL)))
        });
        let rings = [1.0, SMALL].map(|small| {
            let turned =
                |step: u16, at, scale: f32| ring(larger(at, small), f32::from(step) / f32::from(STEPS), scale * small);
            Arc::new(draw(side, STEPS + 1, |step, at, scale| if step == STEPS { 0.0 } else { turned(step, at, scale) }))
        });
        Self { side, rings, others, small }
    }

    pub const fn side(&self) -> u16 {
        self.side
    }

    /// A ring is at rest here, until it's told to `turn`.
    pub fn mark(&self, state: State, at: [i32; 2]) -> Mark {
        let [moon, plus, bell, check, dot] = &self.others;
        let [[ring, small_ring], [small_check, small_dot]] = [&self.rings, &self.small];
        let image = match state {
            State::Works => ring,
            State::Asleep => moon,
            State::Printed => plus,
            State::Rang => bell,
            State::Answered => check,
            State::Needs => dot,
            State::OtherWorks => small_ring,
            State::OtherAnswered => small_check,
            State::OtherAsks => small_dot,
        };
        let at = at.map(|at| i16::try_from(at).unwrap_or(i16::MAX));
        let image = Some(Part { image: Arc::clone(image), from: [0, 0] });
        Mark { at, size: [self.side; 2], color: state.color(), image }
    }

    /// Has the rings among these turn, and adds them to `turning`. `above` goes over them.
    pub fn turn(&self, marks: &mut [Mark], above: &[Mark], turning: &mut Vec<Mark>) {
        let step = if system::TURNS { STEPS } else { step() };
        self.turn_to((!system::is_still()).then_some(step), marks, above, turning);
    }

    /// The same for this step, where the last one is no ring, or at rest.
    pub fn turn_to(&self, step: Option<u16>, marks: &mut [Mark], above: &[Mark], turning: &mut Vec<Mark>) {
        for index in 0..marks.len() {
            let (marks, after) = marks.split_at_mut(index + 1);
            let is_ring = |part: &Part| self.rings.iter().any(|ring| Arc::ptr_eq(&part.image, ring));
            let Some(part) = marks[index].image.as_mut().filter(|part| is_ring(part)) else { continue };
            let cut = part.from[1] % self.side; // at the upper edge of a list
            part.from = [0, cut];
            let ring = marks[index].clone();
            // The one that a Mac turns is whole, and over all that is painted. So one that an edge cuts or something
            // covers is painted, and stands still.
            let is_free = || ring.size == [self.side; 2] && !after.iter().chain(above).any(|mark| meet(mark, &ring));
            let Some(step) = step.filter(|_| !system::TURNS || is_free()) else { continue };
            if let Some(part) = &mut marks[index].image {
                let [left, top] = place(step).map(|at| at * self.side);
                part.from = [left, top + cut];
            }
            turning.push(ring);
        }
    }
}

/// Whether two marks have a pixel in common.
fn meet(one: &Mark, other: &Mark) -> bool {
    let ends = |mark: &Mark, axis: usize| {
        let start = i32::from(mark.at[axis]);
        [start, start + i32::from(mark.size[axis])]
    };
    (0..2).all(|axis| {
        let ([start, end], [from, to]) = (ends(one, axis), ends(other, axis));
        start < to && from < end
    })
}

/// All rings turn together, from this moment.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn step() -> u16 {
    let steps = START.elapsed().as_micros() * u128::from(STEPS) / TURN.as_micros();
    u16::try_from(steps % u128::from(STEPS)).unwrap_or(0)
}

/// When to paint a ring again, if nothing else paints the window before that. While a program draws all the time, the
/// ring costs nothing.
#[cfg_attr(target_os = "macos", expect(dead_code, reason = "a Mac turns them"))]
pub fn next_turn() -> Instant {
    Instant::now() + TURN / STEPS.into()
}

/// The column and the row of a picture among others.
const fn place(index: u16) -> [u16; 2] {
    [index % ROW, index / ROW]
}

/// Draws this many pictures, in rows. `ink` tells how much ink is at a point of one.
fn draw(side: u16, count: u16, ink: impl Fn(u16, [f32; 2], f32) -> f32) -> Image {
    let scale = f32::from(side) / BOX;
    let [across, down] = [count.min(ROW), count.div_ceil(ROW)];
    let pixel = |x: u16, y: u16| {
        let index = y / side * ROW + x / side;
        let at = [x, y].map(|at| (f32::from(at % side) + 0.5) / scale);
        let ink = if index < count { ink(index, at, scale) } else { 0.0 };
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's from 0 to 1")]
        let ink = (ink * 255.0).round() as u8;
        ink
    };
    let whole = [across, down].map(|count| count * side);
    let pixels = (0..whole[1]).flat_map(|y| (0..whole[0]).map(move |x| [x, y])).map(|[x, y]| pixel(x, y)).collect();
    Image { offset: [0, 0], size: whole, colored: false, pixels }
}

/// How much of a pixel is covered by a shape whose edge is this `far`. Inside of the shape that's negative.
fn cover(far: f32, scale: f32) -> f32 {
    far.mul_add(-scale, 0.5).clamp(0.0, 1.0)
}

/// The distance of a point to a line between two others.
pub fn from_line([x, y]: [f32; 2], [from, to]: [[f32; 2]; 2]) -> f32 {
    let [across, down] = [to[0] - from[0], to[1] - from[1]];
    let along = (x - from[0]).mul_add(across, (y - from[1]) * down) / across.mul_add(across, down * down);
    let along = along.clamp(0.0, 1.0);
    (x - along.mul_add(across, from[0])).hypot(y - along.mul_add(down, from[1]))
}

fn from_point([x, y]: [f32; 2], to: [f32; 2]) -> f32 {
    (x - to[0]).hypot(y - to[1])
}

fn dot(at: [f32; 2]) -> f32 {
    from_point(at, [7.0, 7.0]) - 4.6
}

fn check(at: [f32; 2]) -> f32 {
    let lines = [[[2.9, 7.5], [5.7, 10.4]], [[5.7, 10.4], [11.2, 3.8]]];
    lines.map(|line| from_line(at, line)).into_iter().fold(f32::INFINITY, f32::min) - 1.15
}

fn plus(at: [f32; 2]) -> f32 {
    from_line(at, [[7.0, 3.6], [7.0, 10.4]]).min(from_line(at, [[3.6, 7.0], [10.4, 7.0]])) - 0.95
}

fn moon(at: [f32; 2]) -> f32 {
    (from_point(at, [6.7, 7.3]) - 4.7).max(4.1 - from_point(at, [9.0, 5.0]))
}

fn bell(at: [f32; 2]) -> f32 {
    let dome = from_point(at, [7.0, 5.7]) - 3.6;
    let body = (at[0] - 7.0).abs() - (at[1] - 5.7).mul_add(0.12, 3.6);
    let body = body.max((at[1] - 7.6).abs() - 1.9);
    let brim = from_line(at, [[2.8, 9.8], [11.2, 9.8]]) - 0.8;
    let clapper = (from_point(at, [7.0, 11.4]) - 1.7).max(11.3 - at[1]);
    let knob = from_point(at, [7.0, 1.9]) - 0.9;
    [dome, body, brim, clapper, knob].into_iter().fold(f32::INFINITY, f32::min)
}

/// A ring with its gap at this part of a turn from the top.
fn ring(at: [f32; 2], turn: f32, scale: f32) -> f32 {
    // The radius of the ring, half of its thickness, and how much of it there is.
    const FAR: f32 = 4.7;
    const THICK: f32 = 1.05;
    const WHOLE: f32 = 0.7;
    let from_middle = [at[0] - 7.0, at[1] - 7.0];
    let line = (from_middle[0].hypot(from_middle[1]) - FAR).abs();
    let angle = (from_middle[0].atan2(-from_middle[1]) / TAU - turn).rem_euclid(1.0);
    let end = |turn: f32| {
        let (sin, cos) = (turn * TAU).sin_cos();
        from_point(at, [sin.mul_add(FAR, 7.0), cos.mul_add(-FAR, 7.0)])
    };
    let arc = if angle <= WHOLE { line } else { end(turn).min(end(turn + WHOLE)) };
    cover(arc - THICK, scale).max(cover(line - THICK, scale) * GAP)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [State; 9] = [
        State::Asleep,
        State::Printed,
        State::OtherWorks,
        State::OtherAnswered,
        State::Works,
        State::OtherAsks,
        State::Rang,
        State::Answered,
        State::Needs,
    ];

    /// The pixels of a sign, in the size for a Retina display.
    fn drawn(signs: &Signs, state: State) -> Vec<u8> {
        let Part { image, from } = signs.mark(state, [0, 0]).image.unwrap();
        let [side, wide] = [signs.side(), image.size[0]].map(usize::from);
        let rows = image.pixels.chunks(wide);
        rows.flat_map(|row| row[from[0].into()..][..side].to_vec()).collect()
    }

    /// Otherwise a name would move when the state changes, or two states would look the same without colors.
    #[test]
    fn signs_have_one_size_and_no_two_have_one_shape() {
        let signs = Signs::new(28);
        for state in ALL {
            assert_eq!(signs.mark(state, [3, 4]).size, [28; 2]);
            let own = drawn(&signs, state);
            let edge = (0..28).flat_map(|at| [own[at], own[27 * 28 + at], own[at * 28], own[at * 28 + 27]]);
            assert_eq!(edge.max(), Some(0), "{state:?} is cut");
            for other in ALL.into_iter().filter(|other| *other != state) {
                let other = drawn(&signs, other);
                let apart = own.iter().zip(&other).filter(|(one, other)| one.abs_diff(**other) > 128).count();
                assert!(apart > 28, "{state:?} looks like another: {apart} pixels");
            }
        }
    }

    /// Turns one of each to the last step, where no ring is painted, with this over them.
    fn turned(signs: &Signs, step: Option<u16>, above: &[Mark]) -> (Vec<[u16; 2]>, Vec<Mark>) {
        let (mut marks, mut turning) = (vec![], vec![]);
        for (at, state) in (0..).step_by(28).zip(ALL) {
            marks.push(signs.mark(state, [i32::from(at), 0]));
            marks.push(Mark { at: [at, 28], size: [28, 2], color: [0; 3], image: None }); // right under it
        }
        signs.turn_to(Some(STEPS), &mut marks, &[], &mut vec![]);
        signs.turn_to(step, &mut marks, above, &mut turning);
        (marks.iter().step_by(2).map(|mark| mark.image.as_ref().unwrap().from).collect(), turning)
    }

    #[test]
    fn only_the_rings_turn_and_they_stand_still_when_there_is_to_be_less_motion() {
        let signs = Signs::new(28);
        let rings = [State::OtherWorks, State::Works].map(|state| {
            let index = ALL.iter().position(|other| *other == state).unwrap();
            (index, signs.mark(state, [i32::try_from(index).unwrap() * 28, 0]))
        });
        let (from, turning) = turned(&signs, Some(STEPS), &[]);
        let gone = place(STEPS).map(|at| at * 28);
        assert_eq!(turning, rings.clone().map(|(_, ring)| ring), "as they are at rest");
        for (index, from) in from.into_iter().enumerate() {
            let is_ring = rings.iter().any(|(ring, _)| *ring == index);
            assert_eq!(from, if is_ring { gone } else { [0, 0] }, "{:?}", ALL[index]);
        }
        assert_eq!(turned(&signs, None, &[]), (vec![[0, 0]; 9], vec![]));
    }

    /// A Mac would show it over the list that covers it.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_ring_that_something_covers_stands_still() {
        let signs = Signs::new(28);
        let all = Mark { at: [0, 27], size: [28 * 9, 40], color: [0; 3], image: None };
        assert_eq!(turned(&signs, Some(STEPS), std::slice::from_ref(&all)), (vec![[0, 0]; 9], vec![]));
        let beside = Mark { at: [0, 28], ..all };
        assert_eq!(turned(&signs, Some(STEPS), &[beside]).1.len(), 2);
    }

    #[test]
    fn each_step_of_a_ring_is_another_and_the_last_picture_has_none() {
        let signs = Signs::new(28);
        for image in &signs.rings {
            let picture = |index: u16| {
                let [x, y] = place(index).map(|at| usize::from(at * 28));
                let rows = image.pixels.chunks(image.size[0].into()).skip(y).take(28);
                rows.flat_map(|row| row[x..][..28].to_vec()).collect::<Vec<_>>()
            };
            let steps: Vec<_> = (0..STEPS).map(picture).collect();
            assert!(steps.iter().enumerate().all(|(at, step)| !steps[..at].contains(step)));
            assert_eq!(picture(STEPS), vec![0; 28 * 28]);
        }
    }

    #[test]
    fn what_its_user_has_to_do_something_about_goes_before_the_rest() {
        assert!(ALL.is_sorted());
        assert_eq!(ALL.map(State::calls), [false, false, false, false, false, false, true, true, true]);
    }
}
