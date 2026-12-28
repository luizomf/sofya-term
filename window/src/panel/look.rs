//! How the panel looks: where each part of it goes, and what to paint there. As in `row.rs` it's only numbers,
//! all of them in pixels but for the constants.

use std::{ops::Range, sync::Arc};

use sofya_wire::Rgb;

use super::rows::{Entry, Item, Row, Rows};
use crate::{
    font::Image,
    label::{Cut, Labels},
    painter::{Mark, Part},
    row::{disc, rounded, tint, whole},
    settings,
    theme::FOUND,
};

/// In logical pixels: the panel, how far it is from what's around it, its corners, and every line.
pub const WIDTH: f32 = 500.0;
pub const MARGIN: f32 = 8.0;
const RADIUS: f32 = 8.0;
const LINE: f32 = 1.0;

/// The search: its height, its letters, where they start and end, the middle of the glass, and the caret.
const SEARCH: f32 = 44.0;
const SEARCH_SIZE: f32 = 16.0;
const SEARCH_START: f32 = 44.0;
const EDGE: f32 = 16.0;
const GLASS: f32 = 21.0;
const CARET: [f32; 2] = [1.5, 20.0];

/// The list: what's around it, a row, what's between two sessions, the line of one that sleeps, and what's between
/// those that are awake and those that sleep.
const PADDING: [f32; 2] = [8.0, 6.0];
const ROW: f32 = 26.0;
const GAP: f32 = 6.0;
const ROW_ASLEEP: f32 = 22.0;
const BETWEEN: f32 = 14.0;
const SIZE: f32 = 14.0;
const SMALL_SIZE: f32 = 12.0;

/// The column of the marks, which is at the left of what each one is about.
const MARK: f32 = 18.0;

/// The column of the sessions, what's before a name in it and after, and how much of a narrow panel it may take.
const SESSIONS: f32 = 180.0;
const BEFORE_SESSION: f32 = MARK + 2.0;
const AFTER_SESSION: f32 = 10.0;
const MOST: f32 = 0.36;

/// A window: where its number ends, after the mark, what's between it and the name, before a title, and at the end
/// of the row.
const RADIUS_OF_ROW: f32 = 6.0;
const NUMBERS: f32 = MARK + 18.0;
const AFTER_NUMBER: f32 = 8.0;
const BEFORE_TITLE: f32 = 10.0;
const END_OF_ROW: f32 = 6.0;

/// Windows side by side: from a number to its name, and what's before a mark or a number and after a name.
const CLOSE: f32 = 5.0;
const APART: f32 = 9.0;

/// The foot, what's between two keys, and between a key and what it does.
const FOOT: f32 = 32.0;
const KEYS: f32 = 18.0;
const KEY: f32 = 6.0;

/// The scroll bar: how wide it is, how far from the edge, and the shortest that it gets.
const BAR: f32 = 3.0;
const BAR_EDGE: f32 = 2.0;
const SHORTEST: i32 = 24;

/// How much of the text's color there is in each thing.
const PANEL: f32 = 0.08;
const PINNED: f32 = 0.055;
const LINES: f32 = 0.16;
const CHOSEN: f32 = 0.21;
const FAINT: f32 = 0.5;
const DIM: f32 = 0.62;
const TITLE_OF_CHOSEN: f32 = 0.75;

const HINT: &str = "Session, window or folder";
const ASLEEP: &str = "Z";

/// What a screen's panel is drawn with. It's kept after the panel closes, or its letters would take another place
/// among those of the terminal each time.
pub struct Look {
    pub scale: f32,
    search: Labels,
    text: Labels,
    /// Of the sessions' names.
    medium: Labels,
    digits: Labels,
    small: Labels,
    /// For the corners of the panel, of what's inside its edge, and of a row.
    discs: [Arc<Image>; 3],
    glass: Arc<Image>,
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
            discs: [disc(RADIUS), disc(RADIUS - LINE), disc(RADIUS_OF_ROW)],
            glass: Arc::new(glass(scale)),
        }
    }

    fn px(&self, length: f32) -> i32 {
        whole(length * self.scale).into()
    }

    fn far(&self, length: f32) -> f64 {
        f64::from(length * self.scale)
    }
}

