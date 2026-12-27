//! The row of the windows of a session, in the last line of the terminal. As the row of tabs, it's only
//! numbers, in pixels but for the constants.
//!
//! Each window has as much room as the others, and its mark a place at the end: neither a new name nor a
//! bell moves what somebody is about to click.

use sofya_wire::{Colors, Rgb};

use crate::{
    label::Labels,
    painter::Mark,
    row::{tint, whole},
    settings,
    still::Target,
};

/// In logical pixels: the room of a window when there's enough for all, at both ends of the row, for a mark,
/// and between two windows.
const SLOT: f32 = 180.0;
const SIDE: f32 = 8.0;
const MARK: f32 = 18.0;
const GAP: f32 = 8.0;
/// Of a line of the terminal.
const FONT_SIZE: f64 = 0.72;
/// How much of the text's color there is in a window that is awake, and in one that sleeps.
const AWAKE: f32 = 0.75;
const ASLEEP: f32 = 0.42;

/// What it says at the right while Control B waits for the next key.
const LIGHT: &str = "Ctrl+B";

/// What its letters are drawn with, for a line so high.
pub struct Look {
    height: i32,
    labels: Labels,
}

impl Look {
    pub fn new(height: i32) -> Self {
        #[expect(clippy::cast_possible_truncation, reason = "a few dozen pixels")]
        Self { height, labels: Labels::new((f64::from(height) * FONT_SIZE) as f32) }
    }

