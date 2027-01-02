//! The row of tabs, above the terminal and below the title bar if there's one. This is only numbers: where each tab is,
//! and what to paint there. All in pixels, except for the constants.

use std::sync::Arc;

use sofya_wire::{Colors, Rgb};

use crate::{
    figures::{PICTURE, Pictures},
    font::Image,
    label::Labels,
    painter::{Mark, Part},
    settings,
    signs::Signs,
    still::Target,
    theme::mix,
};

/// In logical pixels: the space above the tabs, their height, the space between them, at both ends of the row, and
/// around a title.
const TOP: f32 = 4.0;
const HEIGHT: f32 = 22.0;
const GAP: f32 = 6.0;
const SIDE: f32 = 8.0;
const PADDING: f32 = 8.0;
/// The room for the sign at both ends of a tab. It's always kept, so that the title never moves.
const BELL: f32 = 20.0;
const SIGN: f32 = 14.0;
/// Before the first picture of who is inside, and between two.
const BEFORE: f32 = 8.0;
const BETWEEN: f32 = 4.0;
/// How many pictures have the room of the number of those that have none.
const MORE: usize = 2;
const RADIUS: f32 = 6.0;
const FONT_SIZE: f32 = 12.0;

/// How much of the text's color goes into a tab and into its title: for the one in front, and for the others.
const FRONT: [f32; 2] = [0.21, 1.0];
const BEHIND: [f32; 2] = [0.055, 0.88];
/// One where a terminal that is carried can't go.
const BARRED: [f32; 2] = [0.03, 0.3];
/// How much of the color of a title its pictures have.
const INSIDE: f32 = 0.6;
/// This near to the space between two tabs, a terminal that is carried goes there.
const NEAR: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Shown,
    Hidden,
}

impl Wanted {
    /// With a single tab nothing changes, since there's no row to see: it would be a surprise when the next tab opens.
    pub const fn toggled(self, tabs: usize) -> Self {
        if matches!(self, Self::Shown) && tabs > 1 { Self::Hidden } else { Self::Shown }
    }

    /// How many tabs the row has if the window has this many.
    pub const fn in_row(self, tabs: usize) -> usize {
        if matches!(self, Self::Shown) { tabs } else { 0 }
    }
}

/// How much of the terminal the row takes. Nothing if there's only one tab.
pub fn height(tabs: usize, scale: f32) -> i16 {
    if tabs < 2 { 0 } else { whole((TOP + HEIGHT) * scale) }
}

/// The space after the last tab, and how far the middle of a tab is from the top. What stands beside the tabs goes by
/// them.
pub fn end(scale: f32) -> i32 {
    whole(SIDE * scale).into()
}

pub fn middle(scale: f32) -> i32 {
    whole((TOP + HEIGHT / 2.0) * scale).into()
}

/// What the tabs of a screen are drawn with. Kept between frames, since each new image takes room in the atlas and a
/// title may change many times a second.
pub struct Look {
    pub scale: f32,
    pub labels: Labels,
    /// Its quarters are the corners.
    pub disc: Arc<Image>,
    pub signs: Signs,
    /// Made for the first tab with several shells.
    pictures: Option<Pictures>,
}

impl Look {
    pub fn new(scale: f32) -> Self {
        let disc = Arc::new(disc(whole(RADIUS * scale).unsigned_abs()));
        let signs = Signs::new(whole(SIGN * scale).unsigned_abs());
        Self { scale, labels: Labels::new(FONT_SIZE * scale), disc, signs, pictures: None }
    }
}

/// Where a terminal that is carried is over the tabs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    On(usize),
    /// Before this one, or after the last.
    Between(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub tabs: usize,
    pub width: u32,
    pub scale: f32,
}

impl Row {
    /// The tab at this place, or the nearest. None below the row, past its end, or without tabs.
    pub fn find(&self, [x, y]: [f64; 2]) -> Option<usize> {
        (y < f64::from(height(self.tabs, self.scale)) && x < f64::from(self.width)).then(|| self.nearest(x))
    }

