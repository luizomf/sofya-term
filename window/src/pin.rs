//! The icon at the right end of the top of a window, which shows and hides the panel beside the terminal: a window with
//! its right side marked, and that side is full while the panel is there. This is only numbers: where it is, and what
//! to paint. All in pixels, except for the constants.
//!
//! It's beside the tabs. With no tabs it's above the blocks, a terminal beside the panel or several of them, which
//! begin lower for it. A terminal alone begins right at the top, so there it's over the corner of the first row, and
//! whoever draws it shows it only while the mouse is near.

use sofya_wire::Rgb;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{
    block,
    figures::drawn,
    font::Image,
    keys,
    label::Labels,
    painter::{Mark, Part},
    row::{self, rounded, tint, whole},
};

/// In logical pixels: the side of its drawing, and the space between the last tab and it.
const DRAWING: f32 = 14.0;
const BEFORE: f32 = 8.0;
/// How much further from the right edge it is than the tabs were: a Mac keeps the corner of a window with no title bar
/// too, about 16 points around, and a click there never arrives.
const CORNER: f32 = 6.0;
/// What it has of the top of a window with no tabs, where it's as low as it can be: a Mac keeps the first 7 points of
/// a window with no title bar for whoever resizes it, and a click there never arrives.
const LOW: f32 = 18.0;
/// How much of what is under it is covered at its left and above it, where it's over letters.
const AROUND: f32 = 3.0;
/// How much of the text's color it has: a quiet grey, and more under the mouse.
const REST: f32 = 0.42;
const LIT: f32 = 0.9;
/// What it says under a mouse that stays: the height, the space around the words and before the icon, the size of the
/// letters, the radius of the corners, and how much of the text's color is behind them.
const TIP: f32 = 18.0;
const PADDING: f32 = 7.0;
const APART: f32 = 6.0;
const FONT_SIZE: f32 = 11.0;
const RADIUS: f32 = 5.0;
const PLATE: f32 = 0.21;
/// How long the mouse stays on it before it says that.
const STAYS: Duration = Duration::from_millis(600);

/// The window where it is: its width, and the height of its row of tabs, which is 0 if it has none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub width: u32,
    pub row: i16,
    pub scale: f32,
}

/// How much of the top of a window is the icon's, and the tabs' if there are any. A panel and the blocks begin below
/// it.
pub fn band(row: i16, scale: f32) -> i16 {
    if row > 0 { row } else { whole(LOW * scale) }
}

/// How much of a window this wide the tabs have, with this much for a panel beside the terminal: up to that panel, or
/// up to the icon, which ends where the last tab did.
pub fn before(width: u32, aside: u32, scale: f32) -> u32 {
    width.saturating_sub(aside.max(whole((DRAWING + BEFORE + CORNER) * scale).unsigned_abs().into()))
}

/// What is over the terminal: the panel, or the card with the windows by their last use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    Panel,
    Card,
}

/// What hides the letters above a panel that is over a terminal with no room for the icon: that panel begins below
/// the icon, and half of the first row would be in sight there. The card is further down, and what is above it is to
/// be read.
pub fn above(place: &Place, has_room: bool, over: Option<([i32; 4], Over)>, color: Rgb) -> Option<Mark> {
    let ([left, top, ..], Over::Panel) = over? else { return None };
    (!has_room).then(|| block::solid([left, 0, place.right() - left, top], color))
}

/// Whether it shows. Where it has no room of its own, a terminal alone that begins at the top of the window, it's over
/// the end of the first row: so it's there while the mouse is near the top, as the handle of the window is, and not
/// over the bar of a search.
pub const fn is_there(has_room: bool, mouse_is_near: bool, is_searching: bool) -> bool {
    has_room || (mouse_is_near && !is_searching)
}

impl Place {
    fn long(&self, length: f32) -> i32 {
        whole(length * self.scale).into()
    }

    fn right(&self) -> i32 {
        i32::try_from(self.width).unwrap_or(i32::MAX)
    }

