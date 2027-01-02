//! How the panel looks: where each part goes, and what to paint there. As in `row.rs` it's only numbers, in pixels
//! except for the constants.

mod card;
pub mod menu;
pub mod recent;

use std::{ops::Range, sync::Arc};

use sofya_wire::{Colors, Rgb};

use super::{
    menu::Menu,
    rows::{Entry, Group, Item, Row, Rows},
};
use crate::{
    block::{self, GAP, RADIUS, border},
    far,
    figures::Pictures,
    font::Image,
    keys::{ENDS, HINTS, UNDOES},
    label::{Cut, Labels},
    painter::{Mark, Part},
    pin,
    row::{disc, rounded, tint, whole},
    settings,
    signs::{Signs, State},
    system::MACHINE,
    theme::{mix, readable},
};

/// In logical pixels: the width over the terminal and beside it, and the distance to what is around it.
pub const WIDTH: f32 = 500.0;
pub const BESIDE: f32 = 360.0;
pub const MARGIN: f32 = GAP;

/// The search: its height, the size of its letters, where they start and end, the middle of the glass, and the caret.
const SEARCH: f32 = 44.0;
const SEARCH_SIZE: f32 = 16.0;
const SEARCH_START: f32 = 44.0;
const EDGE: f32 = 16.0;
const GLASS: f32 = 21.0;
const CARET: [f32; 2] = [1.5, 20.0];
/// The icon that hides a panel beside the terminal, at the end of the search: how much around its drawing counts for a
/// click and lights under the mouse, and the space between that and what is typed or counted.
const AROUND_PIN: f32 = 6.0;
const BEFORE_PIN: f32 = 4.0;
/// What it says under a mouse that stays: the height, the space around the words, and how much of the text's color is
/// behind them.
const TIP: f32 = 22.0;
const TIP_PADDING: f32 = 8.0;
const TIP_GROUND: f32 = 0.3;

/// The space above the first card.
const OVER_CARDS: f32 = 8.0;

/// The list: the space around it, a row, the line of a session that sleeps, and the space around the line across.
const PADDING: [f32; 2] = [8.0, 6.0];
const ROW: f32 = 26.0;
const ROW_ASLEEP: f32 = 22.0;
const BETWEEN: f32 = 14.0;
/// The heading of a machine, no higher than a row: see `Plan::follow`. Then the space before a heading that follows
/// another machine, and where it starts.
const HEADING: f32 = 24.0;
const BEFORE_HEADING: f32 = 8.0;
/// The heading over a card, which has space of its own.
const HEADING_OF_CARDS: f32 = 18.0;
const BEFORE_HEADING_OF_CARDS: f32 = 4.0;
const START_OF_HEADING: f32 = 4.0;
/// Beside the terminal the panes that are awake stay in place while the rest scrolls, if this much is left for the
/// rest.
const LEAST_BELOW: f32 = 8.0 * ROW_ASLEEP;
const SIZE: f32 = 14.0;
const SMALL_SIZE: f32 = 12.0;
const WORDS_SIZE: f32 = 13.0;

/// The column of the marks, to the left of what each one is about.
const MARK: f32 = 18.0;

/// The space before the name of a session. Beside the terminal, pictures take some of it: see `before_names`.
const BEFORE_SESSION: f32 = MARK + 2.0;
const ASLEEP: &str = "Asleep";

/// A row has columns after its mark: the address of the pane, its name, and its title, which gets the rest. For the
/// first two, the share of the row and the most that it may be. Then the space between columns, and at the end.
const WHERE: [f32; 2] = [0.36, 160.0];
/// The share of the first column for the panes that sleep, beside the terminal: there's little room there, and it also
/// has the machine.
const NAME_BESIDE: f32 = 0.54;
/// The most that the machine may take of the room for a session.
const HOST_AT_MOST: f64 = 0.6;
const NAMED: [f32; 2] = [0.28, 140.0];
const BETWEEN_COLUMNS: f32 = 10.0;

/// Panes side by side: from a number to its name. The first number starts where the names of the rows on top do, so
/// that all is on one grid.
const RADIUS_OF_ROW: f32 = 6.0;
const AFTER_NUMBER: f32 = 8.0;
const END_OF_ROW: f32 = 6.0;

/// Between a number and its name, before a mark or a number, and after a name.
const CLOSE: f32 = 5.0;
const APART: f32 = 9.0;

/// The foot over the terminal, the space between two keys, and between a key and what it does.
const FOOT: f32 = 32.0;
const KEYS: f32 = 18.0;
const KEY: f32 = 6.0;
/// The space around the words that undo, and the least that is left for where Enter goes.
const AROUND_UNDO: f32 = 6.0;
const LEAST_PLACE: f32 = 40.0;

/// The scroll bar: its width, the distance to the edge, and the least height.
const BAR: f32 = 3.0;
const BAR_EDGE: f32 = 2.0;
const SHORTEST: i32 = 24;

/// How much of the text's color goes into each part. The surface, at rest and with the keyboard.
const SURFACE: [f32; 2] = [0.11, 0.145];
/// Added to the surface, for lines and the chosen row.
const LINES: f32 = 0.08;
const CHOSEN: f32 = 0.11;
const FAINT: f32 = 0.5;
/// For what was ended here, which is also crossed out.
const OVER: f32 = 0.36;
const DIM: f32 = 0.62;
const TITLE_OF_CHOSEN: f32 = 0.75;

/// The least contrast to the surface for a color of the theme: of a name, and of a mark, which is large.
const NAME_STANDS_OUT: f32 = 4.5;
const MARK_STANDS_OUT: f32 = 3.0;

const HINT: &str = "Session, window or folder";
const UNDO: &str = "Undo";
const SIGN: f32 = 14.0;

/// What the panel is drawn with on a screen. Kept while the panel is closed, or its letters would take new room in the
/// painter each time.
pub struct Look {
    pub scale: f32,
    search: Labels,
    text: Labels,
    /// For the names of sessions.
    medium: Labels,
    digits: Labels,
    small: Labels,
    medium_small: Labels,
    /// For the second line of a pane, and for text outside of the rows.
    words: Labels,
    pictures: Pictures,
    pub signs: Signs,
    /// For the corners of the panel, and of a row.
    discs: [Arc<Image>; 2],
    block: block::Look,
    glass: Arc<Image>,
    /// The icon that hides the panel, as it is while the panel is there.
    pin: Arc<Image>,
}

impl Look {
    pub fn new(scale: f32) -> Self {
        let labels = |size: f32, cut| Labels::cut(size * scale, cut);
        let disc = |radius: f32| Arc::new(disc(whole(radius * scale).unsigned_abs()));
        Self {
            scale,
            search: labels(SEARCH_SIZE, Cut::Regular),
            text: labels(SIZE, Cut::Regular),
            medium: labels(SIZE, Cut::Medium),
            digits: labels(SIZE, Cut::Digits),
            small: labels(SMALL_SIZE, Cut::Regular),
            medium_small: labels(SMALL_SIZE, Cut::Medium),
            words: labels(WORDS_SIZE, Cut::Regular),
            pictures: Pictures::new(scale),
            signs: Signs::new(whole(SIGN * scale).unsigned_abs()),
            discs: [disc(RADIUS), disc(RADIUS_OF_ROW)],
            block: block::Look::new(scale),
            glass: Arc::new(glass(scale)),
            pin: Arc::new(pin::drawn(true, scale)),
        }
    }

    fn px(&self, length: f32) -> i32 {
        whole(length * self.scale).into()
    }

    fn far(&self, length: f32) -> f64 {
        f64::from(length * self.scale)
    }

    /// Whether this is a corner, which is a picture as letters are.
    #[cfg(test)]
    fn is_corner(&self, image: &Arc<Image>) -> bool {
        self.discs.iter().any(|disc| Arc::ptr_eq(disc, image)) || self.block.has(image)
    }
}

/// A part of the list, from its upper left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot {
    what: What,
    area: [i32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// Between the panes on top and those below.
    Divider,
    /// The machine of this group and of those after it, over a card or over a line.
    Heading { group: usize, is_card: bool },
    /// The heading of the panes that sleep.
    Asleep,
    /// The name of this group.
    Name(usize),
    /// A pane. The first one in a line has its number in the column of the numbers.
    Window { group: usize, row: usize, starts: bool },
    /// Nothing was found.
    Lost,
    /// The offer to begin a session, when nothing was found.
    New,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    spots: Vec<Spot>,
    /// The space above the first part.
    above: i32,
    /// The height of what stays in place, with the line below it. 0 if all of it scrolls.
    fixed: i32,
    pub height: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    pub all: bool,
    pub typing: bool,
}

pub struct Shown<'a> {
    pub rows: &'a Rows,
    pub field: &'a Field,
    pub hover: Option<&'a Item>,
    /// What the icon that hides the panel says, once the mouse has stayed on it.
    pub says: Option<&'a str>,
    /// The panel has the keyboard, in a window that has it.
    pub is_lit: bool,
    pub is_pinned: bool,
    /// How far the list is scrolled.
    pub scroll: i32,
    /// Where Enter goes, if not to a pane.
    pub place: Option<String>,
    pub looked: &'a str,
    pub now: u64,
    /// Whether the panel can end what the cursor is on.
    pub ends: bool,
    pub menu: Option<&'a Menu>,
}

impl Shown<'_> {
    fn surface(&self) -> f32 {
        SURFACE[usize::from(self.is_lit)]
    }

    /// For the line across, and for the row under the mouse.
    fn lines(&self) -> Rgb {
        tint(self.surface() + LINES)
    }
}

/// A color of the theme for text on the panel, moved towards the text's color as far as it takes to be readable. It's
/// the same with and without the keyboard.
pub fn on_panel(color: usize, stands_out: f32) -> Rgb {
    let Colors { foreground, background, palette, .. } = settings::now().theme.colors;
    readable(palette[color], foreground, mix(background, foreground, SURFACE[1]), stands_out)
}

fn chosen() -> Rgb {
    tint(SURFACE[1] + CHOSEN)
}

/// Where the panel and its parts are in the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub area: [i32; 4],
    /// The top and the bottom.
    pub search: [i32; 2],
    pub list: [i32; 2],
    /// The line that says how many panes sleep, if there's one.
    pub fold: [i32; 2],
    foot: [i32; 2],
    /// Whether the icon that hides the panel is at the end of the search: the title bar hasn't it, and the panel is
    /// beside the terminal.
    pub pin: bool,
}

impl Frame {
    /// For a window of this size and a list of this height, from `top` on. `beside` is the height of the foot beside
    /// the terminal, where the panel is as high as the window.
    pub fn new([width, height]: [i32; 2], top: i32, list: i32, beside: Option<i32>, folds: bool, look: &Look) -> Self {
        let margin = look.px(MARGIN);
        let wide = look.px(if beside.is_some() { BESIDE } else { WIDTH }).min(width - 2 * margin).max(0);
        let room = (height - top - 2 * margin).max(0);
        let (search, foot) = (look.px(SEARCH), beside.unwrap_or_else(|| look.px(FOOT)));
        let high = beside.map_or_else(|| room.min(search + foot + list + 2 * look.px(PADDING[1])), |_| room);
        let (left, top) = (width - margin - wide, top + margin);
        let search_end = top + search.min(high);
        let foot_start = (top + high - foot).max(search_end);
        let fold_start = (foot_start - if folds { look.px(card::FOLD) } else { 0 }).max(search_end);
        Self {
            area: [left, top, wide, high],
            search: [top, search_end],
            list: [search_end, fold_start],
            fold: [fold_start, foot_start],
            foot: [foot_start, top + high],
            pin: false,
        }
    }

    pub const fn view(&self) -> i32 {
        self.list[1] - self.list[0]
    }

    /// Where the text of the search starts and ends, and the corner and the size of a caret at `at`.
    fn caret(&self, at: f64, look: &Look) -> [i32; 4] {
        let [width, height] = CARET.map(|length| look.px(length).max(1));
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let left = at.round() as i32;
        [left, i32::midpoint(self.search[0], self.search[1]) - height / 2, width, height]
    }

    fn field(&self, count: f64, look: &Look) -> [f64; 2] {
        let gap = if count > 0.0 { look.far(EDGE) } else { 0.0 };
        [f64::from(self.area[0]) + look.far(SEARCH_START), self.end(look) - count - gap]
    }

    /// Where what is typed and counted in the search ends: before the icon, if it's there.
    fn end(&self, look: &Look) -> f64 {
        let [left, _, width, _] = self.area;
        let before = |[pin, ..]: [i32; 4]| f64::from(pin) - look.far(BEFORE_PIN);
        self.pin_area(look).map_or_else(|| f64::from(left + width) - look.far(EDGE), before)
    }