/// A part of the list, and where it is from its upper left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Spot {
    what: What,
    area: [i32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// The mark of a group that sleeps, before its name.
    Asleep(usize),
    /// The name of this group.
    Name(usize),
    /// This row of this group. The first of a line has its number in the column of the numbers.
    Window { group: usize, row: usize, starts: bool },
}

/// Where everything in the list is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    spots: Vec<Spot>,
    pub height: i32,
}

/// What the search has.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    /// All of it is selected.
    pub all: bool,
    /// It has the keyboard.
    pub typing: bool,
}

/// All that the panel shows.
pub struct Shown<'a> {
    pub rows: &'a Rows,
    pub field: &'a Field,
    /// The row under the mouse.
    pub hover: Option<&'a Item>,
    /// It's always there, and the terminal beside it.
    pub is_beside: bool,
    pub is_pinned: bool,
    /// How far down the list is.
    pub scroll: i32,
    /// Where Enter goes, if it's not to a window.
    pub place: Option<String>,
}

/// Of the panel, in the window: where it is, and its three parts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Frame {
    pub area: [i32; 4],
    /// From the top to the bottom.
    pub search: [i32; 2],
    pub list: [i32; 2],
    foot: [i32; 2],
}

impl Frame {
    /// In a window of this size whose tabs end at `top`, for a list so high. One that `fills` has all the height.
    pub fn new([width, height]: [i32; 2], top: i32, list: i32, fills: bool, look: &Look) -> Self {
        let margin = look.px(MARGIN);
        let wide = look.px(WIDTH).min(width - 2 * margin).max(0);
        let room = (height - top - 2 * margin).max(0);
        let (search, foot) = (look.px(SEARCH), look.px(FOOT));
        let high = if fills { room } else { room.min(search + foot + list + 2 * look.px(PADDING[1])) };
        let (left, top) = (width - margin - wide, top + margin);
        let search_end = top + search.min(high);
        let foot_start = (top + high - foot).max(search_end);
        Self {
            area: [left, top, wide, high],
            search: [top, search_end],
            list: [search_end, foot_start],
            foot: [foot_start, top + high],
        }
    }

    /// How much of the list shows.
    pub const fn view(&self) -> i32 {
        self.list[1] - self.list[0]
    }

    /// Where the text in the search starts and ends, and the caret's corner and size if it's `at` there.
    fn caret(&self, at: f64, look: &Look) -> [i32; 4] {
        let [width, height] = CARET.map(|length| look.px(length).max(1));
        #[expect(clippy::cast_possible_truncation, reason = "a window has a few thousand pixels")]
        let left = at.round() as i32;
        [left, i32::midpoint(self.search[0], self.search[1]) - height / 2, width, height]
    }

    fn field(&self, count: f64, look: &Look) -> [f64; 2] {
        let [left, _, width, _] = self.area;
        let gap = if count > 0.0 { look.far(EDGE) } else { 0.0 };
        let right = f64::from(left + width) - look.far(EDGE) - count - gap;
        [f64::from(left) + look.far(SEARCH_START), right]
    }

    /// Where whoever types is, for what the system shows beside it.
    pub fn typing(&self, field: &Field, look: &Look) -> [i32; 4] {
        let [left, right] = self.field(0.0, look);
        self.caret((left + look.search.width(&field.text)).min(right), look)
    }
}