    /// The corner of the drawing: in the middle of a tab if there are tabs, and at the end of what it has if not.
    fn drawing(&self) -> [i32; 2] {
        let left = self.right() - row::end(self.scale) - self.long(CORNER) - self.long(DRAWING);
        let top =
            if self.row > 0 { row::middle(self.scale) - self.long(DRAWING) / 2 } else { self.long(LOW - DRAWING) };
        [left, top]
    }

    /// What a click counts for: from half of the space after the last tab to the edges of the window.
    pub fn area(&self) -> [i32; 4] {
        let left = self.drawing()[0] - self.long(BEFORE) / 2;
        [left, 0, self.right() - left, band(self.row, self.scale).into()]
    }

    pub fn has(&self, [x, y]: [f64; 2]) -> bool {
        let [left, top, width, height] = self.area().map(f64::from);
        (left..left + width).contains(&x) && (top..top + height).contains(&y)
    }
}

/// What it says: what a click does now, and the key that does the same, as the menus have it.
pub fn says(is_open: bool) -> String {
    format!("{} the panel  {}", if is_open { "Hide" } else { "Show" }, keys::HINTS[2])
}

/// Whether it says what it does: only after the mouse has stayed on it, and until a click or until the mouse leaves.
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

    /// A click there: it does it, and says no more until the mouse comes again. Whether it was saying it.
    pub fn click(&mut self) -> bool {
        std::mem::replace(self, Self::Clicked) == Self::Now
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

/// What it's drawn with, for a screen of one scale.
pub struct Look {
    pub scale: f32,
    /// With the side only marked, and with it full.
    drawings: [Arc<Image>; 2],
    labels: Labels,
    /// Its quarters are the corners of what it says.
    disc: Arc<Image>,
}

impl Look {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            drawings: [false, true].map(|is_full| Arc::new(drawn(&lines(is_full), DRAWING, 0.55, scale))),
            labels: Labels::new(FONT_SIZE * scale),
            disc: Arc::new(row::disc(whole(RADIUS * scale).unsigned_abs())),
        }
    }

    /// What hides the letters under it, and under what it says, with the color of the terminal, so that both are as
    /// clear there as anywhere else.
    pub fn plate(place: &Place, said: &[Mark], color: Rgb) -> Mark {
        let [icon, top] = place.drawing();
        let left = said.iter().map(|mark| i32::from(mark.at[0])).fold(icon, i32::min);
        let (around, right) = (place.long(AROUND), place.right());
        block::solid([left - around, top - around, right - left + around, place.long(DRAWING) + 2 * around], color)
    }

    /// The icon, lighter if the mouse is on it.
    pub fn marks(&self, place: &Place, is_open: bool, is_lit: bool) -> Mark {
        let image = &self.drawings[usize::from(is_open)];
        Mark {
            at: place.drawing().map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
            size: image.size,
            color: tint(if is_lit { LIT } else { REST }),
            image: Some(Part { image: Arc::clone(image), from: [0, 0] }),
        }
    }

    /// What it says, at its left, as far as the window goes. Nothing in a window too narrow for a word of it.
    pub fn tip(&mut self, place: &Place, is_open: bool) -> Vec<Mark> {
        let (text, padding) = (says(is_open), f64::from(place.long(PADDING)));
        let [icon, top] = place.drawing();
        let right = f64::from(icon - place.long(APART));
        let wide = self.labels.width(&text).ceil() + padding + padding;
        let left = (right - wide).max(f64::from(place.long(APART)));
        if right - left < 6.0 * padding {
            return vec![];
        }
        let high = place.long(TIP);
        let top = (top + (place.long(DRAWING) - high) / 2).max(0);
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let [from, wide] = [left.floor() as i32, (right - left).ceil() as i32];
        let mut marks = rounded([from, top], [wide, high], &self.disc, tint(PLATE));
        let baseline = self.labels.baseline(top, high);
        marks.extend(self.labels.start(&text, [left + padding, right - padding], baseline, tint(1.0)));
        marks
    }
}

