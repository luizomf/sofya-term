//! The header of one of several terminals: what runs there, how it is, and four buttons. It comes over the first row
//! while the mouse is at the top of that terminal, under its dots, and nothing else moves. It's a little lighter than
//! the terminal, or it would seem that the shell had changed what it wrote there.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use sofya_panes::{Side, agents::Agent};
use sofya_wire::Rgb;

use crate::{
    block::{self, BORDER, RADIUS, border},
    calls::Sign,
    figures::{PICTURE, Pictures, drawn},
    font::Image,
    label::{Cut, Labels},
    layout::Place,
    painter::{Mark, Part},
    panel::ago,
    row::{disc, rounded, tint, whole},
    settings,
};

/// In logical pixels: where the picture starts, the space after it, between two words, and after the last button.
const LEFT: f32 = 13.0;
const AFTER_PICTURE: f32 = 8.0;
const BETWEEN: f32 = 10.0;
const RIGHT: f32 = 10.0;
/// The side of a button, that of its drawing, and the space between two.
const BUTTON: f32 = 24.0;
const DRAWING: f32 = 15.0;
const APART: f32 = 6.0;
const FONT_SIZE: f32 = 14.0;
/// Of what goes with the mouse: how far from it, its height, and the space at both ends.
const ASIDE: [f32; 2] = [16.0, 14.0];
const HEIGHT: f32 = 32.0;
const PADDING: f32 = 12.0;
/// How much of the text's color is behind the words, here and in what goes with the mouse, and in the border of that.
/// As the panel, so that it's lighter in a dark theme and darker in a light one.
const PLATE: f32 = 0.11;
const EDGE: f32 = 0.24;
/// How much of the text's color the less important words have, and the buttons.
const DIM: f32 = 0.62;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    /// Another terminal at this side.
    Split(Side),
    /// All the room for this one, or back to the others.
    Zoom,
    Close,
}

/// From the left to the right.
const BUTTONS: [Button; 4] = [Button::Split(Side::Right), Button::Split(Side::Down), Button::Zoom, Button::Close];

/// What it says of a terminal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub agent: Option<&'static Agent>,
    pub name: String,
    pub sign: Option<Sign>,
    /// Its user marked it as not seen: see `calls.rs`.
    pub marked: bool,
    /// Since when that is so, in milliseconds since 1970.
    pub since: Option<u64>,
    /// What an agent asks.
    pub words: String,
    /// Empty if another terminal of this window is there too.
    pub folder: String,
}

impl Said {
    /// How its agent is, and since when.
    fn how(&self, now: u64) -> String {
        let how = match self.sign {
            Some(Sign::Needs) => "needs you",
            // Its user has nothing to do, and the color isn't that of a call either.
            Some(Sign::OtherAsks) => "asks another agent",
            Some(Sign::Ended) if self.marked => "not seen", // there may be no agent, and no answer
            Some(Sign::Ended | Sign::OtherEnded) => "answered",
            Some(Sign::Works | Sign::OtherWorks) => "works",
            None => "",
        };
        let ago = self.since.map_or_default(|since| ago(since, now));
        [how, &ago].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
    }
}

/// The time, as a program says it.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    u64::try_from(now).unwrap_or(u64::MAX)
}

/// Where it is in this terminal: inside of the border, to the end of the first row. None if it's the only one.
pub fn area(place: &Place, scale: f32) -> Option<[i32; 4]> {
    let [left, top, width, _] = place.block?;
    let line = border(scale);
    let bottom = i32::from(place.origin[1]) + i32::from(place.grid.cell[1]);
    Some([left + line, top + line, width - 2 * line, bottom - top - line])
}

/// Where the mouse brings it: only above the first row, which the program there has.
pub fn door(place: &Place, scale: f32) -> Option<[i32; 4]> {
    let [left, top, width, _] = area(place, scale)?;
    Some([left, top, width, i32::from(place.origin[1]) - top])
}

