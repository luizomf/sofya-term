//! Goes on scrolling for a moment after two fingers leave a touchpad, slower and slower. A Mac does that for all
//! programs. On Wayland each program does it, and this one does it as GTK.

use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

use winit::{
    dpi::PhysicalPosition,
    event::{MouseScrollDelta, TouchPhase},
};

/// Only moves within this time count for the speed. So if the fingers rest before they leave, nothing goes on.
const RECENT: Duration = Duration::from_millis(100);
/// How much of the speed is lost in a second.
const FRICTION: f64 = 4.0;
/// In pixels a second. Below this it doesn't begin, or stops.
const SLOW: f64 = 40.0;
const STEP: Duration = Duration::from_millis(8);

#[derive(Default)]
pub struct Glide {
    /// The last moves, while the fingers are there.
    moves: VecDeque<(Instant, [f64; 2])>,
    /// Once they left: the speed in pixels a second, and up to when it has moved already.
    thrown: Option<([f64; 2], Instant)>,
}

impl Glide {
    /// The fingers moved or left. A wheel has clicks, and never goes on.
    pub fn follow(&mut self, delta: MouseScrollDelta, phase: TouchPhase, now: Instant) {
        self.thrown = None;
        let MouseScrollDelta::PixelDelta(PhysicalPosition { x, y }) = delta else { return self.stop() };
        self.moves.push_back((now, [x, y]));
        self.moves.retain(|(when, _)| now - *when < RECENT);
        if matches!(phase, TouchPhase::Ended) {
            let far = self.moves.iter().fold([0.0, 0.0], |[x, y], (_, by)| [x + by[0], y + by[1]]);
            self.moves.clear();
            self.thrown = Some((far.map(|far| far / RECENT.as_secs_f64()), now)).filter(|(speed, _)| is_fast(*speed));
        }
    }

    pub fn stop(&mut self) {
        (self.thrown, self.moves) = (None, VecDeque::new());
    }

    /// How far to scroll since the last step, if it goes on.
    pub fn step(&mut self, now: Instant) -> Option<MouseScrollDelta> {
        let (speed, since) = self.thrown.filter(|(_, since)| *since + STEP <= now)?;
        let left = (-FRICTION * (now - since).as_secs_f64()).exp();
        let [x, y] = speed.map(|speed| speed * (1.0 - left) / FRICTION);
        self.thrown = Some((speed.map(|speed| speed * left), now)).filter(|(speed, _)| is_fast(*speed));
        Some(MouseScrollDelta::PixelDelta(PhysicalPosition { x, y }))
    }

    pub fn due(&self) -> Option<Instant> {
        self.thrown.map(|(_, since)| since + STEP)
    }
}

fn is_fast([x, y]: [f64; 2]) -> bool {
    x.hypot(y) > SLOW
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn pixels(y: f64) -> MouseScrollDelta {
        MouseScrollDelta::PixelDelta(PhysicalPosition { x: 0.0, y })
    }

    /// Five moves of 10 pixels, 10 ms apart, and the fingers leave this long after the last.
    fn thrown(rest: u64) -> (Glide, Instant) {
        let (mut glide, start) = (Glide::default(), Instant::now());
        for step in 0..5 {
            glide.follow(pixels(10.0), TouchPhase::Moved, start + Duration::from_millis(10 * step));
        }
        let left = start + Duration::from_millis(40 + rest);
        glide.follow(pixels(0.0), TouchPhase::Ended, left);
        (glide, left)
    }

    #[test]
    fn it_goes_on_slower_and_slower_and_as_far_whatever_the_steps() {
        for step in [8, 50] {
            let (mut glide, mut now) = thrown(0);
            let mut steps = vec![];
            while glide.due().is_some() {
                now += Duration::from_millis(step);
                let Some(MouseScrollDelta::PixelDelta(by)) = glide.step(now) else { panic!("it had to move") };
                steps.push(by.y);
            }
            assert!(steps.is_sorted_by(|a, b| a > b), "{steps:?}");
            let far: f64 = steps.iter().sum();
            assert!((105.0..125.0).contains(&far), "500 pixels a second, by 4, went {far}");
        }
    }

    #[test]
    fn it_stays_after_a_rest_a_click_of_the_wheel_or_when_it_is_stopped() {
        assert_eq!(thrown(150).0.due(), None);
        let (mut glide, now) = thrown(0);
        glide.follow(MouseScrollDelta::LineDelta(0.0, 1.0), TouchPhase::Moved, now);
        assert_eq!((glide.due(), glide.step(now + STEP)), (None, None));
        let (mut glide, now) = thrown(0);
        assert_eq!(glide.step(now), None, "not yet");
        glide.stop();
        assert_eq!(glide.step(now + STEP), None);
    }
}
