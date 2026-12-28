//! The row of the windows of a session, in the last line of the terminal: `notes:1 code:2`, close together, and
//! the session at the right. With one window too if somebody gave a name to it or to the session, since the two make
//! the name that every command takes, `docs:2`. Without a name it's a terminal as any other, and has no row: only the
//! light of Control B comes over its last line. As the row of tabs, it's only numbers, in pixels but for the constants.
//!
//! A mark has a place of its own after each name, so a bell moves nothing. A new name does, and waits for the
//! mouse to be still: see `Still`.

use sofya_wire::{Colors, Rgb};

use crate::{
    label::Labels,
    painter::Mark,
    row::{tint, whole},
    settings,
    still::Rows,
};

/// At both ends of the row, in logical pixels.
const SIDE: f32 = 8.0;
/// Of the height of the line: its letters, a mark, what's between a mark and the next name, the longest that a
/// window may be, and the room for the session.
const FONT_SIZE: f64 = 0.72;
const MARK: f64 = 0.9;
const GAP: f64 = 0.2;
const LONGEST: f64 = 16.0;
const RIGHT: f64 = 8.0;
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

    fn part(&self, share: f64) -> f64 {
        (f64::from(self.height) * share).round()
    }

    /// How much room each of these takes, with its mark and what comes before the next.
    pub fn lengths(&self, rows: &Rows) -> Vec<i32> {
        let length = |(index, text): (usize, &str)| {
            let text = self.labels.width(&format!("{text}:{}", index + 1)).ceil();
            #[expect(clippy::cast_possible_truncation, reason = "no longer than a few hundred")]
            let length = (text + self.part(MARK) + self.part(GAP)).min(self.part(LONGEST)) as i32;
            length
        };
        rows.windows.iter().map(|window| window.text.as_str()).enumerate().map(length).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strip<'a> {
    /// What each of the windows would take, by `Look::lengths`.
    pub lengths: &'a [i32],
    /// Of the window of the app.
    pub width: u32,
    pub scale: f32,
    /// Where the line is, and how high.
    pub top: i32,
    pub height: i32,
}