/// Where each button is that has room, from the left.
fn buttons([left, top, width, height]: [i32; 4], scale: f32) -> Vec<(Button, [i32; 4])> {
    let [side, apart, start, end] = [BUTTON, APART, LEFT, RIGHT].map(|length| i32::from(whole(length * scale)));
    let place = |back: i32| left + width - end - side - back * (side + apart);
    let all = (0..).zip(BUTTONS.into_iter().rev()).map(|(back, button)| (button, place(back)));
    let fits = all.take_while(|(_, at)| *at >= left + start);
    let mut found: Vec<_> = fits.map(|(button, at)| (button, [at, top + (height - side) / 2, side, side])).collect();
    found.reverse();
    found
}

/// The button here, if there's one. Each goes from the top to the bottom, with half of the space around it.
pub fn find(area: [i32; 4], x: f64, scale: f32) -> Option<Button> {
    let half = f64::from(APART * scale) / 2.0;
    let is_here = |[left, _, side, _]: [i32; 4]| {
        let [left, side] = [left, side].map(f64::from);
        (left - half..left + side + half).contains(&x)
    };
    buttons(area, scale).into_iter().find(|(_, at)| is_here(*at)).map(|(button, _)| button)
}

pub struct Look {
    pub scale: f32,
    pictures: Pictures,
    drawings: [Arc<Image>; BUTTONS.len()],
    name: Labels,
    words: Labels,
    /// Its quarters are the corners of what goes with the mouse, and of what is inside of its border.
    discs: [Arc<Image>; 2],
}

impl Look {
    pub fn new(scale: f32) -> Self {
        Self {
            scale,
            pictures: Pictures::new(scale),
            drawings: BUTTONS.map(|button| Arc::new(drawn(&lines(button), DRAWING, 0.6, scale))),
            name: Labels::cut(FONT_SIZE * scale, Cut::Medium),
            words: Labels::new(FONT_SIZE * scale),
            discs: [RADIUS, RADIUS - BORDER].map(|radius| Arc::new(disc(whole(radius * scale).unsigned_abs()))),
        }
    }

    /// `lit` is the button under the mouse.
    pub fn marks(&mut self, area: [i32; 4], said: &Said, lit: Option<Button>, now: u64) -> Vec<Mark> {
        let long = |length: f32| i32::from(whole(length * self.scale));
        let [left, top, width, height] = area;
        let mut marks = self.behind(area);
        let buttons = buttons(area, self.scale);
        for (button, [x, y, side, _]) in &buttons {
            let Some(image) = BUTTONS.iter().position(|one| one == button).map(|at| &self.drawings[at]) else {
                continue;
            };
            let aside = (side - i32::from(image.size[0])) / 2;
            let ink = tint(if lit == Some(*button) { 1.0 } else { DIM });
            marks.push(picture(image, [x + aside, y + aside], ink));
        }
        let end = buttons.first().map_or_else(|| left + width - long(RIGHT), |(_, [x, ..])| x - long(BETWEEN));
        let image = self.pictures.of(said.agent);
        let start = left + long(LEFT);
        if start + long(PICTURE) > end {
            return marks;
        }
        marks.push(picture(image, [start, top + (height - i32::from(image.size[0])) / 2], tint(1.0)));
        let mut from = f64::from(start + long(PICTURE) + long(AFTER_PICTURE));
        let needs = said.sign == Some(Sign::Needs);
        let how = if needs { settings::now().theme.colors.palette[3] } else { tint(DIM) };
        let asked = if needs || said.sign == Some(Sign::OtherAsks) { said.words.as_str() } else { "" };
        for (text, color, is_name) in [
            (said.name.as_str(), tint(1.0), true),
            (&said.how(now), how, false),
            (asked, tint(1.0), false),
            (&said.folder, tint(DIM), false),
        ] {
            if text.is_empty() {
                continue;
            }
            let labels = if is_name { &mut self.name } else { &mut self.words };
            let baseline = labels.baseline(top, height);
            marks.extend(labels.start(text, [from, end.into()], baseline, color));
            from += labels.width(text) + f64::from(long(BETWEEN));
        }
        marks
    }