impl Plan {
    /// For a panel so wide.
    pub fn new(rows: &Rows, width: i32, look: &Look) -> Self {
        let [side, above] = PADDING.map(|length| look.px(length));
        let right = width - side;
        let names = look.px(SESSIONS).min(whole(f32::from(i16::try_from(width).unwrap_or(i16::MAX)) * MOST).into());
        let windows = side + names;
        let (row_height, line_height) = (look.px(ROW), look.px(ROW_ASLEEP));
        let mut plan = Self { spots: vec![], height: 0 };
        let mut y = above;
        for (group, one) in rows.groups().iter().enumerate() {
            let is_first_line = one.is_line && !rows.groups()[..group].iter().any(|before| before.is_line);
            if group > 0 && (is_first_line || !one.is_line) {
                y += look.px(if is_first_line { BETWEEN } else { GAP });
            }
            let height = if one.is_line { line_height } else { row_height };
            plan.spots.push(Spot { what: What::Name(group), area: [side, y, names, height] });
            let first = y;
            let mut x = windows;
            for (row, Row { entry, .. }) in one.rows.iter().enumerate() {
                let mut starts = true;
                let mut wide = right - windows;
                if one.is_line {
                    let long = |starts| length_in_line(entry, one.asleep, starts, look).min(right - windows);
                    starts = x == windows || x + long(false) > right;
                    if starts && x > windows {
                        (x, y) = (windows, y + height);
                    }
                    wide = long(starts);
                } else if row > 0 {
                    y += height;
                }
                plan.spots.push(Spot { what: What::Window { group, row, starts }, area: [x, y, wide, height] });
                if one.is_line {
                    x += wide;
                }
            }
            if one.asleep {
                let area = [side, first, look.px(MARK), height];
                plan.spots.push(Spot { what: What::Asleep(group), area });
            }
            y += height;
        }
        plan.height = y - above;
        plan
    }

    /// What is here, from the corner of the list.
    pub fn find(&self, rows: &Rows, [x, y]: [i32; 2]) -> Option<Item> {
        let is_there = |spot: &&Spot| {
            let [left, top, width, height] = spot.area;
            (left..left + width).contains(&x) && (top..top + height).contains(&y)
        };
        self.spots.iter().filter(is_there).find_map(|spot| match spot.what {
            What::Asleep(group) => rows.last_used_in(group),
            what => item(rows, what).cloned(),
        })
    }

    /// From where to where this one is.
    fn place(&self, rows: &Rows, wanted: &Item) -> Option<[i32; 2]> {
        let spot = self.spots.iter().find(|spot| item(rows, spot.what) == Some(wanted))?;
        Some([spot.area[1], spot.area[1] + spot.area[3]])
    }

    /// How far down the list has to be for this one to show, being this far down now: no more than it takes. The
    /// first one brings what's above it, and the last one what's below.
    pub fn follow(&self, rows: &Rows, wanted: &Item, scroll: i32, view: i32, look: &Look) -> i32 {
        let Some([top, bottom]) = self.place(rows, wanted) else { return scroll };
        let more = look.px(ROW);
        let scroll = scroll.min(top - more).max(bottom + more - view);
        self.limit(scroll, view, look)
    }

    /// The nearest to this that there is.
    pub fn limit(&self, scroll: i32, view: i32, look: &Look) -> i32 {
        scroll.min(self.whole(look) - view).max(0)
    }

    /// With what's around it.
    fn whole(&self, look: &Look) -> i32 {
        self.height + 2 * look.px(PADDING[1])
    }
}

fn item(rows: &Rows, what: What) -> Option<&Item> {
    let What::Window { group, row, .. } = what else { return None };
    Some(&rows.groups().get(group)?.rows.get(row)?.item)
}

/// How much room a window takes beside others.
fn length_in_line(entry: &Entry, all_asleep: bool, starts: bool, look: &Look) -> i32 {
    let before = if starts {
        look.far(NUMBERS) + look.far(AFTER_NUMBER)
    } else {
        let column = mark_of(entry, all_asleep).map_or(0.0, |_| look.far(MARK));
        look.far(APART) + column + look.digits.width(&entry.digits()) + look.far(CLOSE)
    };
    #[expect(clippy::cast_possible_truncation, reason = "a name has a few hundred letters")]
    let length = (before + look.text.width(&entry.name) + look.far(APART)).ceil() as i32;
    length
}

/// What goes before a window: what happened there since somebody was, or that it sleeps. When all of its session
/// does, that's said once, before the session's name.
const fn mark_of(entry: &Entry, all_asleep: bool) -> Option<&'static str> {
    if entry.rang {
        Some("🔔")
    } else if entry.printed {
        Some("✚")
    } else if !entry.awake && !all_asleep {
        Some(ASLEEP)
    } else {
        None
    }
}