    /// What it takes of the window, also with a single tab, while something is carried to it.
    pub fn depth(&self) -> i32 {
        whole((TOP + HEIGHT) * self.scale).into()
    }

    pub fn slot(&self, [x, y]: [f64; 2]) -> Option<Slot> {
        if !(0.0..self.depth().into()).contains(&y) || !(0.0..self.width.into()).contains(&x) || self.tabs == 0 {
            return None;
        }
        let index = self.nearest(x);
        let [left, right] = self.edges(index).map(f64::from);
        let near = f64::from(NEAR * self.scale).min((right - left) / 4.0);
        Some(match index {
            _ if x < left + near => Slot::Between(index),
            _ if x > right - near => Slot::Between(index + 1),
            _ => Slot::On(index),
        })
    }

    /// The line that shows where a new tab would be.
    pub fn line(&self, index: usize) -> [i32; 4] {
        let (wide, top) = (i32::from(whole(2.0 * self.scale)), i32::from(whole(TOP * self.scale)));
        let gap = i32::from(whole(GAP * self.scale));
        let middle = match index.checked_sub(1) {
            None => self.edges(0)[0] - gap / 2,
            Some(before) if index < self.tabs => i32::midpoint(self.edges(before)[1], self.edges(index)[0]),
            Some(before) => self.edges(before)[1] + gap / 2,
        };
        [middle - wide / 2, top, wide, self.depth() - top]
    }

    pub fn nearest(&self, x: f64) -> usize {
        let after = (1..self.tabs).take_while(|index| f64::from(self.edges(*index)[0]) <= x);
        after.last().unwrap_or(0)
    }

    fn edges(&self, index: usize) -> [i32; 2] {
        let side = i32::from(whole(SIDE * self.scale));
        let tabs = i32::try_from(self.tabs).unwrap_or(i32::MAX).max(1);
        let room = i32::try_from(self.width).unwrap_or(i32::MAX).saturating_sub(2 * side).max(0);
        // With so many tabs that there's hardly room for them, the space between shrinks first.
        let gap = i32::from(whole(GAP * self.scale)).min(room / tabs / 4);
        let start = |index: usize| {
            let all = i64::from(room + gap) * i64::try_from(index).unwrap_or(i64::MAX);
            side + i32::try_from(all / i64::from(tabs)).unwrap_or(i32::MAX)
        };
        [start(index), start(index + 1) - gap]
    }

    /// What to paint for these tabs. The one with the id `front` is lighter.
    pub fn marks(&self, tabs: &[Target], front: u64, look: &mut Look) -> Vec<Mark> {
        self.marks_by(tabs, |id| if id == front { FRONT } else { BEHIND }, look)
    }

    /// The same while a terminal is carried, which can't go to those that are `barred`. The one that it's on is lighter.
    pub fn marks_for(&self, tabs: &[Target], lit: [u64; 2], barred: &[u64], look: &mut Look) -> Vec<Mark> {
        let shade = |id| match id {
            id if barred.contains(&id) => BARRED,
            id if lit.contains(&id) => FRONT,
            _ => BEHIND,
        };
        self.marks_by(tabs, shade, look)
    }