    /// What is behind it. Round at the top, as the border around it is, and straight where the terminal goes on.
    fn behind(&self, [left, top, width, height]: [i32; 4]) -> Vec<Mark> {
        let disc = &self.discs[1];
        let mut marks = rounded([left, top], [width, height], disc, tint(PLATE));
        let radius = i32::from(disc.size[0] / 2).min(height);
        marks.push(solid([left, top + height - radius], [width, radius], tint(PLATE)));
        marks
    }

    /// What goes with the mouse in the place of a terminal that it carries, and where `to`, in a window with this much room.
    pub fn carried(&mut self, mouse: [f64; 2], room: [u32; 2], said: &Said, to: &str) -> Vec<Mark> {
        let long = |length: f32| i32::from(whole(length * self.scale));
        let [padding, high, line] = [PADDING, HEIGHT, BORDER].map(long);
        let name = self.name.width(&said.name).ceil();
        let more = if to.is_empty() { 0.0 } else { self.words.width(to).ceil() + f64::from(long(BETWEEN)) };
        #[expect(clippy::cast_possible_truncation, reason = "a few words are no wider than a screen")]
        let wide = (name + more) as i32 + 2 * padding + long(PICTURE) + long(AFTER_PICTURE);
        let corner = |axis: usize, size: i32| {
            #[expect(clippy::cast_possible_truncation, reason = "a screen has a few thousand pixels")]
            let at = mouse[axis].round() as i32 + long(ASIDE[axis]);
            at.min(i32::try_from(room[axis]).unwrap_or(i32::MAX) - size).max(0)
        };
        let [left, top] = [corner(0, wide), corner(1, high)];
        let mut marks = rounded([left, top], [wide, high], &self.discs[0], tint(EDGE));
        let within = [wide - 2 * line, high - 2 * line];
        marks.extend(rounded([left + line, top + line], within, &self.discs[1], tint(PLATE)));
        let image = self.pictures.of(said.agent);
        marks.push(picture(image, [left + padding, top + (high - i32::from(image.size[0])) / 2], tint(1.0)));
        let from = f64::from(left + padding + long(PICTURE) + long(AFTER_PICTURE));
        let end = f64::from(left + wide);
        marks.extend(self.name.start(&said.name, [from, end], self.name.baseline(top, high), tint(1.0)));
        if !to.is_empty() {
            let from = from + name + f64::from(long(BETWEEN));
            marks.extend(self.words.start(to, [from, end], self.words.baseline(top, high), tint(DIM)));
        }
        marks
    }
}

fn solid([left, top]: [i32; 2], [width, height]: [i32; 2], color: Rgb) -> Mark {
    block::solid([left, top, width, height], color)
}

fn picture(image: &Arc<Image>, at: [i32; 2], color: Rgb) -> Mark {
    let image = Part { image: Arc::clone(image), from: [0, 0] };
    Mark { image: Some(image.clone()), ..solid(at, image.image.size.map(i32::from), color) }
}

/// The lines of its drawing, in a square of 15.
fn lines(button: Button) -> Vec<[[f32; 2]; 2]> {
    /// A frame with round corners.
    const FRAME: [[f32; 2]; 13] = [
        [3.0, 2.0],
        [12.0, 2.0],
        [13.4, 2.6],
        [14.0, 4.0],
        [14.0, 11.0],
        [13.4, 12.4],
        [12.0, 13.0],
        [3.0, 13.0],
        [1.6, 12.4],
        [1.0, 11.0],
        [1.0, 4.0],
        [1.6, 2.6],
        [3.0, 2.0],
    ];
    let along = |points: &[[f32; 2]]| -> Vec<_> { points.array_windows().copied().collect() };
    let framed = |line| [along(&FRAME), vec![line]].concat();
    match button {
        Button::Split(Side::Left | Side::Right) => framed([[7.5, 2.0], [7.5, 13.0]]),
        Button::Split(Side::Up | Side::Down) => framed([[1.0, 7.5], [14.0, 7.5]]),
        Button::Zoom => [
            along(&[[9.0, 1.5], [13.5, 1.5], [13.5, 6.0]]),
            along(&[[6.0, 13.5], [1.5, 13.5], [1.5, 9.0]]),
            vec![[[13.5, 1.5], [9.0, 6.0]], [[1.5, 13.5], [6.0, 9.0]]],
        ]
        .concat(),
        Button::Close => vec![[[2.5, 2.5], [12.5, 12.5]], [[12.5, 2.5], [2.5, 12.5]]],
    }
}