    /// The corner and the size of the drawing of that icon: at the end of the search, and in the middle of its height.
    fn pin(&self, look: &Look) -> Option<[i32; 4]> {
        let [left, _, width, _] = self.area;
        let [top, bottom] = self.search;
        let side = i32::from(look.pin.size[0]);
        let at = [left + width - look.px(EDGE) - side, i32::midpoint(top, bottom) - side / 2];
        (self.pin && bottom - top >= side).then_some([at[0], at[1], side, side])
    }

    /// What a click on it counts for, which is also what lights under the mouse.
    pub fn pin_area(&self, look: &Look) -> Option<[i32; 4]> {
        let around = look.px(AROUND_PIN);
        self.pin(look).map(|[left, top, side, _]| [left - around, top - around, side + 2 * around, side + 2 * around])
    }

    /// The corner and the size of the words that undo, at the end of the foot.
    pub fn undo(&self, look: &Look) -> [i32; 4] {
        let [left, _, width, _] = self.area;
        let [top, bottom] = self.foot;
        let around = look.px(AROUND_UNDO);
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let wide = (look.medium_small.width(UNDO) + look.far(KEY) + look.small.width(UNDOES)).ceil() as i32;
        let right = left + width - look.px(EDGE);
        let gap = (bottom - top) / 6;
        [right - wide - around, top + gap, wide + 2 * around, bottom - top - 2 * gap]
    }

    /// Where the caret is, for what the system shows beside it.
    pub fn typing(&self, field: &Field, look: &Look) -> [i32; 4] {
        let [left, right] = self.field(0.0, look);
        self.caret((left + look.search.width(&field.text)).min(right), look)
    }
}

impl Plan {
    pub fn new(rows: &Rows, width: i32, look: &Look) -> Self {
        let side = look.px(PADDING[0]);
        let above = look.px(if rows.is_beside() { OVER_CARDS } else { PADDING[1] });
        let right = width - side;
        let [_, [named, _], _] = columns(right - side, look);
        let start = look.far(before_names(rows.is_beside()));
        let wide = f64::from(right - side) - start;
        let named = if rows.is_beside() { wide.mul_add(f64::from(NAME_BESIDE), start) } else { named };
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let [named, numbers] = [named, named + look.digits.width("1")].map(|from| side + from.round() as i32);
        let session = named - side - look.px(BETWEEN_COLUMNS);
        let (row_height, line_height) = (look.px(ROW), look.px(ROW_ASLEEP));
        let mut plan = Self { spots: vec![], above, fixed: 0, height: 0 };
        let mut y = above;
        if rows.is_lost() {
            for (what, height) in [(What::Lost, card::LOST), (What::New, card::NEW)] {
                plan.spots.push(Spot { what, area: [side, y, right - side, look.px(height)] });
                y += look.px(height);
            }
        }
        for (group, one) in rows.groups().iter().enumerate() {
            let over = group.checked_sub(1).map(|over| &rows.groups()[over]);
            let is_first_below = one.is_below && over.is_none_or(|over| !over.is_below);
            // The panes that sleep, or the folders after them.
            if over.is_some_and(|over| over.is_below != one.is_below) {
                let line = border(look.scale);
                let area = [side, y + (look.px(BETWEEN) - line) / 2, right - side, line];
                plan.spots.push(Spot { what: What::Divider, area });
                y += look.px(BETWEEN);
            }
            if is_first_below {
                let height = look.px(HEADING);
                plan.spots.push(Spot { what: What::Asleep, area: [side, y, right - side, height] });
                y += height;
                if rows.is_beside() {
                    plan.fixed = y;
                }
            }
            if one.is_headed && (is_first_below || over.is_none_or(|over| over.host != one.host)) {
                let [before, height] = heading(one.is_card, look);
                y += if is_first_below || over.is_none() { 0 } else { before };
                let what = What::Heading { group, is_card: one.is_card };
                plan.spots.push(Spot { what, area: [side, y, right - side, height] });
                y += height;
            }
            if !one.is_line {
                for row in 0..one.rows.len() {
                    let height = if one.is_card { card::height(one, row, look) } else { row_height };
                    let what = What::Window { group, row, starts: true };
                    plan.spots.push(Spot { what, area: [side, y, right - side, height] });
                    y += height;
                }
                y += if one.is_card { look.px(card::APART) } else { 0 };
                continue;
            }
            let height = line_height;
            let name = plan.spots.len();
            plan.spots.push(Spot { what: What::Name(group), area: [side, y, session, height] });
            let mut x = None;
            for (row, Row { entry, .. }) in one.rows.iter().enumerate() {
                let before = lead(entry, look);
                let long = |starts| length_in_line(entry, starts, look).min(right - numbers + before);
                let starts = x.is_none_or(|x| x + long(false) > right);
                if starts {
                    y += if x.is_some() { height } else { 0 };
                    x = Some(numbers - before);
                }
                let (from, wide) = (x.unwrap_or_default(), long(starts));
                plan.spots.push(Spot { what: What::Window { group, row, starts }, area: [from, y, wide, height] });
                if row == 0 {
                    // A mark before the first pane takes some of the room of the name.
                    plan.spots[name].area[2] = session.min(from - side);
                }
                x = Some(from + wide);
            }
            y += height;
        }
        plan.height = y - above;
        plan
    }

