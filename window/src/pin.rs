//! The icon that shows and hides the panel beside the terminal: a window with its right side marked, which is full
//! while the panel is open. It has two places, and is never in both. Where the system can put a button in the title
//! bar, and while that bar shows, `system.rs` puts it at the end of the bar. Else it's in the panel itself, at the end of
//! its search, where a click hides that panel: `panel/look.rs` says where. A terminal gives it no room.

use std::time::{Duration, Instant};

use crate::{figures, font::Image, keys};

/// The side of the square that its drawing is in, in logical pixels.
pub const SIDE: f32 = 14.0;
/// How wide its lines are.
pub const THICK: f32 = 1.1;
/// How long the mouse stays on the one in the panel before it says what a click does.
const STAYS: Duration = Duration::from_millis(600);

/// What it says to a mouse that stays: what a click does now, and the key that does the same, as the menus have it.
pub fn says(is_open: bool) -> String {
    format!("{} the panel  {}", if is_open { "Hide" } else { "Show" }, keys::HINTS[2])
}

/// The lines of its drawing: a frame with round corners, wider than it's high, and its right side, which is full while
/// the panel is open. They go through the middle of a pixel, so that they are sharp on a screen with few.
pub fn lines(is_open: bool) -> Vec<[[f32; 2]; 2]> {
    const FRAME: [[f32; 2]; 13] = [
        [3.0, 2.5],
        [11.0, 2.5],
        [12.1, 2.9],
        [12.5, 4.0],
        [12.5, 10.0],
        [12.1, 11.1],
        [11.0, 11.5],
        [3.0, 11.5],
        [1.9, 11.1],
        [1.5, 10.0],
        [1.5, 4.0],
        [1.9, 2.9],
        [3.0, 2.5],
    ];
    let mut lines: Vec<_> = FRAME.array_windows().copied().collect();
    lines.push([[8.5, 2.5], [8.5, 11.5]]);
    if is_open {
        // Close enough to leave nothing between them.
        lines.extend([9.0, 9.5, 10.0, 10.5, 11.0, 11.5, 12.0].map(|x| [[x, 3.5], [x, 10.5]]));
    }
    lines
}

/// The drawing as the window paints it, for a screen of this scale.
pub fn drawn(is_open: bool, scale: f32) -> Image {
    figures::drawn(&lines(is_open), SIDE, THICK / 2.0, scale)
}

/// Whether the one in the panel says what it does: only after the mouse has stayed on it, and until a click or until
/// the mouse leaves. In the title bar the system does this.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Says {
    #[default]
    Nothing,
    /// From when on it will.
    Soon(Instant),
    Now,
    /// The mouse is still on it after a click, and whoever clicked knows what it does.
    Clicked,
}

impl Says {
    /// The mouse came to it, or left it. Whether something is to be painted again.
    pub fn point(&mut self, is_on_it: bool, now: Instant) -> bool {
        let was_said = *self == Self::Now;
        *self = match (is_on_it, *self) {
            (false, _) => Self::Nothing,
            (true, Self::Nothing) => Self::Soon(now + STAYS),
            (true, still) => still,
        };
        was_said && *self != Self::Now
    }

    /// A click there: it does it, and says no more until the mouse comes again.
    pub const fn click(&mut self) {
        *self = Self::Clicked;
    }

    /// When it has to be asked again.
    pub const fn due(self) -> Option<Instant> {
        if let Self::Soon(when) = self { Some(when) } else { None }
    }

    /// Whether its time has come, and it's to be painted. It's true once.
    pub fn tick(&mut self, now: Instant) -> bool {
        let is_time = self.due().is_some_and(|when| when <= now);
        if is_time {
            *self = Self::Now;
        }
        is_time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_a_click_does_now_and_the_key_of_the_menus() {
        let key = keys::HINTS[2];
        assert_eq!((says(false), says(true)), (format!("Show the panel  {key}"), format!("Hide the panel  {key}")));
        assert_eq!(key, if cfg!(target_os = "macos") { "⇧⌘S" } else { "Ctrl+Shift+Alt+S" });
    }

    #[test]
    fn its_side_is_full_only_while_the_panel_is_open_and_all_of_it_is_inside_its_square() {
        let (closed, open) = (lines(false), lines(true));
        assert!(open.starts_with(&closed), "the same window");
        let inside = &open[closed.len()..];
        assert!(inside.len() > 1 && inside.iter().all(|[from, to]| from[0].to_bits() == to[0].to_bits()), "it stands");
        let is_at_the_right = |[from, _]: &[[f32; 2]; 2]| from[0] > 8.5 && from[0] < 12.5;
        assert!(inside.iter().all(is_at_the_right), "on the side where the panel opens: {inside:?}");
        let gaps: Vec<_> = inside.array_windows().map(|[one, next]| next[0][0] - one[0][0]).collect();
        assert!(gaps.iter().all(|gap| *gap < THICK), "with nothing between them: {gaps:?}");
        let half = THICK / 2.0;
        let fits = |at: f32| at - half >= 0.0 && at + half <= SIDE;
        assert!(open.iter().flatten().flatten().all(|at| fits(*at)));
    }

    #[test]
    fn what_the_window_paints_has_its_side_full_while_the_panel_is_there() {
        let ink = |image: &Image, [x, y]: [u16; 2]| image.pixels[usize::from(y * image.size[0] + x)];
        let [marked, full] = [false, true].map(|is_open| drawn(is_open, 1.0));
        assert_eq!((marked.size, full.size), ([14, 14], [14, 14]));
        assert_eq!((ink(&marked, [10, 7]), ink(&full, [10, 7])), (0, 255), "inside of the side");
        assert_eq!((ink(&marked, [5, 7]), ink(&full, [5, 7])), (0, 0), "the rest is empty in both");
        assert_eq!((ink(&marked, [8, 7]), ink(&marked, [1, 7])), (255, 255), "the line of the side, and the frame");
        assert_eq!(drawn(true, 2.0).size, [28, 28], "on a screen with more pixels");
    }

    #[test]
    fn it_says_that_only_once_the_mouse_has_stayed_and_until_a_click_or_until_it_leaves() {
        let (mut says, came) = (Says::default(), Instant::now());
        assert!(!says.point(true, came) && says.due() == Some(came + STAYS));
        assert!(!says.point(true, came + STAYS / 2), "it moved over it");
        assert_eq!(says.due(), Some(came + STAYS), "and the time is still counted from when it came");
        assert!(!says.tick(came + STAYS / 2) && says != Says::Now);
        assert!(says.tick(came + STAYS) && says == Says::Now);
        assert!(!says.tick(came + 2 * STAYS) && says.due().is_none(), "painted once");
        assert!(says.point(false, came + 2 * STAYS) && says == Says::Nothing, "it left");

        says.point(true, came);
        says.click();
        assert!(says.due().is_none(), "a click before it said anything");
        assert!(!says.tick(came + STAYS), "the mouse is still there, and whoever clicked knows what it does");
        says.point(false, came);
        says.point(true, came);
        says.tick(came + STAYS);
        says.click();
        assert!(!says.point(true, came + STAYS) && says.due().is_none(), "until the mouse comes again");
    }
}