#[cfg(test)]
mod tests {
    use sofya_wire::Size;

    use super::*;

    fn place(width: i32) -> Place {
        let grid = Size { cols: 20, rows: 10, cell: [16, 34] };
        Place {
            pane: 1,
            block: Some([100, 50, width, 600]),
            inside: [102, 52, width - 4, 596],
            origin: [130, 80],
            grid,
        }
    }

    #[test]
    fn it_covers_one_row_and_no_letter_of_the_next() {
        let area = area(&place(800), 2.0).unwrap();
        assert_eq!(area, [102, 52, 796, 62], "from the border to the end of the first row");
        assert_eq!(door(&place(800), 2.0).unwrap(), [102, 52, 796, 28], "and the mouse brings it from above that");
        assert_eq!(super::area(&Place { block: None, ..place(800) }, 2.0), None, "a terminal alone has none");
    }

    #[test]
    fn a_click_finds_the_button_that_shows_there_and_the_last_to_go_is_the_one_that_closes() {
        for (width, count) in [(800, 4), (280, 4), (270, 3), (130, 1), (40, 0)] {
            let area = area(&place(width), 2.0).unwrap();
            let all = buttons(area, 2.0);
            assert_eq!(all.len(), count, "{width}");
            assert!(all.iter().map(|(button, _)| *button).eq(BUTTONS[4 - count..].iter().copied()));
            for (button, [x, y, side, _]) in all {
                assert_eq!(find(area, f64::from(x + side / 2), 2.0), Some(button));
                let [top, bottom] = [area[1], area[1] + area[3]];
                assert!((top..=bottom).contains(&y) && (top..=bottom).contains(&(y + side)));
            }
            assert_eq!(find(area, f64::from(area[0] + 5), 2.0), None, "that is for the terminal as a whole");
        }
    }

    #[test]
    fn nothing_is_written_under_the_buttons_or_out_of_it_however_narrow() {
        let mut look = Look::new(2.0);
        let words = "Should the settings go with the others, and in which color? ".repeat(3);
        let said = Said { name: "claude".into(), sign: Some(Sign::Needs), since: Some(0), words, ..Said::default() };
        for width in [1600, 800, 500, 270, 130, 40] {
            let area = area(&place(width), 2.0).unwrap();
            let start = buttons(area, 2.0).first().map_or(area[0] + area[2], |(_, [x, ..])| *x);
            let marks = look.marks(area, &said, None, 240_000);
            let behind = look.behind(area).len();
            for mark in marks.iter().skip(behind + buttons(area, 2.0).len()) {
                let [from, to] = [i32::from(mark.at[0]), i32::from(mark.at[0]) + i32::from(mark.size[0])];
                assert!(from >= area[0] && to <= start, "{from} to {to}, of {area:?}");
            }
        }
    }

    /// The terminal is black and the header isn't, or it would seem that the shell wrote it. The border's corners are
    /// round, and a square one would show outside of them.
    #[test]
    fn it_is_lighter_than_the_terminal_all_over_but_for_the_round_corners_at_the_top() {
        let look = Look::new(2.0);
        let area @ [left, top, width, height] = area(&place(800), 2.0).unwrap();
        let marks = look.behind(area);
        let background = settings::now().theme.colors.background;
        assert!(marks.iter().all(|mark| mark.color == tint(PLATE)) && tint(PLATE) != background);
        let covers = |x: i32, y: i32| {
            let has = |mark: &&Mark| {
                let [from, above] = mark.at.map(i32::from);
                let [wide, high] = mark.size.map(i32::from);
                mark.image.is_none() && (from..from + wide).contains(&x) && (above..above + high).contains(&y)
            };
            marks.iter().any(|mark| has(&mark))
        };
        let [right, bottom] = [left + width - 1, top + height - 1];
        assert!(covers(left, bottom) && covers(right, bottom), "the terminal goes on below, so nothing is round there");
        assert!(covers(left + width / 2, top) && covers(left, top + height / 2) && covers(right, top + height / 2));
        assert!(!covers(left, top) && !covers(right, top), "a quarter of a disc is there");
        let inside = |mark: &Mark| {
            let [from, above] = mark.at.map(i32::from);
            let [wide, high] = mark.size.map(i32::from);
            from >= left && above >= top && from + wide <= left + width && above + high <= top + height
        };
        assert!(marks.iter().all(inside), "and nothing is out of it");
    }