/// In the column of the marks that starts at `left`, halfway down by what's drawn: a sign of another font sits
/// wherever that font likes.
fn write_mark(mark: &str, left: f64, [y, high]: [i32; 2], look: &mut Look) -> Vec<Mark> {
    let color = tint(if mark == ASLEEP { FAINT } else { 1.0 });
    let baseline = look.small.baseline(y, high);
    let mut marks = look.small.center(mark, [left, left + look.far(MARK)], baseline, color);
    for drawn in &mut marks {
        let top = y + (high - i32::from(drawn.size[1])) / 2;
        drawn.at[1] = i16::try_from(top).unwrap_or(drawn.at[1]);
    }
    marks
}

/// What to paint over the terminal.
pub fn marks(shown: &Shown<'_>, plan: &Plan, frame: &Frame, look: &mut Look) -> Vec<Mark> {
    let [left, top, width, height] = frame.area;
    if width == 0 || height == 0 {
        return vec![];
    }
    let line = look.px(LINE).max(1);
    let mut marks = vec![];
    let [outer, inner, _] = look.discs.clone();
    // With the keyboard it has the edge of one that's over the terminal, so that a glance tells who has it.
    if shown.is_beside && !shown.field.typing {
        marks.extend(rounded([left, top], [width, height], &outer, tint(PINNED)));
    } else {
        marks.extend(rounded([left, top], [width, height], &outer, tint(LINES)));
        let within = [(width - 2 * line).max(0), (height - 2 * line).max(0)];
        marks.extend(rounded([left + line, top + line], within, &inner, tint(PANEL)));
    }
    search_marks(shown, frame, look, &mut marks);
    let from = marks.len();
    list_marks(shown, plan, frame, look, &mut marks);
    let list = marks.split_off(from);
    marks.extend(list.into_iter().filter_map(|mark| clip(mark, frame.list[0]..frame.list[1])));
    foot_marks(shown, frame, look, &mut marks);
    // The lines go over what's scrolled under them.
    for (at, shows) in [(frame.search[1] - line, true), (frame.foot[0], frame.foot[1] > frame.foot[0])] {
        marks.extend(shows.then(|| solid([left + line, at], [width - 2 * line, line], tint(LINES))));
    }
    marks.into_iter().filter_map(|mark| clip(mark, top..top + height)).collect()
}

fn search_marks(shown: &Shown<'_>, frame: &Frame, look: &mut Look, marks: &mut Vec<Mark>) {
    let [left, _, width, _] = frame.area;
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
    let right = f64::from(left + width) - look.far(EDGE);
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
}

fn list_marks(shown: &Shown<'_>, plan: &Plan, frame: &Frame, look: &mut Look, marks: &mut Vec<Mark>) {
    let [left, _, width, _] = frame.area;
    let start = frame.list[0] - shown.scroll;
    let cursor = shown.rows.cursor().filter(|_| shown.field.typing);
    for Spot { what, area: [x, y, wide, high] } in &plan.spots {
        let (x, y) = (left + x, start + y);
        if y >= frame.list[1] || y + high <= frame.list[0] {
            continue;
        }
        let area = [x, y, *wide, *high];
        match *what {
            What::Asleep(_) => marks.extend(write_mark(ASLEEP, f64::from(x), [y, *high], look)),
            What::Name(group) => {
                let group = &shown.rows.groups()[group];
                let shines =
                    cursor.is_some_and(|cursor| group.has(cursor)) || group.rows.iter().any(|row| row.entry.awake);
                let color = tint(if shines { 1.0 } else { DIM });
                let room = [f64::from(x) + look.far(BEFORE_SESSION), f64::from(x + wide) - look.far(AFTER_SESSION)];
                let baseline = look.medium.baseline(y, *high);
                marks.extend(look.medium.start_lit(&group.name, room, baseline, [color, found()], &group.lit));
            }
            What::Window { group, row, starts } => {
                let group = &shown.rows.groups()[group];
                let row = &group.rows[row];
                let is_chosen = cursor == Some(&row.item);
                let under = if is_chosen {
                    Some(CHOSEN)
                } else {
                    shown.hover.filter(|hover| **hover == row.item).map(|_| LINES)
                };
                if let Some(under) = under {
                    marks.extend(rounded([x, y], [*wide, *high], &look.discs[2], tint(under)));
                }
                if group.is_line {
                    marks.extend(window_in_line(row, group.asleep, area, starts, is_chosen, look));
                } else {
                    marks.extend(window_row(row, group.asleep, area, is_chosen, look));
                }
            }
        }
    }
    let view = frame.view();
    let whole = plan.whole(look);
    if whole > view && view > 0 {
        let (edge, thick) = (look.px(BAR_EDGE), look.px(BAR));
        let room = view - 2 * edge;
        let long = (room * view / whole).max(SHORTEST).min(room);
        let down = (room - long) * shown.scroll / (whole - view);
        marks.push(solid([left + width - edge - thick, frame.list[0] + edge + down], [thick, long], tint(CHOSEN)));
    }
}