    /// What is at this place of the list.
    pub fn find(&self, rows: &Rows, [x, y]: [i32; 2]) -> Option<Item> {
        let is_there = |spot: &&Spot| {
            let [left, top, width, height] = spot.area;
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        self.spots.iter().filter(is_there).find_map(|spot| match spot.what {
            What::New => Some(Item::New),
            what => item(rows, what).cloned(),
        })
    }

    /// The group whose name is at this place of the list.
    pub fn named(&self, [x, y]: [i32; 2]) -> Option<usize> {
        self.spots.iter().find_map(|Spot { what, area: [left, top, width, height] }| match what {
            What::Name(group) if (*left..left + width).contains(&x) && (*top..top + height).contains(&y) => {
                Some(*group)
            }
            _ => None,
        })
    }

    /// The bottom of the last pane of this group.
    fn end_of(&self, wanted: usize) -> Option<i32> {
        let is_in = |spot: &&Spot| matches!(spot.what, What::Window { group, .. } if group == wanted);
        self.spots.iter().filter(is_in).map(|spot| spot.area[1] + spot.area[3]).max()
    }

    /// The top and the bottom of this item.
    fn place(&self, rows: &Rows, wanted: &Item) -> Option<[i32; 2]> {
        let wanted = &wanted.anchor();
        let spot = self.spots.iter().find(|spot| item(rows, spot.what) == Some(wanted))?;
        Some([spot.area[1], spot.area[1] + spot.area[3]])
    }

    /// How far the part that stays in place has to scroll anyway, to leave some room for the rest.
    fn over(&self, view: i32, look: &Look) -> i32 {
        (self.fixed - view + look.px(LEAST_BELOW).min(view / 2)).max(0)
    }

    /// The part that stays in place and the rest, with the list scrolled this far.
    fn stretches(&self, scroll: i32, view: i32, look: &Look) -> [Stretch; 2] {
        let start = self.start(scroll, view, look);
        let part = |is_below: bool, up: i32, shows: Range<i32>| {
            let is_heading = |spot: &Spot| match spot.what {
                What::Heading { .. } => (spot.area[1] >= self.fixed) == is_below,
                What::Asleep => is_below && spot.area[1] >= self.fixed,
                _ => false,
            };
            let headings: Vec<_> = (0..self.spots.len()).filter(|at| is_heading(&self.spots[*at])).collect();
            let gone = headings.partition_point(|at| self.spots[*at].area[1] - up < shows.start);
            let heading = gone.checked_sub(1).map(|last| {
                let [_, y, _, high] = self.spots[headings[last]].area;
                // A heading leaves together with the last row below it.
                let own = headings.get(gone).map(|next| &self.spots[headings[last]..*next]);
                let ends = own.into_iter().flatten().filter(|spot| spot.what != What::Divider);
                let end = ends.map(|spot| spot.area[1] + spot.area[3]).max();
                ([y, end.map_or(shows.start, |end| shows.start.min(end - up - high))], high)
            });
            let rows = heading.map_or(shows.start, |([_, at], high)| at + high).max(shows.start)..shows.end;
            let heading = heading.map(|(heading, _)| heading);
            Stretch { up, shows, heading, rows }
        };
        [part(false, scroll.min(self.over(view, look)), 0..start.min(view)), part(true, scroll, start.min(view)..view)]
    }

    /// Where the part that scrolls begins to show.
    fn start(&self, scroll: i32, view: i32, look: &Look) -> i32 {
        self.fixed - scroll.min(self.over(view, look)).min(self.fixed)
    }

    /// The place in the list that shows at this height. None where a heading is over it.
    pub fn under(&self, y: i32, scroll: i32, view: i32, look: &Look) -> Option<i32> {
        self.stretches(scroll, view, look).into_iter().find(|part| part.rows.contains(&y)).map(|part| y + part.up)
    }

    /// How far to scroll for this item to show, as little as possible from `scroll`. With the first item what is above
    /// it shows too, and with the last what is below.
    pub fn follow(&self, rows: &Rows, wanted: &Item, scroll: i32, view: i32, look: &Look) -> i32 {
        let Some([top, bottom]) = self.place(rows, wanted) else { return scroll };
        let (more, over) = (look.px(ROW), self.over(view, look)); // a heading may cover the first row
        if top < self.fixed {
            let now = scroll.min(over);
            let wanted = now.max(bottom + more - view).min(top - more).clamp(0, over);
            return if wanted == now { scroll } else { wanted }; // the rest needn't move
        }
        let scroll = scroll.max(bottom + more - view).min(top - more - (self.fixed - over));
        self.limit(scroll, view, look)
    }

    /// The nearest valid scroll.
    pub fn limit(&self, scroll: i32, view: i32, look: &Look) -> i32 {
        scroll.min(self.whole(look) - view).max(0)
    }

    /// The height with the space around it.
    fn whole(&self, look: &Look) -> i32 {
        self.height + self.above + look.px(PADDING[1])
    }
}

/// A part of the list that scrolls as one.
struct Stretch {
    up: i32,
    /// The top and the bottom of what shows, from the top of the list.
    shows: Range<i32>,
    /// The heading that stays at the top while its rows go by under it: its index in the plan, and where it shows.
    heading: Option<[i32; 2]>,
    /// Where the rows show.
    rows: Range<i32>,
}

fn heading(is_card: bool, look: &Look) -> [i32; 2] {
    let sizes = if is_card { [BEFORE_HEADING_OF_CARDS, HEADING_OF_CARDS] } else { [BEFORE_HEADING, HEADING] };
    sizes.map(|size| look.px(size))
}

/// The space before the names, so that all of them begin in one column. Beside the terminal, the panes that are awake
/// have a picture there.
const fn before_names(beside: bool) -> f32 {
    if beside { card::BEFORE_NAMES } else { BEFORE_SESSION }
}

fn item(rows: &Rows, what: What) -> Option<&Item> {
    let What::Window { group, row, .. } = what else { return None };
    Some(&rows.groups().get(group)?.rows.get(row)?.item)
}

/// The width from the start of a pane to the end of its number, if it's the first of its line.
fn lead(entry: &Entry, look: &Look) -> i32 {
    let mark = mark_of(entry, true).map_or(0.0, |_| look.far(MARK));
    #[expect(clippy::cast_possible_truncation, reason = "a number has a few digits")]
    let before = (mark + look.digits.width(&entry.digits()) + look.far(CLOSE)).round() as i32;
    before
}

/// What runs in the shells of a window, where two that run the same say it once.
pub fn each_once<T: AsRef<str>>(names: impl Iterator<Item = T>) -> String {
    let mut all: Vec<T> = vec![];
    for name in names {
        if all.iter().all(|one| one.as_ref() != name.as_ref()) {
            all.push(name);
        }
    }
    all.iter().map(AsRef::as_ref).collect::<Vec<_>>().join(", ")
}

/// The name of a window in a line, where nothing else tells what it is.
fn name_in_line(entry: &Entry) -> String {
    if !entry.name.is_empty() || !entry.is_split() {
        return entry.name.clone();
    }
    each_once(entry.splits.iter().map(|split| split.name.as_str()))
}

fn length_in_line(entry: &Entry, starts: bool, look: &Look) -> i32 {
    let before = if starts {
        f64::from(lead(entry, look)) + look.far(AFTER_NUMBER)
    } else {
        let column = mark_of(entry, true).map_or(0.0, |_| look.far(MARK));
        look.far(APART) + column + look.digits.width(&entry.digits()) + look.far(CLOSE)
    };
    #[expect(clippy::cast_possible_truncation, reason = "a name has a few hundred letters")]
    let length = (before + look.text.width(&name_in_line(entry)) + look.far(APART)).ceil() as i32;
    length
}

/// The mark before a pane: what an agent there needs, what happened since somebody was there, or that it sleeps. That
/// one goes first, since nothing works or waits in a pane that sleeps, whatever was last heard of it. The panes below
/// have one heading that says it for all.
fn mark_of(entry: &Entry, is_below: bool) -> Option<State> {
    let all = [
        entry.sign.and_then(|sign| sign.state(entry.awake)),
        entry.rang.then_some(State::Rang),
        (entry.printed && entry.awake).then_some(State::Printed),
        (!entry.awake && !is_below).then_some(State::Asleep),
    ];
    all.into_iter().flatten().max()
}

/// In the column of marks that starts at `left`, in the middle of the height.
#[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
fn write_mark(state: State, left: f64, [y, high]: [i32; 2], look: &Look) -> Vec<Mark> {
    let side = i32::from(look.signs.side());
    vec![look.signs.mark(state, [left.round() as i32 + (look.px(MARK) - side) / 2, y + (high - side) / 2])]
}

fn ends(marks: &[Mark]) -> f64 {
    marks.iter().map(|mark| f64::from(mark.at[0]) + f64::from(mark.size[0])).fold(0.0, f64::max)
}

/// Moves these to the middle of the height, wherever the font puts them.
pub fn halfway(marks: &mut [Mark], [y, high]: [i32; 2]) {
    for drawn in marks {
        let top = y + (high - i32::from(drawn.size[1])) / 2;
        drawn.at[1] = i16::try_from(top).unwrap_or(drawn.at[1]);
    }
}

pub fn marks(shown: &Shown<'_>, plan: &Plan, frame: &Frame, look: &mut Look) -> Vec<Mark> {
    let [left, top, width, height] = frame.area;
    if width == 0 || height == 0 {
        return vec![];
    }
    let line = border(look.scale);
    let mut marks = rounded([left, top], [width, height], &look.discs[0], tint(shown.surface()));
    search_marks(shown, frame, look, &mut marks);
    let from = marks.len();
    list_marks(shown, plan, frame, look, &mut marks);
    let list = marks.split_off(from);
    marks.extend(list.into_iter().filter_map(|mark| clip(mark, frame.list[0]..frame.list[1])));
    if frame.fold[1] > frame.fold[0] {
        let fold = card::fold(shown, frame, look);
        marks.extend(fold.into_iter().filter_map(|mark| clip(mark, frame.fold[0]..frame.fold[1])));
    }
    foot_marks(shown, frame, look, &mut marks);
    // The lines cover what scrolls under them.
    for (at, shows) in [(frame.search[1] - line, true), (frame.foot[0], frame.foot[1] > frame.foot[0])] {
        marks.extend(shows.then(|| solid([left + line, at], [width - 2 * line, line], shown.lines())));
    }
    marks.extend(shown.says.map_or_default(|says| tip_marks(says, frame, look)));
    marks.extend(shown.menu.map_or_default(|menu| menu::marks(menu, frame, look)));
    marks.extend(look.block.border(frame.area, block::edge(shown.is_lit)));
    marks.into_iter().filter_map(|mark| clip(mark, top..top + height)).collect()
}

fn search_marks(shown: &Shown<'_>, frame: &Frame, look: &mut Look, marks: &mut Vec<Mark>) {
    let left = frame.area[0];
    let [top, bottom] = frame.search;
    let side = i32::from(look.glass.size[0]);
    let at = [left + look.px(GLASS) - side / 2, i32::midpoint(top, bottom) - side / 2];
    marks.push(Mark {
        image: Some(Part { image: Arc::clone(&look.glass), from: [0, 0] }),
        ..solid(at, [side, side], tint(DIM))
    });

    let Field { text, all, typing } = shown.field;
    let count = if shown.rows.is_searching() { shown.rows.count().to_string() } else { String::new() };
    let long = look.small.width(&count);
    let room = frame.field(long, look);
    let right = frame.end(look);
    let baseline = look.small.baseline(top, bottom - top);
    marks.extend(look.small.start(&count, [right - long, right + 1.0], baseline, tint(DIM)));

    let baseline = look.search.baseline(top, bottom - top);
    let mut end = room[0];
    if text.is_empty() {
        let hint = [room[0] + look.far(CARET[0] * 2.0), room[1]];
        marks.extend(look.search.start(HINT, hint, baseline, tint(FAINT)));
    } else {
        let (letters, last) = look.search.tail(text, room, baseline, tint(1.0));
        end = last;
        if *all {
            let [from, top, _, height] = frame.caret(room[0], look);
            let color = settings::now().theme.selected.background;
            marks.push(solid([from, top], [frame.caret(end, look)[0] - from, height], color));
        }
        marks.extend(letters);
    }
    if *typing {
        let [x, y, width, height] = frame.caret(end, look);
        marks.push(solid([x, y], [width, height], settings::now().theme.colors.cursor));
    }
    if let (Some([x, y, side, _]), Some([left, top, wide, high])) = (frame.pin(look), frame.pin_area(look)) {
        let is_under = shown.hover == Some(&Item::Pin);
        if is_under {
            marks.extend(rounded([left, top], [wide, high], &look.discs[1], shown.lines()));
        }
        marks.push(Mark {
            image: Some(Part { image: Arc::clone(&look.pin), from: [0, 0] }),
            ..solid([x, y], [side, side], tint(if is_under { 1.0 } else { DIM }))
        });
    }
}

/// What the icon says under a mouse that stays, at its left, over the search, and no further than the panel goes.
fn tip_marks(text: &str, frame: &Frame, look: &mut Look) -> Vec<Mark> {
    let Some([pin, ..]) = frame.pin_area(look) else { return vec![] };
    let padding = look.far(TIP_PADDING);
    let right = f64::from(pin) - look.far(BEFORE_PIN);
    let least = f64::from(frame.area[0]) + look.far(BEFORE_PIN);
    let left = 2.0f64.mul_add(-padding, right - look.small.width(text).ceil()).max(least);
    let high = look.px(TIP);
    let top = i32::midpoint(frame.search[0], frame.search[1]) - high / 2;
    #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
    let [from, wide] = [left.floor() as i32, (right - left).ceil() as i32];
    let mut marks = rounded([from, top], [wide, high], &look.discs[1], tint(TIP_GROUND));
    let baseline = look.small.baseline(top, high);
    marks.extend(look.small.start(text, [left + padding, right - padding], baseline, tint(1.0)));
    marks
}

fn list_marks(shown: &Shown<'_>, plan: &Plan, frame: &Frame, look: &mut Look, marks: &mut Vec<Mark>) {
    let [left, _, width, _] = frame.area;
    let (top, view) = (frame.list[0], frame.view());
    let is_chosen = |item: &Item| shown.field.typing && shown.rows.is_chosen(item);
    let is_all_chosen = |group: &Group| {
        let is_on_session = matches!(shown.rows.cursor(), Some(Item::Session(_)));
        is_on_session && group.is_line && group.rows.iter().any(|row| is_chosen(&row.item))
    };
    let stretches = plan.stretches(shown.scroll, view, look);
    let before_names = look.far(before_names(shown.rows.is_beside()));
    for Spot { what, area: [x, y, wide, high] } in &plan.spots {
        let part = &stretches[usize::from(*y >= plan.fixed)];
        let (y, room, stays) = match part.heading {
            Some([heading, at]) if heading == *y => (at, &part.shows, true),
            _ => (y - part.up, &part.rows, false),
        };
        if y >= room.end || y + high <= room.start {
            continue;
        }
        let (x, y, from) = (left + x, top + y, marks.len());
        let area = [x, y, *wide, *high];
        match *what {
            What::Divider => marks.push(solid([x, y], [*wide, *high], shown.lines())),
            What::Heading { group, .. } => {
                let group = &shown.rows.groups()[group];
                let name = group.host.clone().unwrap_or_else(|| capitalized(MACHINE));
                // In the column of the names below, or it would look like the heading of a machine that is awake.
                let start = if group.is_below { before_names } else { look.far(START_OF_HEADING) };
                let room = [f64::from(x) + start, f64::from(x + wide)];
                marks.extend(look.small.start(&name, room, look.small.baseline(y, *high), tint(DIM)));
                if group.is_below && stays && plan.fixed == 0 {
                    // The heading of all that sleeps is out of sight by now.
                    marks.extend(write_mark(State::Asleep, f64::from(x), [y, *high], look));
                }
            }
            What::Asleep => {
                marks.extend(write_mark(State::Asleep, f64::from(x), [y, *high], look));
                let room = [f64::from(x) + look.far(BEFORE_SESSION), f64::from(x + wide)];
                marks.extend(look.small.start(ASLEEP, room, look.small.baseline(y, *high), tint(DIM)));
            }
            What::Lost => marks.extend(card::lost(shown, area, look)),
            What::New => marks.extend(card::new(shown, area, look)),
            What::Name(group) => {
                let end = plan.end_of(group);
                let group = &shown.rows.groups()[group];
                if let Some(end) = end.filter(|_| is_all_chosen(group)) {
                    let size = [width - 2 * look.px(PADDING[0]), end - (y - top + part.up)];
                    marks.extend(rounded([x, y], size, &look.discs[1], chosen()));
                }
                let shines = group.rows.iter().any(|row| is_chosen(&row.item))
                    || group.rows.iter().any(|row| row.entry.awake && !row.entry.away && !row.entry.ended);
                let color = tint(if group.is_over {
                    OVER
                } else if shines {
                    1.0
                } else {
                    DIM
                });
                let room = [f64::from(x) + before_names, f64::from(x + wide)];
                let baseline = look.medium.baseline(y, *high);
                let name = write_session(group, room, baseline, color, look);
                marks.extend(strike(&name, [y, *high], look).filter(|_| group.is_over));
                marks.extend(name);
            }
            What::Window { group, row, starts } => {
                let end = plan.end_of(group);
                let group = &shown.rows.groups()[group];
                let row = &group.rows[row];
                let is_chosen = is_chosen(&row.item);
                let under = if is_all_chosen(group) {
                    None // there's one under all of them
                } else if is_chosen {
                    Some(chosen())
                } else {
                    shown.hover.filter(|hover| **hover == row.item).map(|_| shown.lines())
                };
                // A window goes with all its shells, so they light up too.
                let end = end.filter(|_| is_chosen && row.entry.is_split() && !group.is_line);
                let high = end.map_or(*high, |end| end - (y - top + part.up));
                if let Some(under) = under {
                    marks.extend(rounded([x, y], [*wide, high], &look.discs[1], under));
                }
                if group.is_card {
                    marks.extend(card::row(group, row, area, is_chosen, shown.now, look));
                } else if !group.is_line && shown.rows.is_beside() {
                    marks.extend(card::line(group, row, area, is_chosen, look));
                } else if group.is_line {
                    marks.extend(window_in_line(row, area, starts, is_chosen, look));
                } else {
                    marks.extend(window_row(group, row, area, is_chosen, look));
                }
            }
        }
        let drawn = marks.split_off(from);
        marks.extend(drawn.into_iter().filter_map(|mark| clip(mark, top + room.start..top + room.end)));
    }
    marks.extend(bar(shown, plan, frame, look));
}

/// It's only beside the part that scrolls, and only when there is more than fits.
fn bar(shown: &Shown<'_>, plan: &Plan, frame: &Frame, look: &Look) -> Option<Mark> {
    let ([left, _, width, _], view) = (frame.area, frame.view());
    let top = if plan.over(view, look) > 0 { 0 } else { plan.fixed };
    let (whole, view) = (plan.whole(look) - top, view - top);
    (whole > view && view > 0).then(|| {
        let (edge, thick) = (look.px(BAR_EDGE), look.px(BAR));
        let room = view - 2 * edge;
        let long = (room * view / whole).max(SHORTEST).min(room);
        let down = (room - long) * shown.scroll / (whole - view);
        solid([left + width - edge - thick, frame.list[0] + top + edge + down], [thick, long], chosen())
    })
}

fn capitalized(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_default(|first| first.to_uppercase().chain(letters).collect())
}

/// A pane in a row of its own. Each column is cut by itself, so that they line up in all rows.
fn window_row(group: &Group, row: &Row, [x, y, wide, high]: [i32; 4], is_chosen: bool, look: &mut Look) -> Vec<Mark> {
    let Entry { name, title, folder, here, .. } = &row.entry;
    let blue = on_panel(4, NAME_STANDS_OUT);
    let (color, dim) = match (is_chosen, here, row.entry.awake && !row.entry.away) {
        _ if row.entry.ended => (tint(OVER), tint(OVER)),
        (true, ..) => (tint(1.0), tint(TITLE_OF_CHOSEN)),
        (_, true, _) => (blue, blue),
        (_, _, true) => (tint(1.0), tint(DIM)),
        _ => (tint(DIM), tint(FAINT)),
    };
    let is_folder = matches!(row.item, Item::Folder(_));
    let left = f64::from(x);
    let [place, named, rest] = columns(wide, look).map(|column| column.map(|from_left| left + from_left));
    let baseline = look.text.baseline(y, high);
    let mut marks = vec![];
    // The shells of a window have marks of their own.
    let has_mark = !is_folder && !row.entry.ended && !row.entry.is_split();
    if let Some(mark) = mark_of(&row.entry, group.is_below).filter(|_| has_mark) {
        marks.extend(write_mark(mark, left, [y, high], look));
    }
    let is_part = matches!(row.item, Item::Split(_));
    let address = if is_part { vec![] } else { write_address(group, row, place, baseline, [color, dim], look).0 };
    let name = write_text(name, &row.lit.name, named, baseline, color, &mut look.text);
    for part in [address, name] {
        marks.extend(strike(&part, [y, high], look).filter(|_| row.entry.ended));
        marks.extend(part);
    }
    if !row.lit.folder.is_empty() {
        marks.extend(write_end(folder, &row.lit.folder, rest, baseline, dim, &mut look.text));
    } else if !title.is_empty() {
        marks.extend(write_text(title, &row.lit.title, rest, baseline, dim, &mut look.text));
    }
    marks
}

/// The left and the right of each column, for a row of this width.
fn columns(wide: i32, look: &Look) -> [[f64; 2]; 3] {
    let (start, end) = (look.far(BEFORE_SESSION), f64::from(wide) - look.far(END_OF_ROW));
    let gap = look.far(BETWEEN_COLUMNS);
    let room = 2.0f64.mul_add(-gap, end - start).max(0.0);
    let [place, named] = [WHERE, NAMED].map(|[share, most]| (room * f64::from(share)).min(look.far(most)));
    let named_from = start + place + gap;
    let rest_from = named_from + named + gap;
    [[start, start + place], [named_from, named_from + named], [rest_from, end.max(rest_from)]]
}

/// `session · machine`, for a line of panes that sleep. If it doesn't fit the session is cut, since the machine tells
/// sessions of one name apart.
fn write_session(group: &Group, [from, to]: [f64; 2], baseline: i16, color: Rgb, look: &mut Look) -> Vec<Mark> {
    let (session, host) = group.parts();
    let (lit, lit_host) = group.lit_parts();
    let wide = look.medium.width(&host).min((to - from) * HOST_AT_MOST);
    let end = from + look.medium.width(session).min(to - from - wide);
    let mut marks = look.medium.start_lit(session, [from, end + 1.0], baseline, color, &lit);
    let end = if marks.is_empty() { end } else { end.min(ends(&marks)) }; // where it was cut
    marks.extend(look.medium.start_lit(&host, [end, end + wide + 1.0], baseline, color, &lit_host));
    marks
}

/// `session:number · machine`, and where it ends. If it doesn't fit the session is cut, since the number and the
/// machine tell the panes apart.
fn write_address(
    group: &Group,
    row: &Row,
    [from, to]: [f64; 2],
    baseline: i16,
    [color, dim]: [Rgb; 2],
    look: &mut Look,
) -> (Vec<Mark>, f64) {
    let (session, host) = group.parts();
    let (lit_session, lit_host) = group.lit_parts();
    let digits = if row.entry.number == 0 { String::new() } else { format!(":{}", row.entry.digits()) };
    let width = look.medium.width(&digits);
    let of_host = look.text.width(&host).min((to - from) * HOST_AT_MOST);
    let end = from + look.medium.width(session).min((to - from - width - of_host).max(0.0));
    let mut marks = look.medium.start_lit(session, [from, end + 1.0], baseline, color, &lit_session);
    let lit: Vec<_> = row.lit.number.iter().map(|place| place + 1).collect(); // after the colon
    let end = if marks.is_empty() { end } else { end.min(ends(&marks)) };
    marks.extend(look.medium.start_lit(&digits, [end, end + width + 1.0], baseline, color, &lit));
    let end = end + width;
    marks.extend(look.text.start_lit(&host, [end, end + of_host + 1.0], baseline, dim, &lit_host));
    (marks, end + of_host)
}

/// The same as `start_lit`, but it cuts the start of a path, since the last part says which one it is.
fn write_text(text: &str, lit: &[usize], room: [f64; 2], baseline: i16, color: Rgb, labels: &mut Labels) -> Vec<Mark> {
    if text.starts_with(['~', '/']) {
        write_end(text, lit, room, baseline, color, labels)
    } else {
        labels.start_lit(text, room, baseline, color, lit)
    }
}

/// Writes the end of the text, and as much before it as it takes to show what was found.
fn write_end(
    text: &str,
    lit: &[usize],
    [from, to]: [f64; 2],
    baseline: i16,
    color: Rgb,
    labels: &mut Labels,
) -> Vec<Mark> {
    let (shown, skip) = without_start(text, lit.first().copied(), |shown| labels.width(shown) <= to - from);
    let places: Vec<_> = lit.iter().map(|place| if skip == 0 { *place } else { place - skip + 1 }).collect();
    labels.start_lit(&shown, [from, to], baseline, color, &places)
}

/// What is left of `text` when its start is cut to fit, and how many characters the ellipsis replaced. As few as
/// possible, and never the one at `keep`.
fn without_start(text: &str, keep: Option<usize>, fits: impl Fn(&str) -> bool) -> (String, usize) {
    let without = |skip: usize| match skip {
        0 => text.to_owned(),
        _ => format!("…{}", text.chars().skip(skip).collect::<String>()),
    };
    let most = keep.unwrap_or_else(|| text.chars().count().saturating_sub(1));
    let skip = (0..most).find(|skip| fits(&without(*skip))).unwrap_or(most);
    (without(skip), skip)
}

/// A line through these, from their start to their end.
fn strike(marks: &[Mark], [y, high]: [i32; 2], look: &Look) -> Option<Mark> {
    let start = marks.iter().map(|mark| i32::from(mark.at[0])).min()?;
    let end = marks.iter().map(|mark| i32::from(mark.at[0]) + i32::from(mark.size[0])).max()?;
    let thick = look.px(1.0).max(1);
    Some(solid([start, y + (high - thick) / 2 + thick], [end - start, thick], tint(OVER)))
}

fn write_number(number: &str, right: f64, baseline: i16, color: Rgb, look: &mut Look) -> Vec<Mark> {
    let room = [right - look.digits.width(number), right + 1.0];
    look.digits.start(number, room, baseline, color)
}

fn window_in_line(
    row: &Row,
    [x, y, wide, high]: [i32; 4],
    starts: bool,
    is_chosen: bool,
    look: &mut Look,
) -> Vec<Mark> {
    let Entry { here, .. } = &row.entry;
    let number = row.entry.digits();
    // A pane may wake while the panel is open, and it stays in its place.
    let [of_number, of_name] = match (is_chosen, here, row.entry.awake && !row.entry.away) {
        _ if row.entry.ended => [tint(OVER); 2],
        (true, ..) => [tint(1.0); 2],
        (_, true, _) => [on_panel(4, NAME_STANDS_OUT); 2],
        (_, _, true) => [tint(1.0); 2],
        _ => [DIM, FAINT].map(tint),
    };
    let left = f64::from(x);
    let baseline = look.text.baseline(y, high);
    let mark = mark_of(&row.entry, true);
    let (column, numbers, gap) = if starts {
        (left, left + f64::from(lead(&row.entry, look)), AFTER_NUMBER)
    } else {
        let column = left + look.far(APART);
        let width = mark.map_or(0.0, |_| look.far(MARK));
        (column, column + width + look.digits.width(&number), CLOSE)
    };
    // What was ended has no mark, but its room stays, or those beside it would move.
    let mark = mark.filter(|_| !row.entry.ended);
    let mut marks = mark.map_or_else(Vec::new, |mark| write_mark(mark, column, [y, high], look));
    let number = write_number(&number, numbers, baseline, of_number, look);
    let right = f64::from(x + wide) - look.far(APART);
    // A pixel more, since each part was rounded.
    let room = [numbers + look.far(gap), right + 1.0];
    let name = write_text(&name_in_line(&row.entry), &[], room, baseline, of_name, &mut look.text);
    for part in [number, name] {
        marks.extend(strike(&part, [y, high], look).filter(|_| row.entry.ended));
        marks.extend(part);
    }
    marks
}

/// The chosen pane in one line.
pub fn called(group: &Group, row: &Row) -> String {
    let Entry { number, name, folder, address, .. } = &row.entry;
    // `zsh:1` would tell nobody which one it is.
    match (*number, &row.item) {
        (0, Item::Split(_)) => format!("{name} · {folder}"),
        (0, _) => format!("{} · {name}", group.name),
        _ => far::at(address, group.host.as_deref()),
    }
}

fn foot_marks(shown: &Shown<'_>, frame: &Frame, look: &mut Look, marks: &mut Vec<Mark>) {
    let [left, _, width, _] = frame.area;
    let [top, bottom] = frame.foot;
    let baseline = look.small.baseline(top, bottom - top);
    if let Some(farewell) = shown.rows.farewell() {
        return marks.extend(undo_marks(shown, &farewell, frame, look));
    }
    let pins = (HINTS[2], if shown.is_pinned { "close" } else { "pin" }, DIM);
    let [new_tab, search] = [(HINTS[0], "new tab", DIM), (HINTS[1], "search", DIM)];
    let keys = match (shown.rows.is_lost(), shown.field.typing) {
        (true, _) => vec![("esc", "clear", DIM), pins],
        // Beside the terminal there's only room for two.
        (_, true) if shown.ends && shown.rows.is_beside() => vec![(ENDS, "end", 1.0), new_tab],
        (_, true) if shown.ends => vec![(ENDS, "end", 1.0), new_tab, pins],
        (_, true) => vec![new_tab, pins],
        _ => vec![search, pins],
    };
    let mut right = f64::from(left + width) - look.far(EDGE);
    for (at, (key, what, share)) in keys.into_iter().rev().enumerate() {
        let wide = look.small.width(what) + look.small.width(key) + look.far(KEY);
        let least = if at > 0 && shown.ends { LEAST_PLACE } else { 0.0 };
        if right - wide < f64::from(left) + look.far(EDGE + least) {
            break; // where the keys are words, a small window has no room for all of them
        }
        for (text, gap) in [(what, KEY), (key, KEYS)] {
            let start = right - look.small.width(text);
            marks.extend(look.small.start(text, [start, right + 1.0], baseline, tint(share)));
            right = start - look.far(gap);
        }
    }
    let whole = matches!(shown.rows.cursor(), Some(Item::Session(_)));
    let name = |(group, row): (&Group, &Row)| if whole { group.name.clone() } else { called(group, row) };
    let place = shown.place.clone().or_else(|| shown.rows.chosen().map(name));
    let Some(place) = place.filter(|_| shown.field.typing) else { return };
    // Enter is in the column of the marks, and where it goes begins with the names.
    let column = left + look.px(PADDING[0]);
    let room = [f64::from(column), f64::from(column) + look.far(MARK)];
    let mut enter = look.small.center("⏎", room, baseline, tint(DIM));
    for drawn in &mut enter {
        let start = column + (look.px(MARK) - i32::from(drawn.size[0])) / 2;
        drawn.at[0] = i16::try_from(start).unwrap_or(drawn.at[0]);
    }
    marks.extend(enter);
    let start = f64::from(column) + look.far(BEFORE_SESSION);
    let mut room = [start, right];
    // The end of a path says which one it is.
    if look.small.width(&place) > right - start {
        let more = look.small.width("…");
        marks.extend(look.small.start("…", [start, start + more + 1.0], baseline, tint(DIM)));
        room[0] += more;
    }
    marks.extend(look.small.tail(&place, room, baseline, tint(1.0)).0);
}

/// What was ended, and the way back.
fn undo_marks(shown: &Shown<'_>, farewell: &str, frame: &Frame, look: &mut Look) -> Vec<Mark> {
    let [top, bottom] = frame.foot;
    let [x, y, wide, high] = frame.undo(look);
    let is_under = shown.hover == Some(&Item::Undo);
    let mut marks = if is_under { rounded([x, y], [wide, high], &look.discs[1], shown.lines()) } else { Vec::new() };
    let baseline = look.small.baseline(top, bottom - top);
    let start = f64::from(x) + look.far(AROUND_UNDO);
    let key = start + look.medium_small.width(UNDO) + look.far(KEY);
    marks.extend(look.medium_small.start(UNDO, [start, key], baseline, tint(1.0)));
    marks.extend(look.small.start(UNDOES, [key, f64::from(x + wide)], baseline, tint(DIM)));
    let from = f64::from(frame.area[0] + look.px(PADDING[0])) + look.far(BEFORE_SESSION);
    marks.extend(look.small.start(farewell, [from, f64::from(x) - look.far(KEY)], baseline, tint(1.0)));
    marks
}

fn solid(at: [i32; 2], size: [i32; 2], color: Rgb) -> Mark {
    let at = at.map(|at| i16::try_from(at).unwrap_or(if at < 0 { i16::MIN } else { i16::MAX }));
    Mark { at, size: size.map(|length| u16::try_from(length).unwrap_or(0)), color, image: None }
}

fn clip(mut mark: Mark, view: Range<i32>) -> Option<Mark> {
    let top = i32::from(mark.at[1]);
    let bottom = top + i32::from(mark.size[1]);
    let (from, to) = (top.max(view.start), bottom.min(view.end));
    if from >= to {
        return None;
    }
    let hidden = u16::try_from(from - top).ok()?;
    if let Some(part) = &mut mark.image {
        part.from[1] += hidden;
    }
    mark.at[1] = from.try_into().ok()?;
    mark.size[1] = (to - from).try_into().ok()?;
    Some(mark)
}

/// A magnifying glass, 15 logical pixels wide.
fn glass(scale: f32) -> Image {
    const SIDE: f32 = 15.0;
    const RING: f32 = 5.0;
    const THICK: f32 = 1.5;
    /// The middle of the ring, and both ends of the handle.
    const MIDDLE: f32 = 6.5;
    const HANDLE: [f32; 2] = [10.2, 14.0];
    let side = whole(SIDE * scale).unsigned_abs();
    let ink = |x: u16, y: u16| {
        let [x, y] = [x, y].map(|at| (f32::from(at) + 0.5) / scale);
        let ring = ((x - MIDDLE).hypot(y - MIDDLE) - RING).abs();
        // The handle goes down as much as it goes right.
        let along = f32::midpoint(x, y).clamp(HANDLE[0], HANDLE[1]);
        let far = ring.min((x - along).hypot(y - along)) - THICK / 2.0;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's clamped")]
        let ink = (far.mul_add(-scale, 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
        ink
    };
    let pixels = (0..side).flat_map(|y| (0..side).map(move |x| ink(x, y))).collect();
    Image { offset: [0, 0], size: [side, side], colored: false, pixels }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use sofya_panes::agents::AGENTS;

    use super::*;
    use crate::{
        calls::Sign,
        layout,
        panel::rows::{Session, Step},
    };

    /// `first` with three panes, and more sessions after it, each with this many and awake or not.
    fn rows(sessions: &[(usize, bool)]) -> Rows {
        let mut rows = Rows::default();
        let mut pane = 0;
        let mut entry = |number, awake| {
            pane += 1;
            Entry { pane, number, name: format!("window-{number}"), awake, visited: 1, ..Entry::default() }
        };
        let mut session = |(index, (windows, awake)): (usize, &(usize, bool))| Session {
            key: index.to_string(),
            name: format!("session-{index:02}"),
            entries: (1..=*windows).map(|number| entry(number, *awake)).collect(),
            ..Session::default()
        };
        rows.follow(sessions.iter().enumerate().map(&mut session).collect());
        rows.sort();
        rows
    }

    fn windows(plan: &Plan) -> Vec<[i32; 4]> {
        let is_window = |spot: &&Spot| matches!(spot.what, What::Window { .. });
        plan.spots.iter().filter(is_window).map(|spot| spot.area).collect()
    }

    #[test]
    fn every_window_has_a_place_of_its_own_inside_the_panel() {
        let look = Look::new(1.0);
        let rows = rows(&[(3, true), (1, true), (9, false), (2, false)]);
        for width in [500, 300, 150] {
            let plan = Plan::new(&rows, width, &look);
            let areas = windows(&plan);
            assert_eq!(areas.len(), 15);
            for (at, &[x, y, wide, high]) in areas.iter().enumerate() {
                assert!(x >= 0 && wide > 0 && x + wide <= width, "{width}: {:?}", areas[at]);
                for &[left, top, long, tall] in &areas[at + 1..] {
                    let is_apart = left >= x + wide || x >= left + long || top >= y + high || y >= top + tall;
                    assert!(is_apart, "{width}: {:?} is over another", areas[at]);
                }
            }
            let last = areas.iter().map(|area| area[1] + area[3]).max();
            assert_eq!(last, Some(plan.height + look.px(PADDING[1])), "and there's nothing under the last");
        }
        let plan = Plan::new(&rows, 500, &look);
        let tops: Vec<_> = windows(&plan)[..4].iter().map(|area| area[1]).collect();
        assert_eq!(tops, [6, 32, 58, 84], "one row for each of those awake, one right after the other");
        let found = windows(&plan).into_iter().map(|[x, y, wide, high]| plan.find(&rows, [x + wide / 2, y + high / 2]));
        let items: Vec<_> =
            rows.groups().iter().flat_map(|group| &group.rows).map(|row| Some(row.item.clone())).collect();
        assert_eq!(found.collect::<Vec<_>>(), items, "and a click finds each one");
    }

    #[test]
    fn those_awake_stay_in_sight_beside_the_terminal_while_what_sleeps_goes_by() {
        let look = Look::new(1.0);
        let mut rows = Rows::new(true);
        rows.set_beside(true);
        let entry = |pane, awake| Entry { pane, number: 1, name: "code".into(), awake, ..Entry::default() };
        let session = |pane: u32, awake| {
            let name = format!("{pane:02}");
            Session { key: name.clone(), name, entries: vec![entry(pane, awake)], ..Session::default() }
        };
        let mut all: Vec<_> = (0..40).map(|pane| session(pane, pane < 2)).collect();
        rows.follow(all.clone());
        rows.sort();
        let (plan, view) = (Plan::new(&rows, 400, &look), 500);
        let find = |plan: &Plan, rows: &Rows, y, scroll| {
            (0..400).find_map(|x| plan.find(rows, [x, plan.under(y, scroll, view, &look)?]))
        };
        let far = plan.limit(i32::MAX, view, &look);
        assert!(far > 0);
        for scroll in [0, far] {
            assert_eq!(find(&plan, &rows, 20, scroll), Some(Item::Window(0)), "{scroll}");
        }
        let under = plan.fixed + 10;
        let [first, later] = [0, far].map(|scroll| find(&plan, &rows, under, scroll));
        assert!(first != later && first == Some(Item::Window(2)), "{first:?} {later:?}");
        // The cursor reaches each of them, and none is behind the part on top.
        for pane in 2..40 {
            for from in [0, far] {
                let scroll = plan.follow(&rows, &Item::Window(pane), from, view, &look);
                let [top, bottom] = plan.place(&rows, &Item::Window(pane)).unwrap().map(|y| y - scroll);
                assert!(top >= plan.fixed && bottom <= view, "{pane} from {from}: {top} to {bottom}");
            }
        }
        assert_eq!(plan.follow(&rows, &Item::Window(1), far, view, &look), far, "it's in sight already");
        // With too many on top, that part scrolls too.
        all.iter_mut().take(20).for_each(|session| session.entries[0].awake = true);
        rows.follow(all);
        rows.sort();
        let plan = Plan::new(&rows, 400, &look);
        let far = plan.limit(i32::MAX, view, &look);
        assert!(plan.fixed > view && plan.start(far, view, &look) < view);
        for item in [Item::Window(0), Item::Window(19), Item::Window(20), Item::Window(39)] {
            for from in [0, far] {
                let scroll = plan.follow(&rows, &item, from, view, &look);
                let [top, bottom] = plan.place(&rows, &item).unwrap();
                let up = plan.stretches(scroll, view, &look)[usize::from(top >= plan.fixed)].up;
                let [top, bottom] = [top, bottom].map(|y| y - up);
                let from_top = if matches!(item, Item::Window(..20)) { 0 } else { plan.start(scroll, view, &look) };
                assert!(top >= from_top && bottom <= view, "{item:?} from {from}: {top} to {bottom}");
            }
        }
    }

    /// This many panes on each machine, the first of them awake, all in one session. This machine comes first.
    fn machines(beside: bool, all: &[(Option<&str>, [u32; 2])]) -> Rows {
        let mut rows = Rows::new(true);
        rows.set_beside(beside);
        let mut pane = 0;
        let mut session = |&(host, [awake, asleep]): &(Option<&str>, [u32; 2])| {
            let entry = |number: u32| {
                pane += 1;
                let name = "a-name-to-have-a-line-of-its-own".into();
                Entry { pane, number: number as usize, name, awake: number <= awake, ..Entry::default() }
            };
            let entries = (1..=awake + asleep).map(entry).collect();
            let name = host.map_or_else(|| "docs".into(), |host| format!("docs · {host}"));
            Session { key: format!("{host:?}"), name, host: host.map(Into::into), entries }
        };
        rows.follow(all.iter().map(&mut session).collect());
        rows.sort();
        rows
    }

    #[test]
    fn each_machine_has_a_heading_if_there_are_more_than_one_and_a_search_has_none() {
        let look = Look::new(1.0);
        let headings = |rows: &Rows| {
            let plan = Plan::new(rows, 400, &look);
            let of = |spot: &Spot| match spot.what {
                What::Heading { group, .. } => Some(rows.groups()[group].host.clone().unwrap_or_default()),
                What::Divider => Some("-".into()),
                _ => None,
            };
            plan.spots.iter().filter_map(of).collect::<Vec<_>>()
        };
        let says_machine = |rows: &Rows| rows.groups().iter().filter(|group| !group.parts().1.is_empty()).count();
        for beside in [false, true] {
            let mut rows = machines(beside, &[(None, [2, 1]), (Some("attic"), [0, 1]), (Some("well"), [2, 1])]);
            assert_eq!(headings(&rows), ["", "well", "-", "", "attic", "well"], "of each of the two lists");
            assert_eq!(says_machine(&rows), 0);
            rows.look_for("docs");
            assert_eq!((headings(&rows), says_machine(&rows)), (vec!["-".into()], 4), "it's in the rows");
            for host in [None, Some("attic")] {
                let rows = machines(beside, &[(host, [2, 1])]);
                assert_eq!(headings(&rows), ["-"]);
                assert_eq!(says_machine(&rows), host.map_or(0, |_| rows.groups().len()));
            }
        }
    }

    /// A click finds what is under the mouse, and each row has the heading of its machine above it.
    #[test]
    fn what_shows_is_what_a_click_finds_wherever_the_list_is() {
        const X: i32 = 230; // on a card, and on a pane of a line
        let (look, mut pen) = (Look::new(1.0), Look::new(1.0));
        let field = Field::default();
        let few: &[_] = &[(None, [2, 9]), (Some("attic"), [1, 9]), (Some("well"), [1, 9])];
        let many: &[_] = &[(None, [9, 4]), (Some("attic"), [9, 30]), (Some("well"), [2, 5])];
        for (beside, all) in [(true, few), (true, many), (false, many), (true, &many[..1])] {
            let rows = machines(beside, all);
            let plan = Plan::new(&rows, 360, &look);
            for height in [210, 260, 420, 900] {
                let foot = beside.then_some(33);
                let frame = Frame::new([1200, height], 0, plan.height, foot, beside, &look);
                let (view, left) = (frame.view(), frame.area[0]);
                let mut seen = [0; 2];
                let most = plan.limit(i32::MAX, view, &look);
                for scroll in (0..=most).step_by(97).chain([most]) {
                    let find = |y| plan.find(&rows, [X, plan.under(y, scroll, view, &look)?]);
                    for (y, hover) in (0..view).step_by(23).filter_map(|y| Some((y, find(y)?))) {
                        let is_asleep = rows.groups().iter().any(|group| group.is_line && has(group, &hover));
                        seen[usize::from(is_asleep)] += 1;
                        let shown = Shown { scroll, hover: Some(&hover), ..at_rest(&rows, &field) };
                        let is_under = |mark: &Mark| {
                            let [x, top] = mark.at.map(i32::from);
                            let [wide, high] = mark.size.map(i32::from);
                            mark.color == shown.lines()
                                && (x..x + wide).contains(&(left + X))
                                && (top..top + high).contains(&(frame.list[0] + y))
                        };
                        let painted = marks(&shown, &plan, &frame, &mut pen);
                        assert!(painted.iter().any(is_under), "{hover:?} at {y} of {view}, {scroll} down");
                    }
                    if all.len() > 1 {
                        let host =
                            |item: &Item| rows.groups().iter().find(|group| has(group, item)).unwrap().host.clone();
                        for part in plan.stretches(scroll, view, &look) {
                            if let Some([heading, at]) = part.heading
                                && (at == part.shows.start && !part.rows.is_empty() && heading >= plan.fixed)
                            {
                                let start = part.rows.start + part.up;
                                let row = [start, start - 1].iter().find_map(|y| plan.find(&rows, [X, *y]));
                                assert!(row.is_some(), "a heading with nothing under it, {scroll} down");
                            }
                            let Some(first) = part.rows.clone().find_map(find) else { continue };
                            let over = |spot: &&Spot| match spot.what {
                                What::Heading { group, .. } => {
                                    let is_there = part.heading.is_some_and(|[y, _]| y == spot.area[1])
                                        || part.rows.contains(&(spot.area[1] - part.up));
                                    is_there && rows.groups()[group].host == host(&first)
                                }
                                _ => false,
                            };
                            assert!(plan.spots.iter().any(|spot| over(&spot)), "{first:?} has none, {scroll} down");
                        }
                    }
                }
                assert!(seen.iter().all(|seen| *seen > 0), "none awake or none asleep in {height}: {seen:?}");
                for (item, from) in rows.groups().iter().flat_map(|group| &group.rows).zip([0, most].iter().cycle()) {
                    let scroll = plan.follow(&rows, &item.item, *from, view, &look);
                    let [top, bottom] = plan.place(&rows, &item.item).unwrap();
                    let part = &plan.stretches(scroll, view, &look)[usize::from(top >= plan.fixed)];
                    let fits = part.shows.end - part.shows.start >= bottom - top + 2 * look.px(ROW);
                    let is_seen = part.rows.start <= top - part.up && bottom - part.up <= part.rows.end;
                    assert!(is_seen || !fits, "{:?} from {from}, {scroll} down of {view}", item.item);
                }
            }
        }
    }

    #[test]
    fn what_sleeps_neither_works_nor_waits_for_anybody() {
        for (sign, awake) in [(Sign::Needs, State::Needs), (Sign::Works, State::Works)] {
            let mut entry = Entry { sign: Some(sign), printed: true, awake: true, ..Entry::default() };
            assert_eq!(mark_of(&entry, false), Some(awake));
            entry.awake = false;
            assert_eq!(mark_of(&entry, false), Some(State::Asleep), "whatever was last heard of it");
        }
    }

    #[test]
    fn tab_reads_the_windows_left_to_right_and_then_down() {
        let look = Look::new(1.0);
        let mut rows = rows(&[(3, true), (9, false), (2, false)]);
        let plan = Plan::new(&rows, 300, &look);
        let tops: HashSet<_> = windows(&plan)[3..12].iter().map(|area| area[1]).collect();
        assert!(tops.len() > 1, "the nine that sleep take more than a line");
        rows.go(Step::First);
        let places: Vec<_> = (0..=rows.count())
            .map(|_| {
                let [x, y, ..] = windows(&plan)
                    .into_iter()
                    .find(|&[x, y, ..]| plan.find(&rows, [x, y]).as_ref() == rows.cursor())
                    .unwrap();
                rows.go(Step::Next);
                (y, x)
            })
            .collect();
        let (again, once) = places.split_last().unwrap();
        assert!(once.is_sorted_by(|one, next| one < next), "{once:?}");
        assert_eq!(again, &once[0], "and round");
    }

    fn has(group: &Group, item: &Item) -> bool {
        group.rows.iter().any(|row| row.item == *item)
    }

    fn at_rest<'a>(rows: &'a Rows, field: &'a Field) -> Shown<'a> {
        Shown {
            rows,
            field,
            hover: None,
            says: None,
            is_lit: false,
            is_pinned: false,
            scroll: 0,
            place: None,
            looked: "here",
            now: 0,
            ends: false,
            menu: None,
        }
    }

    /// Paints these rows without the keyboard.
    fn paint(rows: &Rows, look: &mut Look) -> (Plan, Vec<Mark>) {
        let plan = Plan::new(rows, 500, look);
        let frame = Frame::new([516, 600], 0, plan.height, None, false, look);
        let field = Field::default();
        let painted = marks(&at_rest(rows, &field), &plan, &frame, look);
        (plan, painted)
    }

    /// Where the letters of a row start, looking only between these two from the left of the panel.
    fn starts(painted: &[Mark], top: i32, [from, to]: [i32; 2]) -> Option<i32> {
        let is_there = |mark: &&Mark| {
            let [x, y] = mark.at.map(i32::from);
            mark.image.is_some() && (top..top + 26).contains(&y) && (from..to).contains(&x)
        };
        painted.iter().filter(is_there).map(|mark| i32::from(mark.at[0])).min()
    }

    #[test]
    fn a_path_that_does_not_fit_loses_its_start() {
        let fits = |shown: &str| shown.chars().count() <= 9;
        assert_eq!(without_start("~/work/compost", None, fits), ("…/compost".into(), 6));
        assert_eq!(without_start("~/compost", None, fits), ("~/compost".into(), 0));
        assert_eq!(without_start("~/work/compost", Some(2), fits), ("…work/compost".into(), 2), "what was found shows");
    }

    #[test]
    fn columns_do_not_move_from_row_to_row() {
        let mut look = Look::new(1.0);
        let entry = |pane, number| Entry {
            pane,
            number,
            name: "nnnnnnnnnnnnnnnnnnnnnnnnnnnnnn".into(),
            title: "title".into(),
            ..Entry::default()
        };
        let session = |name: &str, pane, number| {
            let mut entry = entry(pane, number);
            entry.awake = true;
            Session { key: name.into(), name: name.into(), entries: vec![entry], ..Session::default() }
        };
        let mut rows = Rows::default();
        rows.follow(vec![session("a", 1, 1), session("a-very-long-name-of-a-session-indeed", 2, 7)]);
        rows.sort();
        let (plan, painted) = paint(&rows, &mut look);
        let [left, top] = [look.px(MARGIN + PADDING[0]), look.px(MARGIN + SEARCH)];
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let columns = columns(windows(&plan)[0][2], &look).map(|column| column.map(|side| left + side as i32));
        for [from, to] in columns {
            let first = starts(&painted, top + windows(&plan)[0][1], [from - 1, to]);
            let second = starts(&painted, top + windows(&plan)[1][1], [from - 1, to]);
            assert!(first.is_some(), "nothing from {from} to {to}");
            assert_eq!(first, second, "from {from} to {to}");
        }
        // The number of a long name is at the end of its column, and the name doesn't reach the next one.
        let [[_, end], [next, _], _] = columns;
        let second = top + windows(&plan)[1][1];
        assert!(starts(&painted, second, [end - 16, end + 1]).is_some(), "its number stays");
        assert_eq!(starts(&painted, second, [end + 2, next - 1]), None, "and what's cut stays in its column");
    }

    #[test]
    fn all_the_names_begin_in_one_column() {
        let mut look = Look::new(2.0);
        for beside in [false, true] {
            let mut rows = rows(&[(2, true), (2, false), (3, false)]);
            rows.set_beside(beside);
            rows.toggle_fold();
            let width = look.px(if beside { BESIDE } else { WIDTH });
            for query in ["", "window"] {
                rows.look_for(query);
                let plan = Plan::new(&rows, width, &look);
                let frame = Frame::new([width + 100, 1600], 0, plan.height, beside.then_some(66), beside, &look);
                let painted = marks(&at_rest(&rows, &Field::default()), &plan, &frame, &mut look);
                let names = plan.spots.iter().filter(|spot| match spot.what {
                    What::Name(_) => true,
                    What::Window { group, .. } => !rows.groups()[group].is_line,
                    _ => false,
                });
                let from = frame.area[0] + look.px(PADDING[0] + before_names(beside)) - 1;
                let starts: Vec<_> = names
                    .map(|spot| {
                        let top = frame.list[0] + spot.area[1];
                        let is_there = |mark: &&Mark| {
                            let [x, y] = mark.at.map(i32::from);
                            mark.image.is_some() && x >= from && (top..top + look.px(ROW)).contains(&y)
                        };
                        painted.iter().filter(is_there).map(|mark| i32::from(mark.at[0])).min().unwrap()
                    })
                    .collect();
                assert_eq!(starts.len(), if query.is_empty() { 4 } else { 7 });
                assert!(starts.iter().all(|start| *start == starts[0] && start - from < 6), "{from}: {starts:?}");
                let titles = plan.spots.iter().filter(|spot| spot.what == What::Asleep);
                let titles: Vec<_> = titles.map(|spot| spot.area[1]).collect();
                let [last_awake, first_asleep] = [1, 2].map(|at| windows(&plan)[at][1]);
                assert!(titles.len() == 1 && (last_awake..first_asleep).contains(&titles[0]), "{titles:?}");
            }
        }
    }

    #[test]
    fn what_is_below_is_on_the_grid_of_what_is_on_top() {
        let look = Look::new(1.0);
        let rows = rows(&[(1, true), (3, false), (12, false)]);
        for width in [500, 340] {
            let plan = Plan::new(&rows, width, &look);
            let [_, [named, _], _] = columns(windows(&plan)[0][2], &look);
            let digit = look.digits.width("1");
            let starts: Vec<_> = plan
                .spots
                .iter()
                .filter_map(|spot| match spot.what {
                    What::Window { group, row, starts: true } if rows.groups()[group].is_line => {
                        let before = lead(&rows.groups()[group].rows[row].entry, &look);
                        Some(f64::from(spot.area[0] + before) - digit - f64::from(PADDING[0]))
                    }
                    _ => None,
                })
                .collect();
            assert!(starts.len() > 2, "one of them wraps: {starts:?}");
            // A number of two digits ends where the others do.
            assert!(starts.iter().all(|start| (start - named).abs() <= digit + 1.0), "{named}: {starts:?}");
        }
    }

    #[test]
    fn that_all_sleep_is_said_once_and_a_mark_moves_no_name() {
        let mut look = Look::new(1.0);
        let z = look.signs.mark(State::Asleep, [0, 0]).image.unwrap();
        let list = |first_is_awake| {
            let entry = |pane, number, awake| Entry { pane, number, name: "zsh".into(), awake, ..Entry::default() };
            let session =
                |name: &str, entries| Session { key: name.into(), name: name.into(), entries, ..Session::default() };
            let mut used = entry(4, 2, false);
            used.visited = 9;
            vec![
                session("up", vec![entry(1, 1, first_is_awake), entry(2, 2, true)]),
                session("down", vec![entry(3, 1, false), used, entry(5, 3, false)]),
            ]
        };
        let mut rows = Rows::default();
        rows.follow(list(true));
        rows.sort();
        let mut split = |rows: &Rows| {
            let (plan, painted) = paint(rows, &mut look);
            let (of_z, others): (Vec<_>, Vec<_>) = painted.into_iter().partition(|mark| {
                mark.image.as_ref().is_some_and(|part| Arc::ptr_eq(&part.image, &z.image) && part.from == z.from)
            });
            let others: Vec<_> = others.iter().map(|mark| (mark.at, mark.size)).collect();
            (plan, of_z.iter().map(|mark| mark.at[0]).collect::<Vec<_>>(), others)
        };
        let (_, awake, without) = split(&rows);
        rows.follow(list(false)); // it falls asleep in its place
        let (plan, asleep, with) = split(&rows);
        assert_eq!(awake.len(), 1, "one for all that sleep, over them");
        assert_eq!(asleep, [awake[0]; 2], "and one in the same column for the row that fell asleep");
        assert_eq!(with, without, "nothing moves to make room for it");
        let tops: Vec<_> = windows(&plan).iter().map(|area| area[1]).collect();
        assert_eq!(tops, [6, 32, 96, 96, 96], "a line across between them, and what says that the rest sleeps");
        assert!(plan.spots.iter().any(|spot| spot.what == What::Divider && spot.area[1] == 64));
        let [row, line] = [windows(&plan)[0], windows(&plan)[2]];
        assert_eq!(plan.find(&rows, [row[0] + 2, row[1] + 2]), Some(Item::Window(1)), "a mark is part of its row");
        let side = look.px(PADDING[0]);
        assert_eq!(plan.find(&rows, [side + 40, line[1] + 2]), None, "the name of a session is not to click");
    }

    #[test]
    fn a_window_has_the_mark_that_its_user_has_most_to_do_about() {
        let entry = |sign, rang, printed| Entry { sign, rang, printed, awake: true, ..Entry::default() };
        for (entry, mark) in [
            (entry(Some(Sign::Needs), true, true), Some(State::Needs)),
            (entry(Some(Sign::Ended), true, true), Some(State::Answered)),
            (entry(Some(Sign::Works), true, true), Some(State::Rang)),
            (entry(Some(Sign::Works), false, true), Some(State::Works)),
            (entry(None, false, true), Some(State::Printed)),
            (entry(None, false, false), None),
        ] {
            assert_eq!(mark_of(&entry, false), mark);
        }
    }

    /// A letter of another font has another weight, and sits where that font puts it.
    #[test]
    fn a_sign_is_in_the_middle_of_its_row_and_every_letter_is_of_the_system_font() {
        let mut look = Look::new(2.0);
        let mut rows = rows(&[(3, true), (2, false)]);
        let mut all = vec![];
        let signs = [None, None, Some(Sign::Needs), Some(Sign::Ended), Some(Sign::Works)];
        for (pane, sign) in (1..).zip(signs) {
            let (rang, printed) = (pane == 1, pane == 2);
            let entry = Entry {
                pane,
                number: pane as usize,
                address: format!("a:{pane}"),
                awake: true,
                rang,
                printed,
                sign,
                ..Entry::default()
            };
            all.push(entry);
        }
        all.push(Entry { pane: 6, number: 6, ..Entry::default() });
        rows.follow(vec![Session { key: "0".into(), name: "a".into(), entries: all, ..Session::default() }]);
        rows.sort();
        let plan = Plan::new(&rows, 1000, &look);
        let frame = Frame::new([1100, 900], 0, plan.height, None, false, &look);
        for (typing, is_pinned) in [(true, false), (false, true)] {
            let field = Field { typing, ..Field::default() };
            let shown = Shown { is_lit: typing, is_pinned, ..at_rest(&rows, &field) };
            let painted = marks(&shown, &plan, &frame, &mut look);
            if typing {
                let mut foot: Vec<_> = painted
                    .iter()
                    .filter(|mark| i32::from(mark.at[1]) > frame.list[1])
                    .filter(|mark| mark.image.as_ref().is_some_and(|part| !look.is_corner(&part.image)))
                    .map(|mark| [i32::from(mark.at[0]), i32::from(mark.size[0])])
                    .collect();
                foot.sort_unstable();
                let [[enter, wide], [place, _]] = [foot[0], foot[1]];
                let side = frame.area[0] + look.px(PADDING[0]);
                let off = enter + wide / 2 - (side + look.px(MARK) / 2);
                assert!(off.abs() <= 1, "Enter is {off} pixels off the column of the marks");
                let off = place - (side + look.px(BEFORE_SESSION));
                assert!((0..=3).contains(&off), "the place starts {off} pixels off the names");
                assert!(enter + wide < place, "they touch");
            }
            let height = look.px(ROW);
            let top = frame.list[0] + look.px(PADDING[1]);
            let column = frame.area[0] + look.px(PADDING[0]);
            // A pane that needs its user goes to the top.
            let states = [State::Needs, State::Rang, State::Printed, State::Answered, State::Works, State::Asleep];
            for (row, state) in (0..).zip(states) {
                // The rows on top, the line across, and the heading of what sleeps.
                let line = 5 * height + look.px(BETWEEN) + look.px(HEADING) / 2;
                let middle = top + if row < 5 { row * height + height / 2 } else { line };
                let drawn = painted.iter().find(|mark| {
                    let [x, y] = mark.at.map(i32::from);
                    let is_here = (column..column + look.px(MARK)).contains(&x) && (y - middle).abs() < height / 2;
                    is_here && mark.image.as_ref().is_some_and(|part| !look.is_corner(&part.image))
                });
                let drawn = drawn.unwrap_or_else(|| panic!("no {state:?}"));
                assert_eq!(drawn.color, state.color(), "{state:?}");
                let off = i32::from(drawn.at[1]) + i32::from(drawn.size[1]) / 2 - middle;
                assert!(off.abs() <= 1, "{state:?} is {off} pixels off the middle of its row");
            }
        }
        let system = Labels::new(SMALL_SIZE * 2.0).font_name();
        for (font, glyph) in look.small.glyphs() {
            // On Linux it depends on the desktop which font this is, and which letters it has.
            assert!(font == system || !cfg!(target_os = "macos"), "glyph {glyph} of {font}");
        }
    }

    #[test]
    fn the_list_goes_no_further_than_the_chosen_one_needs() {
        let look = Look::new(1.0);
        let rows = rows(&[(40, true)]);
        let plan = Plan::new(&rows, 500, &look);
        let view = 200;
        let end = 40 * 26 + 12 - view;
        let item = |row: usize| rows.groups()[row].rows[0].item.clone();
        let follow = |row, scroll| plan.follow(&rows, &item(row), scroll, view, &look);
        assert_eq!(follow(2, 0), 0, "it shows already");
        assert_eq!(follow(0, 300), 0, "the first one shows what's above it");
        assert_eq!(follow(39, 0), end, "and the last what's below");
        let scroll = follow(20, 0);
        let [top, bottom] = plan.place(&rows, &item(20)).unwrap();
        assert!(top >= scroll && bottom <= scroll + view);
        assert_eq!(follow(19, scroll), scroll, "one more that shows");
        assert_eq!((plan.limit(-9, view, &look), plan.limit(9999, view, &look)), (0, end));
        assert_eq!(plan.limit(50, 5000, &look), 0, "there's room for all");
    }

    /// The icon that hides the panel is at the end of the search, where the count was, and what is typed and counted
    /// ends before it. Without it nothing moves.
    #[test]
    fn the_search_ends_before_the_icon_that_hides_the_panel() {
        let mut look = Look::new(2.0);
        let mut rows = rows(&[(30, true), (12, false)]);
        rows.set_beside(true);
        rows.look_for("window");
        let plan = Plan::new(&rows, 720, &look);
        let field =
            Field { text: "window, and much more than its field can show of it".into(), all: false, typing: true };
        let mut frame = Frame::new([3000, 2000], 0, plan.height, Some(66), true, &look);
        assert_eq!(frame.pin_area(&look), None, "the title bar has it, or the panel is over the terminal");
        let bare = marks(&at_rest(&rows, &field), &plan, &frame, &mut look);
        frame.pin = true;
        let [left, top, wide, high] = frame.pin_area(&look).unwrap();
        let right = frame.area[0] + frame.area[2];
        assert_eq!([right - left - wide, wide, high], [20, 52, 52], "its drawing ends where the count did");
        assert_eq!(top + high / 2, i32::midpoint(frame.search[0], frame.search[1]), "in the middle of the search");

        let icon = Arc::clone(&look.pin);
        let is_icon = |mark: &Mark| mark.image.as_ref().is_some_and(|part| Arc::ptr_eq(&part.image, &icon));
        // The letters of the search, and how far they go.
        let end = |marks: &[Mark], look: &Look| {
            let is_letter = |mark: &&Mark| {
                let is_in_search = (frame.search[0]..frame.search[1] - 2).contains(&i32::from(mark.at[1]));
                let is_drawn = mark.image.as_ref().is_some_and(|part| !look.is_corner(&part.image));
                is_in_search && is_drawn && !is_icon(mark)
            };
            marks.iter().filter(is_letter).map(|mark| i32::from(mark.at[0]) + i32::from(mark.size[0])).max().unwrap()
        };
        assert!(!bare.iter().any(is_icon));
        assert!(end(&bare, &look) > left, "the count was where the icon is now");

        let worn = marks(&at_rest(&rows, &field), &plan, &frame, &mut look);
        let drawn: Vec<_> = worn.iter().filter(|mark| is_icon(mark)).collect();
        assert_eq!(drawn.len(), 1);
        assert_eq!(drawn[0].at.map(i32::from), [left + 12, top + 12], "with some room around it for a click");
        assert_eq!((drawn[0].size, drawn[0].color), ([28; 2], tint(DIM)));
        assert!(end(&worn, &look) <= left, "what is typed and counted ends before it: {}", end(&worn, &look));

        let lit = marks(&Shown { hover: Some(&Item::Pin), ..at_rest(&rows, &field) }, &plan, &frame, &mut look);
        assert!(lit.len() > worn.len(), "something lights behind it under the mouse");
        assert_eq!(lit.iter().find(|mark| is_icon(mark)).unwrap().color, tint(1.0));

        let said = marks(&Shown { says: Some("Hide the panel"), ..at_rest(&rows, &field) }, &plan, &frame, &mut look);
        assert!(said.len() > worn.len() + 10, "what a click does, and its key");
        assert!(end(&said, &look) <= left, "at its left");
        for mark in &said {
            let (from, to) = (i32::from(mark.at[0]), i32::from(mark.at[0]) + i32::from(mark.size[0]));
            assert!(from >= frame.area[0] - 2 && to <= right + 2, "inside of the panel: {mark:?}");
        }
    }

    #[test]
    fn nothing_is_painted_outside_the_panel_however_small_the_window() {
        let mut look = Look::new(2.0);
        let mut rows = rows(&[(30, true), (12, false)]);
        let field = Field { text: "a search that is longer than its field, by far".into(), all: true, typing: true };
        for size in [[3000, 2000], [1100, 300], [500, 120], [120, 90], [20, 20], [0, 0]] {
            for (fills, scroll) in [(false, 0), (true, 133), (false, 700)] {
                rows.set_beside(fills);
                let width = Frame::new(size, 60, 0, fills.then_some(66), fills, &look).area[2];
                let plan = Plan::new(&rows, width, &look);
                let frame = Frame::new(size, 60, plan.height, fills.then_some(66), fills, &look);
                let [left, top, wide, high] = frame.area;
                assert!(high == 0 || (left >= 0 && top + high <= size[1]), "{size:?}: {:?}", frame.area);
                let place = Some("~/a/folder/whose/path/is/so/long/that/its/start/has/to/go/away/or/more".into());
                let (hover, is_lit, is_pinned) = (rows.cursor(), fills, fills);
                let shown = Shown { hover, is_lit, is_pinned, scroll, place, ..at_rest(&rows, &field) };
                for mark in marks(&shown, &plan, &frame, &mut look) {
                    let [y, tall] = [mark.at[1].into(), i32::from(mark.size[1])];
                    assert!(y >= top && y + tall <= top + high, "{size:?}: {mark:?}");
                    let is_wide_enough = wide > 400; // with less, the keys have no room
                    assert!(!is_wide_enough || i32::from(mark.at[0]) >= left - 2, "{size:?}: {mark:?}");
                }
            }
        }
    }

    /// In the middle between the line above and the border below, whatever the height of the row of tabs beside it.
    #[test]
    fn what_the_foot_says_is_in_the_middle_of_it() {
        for scale in [1.0, 2.0] {
            let mut look = Look::new(scale);
            let rows = rows(&[(1, true)]);
            for cell in [11, 34, 49, 120] {
                let foot = layout::foot(cell, scale);
                let frame = Frame::new([1100, 1600], 0, 0, Some(foot), false, &look);
                let plan = Plan::new(&rows, frame.area[2], &look);
                let field = Field::default();
                let shown = Shown { is_pinned: true, ..at_rest(&rows, &field) };
                let mut marks = vec![];
                foot_marks(&shown, &frame, &mut look, &mut marks);
                assert!(plan.height > 0 && marks.len() > 10);
                // Most letters stand on the line, but some have a tail, and the `+` between two keys hangs above it.
                let mut bottoms: Vec<_> =
                    marks.iter().map(|mark| i32::from(mark.at[1]) + i32::from(mark.size[1])).collect();
                bottoms.sort_unstable();
                let bottom = bottoms[bottoms.len() / 2];
                let top = marks.iter().map(|mark| i32::from(mark.at[1])).min().unwrap();
                let line = border(scale);
                let [over, under] = [frame.foot[0] + line, frame.foot[1] - line];
                let off = (top - over) - (under - bottom);
                assert!(
                    off.abs() <= look.px(2.0),
                    "{cell} at {scale}: {} above and {} below",
                    top - over,
                    under - bottom
                );
            }
        }
    }

    /// Three panes that are awake, each with an agent, and two that sleep.
    fn cards() -> Rows {
        let mut entries = vec![];
        let signs = [Sign::Needs, Sign::Ended, Sign::Works];
        for (number, sign) in (1..).zip(signs) {
            let (words, name) = ("What it says of that, in as many words as it takes".into(), "a-name".into());
            let agent = Some(AGENTS[0]);
            let entry = Entry { pane: number, number: number as usize, name, words, agent, ..Entry::default() };
            entries.push(Entry { sign: Some(sign), since: Some(0), tells: true, awake: true, ..entry });
        }
        entries.extend([4, 5].map(|pane| Entry { pane, number: pane as usize, ..Entry::default() }));
        let mut rows = Rows::default();
        rows.set_beside(true);
        let (name, host) = ("notes · attic".into(), Some("attic".into()));
        rows.follow(vec![Session { key: "0".into(), name, host, entries }]);
        rows.sort();
        rows
    }

    /// On a Mac a ring that turns is always whole, so it would hang over the edge of the list.
    #[test]
    fn a_ring_at_the_edge_of_the_list_is_cut_as_before_and_only_whole_ones_turn() {
        let (mut look, rows, field) = (Look::new(2.0), cards(), Field::default());
        let plan = Plan::new(&rows, 720, &look);
        let frame = Frame::new([1440, 300], 0, plan.height, Some(33), true, &look);
        let whole = [look.signs.side(); 2];
        let (mut turned, mut cut) = (0, 0);
        for scroll in 0..plan.height {
            let painted = marks(&Shown { scroll, ..at_rest(&rows, &field) }, &plan, &frame, &mut look);
            let (mut marks, mut turning) = (painted.clone(), vec![]);
            look.signs.turn_to(Some(0), &mut marks, &[], &mut turning);
            assert_eq!(marks, painted, "the first step looks as at rest, {scroll}");
            turned += turning.iter().filter(|ring| ring.size == whole).count();
            cut += turning.iter().filter(|ring| ring.size != whole).count();
        }
        assert!(turned > 0);
        assert_eq!(cut > 0, !crate::system::TURNS, "{cut}");
    }

    /// In both panels the foot names the pane as its row does: `notes:1 · attic`.
    #[test]
    fn a_window_of_another_machine_has_one_address() {
        let mut look = Look::new(1.0);
        let (name, host) = ("notes · attic".to_owned(), Some("attic".to_owned()));
        let entries = vec![Entry { pane: 1, number: 1, address: "notes:1".into(), ..Entry::default() }];
        for beside in [false, true] {
            let mut rows = Rows::default();
            rows.set_beside(beside);
            rows.follow(vec![Session {
                key: "0".into(),
                name: name.clone(),
                host: host.clone(),
                entries: entries.clone(),
            }]);
            rows.look_for("notes");
            let (group, row) = rows.chosen().unwrap();
            let area = [0, 0, 800, 40];
            let in_row = if beside {
                card::line(group, row, area, false, &mut look)
            } else {
                window_row(group, row, area, false, &mut look)
            };
            // Compared by height, since the width of a letter depends on where it falls. A digit is higher.
            let last = |marks: &[Mark]| marks.last().unwrap().size[1];
            let wanted = look.text.start("attic", [0.0, 200.0], 20, tint(1.0));
            assert_eq!(last(&in_row), last(&wanted), "{beside}");

            assert_eq!(called(group, row), "notes:1 · attic", "in the foot");
        }
    }

    #[test]
    fn each_part_of_a_window_that_is_awake_has_its_own_place() {
        let mut look = Look::new(1.0);
        let mut rows = cards();
        for (now, query) in [(60_000, ""), (100 * 60_000, ""), (60_000, "notes")] {
            rows.look_for(query);
            let foot = Some(33);
            let plan = Plan::new(&rows, 360, &look);
            let frame = Frame::new([1200, 800], 0, plan.height, foot, rows.fold().is_some(), &look);
            let field = Field::default();
            let painted = marks(&Shown { now, ..at_rest(&rows, &field) }, &plan, &frame, &mut look);
            let areas = windows(&plan);
            assert_eq!(areas[..2], [[8, 8, 344, 54], [8, 66, 344, 54]]);
            for [x, y, wide, _] in areas.into_iter().take(3) {
                let (left, top) = (frame.area[0] + x, frame.list[0] + y);
                let of = |[from, to]: [i32; 2], [above, below]: [i32; 2]| {
                    let mut drawn: Vec<_> = painted.iter().filter(|mark| mark.image.is_some()).collect();
                    drawn.retain(|mark| (top + above..top + below).contains(&(i32::from(mark.at[1]))));
                    drawn.retain(|mark| (left + from..left + to).contains(&i32::from(mark.at[0])));
                    drawn.len()
                };
                assert!(of([0, 18], [0, 54]) == 1, "its mark");
                assert!(of([26, 42], [0, 26]) == 1, "its picture, and nothing over it");
                assert!(of([49, 300], [0, 27]) > 10, "where it is");
                assert!(of([wide - 60, wide], [0, 27]) > 1, "the time");
                assert!(
                    of([18, 48], [27, 54]) == 0 && of([49, 58], [27, 54]) > 0,
                    "and what it says is under the name"
                );
                let end = painted.iter().filter(|mark| (top..top + 54).contains(&i32::from(mark.at[1])));
                let end = end.filter(|mark| mark.image.is_some());
                let end = end.map(|mark| i32::from(mark.at[0]) + i32::from(mark.size[0])).max().unwrap();
                assert!((0..12).contains(&(left + wide - end)), "it ends {} before the edge", left + wide - end);
            }
        }
    }

    /// What goes with a window lights up with it, and a line alone.
    #[test]
    fn a_window_has_a_line_for_each_of_its_shells_and_lights_up_with_them() {
        let mut look = Look::new(1.0);
        for (beside, heights) in [(true, [26, 23, 26]), (false, [26, 26, 26])] {
            let mut rows = cards();
            rows.set_beside(beside);
            let mut sessions = rows.sessions().to_vec();
            let shells =
                [7, 8].map(|pane| Entry { pane, title: "what it says".into(), ..sessions[0].entries[0].clone() });
            sessions[0].entries[0] = Entry { pane: 7, ..sessions[0].entries[0].clone() }.with(shells.to_vec());
            rows.follow(sessions);
            rows.sort();
            let plan = Plan::new(&rows, 360, &look);
            let frame = Frame::new([1200, 800], 0, plan.height, None, false, &look);
            let areas = windows(&plan);
            assert_eq!([areas[0][3], areas[1][3], areas[2][3]], heights, "{beside}");
            assert!(areas.windows(2).take(2).all(|two| two[0][1] + two[0][3] == two[1][1]), "all together");
            let field = Field { typing: true, ..Field::default() };
            let is_lit = |mark: &&Mark| mark.color == chosen() && i32::from(mark.at[0]) < frame.area[0] + 300; // and no bar
            let mut lit = |item| {
                rows.point_to(item);
                let painted = marks(&at_rest(&rows, &field), &plan, &frame, &mut look);
                let tops: Vec<_> = painted.iter().filter(|mark| is_lit(mark)).collect();
                let top = tops.iter().map(|mark| i32::from(mark.at[1])).min().unwrap();
                let end = tops.iter().map(|mark| i32::from(mark.at[1]) + i32::from(mark.size[1])).max().unwrap();
                [top - frame.list[0], end - top]
            };
            assert_eq!(lit(Item::Window(7)), [areas[0][1], heights.iter().sum()], "{beside}");
            assert_eq!(lit(Item::Split(8)), [areas[2][1], heights[2]], "{beside}");
        }
    }

    #[test]
    fn the_time_comes_after_a_minute_and_the_name_beside_it_stays_as_it_was() {
        let mut look = Look::new(2.0);
        for name in ["a-name", "a-name-that-is-longer-than-the-room-for-it-in-a-panel-beside-the-terminal"] {
            let mut rows = cards();
            let mut sessions = rows.sessions().to_vec();
            sessions[0].entries.iter_mut().for_each(|entry| entry.name = name.into());
            rows.follow(sessions);
            let yellow = on_panel(3, MARK_STANDS_OUT);
            for (group, color) in rows.groups()[..3].iter().zip([yellow, tint(DIM), tint(DIM)]) {
                let mut at = |minutes: u64| {
                    let (area, now) = ([0, 0, 688, 108], minutes * 60_000);
                    card::row(group, &group.rows[0], area, false, now, &mut look)
                };
                let begun = at(0);
                for minutes in [1, 12, 59] {
                    let (time, others): (Vec<_>, Vec<_>) =
                        at(minutes).into_iter().partition(|mark| !begun.contains(mark));
                    assert_eq!(others, begun, "{name} after {minutes} minutes");
                    let length = if minutes < 10 { 2 } else { 3 };
                    assert!(time.len() == length && time.iter().all(|mark| mark.color == color), "{minutes}: {time:?}");
                }
            }
        }
    }

    #[test]
    fn those_that_sleep_are_said_right_over_the_foot_wherever_the_list_is() {
        let mut look = Look::new(1.0);
        let rows = cards();
        let plan = Plan::new(&rows, 360, &look);
        let frame = Frame::new([1200, 800], 0, plan.height, Some(33), true, &look);
        assert_eq!((frame.fold[1] - frame.fold[0], frame.fold[1]), (36, frame.foot[0]));
        assert_eq!(frame.list[1], frame.fold[0], "and no window is under it");
        let field = Field::default();
        let mut at = |scroll| {
            let painted = marks(&Shown { scroll, ..at_rest(&rows, &field) }, &plan, &frame, &mut look);
            painted.into_iter().filter(|mark| i32::from(mark.at[1]) >= frame.fold[0]).collect::<Vec<_>>()
        };
        let still = at(0);
        assert!(still.len() > 20 && at(100) == still);
    }

    #[test]
    fn the_line_of_those_that_sleep_is_blue_while_it_has_the_window_of_its_user() {
        let mut look = Look::new(1.0);
        let blue = on_panel(4, NAME_STANDS_OUT);
        // The sign of an agent that works is blue too.
        let ring = look.signs.mark(State::Works, [0, 0]).image.unwrap().image;
        for (here, is_open) in [(1, false), (4, false), (4, true)] {
            let mut rows = cards();
            let mut sessions = rows.sessions().to_vec();
            sessions[0].entries.iter_mut().for_each(|entry| entry.here = entry.pane == here);
            rows.follow(sessions);
            if is_open {
                rows.toggle_fold();
            }
            let plan = Plan::new(&rows, 360, &look);
            let frame = Frame::new([1200, 800], 0, plan.height, Some(33), true, &look);
            let painted = marks(&at_rest(&rows, &Field::default()), &plan, &frame, &mut look);
            let (fold, list): (Vec<_>, Vec<_>) = painted
                .iter()
                .filter(|mark| mark.color == blue)
                .filter(|mark| mark.image.as_ref().is_some_and(|part| !Arc::ptr_eq(&part.image, &ring)))
                .partition(|mark| i32::from(mark.at[1]) >= frame.fold[0]);
            assert_eq!([!fold.is_empty(), !list.is_empty()], [here == 4 && !is_open, here == 1 || is_open], "{here}");
        }
    }

    #[test]
    fn a_search_that_finds_nothing_says_so_and_what_can_be_done() {
        let mut look = Look::new(2.0);
        let mut rows = cards();
        rows.look_for("zzz");
        let plan = Plan::new(&rows, 720, &look);
        let [x, y, _, high] = plan.spots.iter().find(|spot| spot.what == What::New).unwrap().area;
        assert_eq!(plan.find(&rows, [x + 5, y + high / 2]), Some(Item::New));
        assert_eq!(plan.find(&rows, [x + 5, y - 5]), None, "what was looked for goes nowhere");
        let frame = Frame::new([2400, 1600], 0, plan.height, Some(66), rows.fold().is_some(), &look);
        assert_eq!(frame.fold[0], frame.fold[1], "what sleeps was looked at too");
        let field = Field { text: "zzz".into(), typing: true, ..Field::default() };
        let painted = marks(&at_rest(&rows, &field), &plan, &frame, &mut look);
        let in_list = painted.iter().filter(|mark| (frame.list[0]..frame.list[1]).contains(&i32::from(mark.at[1])));
        assert!(in_list.count() > 40);
    }

    #[test]
    fn a_mark_is_cut_with_its_picture() {
        let image = Arc::new(disc(5));
        let part = Part { image, from: [0, 2] };
        let mark = Mark { at: [3, 10], size: [4, 8], color: [1, 2, 3], image: Some(part) };
        let cut = clip(mark.clone(), 13..15).unwrap();
        assert_eq!((cut.at, cut.size, cut.image.unwrap().from), ([3, 13], [4, 2], [0, 5]));
        assert_eq!(clip(mark.clone(), 0..10), None);
        assert_eq!(clip(mark.clone(), 0..100), Some(mark));
    }
}