impl Strip<'_> {
    /// Which window is here.
    pub fn find(&self, [x, y]: [f64; 2]) -> Option<usize> {
        let inside = x >= 0.0 && (f64::from(self.top)..f64::from(self.top + self.height)).contains(&y);
        self.edges().iter().position(|[_, right]| inside && x < f64::from(*right))
    }

    /// How far from the left of a window this is.
    pub fn hold(&self, index: usize, x: f64) -> f64 {
        x - self.edges().get(index).map_or(0.0, |[left, _]| f64::from(*left))
    }

    /// Which place a window goes to, when it's dragged so that its left would be here: where it moves the least.
    /// The others may be longer or shorter, and it never jumps back and forth between two of them.
    pub fn place(&self, index: usize, left: f64) -> usize {
        let edges = self.edges();
        let lengths = edges.iter().map(|[left, right]| right - left).enumerate();
        let mut lefts = vec![self.side()];
        for (_, length) in lengths.filter(|(other, _)| *other != index) {
            lefts.push(lefts.last().map_or(0, |last| last + length));
        }
        let far = |place: &usize| (f64::from(lefts[*place]) - left).abs();
        (0..lefts.len()).min_by(|one, other| far(one).total_cmp(&far(other))).unwrap_or(index)
    }

    fn side(&self) -> i32 {
        whole(SIDE * self.scale).into()
    }

    fn right(&self) -> i32 {
        i32::try_from(self.width).unwrap_or(i32::MAX) - self.side()
    }

    /// For the session, in which nothing else goes.
    fn room(&self) -> i32 {
        #[expect(clippy::cast_possible_truncation, reason = "a few hundred pixels")]
        let room = (f64::from(self.height) * RIGHT) as i32;
        room.min(self.right() / 3).max(0)
    }

    /// The left and the right of what each window has. Without room for all of them the longest give up theirs.
    fn edges(&self) -> Vec<[i32; 2]> {
        let mut left = (self.right() - self.room() - self.side()).max(0);
        let mut sorted = self.lengths.to_vec();
        sorted.sort_unstable();
        let mut most = i32::MAX;
        for (length, count) in sorted.iter().zip((1..=i32::try_from(sorted.len()).unwrap_or(i32::MAX)).rev()) {
            if *length > left / count {
                most = left / count;
                break;
            }
            left -= length;
        }
        let mut end = self.side();
        let edges = self.lengths.iter().map(|length| {
            let start = end;
            end += length.min(&most);
            [start, end]
        });
        edges.collect()
    }

    /// The windows, the one in front being blue, and the session, or the light of Control B while that waits.
    pub fn marks(&self, rows: &Rows, waits: bool, look: &mut Look) -> Vec<Mark> {
        let Colors { background, palette: [_, _, _, _, blue, ..], .. } = settings::now().theme.colors;
        let [mark, gap] = [MARK, GAP].map(|share| look.part(share));
        let labels = &mut look.labels;
        let baseline = labels.baseline(self.top, self.height);
        let right = f64::from(self.right());
        if rows.windows.is_empty() {
            let left = right - labels.width(LIGHT);
            #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
            let under = self.under_from((left - gap).floor() as i32, background);
            let light = labels.start(LIGHT, [left, right + 1.0], baseline, blue);
            return if waits { [vec![under], light].concat() } else { vec![] };
        }
        let mut marks = vec![self.under_from(0, background)];
        for (index, (window, edges)) in rows.windows.iter().zip(self.edges()).enumerate() {
            let [left, right] = edges.map(f64::from);
            let color = if window.id == rows.window { blue } else { tint(if window.asleep { ASLEEP } else { AWAKE }) };
            let end = right - gap - mark;
            // A name may lose its end, and the number is what a command takes.
            let number = format!(":{}", index + 1);
            let middle = end - labels.width(&number);
            if labels.width(&format!("{}{number}", window.text)) <= end - left {
                marks.extend(labels.start(&format!("{}{number}", window.text), [left, end], baseline, color));
            } else if middle > left {
                marks.extend(labels.start(&window.text, [left, middle], baseline, color));
                marks.extend(labels.start(&number, [middle, end + 1.0], baseline, color));
            } else {
                marks.extend(labels.start(&number[1..], [left, right], baseline, color));
            }
            let sign = if window.rang { "🔔" } else { "✚" };
            if (window.rang || window.printed) && end >= left {
                marks.extend(labels.center(sign, [end, end + mark], baseline, tint(AWAKE)));
            }
        }
        let (text, color) = if waits { (LIGHT, blue) } else { (rows.session.as_str(), tint(ASLEEP)) };
        let left = right - labels.width(text).min(self.room().into());
        marks.extend(labels.start(text, [left, right + 1.0], baseline, color));
        marks
    }

    /// All of the line from here on.
    fn under_from(&self, left: i32, color: Rgb) -> Mark {
        let left = left.max(0);
        let size = [self.width.saturating_sub(left.unsigned_abs()), self.height.unsigned_abs()];
        let at = [left, self.top].map(|at| i16::try_from(at).unwrap_or(i16::MAX));
        Mark { at, size: size.map(|length| u16::try_from(length).unwrap_or(u16::MAX)), color, image: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::still::Target;

    const HEIGHT: i32 = 32;

    fn rows(names: &[&str]) -> Rows {
        let target = |(id, name): (u64, &&str)| Target { id, text: (*name).into(), ..Target::default() };
        let windows = (0..).zip(names).map(target).collect();
        Rows { windows, session: "docs".into(), ..Rows::default() }
    }

    const fn strip(lengths: &[i32], width: u32) -> Strip<'_> {
        Strip { lengths, width, scale: 2.0, top: 1000, height: HEIGHT }
    }

    #[test]
    fn a_click_finds_its_window_and_the_rest_of_the_line_is_nobodys() {
        let strip = strip(&[100, 60, 200], 1920);
        assert_eq!(strip.find([0.0, 1000.0]), Some(0), "the very corner");
        assert_eq!(strip.find([116.0, 1031.0]), Some(1));
        assert_eq!(strip.find([375.0, 1010.0]), Some(2));
        assert_eq!(strip.find([376.0, 1010.0]), None);
        assert_eq!(strip.find([20.0, 999.0]), None, "the terminal");
        assert_eq!(strip.find([20.0, 1032.0]), None, "the margin");
    }

    #[test]
    fn names_are_close_together_and_give_up_room_only_when_there_is_none() {
        let look = Look::new(HEIGHT);
        let lengths = look.lengths(&rows(&["code", "a somewhat longer name", "x"]));
        let edges = strip(&lengths, 1920).edges();
        assert!(edges.windows(2).all(|pair| pair[0][1] == pair[1][0]));
        assert!(edges[2][1] - edges[2][0] < 2 * HEIGHT + 16, "{edges:?}");
        for (lengths, width) in [(vec![300; 9], 1920), (vec![40, 500, 90], 700), (vec![50; 300], 400), (vec![90], 0)] {
            let strip = strip(&lengths, width);
            let edges = strip.edges();
            let last = edges[edges.len() - 1][1];
            assert!(last <= (strip.right() - strip.room()).max(16), "{lengths:?} in {width}: {last}");
        }
        let edges = strip(&[40, 500, 90], 700).edges();
        assert_eq!((edges[0], edges[2][1] - edges[2][0]), ([16, 56], 90), "only the long one gives");
    }

    #[test]
    fn a_mark_moves_nothing_and_the_number_stays_when_the_name_does_not_fit() {
        let mut look = Look::new(HEIGHT);
        let mut rows = rows(&["dotfiles", "claude", &"a long name ".repeat(9)]);
        let lengths = look.lengths(&rows);
        let before = strip(&lengths, 1920).marks(&rows, false, &mut look);
        (rows.windows[0].printed, rows.windows[1].rang, rows.windows[2].rang) = (true, true, true);
        assert_eq!(look.lengths(&rows), lengths);
        let after = strip(&lengths, 1920).marks(&rows, false, &mut look);
        assert_eq!(after.len(), before.len() + 3);
        assert!(before.iter().all(|mark| after.contains(mark)));

        // The last letter of each is its number, whatever is left of the name.
        for width in [1920, 600, 420, 300] {
            let marks = strip(&lengths, width).marks(&rows, false, &mut look);
            for (index, [left, right]) in strip(&lengths, width).edges().into_iter().enumerate() {
                // A letter may begin anywhere in a pixel, and be a little wider for it.
                let mut at = |x| look.labels.start(&(index + 1).to_string(), [x, 99.0], 0, [0; 3]).remove(0).size;
                let numbers = [0.0, 0.25, 0.5, 0.75].map(&mut at);
                let its = marks.iter().filter(|mark| (left..right).contains(&mark.at[0].into()));
                let there = its.filter(|mark| mark.image.is_some() && numbers.contains(&mark.size)).count();
                assert!(there > 0, "{} of {width}", index + 1);
            }
        }
    }

    #[test]
    fn the_session_is_at_the_right_and_gives_its_place_to_the_light() {
        let mut look = Look::new(HEIGHT);
        let rows = rows(&["a"]);
        let lengths = look.lengths(&rows);
        let mut right = |waits| {
            let marks = strip(&lengths, 1920).marks(&rows, waits, &mut look);
            marks.into_iter().filter(|mark| mark.at[0] > 1600).collect::<Vec<_>>()
        };
        assert_eq!((right(false).len(), right(true).len()), ("docs".len(), LIGHT.len()));
        assert_ne!(right(false)[0].color, right(true)[0].color);
    }

    #[test]
    fn a_plain_terminal_has_nothing_over_it_but_the_light_while_control_b_waits() {
        let mut look = Look::new(HEIGHT);
        let rows = Rows::default();
        assert_eq!(look.lengths(&rows), [0; 0]);
        let strip = strip(&[], 1920);
        assert_eq!((strip.marks(&rows, false, &mut look), strip.find([20.0, 1010.0])), (vec![], None));
        let marks = strip.marks(&rows, true, &mut look);
        assert_eq!(marks.len(), 1 + LIGHT.len());
        assert!(marks.iter().all(|mark| mark.at[0] > 1600), "the rest of the line is the terminal's");
        assert_eq!(i32::from(marks[0].at[0]) + i32::from(marks[0].size[0]), 1920);
    }

    #[test]
    fn a_dragged_window_goes_past_another_once_and_does_not_come_back_by_itself() {
        // A short one, a long one and a short one: under a mouse that stands still they would take turns.
        let mut lengths = vec![50, 300, 60];
        let mut at = 0;
        let hold = strip(&lengths, 1920).hold(at, 40.0);
        let mut places = vec![];
        for x in (40..700).step_by(4) {
            for _ in 0..2 {
                let place = strip(&lengths, 1920).place(at, f64::from(x) - hold);
                let own = lengths.remove(at);
                lengths.insert(place, own);
                at = place;
                places.push(at);
            }
        }
        assert!(places.is_sorted(), "{places:?}");
        assert_eq!((places[0], at), (0, 2));
        for index in 0..3 {
            let [left, _] = strip(&lengths, 1920).edges()[index];
            assert_eq!(strip(&lengths, 1920).place(index, left.into()), index, "one that wasn't moved stays");
        }
        assert_eq!(strip(&lengths, 1920).place(2, -500.0), 0, "the mouse left the window");
    }
}
