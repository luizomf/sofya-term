//! How the mouse moves and resizes a window. One without a title bar has no edges from the desktop, so this handles
//! them. It also finds double clicks, which no event tells.

use std::time::{Duration, Instant};

use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::{ElementState, MouseButton, WindowEvent},
    window::{CursorIcon, ResizeDirection as To, Window},
};

/// How close to an edge the mouse has to be, in logical pixels. That's inside of the margin of the terminal, so no
/// letter is there.
const NEAR: f64 = 6.0;

/// The longest time between the two clicks of a double click: the default of most desktops.
const SOON: Duration = Duration::from_millis(400);

#[derive(Default)]
pub struct Grip {
    under: Option<To>,
    /// When and where the button went down, unless that was the second click.
    pressed: Option<(Instant, PhysicalPosition<f64>)>,
    is_double: bool,
    at: PhysicalPosition<f64>,
}

impl Grip {
    /// Whether this event was for an edge. `bar` tells that the window has a title bar, and then the desktop handles
    /// its edges.
    pub fn touch(&mut self, window: &Window, event: &WindowEvent, bar: bool) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.at = *position;
                let near = NEAR * window.scale_factor();
                let under =
                    (!bar && !window.is_maximized()).then(|| find(*position, window.inner_size(), near)).flatten();
                if under != self.under {
                    self.under = under;
                    window.set_cursor(under.map_or(CursorIcon::Text, CursorIcon::from));
                }
                under.is_some()
            }
            WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                self.count(Instant::now(), window.scale_factor());
                let Some(under) = self.under.take_if(|_| !bar) else { return false };
                if let Err(error) = window.drag_resize_window(under) {
                    eprintln!("the window keeps its size: {error}");
                }
                true // the desktop has the mouse until the button is up, and gets that event
            }
            WindowEvent::CursorLeft { .. } => {
                self.under = None;
                false
            }
            _ => false,
        }
    }

    /// Whether the last click was the second of a double click.
    pub const fn is_double_click(&self) -> bool {
        self.is_double
    }

    fn count(&mut self, now: Instant, scale: f64) {
        let is_near = |from: PhysicalPosition<f64>| (self.at.x - from.x).hypot(self.at.y - from.y) < NEAR * scale;
        self.is_double = self.pressed.is_some_and(|(when, from)| now - when < SOON && is_near(from));
        self.pressed = (!self.is_double).then_some((now, self.at));
    }
}

fn find(at: PhysicalPosition<f64>, size: PhysicalSize<u32>, near: f64) -> Option<To> {
    let ends = |at: f64, length: u32| (at < near, at >= f64::from(length) - near);
    let ((left, right), (top, bottom)) = (ends(at.x, size.width), ends(at.y, size.height));
    Some(match (top, bottom, left, right) {
        (true, _, true, _) => To::NorthWest,
        (true, _, _, true) => To::NorthEast,
        (_, true, true, _) => To::SouthWest,
        (_, true, _, true) => To::SouthEast,
        (true, ..) => To::North,
        (_, true, ..) => To::South,
        (_, _, true, _) => To::West,
        (_, _, _, true) => To::East,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_clicks_in_one_place_are_a_double_one_and_the_third_begins_again() {
        let (mut grip, start) = (Grip::default(), Instant::now());
        let mut click = |after: u64, x: f64| {
            grip.at = PhysicalPosition::new(x, 0.0);
            grip.count(start + Duration::from_millis(after), 1.0);
            grip.is_double_click()
        };
        assert_eq!([click(0, 0.0), click(100, 1.0), click(200, 1.0), click(300, 1.0)], [false, true, false, true]);
        assert_eq!([click(1000, 1.0), click(1500, 1.0)], [false, false], "too late");
        assert_eq!([click(3000, 1.0), click(3100, 50.0)], [false, false], "too far");
    }

    #[test]
    fn an_edge_pulls_one_side_and_a_corner_two() {
        let find = |x, y| find(PhysicalPosition::new(x, y), PhysicalSize::new(100, 50), 6.0);
        assert_eq!([find(0.0, 25.0), find(99.0, 25.0)], [Some(To::West), Some(To::East)]);
        assert_eq!([find(50.0, 5.9), find(50.0, 44.0)], [Some(To::North), Some(To::South)]);
        assert_eq!([find(1.0, 1.0), find(98.0, 1.0)], [Some(To::NorthWest), Some(To::NorthEast)]);
        assert_eq!([find(1.0, 48.0), find(98.0, 48.0)], [Some(To::SouthWest), Some(To::SouthEast)]);
        assert_eq!(find(50.0, 25.0), None);
    }
}
