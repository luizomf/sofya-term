//! The button at the right end of a Mac's title bar, which shows and hides the panel beside the terminal: its drawing,
//! a window with its right side marked, and what it says. `system.rs` puts it in the bar, so it's there only while the
//! bar is, and the terminal gives it no room.

use crate::keys;

/// The side of the square that its drawing is in, in points.
pub const SIDE: f64 = 14.0;
/// How wide its lines are.
pub const THICK: f64 = 1.1;

/// What it says to a mouse that stays: what a click does now, and the key that does the same, as the menus have it.
pub fn says(is_open: bool) -> String {
    format!("{} the panel  {}", if is_open { "Hide" } else { "Show" }, keys::HINTS[2])
}

/// The lines of its drawing: a frame with round corners, wider than it's high, and its right side, which is full while
/// the panel is open. They go through the middle of a pixel, so that they are sharp on a screen with few.
pub fn lines(is_open: bool) -> Vec<[[f64; 2]; 2]> {
    const FRAME: [[f64; 2]; 13] = [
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_what_a_click_does_now_and_the_key_of_the_menus() {
        assert_eq!(says(false), "Show the panel  ⇧⌘S");
        assert_eq!(says(true), "Hide the panel  ⇧⌘S");
    }

    #[test]
    fn its_side_is_full_only_while_the_panel_is_open_and_all_of_it_is_inside_its_square() {
        let (closed, open) = (lines(false), lines(true));
        assert!(open.starts_with(&closed), "the same window");
        let inside = &open[closed.len()..];
        assert!(inside.len() > 1 && inside.iter().all(|[from, to]| from[0].to_bits() == to[0].to_bits()), "it stands");
        let is_at_the_right = |[from, _]: &[[f64; 2]; 2]| from[0] > 8.5 && from[0] < 12.5;
        assert!(inside.iter().all(is_at_the_right), "on the side where the panel opens: {inside:?}");
        let gaps: Vec<_> = inside.array_windows().map(|[one, next]| next[0][0] - one[0][0]).collect();
        assert!(gaps.iter().all(|gap| *gap < THICK), "with nothing between them: {gaps:?}");
        let half = THICK / 2.0;
        let fits = |at: f64| at - half >= 0.0 && at + half <= SIDE;
        assert!(open.iter().flatten().flatten().all(|at| fits(*at)));
    }
}