    fn marks_by(&self, tabs: &[Target], shade: impl Fn(u64) -> [f32; 2], look: &mut Look) -> Vec<Mark> {
        let Look { labels, disc, signs, pictures, .. } = look;
        let (top, height) = (whole(TOP * self.scale), whole(HEIGHT * self.scale));
        let padding = f64::from(PADDING * self.scale);
        let baseline = labels.baseline(top.into(), height.into());
        let mut marks = vec![];
        let bell = f64::from(BELL * self.scale);
        for (index, target) in tabs.iter().enumerate() {
            let [tab, title_ink] = shade(target.id);
            let [tab, letters] = [tab, title_ink].map(tint);
            let [left, right] = self.edges(index);
            let width = (right - left).max(0);
            marks.extend(rounded([left, top.into()], [width, height.into()], disc, tab));
            let [left, right] = [f64::from(left) + padding, f64::from(right) - padding];
            let [left, right] = [left + bell, right - bell];
            let (apart, step) = (f64::from(BEFORE * self.scale), f64::from((PICTURE + BETWEEN) * self.scale));
            // The title has at least half of the room.
            let (inside, more) = who_shows(&target.inside, ((right - left) / 2.0 - apart) / step);
            let steps = inside.len() + if more > 0 { MORE } else { 0 };
            let wide = if steps == 0 { 0.0 } else { step.mul_add(near(steps), apart) };
            let title = labels.center_with(&target.text, &target.known, [left, right - wide], baseline, letters);
            let end = title.last().map_or(left, |letter| f64::from(letter.at[0]) + f64::from(letter.size[0]));
            let place = |index: usize| step.mul_add(near(index), end + apart);
            for (index, agent) in inside.iter().enumerate() {
                let image = pictures.get_or_insert_with(|| Pictures::new(self.scale)).of(*agent);
                let side = i32::from(image.size[0]);
                #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
                let at = [place(index).round() as i32, i32::from(top) + (i32::from(height) - side) / 2];
                marks.push(Mark {
                    at: at.map(|at| i16::try_from(at).unwrap_or(i16::MAX)),
                    size: image.size,
                    color: tint(title_ink * INSIDE),
                    image: Some(Part { image: Arc::clone(image), from: [0, 0] }),
                });
            }
            if more > 0 {
                let from = place(inside.len());
                marks.extend(labels.start(&format!("+{more}"), [from, right], baseline, tint(title_ink * INSIDE)));
            }
            if let Some(state) = target.state {
                // Right before the title.
                let start = title.first().map_or(left, |letter| f64::from(letter.at[0]));
                let side = i32::from(signs.side());
                #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
                let at = (start - f64::midpoint(bell, f64::from(side))).round() as i32;
                marks.push(signs.mark(state, [at, i32::from(top) + (i32::from(height) - side) / 2]));
            }
            marks.extend(title);
        }
        marks
    }
}

/// Those whose picture shows where this many fit, and how many more there are. None if there's no room for one and that
/// number.
fn who_shows<T>(all: &[T], fit: f64) -> (&[T], usize) {
    if near(all.len()) <= fit {
        return (all, 0);
    }
    let some = (1..all.len()).take_while(|some| near(some + MORE) <= fit).last();
    some.map_or((&[], 0), |some| (&all[..some], all.len() - some))
}

/// A few of something, as a length takes it.
fn near(count: usize) -> f64 {
    f64::from(u16::try_from(count).unwrap_or(u16::MAX))
}

pub fn tint(share: f32) -> Rgb {
    let Colors { background, foreground, .. } = settings::now().theme.colors;
    mix(background, foreground, share)
}

/// A rectangle with round corners: the four quarters of a disc, and what is in between. If it's too small for them, its
/// corners are square.
pub fn rounded([left, top]: [i32; 2], [width, height]: [i32; 2], disc: &Arc<Image>, color: Rgb) -> Vec<Mark> {
    let radius = i32::from(disc.size[0] / 2);
    let mark = |[x, y]: [i32; 2], [width, height]: [i32; 2], image| {
        let at = [x, y].map(|at| i16::try_from(at).unwrap_or(i16::MAX));
        let size = [width, height].map(|length| u16::try_from(length).unwrap_or(0));
        Mark { at, size, color, image }
    };
    if width < 2 * radius {
        return vec![mark([left, top], [width, height], None)];
    }
    let corner = |right: bool, below: bool| {
        let from = [right, below].map(|far| if far { disc.size[0] / 2 } else { 0 });
        let at = [if right { left + width - radius } else { left }, if below { top + height - radius } else { top }];
        mark(at, [radius, radius], Some(Part { image: Arc::clone(disc), from }))
    };
    vec![
        corner(false, false),
        corner(true, false),
        corner(false, true),
        corner(true, true),
        mark([left + radius, top], [width - 2 * radius, height], None),
        mark([left, top + radius], [radius, height - 2 * radius], None),
        mark([left + width - radius, top + radius], [radius, height - 2 * radius], None),
    ]
}