/// The lines of its drawing, in a square of 14: a frame with round corners, wider than it's high, and its right side.
/// They go through the middle of a pixel, so that they are sharp on a screen with few.
fn lines(is_full: bool) -> Vec<[[f32; 2]; 2]> {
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
    if is_full {
        // Close enough to leave nothing between them.
        lines.extend([9.0, 9.5, 10.0, 10.5, 11.0, 11.5, 12.0].map(|x| [[x, 3.5], [x, 10.5]]));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    const WITH_TABS: Place = Place { width: 1000, row: 26, scale: 1.0 };
    const ALONE: Place = Place { width: 1000, row: 0, scale: 1.0 };

    #[test]
    fn it_stands_at_the_right_end_of_the_top_with_tabs_or_with_none() {
        assert_eq!(WITH_TABS.drawing(), [972, 8], "after the last tab, in the middle of a tab");
        assert_eq!(ALONE.drawing(), [972, 4], "below what a Mac keeps of the top of a window");
        assert_eq!(WITH_TABS.area(), [968, 0, 32, 26]);
        assert_eq!(ALONE.area(), [968, 0, 32, 18]);
        let plate = Look::plate(&ALONE, &[], [0; 3]);
        assert_eq!((plate.at, plate.size), ([969, 1], [31, 20]), "to the edge of the window, and no further down");
        assert_eq!(
            Place { scale: 2.0, width: 2000, row: 52 }.area(),
            [1936, 0, 64, 52],
            "on a screen with more pixels"
        );
    }

    #[test]
    fn a_click_counts_up_to_the_corner_of_the_window_and_not_over_a_tab_or_a_letter() {
        assert!(WITH_TABS.has([999.0, 0.0]) && WITH_TABS.has([968.0, 25.0]));
        assert!(!WITH_TABS.has([967.0, 10.0]) && !WITH_TABS.has([990.0, 26.0]));
        assert!(ALONE.has([990.0, 17.0]) && !ALONE.has([990.0, 18.0]));
    }

    /// Real clicks on a Mac, in a window with no title bar: none arrives in the first 7 points of the top, nor up to
    /// about 16 points from the corner. The tests that drive the app can't see that, so the numbers are here.
    #[test]
    fn its_lines_are_out_of_the_corner_that_a_mac_keeps() {
        for place in [WITH_TABS, ALONE] {
            let [left, top] = place.drawing();
            // The corner of its frame at the right of its top, and the first row of pixels that a click reaches.
            let (across, down) = (f64::from(place.right() - left) - 12.5, (f64::from(top) + 2.5).max(7.0));
            assert!(across.hypot(down) > 16.5, "{across} from the right and {down} from the top");
        }
    }

    #[test]
    fn over_letters_it_is_there_only_while_the_mouse_is_near_and_nobody_searches() {
        assert!(is_there(true, false, false) && is_there(true, false, true), "beside the tabs, or above the blocks");
        assert!(!is_there(false, false, false), "the first row is for its letters");
        assert!(is_there(false, true, false));
        assert!(!is_there(false, true, true), "the bar of the search is there");
    }

    /// Over letters, they show neither through what it says nor between that and the icon.
    #[test]
    fn what_it_says_over_letters_has_them_hidden_too() {
        let said = Look::new(1.0).tip(&ALONE, false);
        let left = said.iter().map(|mark| i32::from(mark.at[0])).min().unwrap();
        let plate = Look::plate(&ALONE, &said, [0; 3]);
        assert!(left < 900, "the words are at the left of the icon: {left}");
        assert_eq!(plate.at.map(i32::from), [left - 3, 1]);
        assert_eq!(plate.size.map(i32::from), [1003 - left, 20], "to the edge of the window");
        for mark in &said {
            let (top, bottom) = (i32::from(mark.at[1]), i32::from(mark.at[1]) + i32::from(mark.size[1]));
            assert!(top >= 1 && bottom <= 21, "from {top} to {bottom}");
        }
    }

    #[test]
    fn a_panel_over_a_terminal_alone_has_nothing_above_it_and_a_card_keeps_what_is_above_it() {
        let panel = [392, 18, 600, 300];
        let above = above(&ALONE, false, Some((panel, Over::Panel)), [0; 3]).unwrap();
        assert_eq!((above.at, above.size), ([392, 0], [608, 18]), "up to the top and to the right edge");
        assert!(super::above(&ALONE, false, Some(([260, 243, 440, 130], Over::Card)), [0; 3]).is_none());
        assert!(super::above(&WITH_TABS, true, Some((panel, Over::Panel)), [0; 3]).is_none(), "the tabs are there");
        assert!(super::above(&ALONE, false, None, [0; 3]).is_none());
    }

    /// Whatever the tabs have of the width ends before it.
    #[test]
    fn the_tabs_leave_it_its_room() {
        let tabs = row::Row { tabs: 40, width: before(1000, 0, 1.0), scale: 1.0 };
        assert_eq!(tabs.find([967.0, 10.0]), Some(39), "the last tab, right before it");
        assert_eq!(tabs.find([972.0, 10.0]), None);
        assert_eq!(
            before(1000, 368, 1.0),
            632,
            "a panel beside the terminal has more than that, and the icon is above it"
        );
        assert_eq!(before(10, 0, 1.0), 0);
        assert_eq!(band(26, 1.0), 26);
        assert_eq!(band(0, 2.0), 36, "a panel begins below it where there are no tabs too");
    }

    #[test]
    fn its_side_is_full_while_the_panel_is_there() {
        let ink = |image: &Image, [x, y]: [u16; 2]| image.pixels[usize::from(y * image.size[0] + x)];
        let look = Look::new(1.0);
        let [marked, full] = [false, true].map(|is_open| look.marks(&WITH_TABS, is_open, false).image.unwrap().image);
        assert_eq!((ink(&marked, [10, 7]), ink(&full, [10, 7])), (0, 255), "inside of the side");
        assert_eq!((ink(&marked, [5, 7]), ink(&full, [5, 7])), (0, 0), "the rest is empty in both");
        assert_eq!((ink(&marked, [8, 7]), ink(&marked, [1, 7])), (255, 255), "the line of the side, and the frame");
    }

    #[test]
    fn it_says_what_a_click_does_and_its_key() {
        assert!(says(false).starts_with("Show the panel") && says(true).starts_with("Hide the panel"));
        assert!(says(false).ends_with(keys::HINTS[2]));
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
        assert!(!says.click() && says.due().is_none(), "a click before it said anything");
        assert!(!says.tick(came + STAYS), "the mouse is still there, and whoever clicked knows what it does");
        says.point(false, came);
        says.point(true, came);
        says.tick(came + STAYS);
        assert!(says.click() && !says.point(true, came + STAYS), "a click takes it away");
        assert!(says.due().is_none(), "until the mouse comes again");
    }

    /// The words end before the icon, and begin inside of the window.
    #[test]
    fn what_it_says_is_at_its_left_and_inside_of_the_window() {
        let mut look = Look::new(1.0);
        for place in [WITH_TABS, ALONE, Place { width: 200, ..ALONE }] {
            let marks = look.tip(&place, false);
            assert!(marks.len() > 4, "a plate and letters");
            let [icon, _] = place.drawing();
            for mark in &marks {
                let (left, right) = (i32::from(mark.at[0]), i32::from(mark.at[0]) + i32::from(mark.size[0]));
                assert!(left >= 6 && right <= icon - 6, "from {left} to {right}, with the icon at {icon}");
                assert!(mark.at[1] >= 0);
            }
        }
        assert!(look.tip(&Place { width: 60, ..ALONE }, false).is_empty(), "no room for a word");
    }
}