/// The ink of the letters that a search found. On a light background yellow can't be read.
fn found() -> Rgb {
    let colors = &settings::now().theme.colors;
    if colors.is_light() { colors.palette[1] } else { FOUND.background }
}

fn window_row(
    row: &Row,
    all_asleep: bool,
    [x, y, wide, high]: [i32; 4],
    is_chosen: bool,
    look: &mut Look,
) -> Vec<Mark> {
    let Entry { name, title, awake, here, .. } = &row.entry;
    let blue = settings::now().theme.colors.palette[4];
    let (color, dim) = match (is_chosen, here, awake) {
        (true, ..) => (tint(1.0), tint(TITLE_OF_CHOSEN)),
        (_, true, _) => (blue, blue),
        (_, _, true) => (tint(1.0), tint(DIM)),
        _ => (tint(DIM), tint(FAINT)),
    };
    let ink = found();
    let is_folder = matches!(row.item, Item::Folder(_));
    let left = f64::from(x);
    let right = f64::from(x + wide) - look.far(END_OF_ROW);
    let baseline = look.text.baseline(y, high);
    let mut marks = vec![];
    if let Some(mark) = mark_of(&row.entry, all_asleep).filter(|_| !is_folder) {
        marks.extend(write_mark(mark, left, [y, high], look));
    }
    let numbers = left + look.far(NUMBERS);
    if !is_folder {
        marks.extend(write_number(&row.entry.digits(), numbers, baseline, [color, ink], &row.lit.number, look));
    }
    let start = numbers + look.far(AFTER_NUMBER);
    marks.extend(look.text.start_lit(name, [start, right], baseline, [color, ink], &row.lit.name));
    let start = start + look.text.width(name) + look.far(BEFORE_TITLE);
    if !title.is_empty() && start < right {
        marks.extend(look.text.start_lit(title, [start, right], baseline, [dim, ink], &row.lit.title));
    }
    marks
}

/// Its last digit ends at `right`.
fn write_number(
    number: &str,
    right: f64,
    baseline: i16,
    colors: [Rgb; 2],
    lit: &[usize],
    look: &mut Look,
) -> Vec<Mark> {
    let room = [right - look.digits.width(number), right + 1.0];
    look.digits.start_lit(number, room, baseline, colors, lit)
}

