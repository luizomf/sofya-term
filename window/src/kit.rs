//! The three buttons at the right end of a Mac's title bar: a new tab, a shell beside this one, and the panel beside
//! the terminal. Here are their drawings and what each says. `system.rs` puts them in the bar, so they are there only
//! while the bar is, and the terminal gives them no room.

use sofya_panes::Side;

use crate::{keys::Shortcut, menu};

/// What a click on each does, from the left: its key does the same.
pub const DOES: [Shortcut; 3] = [Shortcut::OpenTab, Shortcut::Split(Side::Right), Shortcut::Pin];
/// The side of the square that a drawing is in, in points.
pub const SIDE: f64 = 14.0;
/// How wide its lines are.
pub const THICK: f64 = 1.1;

/// What one says to a mouse that stays: what a click does now, and the key that does the same, as the menus have
/// both. The one of the panel says whether it shows it or hides it.
pub fn says(does: Shortcut, is_open: bool) -> String {
    let name = match does {
        Shortcut::Pin if is_open => "Hide the panel",
        Shortcut::Pin => "Show the panel",
        _ => menu::name(does).unwrap_or_default(),
    };
    format!("{name}  {}", menu::hint(does))
}

/// A frame with round corners, wider than it's high: a window.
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

/// The lines of a drawing. A new tab is a plus, and a shell beside this one is a window cut in two. The panel is a
/// window with its right side marked, which is full while the panel is open. Most go through the middle of a pixel,
/// so that they are sharp on a screen with few.
pub fn lines(does: Shortcut, is_open: bool) -> Vec<[[f64; 2]; 2]> {
    let mut lines: Vec<_> = FRAME.array_windows().copied().collect();
    match does {
        Shortcut::Pin => {
            lines.push([[8.5, 2.5], [8.5, 11.5]]);
            if is_open {
                // Close enough to leave nothing between them.
                lines.extend([9.0, 9.5, 10.0, 10.5, 11.0, 11.5, 12.0].map(|x| [[x, 3.5], [x, 10.5]]));
            }
        }
        Shortcut::Split(_) => lines.push([[7.0, 2.5], [7.0, 11.5]]),
        _ => lines = vec![[[7.0, 2.5], [7.0, 11.5]], [[2.5, 7.0], [11.5, 7.0]]],
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_says_what_a_click_does_now_and_the_key_of_the_menus() {
        let says = |is_open| DOES.map(|does| says(does, is_open));
        assert_eq!(says(false), ["New Tab  ⌘T", "Split Right  ⌘D", "Show the panel  ⇧⌘S"]);
        assert_eq!(says(true), ["New Tab  ⌘T", "Split Right  ⌘D", "Hide the panel  ⇧⌘S"]);
    }

    #[test]
    fn the_side_of_the_panel_is_full_only_while_it_is_open_and_all_of_it_is_inside_its_square() {
        let (closed, open) = (lines(Shortcut::Pin, false), lines(Shortcut::Pin, true));
        assert!(open.starts_with(&closed), "the same window");
        let inside = &open[closed.len()..];
        assert!(inside.len() > 1 && inside.iter().all(|[from, to]| from[0].to_bits() == to[0].to_bits()), "it stands");
        let is_at_the_right = |[from, _]: &[[f64; 2]; 2]| from[0] > 8.5 && from[0] < 12.5;
        assert!(inside.iter().all(is_at_the_right), "on the side where the panel opens: {inside:?}");
        let gaps: Vec<_> = inside.array_windows().map(|[one, next]| next[0][0] - one[0][0]).collect();
        assert!(gaps.iter().all(|gap| *gap < THICK), "with nothing between them: {gaps:?}");
    }

    #[test]
    fn no_two_have_the_same_drawing_and_each_is_inside_its_square() {
        let drawn = DOES.map(|does| lines(does, false));
        assert!(drawn[0] != drawn[1] && drawn[1] != drawn[2] && drawn[0] != drawn[2]);
        assert_eq!(drawn[0].len(), 2, "a plus");
        assert!(
            drawn[1].starts_with(&drawn[2][..FRAME.len() - 1]),
            "a shell beside and the panel are both in a window"
        );
        let half = THICK / 2.0;
        let fits = |at: f64| at - half >= 0.0 && at + half <= SIDE;
        let open = lines(Shortcut::Pin, true);
        assert!(drawn.iter().chain([&open]).flatten().flatten().flatten().all(|at| fits(*at)));
        // The other two are the same whatever the panel does.
        assert!(DOES[..2].iter().all(|does| lines(*does, true) == lines(*does, false)));
    }
}