pub fn disc(radius: u16) -> Image {
    let (side, middle) = (2 * radius, f32::from(radius));
    let ink = |x: u16, y: u16| {
        let far = |at: u16| f32::from(at) + 0.5 - middle;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's clamped")]
        let ink = ((middle + 0.5 - far(x).hypot(far(y))).clamp(0.0, 1.0) * 255.0).round() as u8;
        ink
    };
    let pixels = (0..side).flat_map(|y| (0..side).map(move |x| ink(x, y))).collect();
    Image { offset: [0, 0], size: [side, side], colored: false, pixels }
}

#[expect(clippy::cast_possible_truncation, reason = "a few dozen pixels")]
pub const fn whole(length: f32) -> i16 {
    length.round() as i16
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sofya_panes::agents::AGENTS;

    use super::*;
    use crate::signs::State;

    fn targets(titles: &[&str]) -> Vec<Target> {
        let target = |(id, title): (u64, &&str)| Target { id, text: (*title).into(), ..Target::default() };
        (0..).zip(titles).map(target).collect()
    }

    const fn row(tabs: usize, width: u32) -> Row {
        Row { tabs, width, scale: 2.0 }
    }

    #[test]
    fn one_tab_has_no_row() {
        assert_eq!((height(1, 2.0), height(2, 2.0), height(9, 1.0)), (0, 52, 26));
        assert_eq!(row(1, 1920).find([100.0, 0.0]), None);
    }

    #[test]
    fn a_hidden_row_takes_no_room_and_has_nothing_to_click() {
        let hidden = Wanted::Shown.toggled(3);
        assert_eq!(hidden, Wanted::Hidden);
        assert_eq!((hidden.in_row(3), height(hidden.in_row(3), 2.0)), (0, 0));
        assert_eq!(row(hidden.in_row(3), 1920).find([100.0, 0.0]), None);
        assert_eq!(hidden.in_row(4), 0, "one more tab doesn't bring it back");
        assert_eq!((hidden.toggled(3), Wanted::Shown.in_row(3)), (Wanted::Shown, 3), "and the same key does");
    }

    #[test]
    fn with_one_tab_the_row_can_only_come_back() {
        assert_eq!(Wanted::Shown.toggled(1), Wanted::Shown);
        assert_eq!(Wanted::Hidden.toggled(1), Wanted::Shown);
    }

    #[test]
    fn tabs_of_one_width_fill_the_window() {
        for (tabs, width) in [(2, 1920), (3, 1921), (7, 3456), (40, 1920)] {
            let row = row(tabs, width);
            let edges: Vec<_> = (0..tabs).map(|index| row.edges(index)).collect();
            assert_eq!((edges[0][0], edges[tabs - 1][1]), (16, i32::try_from(width).unwrap() - 16), "from end to end");
            let widths: Vec<_> = edges.iter().map(|[left, right]| right - left).collect();
            assert!(widths.iter().max().unwrap() - widths.iter().min().unwrap() <= 1, "{widths:?}");
            assert!(edges.windows(2).all(|pair| pair[0][1] < pair[1][0]), "with something between them");
        }
    }

    #[test]
    fn a_window_too_small_for_its_tabs_is_no_problem() {
        let mut look = Look::new(2.0);
        for (tabs, width) in [(300, 400), (3, 10), (2, 0)] {
            row(tabs, width).marks(&targets(&vec!["title"; tabs]), 0, &mut look);
            assert!(row(tabs, width).nearest(200.0) < tabs);
        }
    }

    #[test]
    fn a_click_finds_its_tab() {
        let row = row(3, 1920);
        assert_eq!(row.find([0.0, 10.0]), Some(0), "the very corner");
        assert_eq!(row.find([960.0, 0.0]), Some(1), "above it too");
        assert_eq!(row.find([1919.0, 51.0]), Some(2));
        assert_eq!(row.find([960.0, 52.0]), None, "the terminal");
        assert_eq!(row.find([1920.0, 10.0]), None, "over the panel, which is beside them");
        assert_eq!(row.nearest(-5.0), 0, "the mouse left the window with a button down");
        assert_eq!(row.nearest(9999.0), 2);
    }

    #[test]
    fn what_is_carried_goes_to_a_tab_or_between_two_also_with_one() {
        let (three, one) = (row(3, 1920), row(1, 1920));
        assert_eq!(three.slot([960.0, 20.0]), Some(Slot::On(1)));
        assert_eq!(three.slot([0.0, 0.0]), Some(Slot::Between(0)));
        assert_eq!(three.slot([1919.0, 20.0]), Some(Slot::Between(3)));
        for index in 0..=3 {
            let [left, _, wide, _] = three.line(index);
            assert_eq!(three.slot([f64::from(left + wide / 2), 20.0]), Some(Slot::Between(index)), "under its line");
        }
        assert_eq!((three.slot([960.0, 52.0]), three.slot([960.0, -1.0])), (None, None), "below and above it");
        assert_eq!((one.slot([960.0, 20.0]), one.slot([1915.0, 20.0])), (Some(Slot::On(0)), Some(Slot::Between(1))));
        assert_eq!(row(0, 1920).slot([960.0, 20.0]), None);
    }

    #[test]
    fn the_title_is_in_the_middle_of_its_tab_and_never_out_of_it() {
        let mut look = Look::new(2.0);
        let row = row(3, 1920);
        for title in ["zsh", &"a very long title ".repeat(20)] {
            let marks = row.marks(&targets(&[title; 3]), 1, &mut look);
            let letters = marks.iter().filter(|mark| mark.image.as_ref().is_some_and(|part| part.image.size[0] != 24));
            let middle = letters.filter(|mark| (row.edges(1)[0]..row.edges(1)[1]).contains(&mark.at[0].into()));
            let middle: Vec<_> = middle.collect();
            let left = i32::from(middle[0].at[0]) - row.edges(1)[0];
            let last = middle.last().unwrap();
            let right = row.edges(1)[1] - i32::from(last.at[0]) - i32::from(last.size[0]);
            assert!((left - right).abs() <= 4 && left >= 16, "{left} on one side, {right} on the other");
        }
    }

    #[test]
    fn a_sign_is_before_its_title_and_moves_no_letter() {
        let mut look = Look::new(2.0);
        for title in ["zsh", &"a very long title ".repeat(20)] {
            let mut tabs = targets(&[title; 3]);
            let before = row(3, 1920).marks(&tabs, 0, &mut look);
            for state in [State::Printed, State::Works, State::Needs] {
                tabs[1].state = Some(state);
                let after = row(3, 1920).marks(&tabs, 0, &mut look);
                assert_eq!(after.len(), before.len() + 1);
                assert_eq!(before.iter().filter(|mark| !after.contains(mark)).count(), 0);
                let sign = after.iter().find(|mark| !before.contains(mark)).unwrap();
                assert_eq!(sign.color, state.color());
                let [left, right] = row(3, 1920).edges(1);
                let title = before.iter().filter(|mark| mark.color == tint(BEHIND[1]) && mark.at[0] > sign.at[0]);
                let start = title.map(|mark| i32::from(mark.at[0])).min().unwrap();
                let end = i32::from(sign.at[0]) + i32::from(sign.size[0]);
                assert!(i32::from(sign.at[0]) >= left && end <= start && start - end < 30 && start < right);
            }
        }
    }

    #[test]
    fn a_tab_with_several_shells_has_a_picture_for_each_after_its_title_and_says_how_many_have_no_room() {
        let mut look = Look::new(2.0);
        let mut tabs = targets(&["docs", "notes"]);
        let bare = row(2, 1920).marks(&tabs, 0, &mut look);
        tabs[0].inside = vec![Some(AGENTS[0]), None, None];
        tabs[0].state = Some(State::Needs);
        let marks = row(2, 1920).marks(&tabs, 0, &mut look);
        assert_eq!(marks.len(), bare.len() + 4);
        let side = whole(PICTURE * 2.0).unsigned_abs();
        let pictures: Vec<_> = marks.iter().filter(|mark| mark.color == tint(FRONT[1] * INSIDE)).collect();
        assert_eq!(pictures.len(), 3);
        assert!(pictures.iter().all(|mark| mark.size == [side, side]));
        let images: Vec<_> = pictures.iter().map(|mark| Arc::as_ptr(&mark.image.as_ref().unwrap().image)).collect();
        assert!(images[0] != images[1] && images[1] == images[2], "an agent has its own");
        let [left, right] = row(2, 1920).edges(0);
        let title = marks.iter().filter(|mark| mark.color == tint(FRONT[1]));
        let [first, last] = [title.clone().map(|mark| mark.at[0]).min(), title.map(|mark| mark.at[0]).max()];
        let (first, last) = (i32::from(first.unwrap()), i32::from(last.unwrap()));
        assert!(last < i32::from(pictures[0].at[0]));
        let end = i32::from(pictures[2].at[0]) + i32::from(side);
        assert!(((first - left) - (right - end)).abs() <= 20, "title and pictures are in the middle together");

        for (fit, shown) in [(3.0, (3, 0)), (2.9, (0, 0)), (4.0, (4, 0)), (1.0, (0, 0))] {
            let all = vec![(); if shown.0 == 4 { 4 } else { 3 }];
            let (some, more) = who_shows(&all, fit);
            assert_eq!((some.len(), more), shown, "{fit}");
        }
        let (some, more) = who_shows(&[(); 12], 7.5);
        assert_eq!((some.len(), more), (5, 7), "and the number has room too");
        tabs[0].inside = vec![None; 60];
        let crowded = row(2, 1920).marks(&tabs, 0, &mut look);
        let last = crowded.iter().filter(|mark| mark.color == tint(FRONT[1] * INSIDE)).map(|mark| mark.at[0]).max();
        assert!(i32::from(last.unwrap()) < right - 16, "never out of its tab");
    }

    #[test]
    fn a_title_that_changes_brings_no_image_but_its_letters() {
        let mut look = Look::new(2.0);
        let mut images = |title: &str, front| {
            let marks = row(3, 1920).marks(&targets(&[title, "b", "c"]), front, &mut look);
            marks.into_iter().filter_map(|mark| Some(Arc::as_ptr(&mark.image?.image))).collect::<HashSet<_>>()
        };
        let before = images("a", 0);
        assert_eq!(before.len(), 4, "a disc for all the corners, and three letters");
        assert_eq!(images("a", 2), before, "another one in front");
        let new = images("aa", 0).difference(&before).count();
        // How many depends on the width of the letter, and so on the font.
        let is_right = if cfg!(target_os = "macos") { new == 1 } else { (1..=2).contains(&new) };
        assert!(is_right, "the same letter, elsewhere in a pixel: {new}");
    }

    #[test]
    fn a_disc_is_round() {
        let Image { pixels, .. } = disc(12);
        let at = |x: usize, y: usize| pixels[y * 24 + x];
        assert_eq!((at(0, 0), at(12, 12)), (0, 255));
        assert_eq!(at(3, 4), at(20, 19), "the same on both sides");
        assert!((1..255).contains(&at(3, 3)), "and smooth at its edge");
    }
}