fn window_in_line(
    row: &Row,
    all_asleep: bool,
    [x, y, wide, high]: [i32; 4],
    starts: bool,
    is_chosen: bool,
    look: &mut Look,
) -> Vec<Mark> {
    let Entry { name, awake, here, .. } = &row.entry;
    let number = row.entry.digits();
    // One may wake while the panel is open, and stays where it is.
    let [of_number, of_name] = match (is_chosen, here, awake) {
        (true, ..) => [tint(1.0); 2],
        (_, true, _) => [settings::now().theme.colors.palette[4]; 2],
        (_, _, true) => [tint(1.0); 2],
        _ => [DIM, FAINT].map(tint),
    };
    let left = f64::from(x);
    let baseline = look.text.baseline(y, high);
    let mark = mark_of(&row.entry, all_asleep);
    let (column, numbers, gap) = if starts {
        (left, left + look.far(NUMBERS), AFTER_NUMBER)
    } else {
        let column = left + look.far(APART);
        let width = mark.map_or(0.0, |_| look.far(MARK));
        (column, column + width + look.digits.width(&number), CLOSE)
    };
    let mut marks = mark.map_or_else(Vec::new, |mark| write_mark(mark, column, [y, high], look));
    marks.extend(write_number(&number, numbers, baseline, [of_number; 2], &[], look));
    let right = f64::from(x + wide) - look.far(APART);
    // With what the sum of its parts may be rounded by.
    let room = [numbers + look.far(gap), right + 1.0];
    marks.extend(look.text.start(name, room, baseline, of_name));
    marks
}

fn foot_marks(shown: &Shown<'_>, frame: &Frame, look: &mut Look, marks: &mut Vec<Mark>) {
    let [left, _, width, _] = frame.area;
    let [top, bottom] = frame.foot;
    let baseline = look.small.baseline(top, bottom - top);
    let pin = if shown.is_pinned { "close" } else { "pin" };
    let keys = [if shown.field.typing { ("⌘⏎", "new tab") } else { ("⌘P", "search") }, ("⇧⌘S", pin)];
    let mut right = f64::from(left + width) - look.far(EDGE);
    for (key, what) in keys.into_iter().rev() {
        for (text, gap) in [(what, KEY), (key, KEYS)] {
            let start = right - look.small.width(text);
            marks.extend(look.small.start(text, [start, right + 1.0], baseline, tint(DIM)));
            right = start - look.far(gap);
        }
    }
    let place = shown.place.clone().or_else(|| {
        let (group, row) = shown.rows.chosen()?;
        let Entry { number, name, .. } = &row.entry;
        // Nobody would know what `zsh:1` is.
        Some(if *number == 0 { format!("{} · {name}", group.name) } else { format!("{}:{number}", group.name) })
    });
    let Some(place) = place.filter(|_| shown.field.typing) else { return };
    // Enter is in the column of the marks, and where it goes starts with the names.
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
    // Its end says which one it is.
    if look.small.width(&place) > right - start {
        let more = look.small.width("…");
        marks.extend(look.small.start("…", [start, start + more + 1.0], baseline, tint(DIM)));
        room[0] += more;
    }
    marks.extend(look.small.tail(&place, room, baseline, tint(1.0)).0);
}

fn solid(at: [i32; 2], size: [i32; 2], color: Rgb) -> Mark {
    let at = at.map(|at| i16::try_from(at).unwrap_or(if at < 0 { i16::MIN } else { i16::MAX }));
    Mark { at, size: size.map(|length| u16::try_from(length).unwrap_or(0)), color, image: None }
}

/// As much of it as is between these two heights.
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

