//! What tells how a window is, at a glance: one sign for each state, the same in the panel, on a tab and in the row of windows.
//! They're drawn here, as wide as each other, so that none depends on a font and nothing moves from one to the next. Each has a
//! shape of its own too, for whoever can't tell the colors apart.

use std::{
    f32::consts::TAU,
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use sofya_wire::Rgb;

use crate::{
    font::Image,
    painter::{Mark, Part},
    panel::on_panel,
    row::tint,
    system,
};

/// The box that each is drawn in, in units of its own.
const BOX: f32 = 14.0;
/// How many places the gap of the ring goes through in a turn, and how long it stays in each.
const STEPS: u16 = 12;
const PACE: Duration = Duration::from_millis(125);
/// How much of the ring there is where its gap is.
const GAP: f32 = 0.28;
/// How many times as light as what's around it a sign with a color is at least, or as dark.
const STANDS_OUT: f32 = 3.0;

/// How a window is. Of two, what shows is the greater: what its user has more to do about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Asleep,
    /// It printed something since somebody was there.
    Printed,
    /// Its agent does.
    Works,
    Rang,
    /// Its agent did, and nobody has seen it yet.
    Answered,
    /// Its agent waits for its user.
    Needs,
}

impl State {
    /// Whether it's for its user to do something about.
    pub fn calls(self) -> bool {
        self >= Self::Rang
    }

    pub fn color(self) -> Rgb {
        match self {
            Self::Needs => on_panel(3, STANDS_OUT),
            Self::Answered => on_panel(2, STANDS_OUT),
            Self::Works => on_panel(4, STANDS_OUT),
            Self::Rang => tint(0.9),
            Self::Printed => tint(0.62),
            Self::Asleep => tint(0.5),
        }
    }
}

/// All of them, in one size.
pub struct Signs {
    side: u16,
    /// Each time that the gap of the ring is somewhere else, beside each other.
    ring: Arc<Image>,
    others: [Arc<Image>; 5],
}

impl Signs {
    /// `side` is in pixels.
    pub fn new(side: u16) -> Self {
        let one = |ink: fn([f32; 2]) -> f32| Arc::new(draw(side, 1, |_, at, scale| cover(ink(at), scale)));
        let turned = |step: u16, at, scale| ring(at, f32::from(step) / f32::from(STEPS), scale);
        let others = [moon, plus, bell, check, dot].map(one);
        Self { side, ring: Arc::new(draw(side, STEPS, turned)), others }
    }

    pub const fn side(&self) -> u16 {
        self.side
    }

    /// With its upper left corner there.
    pub fn mark(&self, state: State, at: [i32; 2]) -> Mark {
        let [moon, plus, bell, check, dot] = &self.others;
        let (image, from) = match state {
            State::Works => (&self.ring, [step().unwrap_or(0) * self.side, 0]),
            State::Asleep => (moon, [0, 0]),
            State::Printed => (plus, [0, 0]),
            State::Rang => (bell, [0, 0]),
            State::Answered => (check, [0, 0]),
            State::Needs => (dot, [0, 0]),
        };
        let at = at.map(|at| i16::try_from(at).unwrap_or(i16::MAX));
        let image = Some(Part { image: Arc::clone(image), from });
        Mark { at, size: [self.side; 2], color: state.color(), image }
    }

    /// Turns the rings among these to where they are by now. False if there's none that turns.
    pub fn turn(&self, marks: &mut [Mark]) -> bool {
        self.turn_to(step(), marks)
    }

    fn turn_to(&self, step: Option<u16>, marks: &mut [Mark]) -> bool {
        let mut turns = false;
        let parts = marks.iter_mut().filter_map(|mark| mark.image.as_mut());
        for part in parts.filter(|part| Arc::ptr_eq(&part.image, &self.ring)) {
            (part.from, turns) = ([step.unwrap_or(0) * self.side, 0], step.is_some());
        }
        turns
    }
}

/// Since when they all turn, together.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// None while they stand still, for whoever asked the system for less motion.
fn step() -> Option<u16> {
    (!system::is_still()).then(|| {
        let steps = START.elapsed().as_millis() / PACE.as_millis();
        u16::try_from(steps % u128::from(STEPS)).unwrap_or(0)
    })
}

/// When a ring is to be painted again, if nothing else has the window painted before that: it turns with whatever does, and a
/// program that draws all the time makes it cost nothing.
pub fn next_turn() -> Instant {
    Instant::now() + PACE
}

/// So many pictures beside each other. `ink` says how much there is at a point of one.
fn draw(side: u16, count: u16, ink: impl Fn(u16, [f32; 2], f32) -> f32) -> Image {
    let scale = f32::from(side) / BOX;
    let pixel = |x: u16, y: u16| {
        let at = [x % side, y].map(|at| (f32::from(at) + 0.5) / scale);
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's from 0 to 1")]
        let ink = (ink(x / side, at, scale) * 255.0).round() as u8;
        ink
    };
    let pixels = (0..side).flat_map(|y| (0..side * count).map(move |x| [x, y])).map(|[x, y]| pixel(x, y)).collect();
    Image { offset: [0, 0], size: [side * count, side], colored: false, pixels }
}

/// How much of a pixel a shape covers, that's so far from its middle. It's less than nothing inside.
fn cover(far: f32, scale: f32) -> f32 {
    far.mul_add(-scale, 0.5).clamp(0.0, 1.0)
}

/// How far a point is from a line between two others.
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

/// What's left of one round thing behind another.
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

/// With its gap so much of a turn from the top.
fn ring(at: [f32; 2], turn: f32, scale: f32) -> f32 {
    // From the middle to the middle of its line, half of how thick that is, and how much of it there is.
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

    const ALL: [State; 6] = [State::Asleep, State::Printed, State::Works, State::Rang, State::Answered, State::Needs];

    /// The one of a sign, in the size of a Retina display.
    fn drawn(signs: &Signs, state: State) -> Vec<u8> {
        let Part { image, from } = signs.mark(state, [0, 0]).image.unwrap();
        let [side, wide] = [signs.side(), image.size[0]].map(usize::from);
        let rows = image.pixels.chunks(wide);
        rows.flat_map(|row| row[from[0].into()..][..side].to_vec()).collect()
    }

    /// Or a name would move when the state of its window does, and who can't tell the colors apart would see one sign.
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

    #[test]
    fn only_a_ring_turns_and_it_stands_still_when_there_is_to_be_less_motion() {
        let signs = Signs::new(28);
        let mut marks = ALL.map(|state| signs.mark(state, [0, 0]));
        let from = |marks: &[Mark]| marks.iter().map(|mark| mark.image.as_ref().unwrap().from[0]).collect::<Vec<_>>();
        assert!(signs.turn_to(Some(5), &mut marks));
        assert_eq!(from(&marks), [0, 0, 5 * 28, 0, 0, 0]);
        assert!(!signs.turn_to(None, &mut marks), "nothing to paint again");
        assert_eq!(from(&marks), [0; 6]);
        assert!(!signs.turn_to(Some(5), &mut marks[3..]), "with no ring there's nothing to paint again either");
        let now = Instant::now();
        assert!(next_turn() >= now + PACE, "no sooner after what something else had painted");
    }

    #[test]
    fn what_its_user_has_to_do_something_about_goes_before_the_rest() {
        assert!(ALL.is_sorted());
        assert_eq!(ALL.map(State::calls), [false, false, false, true, true, true]);
    }
}