    pub const fn is_for(&self, height: i32) -> bool {
        self.height == height
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip {
    /// It shows with two or more.
    pub windows: usize,
    /// Of the window of the app.
    pub width: u32,
    pub scale: f32,
    /// Where the line is, and how high.
    pub top: i32,
    pub height: i32,
}

impl Strip {
    pub const fn shows(&self) -> bool {
        self.windows > 1
    }

    /// Which window is here.
    pub fn find(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let inside = self.shows() && (f64::from(self.top)..f64::from(self.top + self.height)).contains(&y);
        (0..self.windows).find(|index| inside && x < f64::from(self.edges(*index)[1]) && x >= 0.0)
    }

    /// The left and the right of what a window has.
    fn edges(&self, index: usize) -> [i32; 2] {
        let [side, slot, light] = [SIDE, SLOT, SLOT / 2.0].map(|length| i32::from(whole(length * self.scale)));
        let windows = i32::try_from(self.windows).unwrap_or(i32::MAX).max(1);
        let index = i32::try_from(index).unwrap_or(i32::MAX);
        let room = i32::try_from(self.width).unwrap_or(i32::MAX) - 2 * side - light;
        let slot = slot.min(room / windows).max(0);
        [index, index.saturating_add(1)].map(|index| index.saturating_mul(slot).saturating_add(side))
    }

    /// The windows, the one that has the number `front` being the blue one, and whether Control B waits. That
    /// one shows without the row too, over whatever is there.
    pub fn marks(&self, windows: &[Target], front: u64, waits: bool, look: &mut Look) -> Vec<Mark> {
        let Colors { background, palette: [_, _, _, _, blue, ..], .. } = settings::now().theme.colors;
        let labels = &mut look.labels;
        let baseline = labels.baseline(self.top, self.height);
        let mut marks = vec![];
        let right = i32::try_from(self.width).unwrap_or(i32::MAX);
        if self.shows() {
            marks.push(self.box_between([0, right], background));
            for (index, target) in windows.iter().enumerate() {
                let [left, right] = self.edges(index).map(f64::from);
                let [mark, gap] = [MARK, GAP].map(|length| f64::from(length * self.scale));
                let color = match target {
                    Target { id, .. } if *id == front => blue,
                    Target { asleep: true, .. } => tint(ASLEEP),
                    _ => tint(AWAKE),
                };
                let text = format!("{}:{}", index + 1, target.text);
                let end = right - gap - mark;
                marks.extend(labels.start(&text, [left, end], baseline, color));
                let sign = if target.rang { "🔔" } else { "✚" };
                if target.rang || target.printed {
                    marks.extend(labels.center(sign, [end, end + mark], baseline, tint(AWAKE)));
                }
            }
        }
        if waits {
            let side = i32::from(whole(SIDE * self.scale));
            #[expect(clippy::cast_possible_truncation, reason = "a few dozen pixels")]
            let left = right - side - labels.width(LIGHT).ceil() as i32;
            marks.push(self.box_between([left - side, right], background));
            marks.extend(labels.start(LIGHT, [left.into(), right.into()], baseline, blue));
        }
        marks
    }

    fn box_between(&self, [left, right]: [i32; 2], color: Rgb) -> Mark {
        let at = [left, self.top].map(|at| i16::try_from(at).unwrap_or(i16::MAX));
        let size = [right - left, self.height].map(|length| u16::try_from(length).unwrap_or(0));
        Mark { at, size, color, image: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn strip(windows: usize, width: u32) -> Strip {
        Strip { windows, width, scale: 2.0, top: 1000, height: 32 }
    }

    fn targets(names: &[&str]) -> Vec<Target> {
        let target = |(id, name): (u64, &&str)| Target { id, text: (*name).into(), ..Target::default() };
        (0..).zip(names).map(target).collect()
    }

    #[test]
    fn a_click_finds_its_window_and_the_rest_of_the_line_is_nobodys() {
        let strip = strip(3, 1920);
        assert_eq!(strip.find([0.0, 1000.0]), Some(0), "the very corner");
        assert_eq!(strip.find([16.0 + 360.0, 1031.0]), Some(1));
        assert_eq!(strip.find([1096.0, 1010.0]), None);
        assert_eq!(strip.find([20.0, 999.0]), None, "the terminal");
        assert_eq!(strip.find([20.0, 1032.0]), None, "the margin");
        assert_eq!(Strip { windows: 1, ..strip }.find([20.0, 1010.0]), None);
    }

    #[test]
    fn another_window_moves_none_while_there_is_room_for_all() {
        for windows in 2..=4 {
            assert_eq!(strip(windows, 1920).edges(1), strip(2, 1920).edges(1));
        }
        for (windows, width) in [(9, 1920), (40, 1920), (300, 400), (2, 0)] {
            let strip = strip(windows, width);
            let last = strip.edges(windows - 1)[1];
            assert!(last <= i32::try_from(width).unwrap().max(16), "{windows} in {width}: {last}");
        }
    }

    #[test]
    fn neither_a_mark_nor_a_new_name_moves_the_others() {
        let mut look = Look::new(32);
        let mut windows = targets(&["dotfiles", "claude", &"a long name ".repeat(9)]);
        let mut marks = |windows: &[Target]| strip(3, 1920).marks(windows, 0, false, &mut look);
        let before = marks(&windows);
        (windows[0].printed, windows[1].rang, windows[2].rang) = (true, true, true);
        let after = marks(&windows);
        assert_eq!(after.len(), before.len() + 3);
        assert!(before.iter().all(|mark| after.contains(mark)));
        windows[0].text = "x".into();
        let renamed = marks(&windows);
        let right = |marks: &[Mark]| marks.iter().filter(|mark| mark.at[0] >= 376).cloned().collect::<Vec<_>>();
        assert_eq!(right(&renamed), right(&after));
    }

    #[test]
    fn the_light_shows_with_one_window_too() {
        let mut look = Look::new(32);
        let alone = strip(1, 1920);
        assert_eq!(alone.marks(&targets(&["a"]), 0, false, &mut look), []);
        let marks = alone.marks(&targets(&["a"]), 0, true, &mut look);
        assert_eq!(marks.len(), 1 + LIGHT.len());
        assert!(marks.iter().all(|mark| mark.at[0] > 1700 && mark.at[1] >= 1000), "at the right, over the last line");
    }
}