/// A magnifying glass: a ring and its handle, 15 logical pixels from side to side.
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
        // It goes down as much as it goes right.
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

    use super::*;
    use crate::panel::rows::{Session, Step};

    /// `first` with three windows and more sessions after it, each with as many as it says, awake or not.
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
        assert_eq!(tops, [6, 32, 58, 90], "one row for each of those awake, and a gap between two sessions");
        let found = windows(&plan).into_iter().map(|[x, y, wide, high]| plan.find(&rows, [x + wide / 2, y + high / 2]));
        let items: Vec<_> =
            rows.groups().iter().flat_map(|group| &group.rows).map(|row| Some(row.item.clone())).collect();
        assert_eq!(found.collect::<Vec<_>>(), items, "and a click finds each one");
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

    #[test]
    fn marks_are_at_the_left_and_move_no_name() {
        let mut look = Look::new(1.0);
        let z = look.small.center(ASLEEP, [0.0, 20.0], 20, tint(FAINT))[0].image.clone().unwrap();
        // The panes: 1 and 2 in a session that is awake, 3 to 5 in one that sleeps.
        let list = |second_is_awake| {
            let entry = |pane, number, awake| Entry { pane, number, name: "zsh".into(), awake, ..Entry::default() };
            let session = |name: &str, entries| Session { key: name.into(), name: name.into(), entries };
            let mut rows = Rows::default();
            let mut used = entry(4, 2, false);
            used.visited = 9;
            rows.follow(vec![
                session("up", vec![entry(1, 1, true), entry(2, 2, second_is_awake)]),
                session("down", vec![entry(3, 1, false), used, entry(5, 3, false)]),
            ]);
            rows.sort();
            rows
        };
        let mut paint = |rows: &Rows| {
            let plan = Plan::new(rows, 500, &look);
            let frame = Frame::new([516, 600], 0, plan.height, false, &look);
            let shown = Shown {
                rows,
                field: &Field::default(),
                hover: None,
                is_beside: false,
                is_pinned: false,
                scroll: 0,
                place: None,
            };
            let (marks_of_z, others): (Vec<_>, Vec<_>) =
                marks(&shown, &plan, &frame, &mut look).into_iter().partition(|mark| {
                    mark.image.as_ref().is_some_and(|part| Arc::ptr_eq(&part.image, &z.image) && part.from == z.from)
                });
            let others: Vec<_> = others.iter().map(|mark| (mark.at, mark.size)).collect();
            (plan, marks_of_z.iter().map(|mark| mark.at[0]).collect::<Vec<_>>(), others)
        };
        let (_, awake, without) = paint(&list(true));
        let rows = list(false);
        let (plan, asleep, with) = paint(&rows);
        assert_eq!(awake.len(), 1, "one for the whole session that sleeps");
        let [window, session] = asleep[..] else { panic!("{asleep:?}") };
        assert_eq!(session, awake[0]);
        assert!(window > session, "one before a number, and one before a name");
        assert_eq!(with, without, "nothing moves to make room for it");
        let tops: Vec<_> = windows(&plan).iter().map(|area| area[1]).collect();
        assert_eq!(tops, [6, 32, 72, 72, 72], "no heading, and a gap");
        let [[x, y, ..], line] = [windows(&plan)[1], windows(&plan)[2]];
        assert_eq!(plan.find(&rows, [x + 2, y + 2]), Some(Item::Window(2)), "a mark is part of its row");
        let side = look.px(PADDING[0]);
        assert_eq!(plan.find(&rows, [side + 2, line[1] + 2]), Some(Item::Window(4)), "the last used of them");
        assert_eq!(plan.find(&rows, [side + 40, line[1] + 2]), None, "a name is not to click");
    }

    /// A sign of another font is drawn with another stroke, and where that font likes. Those that the panel writes
    /// are of the system's own font, or here with why not.
    #[test]
    fn every_sign_is_of_the_system_font_or_says_why_not() {
        let why_not = [
            ("🔔", "an emoji, which only the emoji font has"),
            ("✚", "the system's font has no such cross, and a mark is centered by what's drawn"),
        ];
        let mut look = Look::new(2.0);
        let mut rows = rows(&[(3, true), (2, false)]);
        let mut all = vec![];
        for (pane, rang) in [(1, true), (2, false)] {
            let entry = Entry { pane, number: pane as usize, awake: true, rang, printed: !rang, ..Entry::default() };
            all.push(entry);
        }
        all.push(Entry { pane: 3, number: 3, ..Entry::default() });
        rows.follow(vec![Session { key: "0".into(), name: "a".into(), entries: all }]);
        let plan = Plan::new(&rows, 1000, &look);
        let frame = Frame::new([1100, 900], 0, plan.height, false, &look);
        for (typing, is_pinned) in [(true, false), (false, true)] {
            let field = Field { typing, ..Field::default() };
            let shown =
                Shown { rows: &rows, field: &field, hover: None, is_beside: false, is_pinned, scroll: 0, place: None };
            let painted = marks(&shown, &plan, &frame, &mut look);
            if typing {
                let mut foot: Vec<_> = painted
                    .iter()
                    .filter(|mark| i32::from(mark.at[1]) > frame.list[1])
                    // The corners of the panel are pictures too.
                    .filter(|mark| {
                        let is_letter = |part: &Part| !look.discs.iter().any(|disc| Arc::ptr_eq(disc, &part.image));
                        mark.image.as_ref().is_some_and(is_letter)
                    })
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
            let column = frame.area[0] + look.px(PADDING[0]) + look.px(SESSIONS).min(360);
            for (row, sign) in ["🔔", "✚", ASLEEP].into_iter().enumerate() {
                let middle = top + i32::try_from(row).unwrap() * height + height / 2;
                // Not the corners of the row that the cursor is on.
                let is_letter = |part: &Part| !look.discs.iter().any(|disc| Arc::ptr_eq(disc, &part.image));
                let drawn = painted.iter().find(|mark| {
                    let [x, y] = mark.at.map(i32::from);
                    let is_here = (column..column + look.px(MARK)).contains(&x) && (y - middle).abs() < height / 2;
                    is_here && mark.image.as_ref().is_some_and(is_letter)
                });
                let drawn = drawn.unwrap_or_else(|| panic!("no {sign}"));
                let off = i32::from(drawn.at[1]) + i32::from(drawn.size[1]) / 2 - middle;
                assert!(off.abs() <= 1, "{sign} is {off} pixels off the middle of its row");
            }
        }
        let system = Labels::new(SMALL_SIZE * 2.0).font_name();
        let mut excused = HashSet::new();
        for (sign, why) in why_not {
            let mut alone = Labels::new(SMALL_SIZE * 2.0);
            alone.start(sign, [0.0, 100.0], 50, tint(1.0));
            let glyphs: Vec<_> = alone.glyphs().map(|(font, glyph)| (font.to_owned(), glyph)).collect();
            assert!(glyphs.iter().all(|(font, _)| *font != system), "{sign} needs no excuse: {why}");
            excused.extend(glyphs);
        }
        for (font, glyph) in look.small.glyphs() {
            let is_excused = excused.contains(&(font.to_owned(), glyph));
            assert!(font == system || is_excused, "glyph {glyph} of {font}");
        }
    }

    #[test]
    fn the_list_goes_no_further_than_the_chosen_one_needs() {
        let look = Look::new(1.0);
        let rows = rows(&[(40, true)]);
        let plan = Plan::new(&rows, 500, &look);
        let view = 200;
        let end = 40 * 26 + 12 - view;
        let item = |row: usize| rows.groups()[0].rows[row].item.clone();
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

    #[test]
    fn nothing_is_painted_outside_the_panel_however_small_the_window() {
        let mut look = Look::new(2.0);
        let rows = rows(&[(30, true), (12, false)]);
        let field = Field { text: "a search that is longer than its field, by far".into(), all: true, typing: true };
        for size in [[3000, 2000], [1100, 300], [500, 120], [120, 90], [20, 20], [0, 0]] {
            for (fills, scroll) in [(false, 0), (true, 133), (false, 700)] {
                let width = Frame::new(size, 60, 0, fills, &look).area[2];
                let plan = Plan::new(&rows, width, &look);
                let frame = Frame::new(size, 60, plan.height, fills, &look);
                let [left, top, wide, high] = frame.area;
                assert!(high == 0 || (left >= 0 && top + high <= size[1]), "{size:?}: {:?}", frame.area);
                let place = Some("~/a/folder/whose/path/is/so/long/that/its/start/has/to/go/away/or/more".into());
                let shown = Shown {
                    rows: &rows,
                    field: &field,
                    hover: rows.cursor(),
                    is_beside: fills,
                    is_pinned: fills,
                    scroll,
                    place,
                };
                for mark in marks(&shown, &plan, &frame, &mut look) {
                    let [y, tall] = [mark.at[1].into(), i32::from(mark.size[1])];
                    assert!(y >= top && y + tall <= top + high, "{size:?}: {mark:?}");
                    let is_wide_enough = wide > 400; // with less than that the keys have no room
                    assert!(!is_wide_enough || i32::from(mark.at[0]) >= left - 2, "{size:?}: {mark:?}");
                }
            }
        }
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