    /// The dots are what says that it can be held, and they stay over it.
    #[test]
    fn nothing_of_it_is_written_over_the_dots_of_its_terminal() {
        let mut look = Look::new(2.0);
        let words = "Should the settings go with the others, and in which color? ".repeat(3);
        let said = Said { name: "CLAUDE".into(), sign: Some(Sign::Needs), since: Some(0), words, ..Said::default() };
        let place = place(800);
        let area = area(&place, 2.0).unwrap();
        // The number of those that a terminal with all the room hides would touch the words, and isn't there.
        let hides = crate::dots::Said { hides: 12, hidden_call: true, ..crate::dots::Said::default() };
        let dots = crate::dots::Look::new(2.0).marks(place.block.unwrap(), hides.over_header(), true);
        assert_eq!(dots.len(), 6, "three dots, each of two parts, and no number");
        let behind = look.behind(area).len();
        let written: Vec<_> = look.marks(area, &said, None, 240_000).into_iter().skip(behind).collect();
        let meets = |one: &Mark, other: &Mark| {
            let apart = |axis: usize| {
                let [from, to] = [one, other].map(|mark| i32::from(mark.at[axis]));
                let [long, wide] = [one, other].map(|mark| i32::from(mark.size[axis]));
                from + long <= to || to + wide <= from
            };
            !apart(0) && !apart(1)
        };
        let middle = area[0] + area[2] / 2;
        assert!(written.iter().any(|mark| i32::from(mark.at[0]) > middle), "the words go beyond the middle");
        assert!(dots.iter().all(|dot| written.iter().all(|mark| !meets(dot, mark))), "{dots:?}");
    }

    #[test]
    fn what_an_agent_asks_is_there_and_only_its_user_is_called() {
        let mut look = Look::new(2.0);
        let area = area(&place(1600), 2.0).unwrap();
        let yellow = settings::now().theme.colors.palette[3];
        let mut shows = |sign, words: &str| {
            let said = Said { name: "claude".into(), sign: Some(sign), words: words.into(), ..Said::default() };
            let marks = look.marks(area, &said, None, 0);
            (marks.len(), marks.iter().any(|mark| mark.color == yellow))
        };
        for (sign, asks, calls) in [
            (Sign::Needs, true, true),
            (Sign::OtherAsks, true, false),
            (Sign::OtherEnded, false, false),
            (Sign::OtherWorks, false, false),
        ] {
            let ((without, _), (with, is_yellow)) = (shows(sign, ""), shows(sign, "run it"));
            assert_eq!((with > without, is_yellow), (asks, calls), "{sign:?}");
        }
    }

    #[test]
    fn it_says_how_an_agent_is_and_since_when() {
        let how = |sign, since| Said { sign, since, ..Said::default() }.how(33 * 60_000);
        assert_eq!(how(Some(Sign::Works), Some(0)), "works 33m");
        assert_eq!(how(Some(Sign::Needs), Some(29 * 60_000)), "needs you 4m");
        assert_eq!(how(Some(Sign::Ended), Some(33 * 60_000)), "answered", "a moment ago");
        assert_eq!(how(Some(Sign::OtherWorks), Some(0)), "works 33m");
        assert_eq!(how(Some(Sign::OtherAsks), Some(29 * 60_000)), "asks another agent 4m");
        assert_eq!(how(Some(Sign::OtherEnded), Some(33 * 60_000)), "answered");
        assert_eq!(how(None, None), "");
        let marked = |sign| Said { sign: Some(sign), marked: true, ..Said::default() }.how(0);
        assert_eq!([marked(Sign::Ended), marked(Sign::Works)], ["not seen", "works"]);
    }
}
