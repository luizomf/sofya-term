//! The parts that only the panel beside the terminal has: a pane that is awake in two lines, the second for what goes
//! on there, the line at the bottom that says how many sleep, and what shows when a search finds nothing.

use std::sync::Arc;

use sofya_panes::agents::{AGENTS, Agent};

use super::{
    BEFORE_SESSION, DIM, EDGE, FAINT, Frame, Look, MARK, MARK_STANDS_OUT, NAME_STANDS_OUT, OVER, PADDING, Shown,
    TITLE_OF_CHOSEN, border, chosen, halfway, mark_of, on_panel, solid, strike, tint, whole, write_address, write_end,
    write_mark, write_text,
};
use crate::{
    calls::Sign,
    font::Image,
    keys::HINTS,
    painter::{Mark, Part},
    panel::{
        ago::ago,
        rows::{Entry, Group, Item, Row},
    },
    row::rounded,
    signs::{State, from_line},
};

/// In logical pixels: the height of a card, and the space between two.
pub const HEIGHT: f32 = 54.0;
pub const APART: f32 = 4.0;
/// The space above the first line, and the height of each line.
const ABOVE: f32 = 7.0;
const FIRST: f32 = 21.0;
const SECOND: f32 = 19.0;
/// Of a window with several shells: the space above its first line, the height of the line of each shell, and the space
/// below the last.
const ABOVE_SPLITS: f32 = 5.0;
const SPLIT: f32 = 23.0;
const BELOW_SPLITS: f32 = 3.0;
/// Where the picture starts, and the space at the end of the lines. The marks are to the left of the pictures, in a
/// column of their own.
const LEFT: f32 = 28.0;
const RIGHT: f32 = 8.0;
/// The size of the picture, and the space after it.
const PICTURE: f32 = 14.0;
const AFTER_PICTURE: f32 = 7.0;
/// A pane that sleeps has no picture, but its name begins where the others do.
pub const BEFORE_NAMES: f32 = LEFT + PICTURE + AFTER_PICTURE;
/// The space before the name of a pane, and before the time.
const BETWEEN: f32 = 10.0;
/// The room for the time, taken from the start. Otherwise the name would get shorter when the first minute is over.
const ROOM_FOR_TIME: &str = "00m";
/// With less room than this, the name of the pane isn't shown.
const LEAST_NAME: f32 = 24.0;
/// How strong the text of an answer is that nobody has seen: less than a question, and more than the rest.
const ANSWER: f32 = 0.88;

/// The line that says how many panes sleep.
pub const FOLD: f32 = 36.0;
/// The space around it, inside of its background.
const IN_FOLD: f32 = 3.0;

/// When a search finds nothing: the height of the message, where its lines start, and the height of the offer below it.
pub const LOST: f32 = 52.0;
const LOST_LINES: [f32; 2] = [4.0, 26.0];
pub const NEW: f32 = 35.0;

/// The height of this row of a card.
pub fn height(group: &Group, row: usize, look: &Look) -> i32 {
    let last = group.rows.len() - 1;
    let below = if row == last { look.px(BELOW_SPLITS) } else { 0 };
    match (row, last) {
        (0, 0) if !group.rows[0].entry.is_split() => look.px(HEIGHT),
        (0, _) => look.px(ABOVE_SPLITS) + look.px(FIRST) + below,
        _ => look.px(SPLIT) + below,
    }
}

/// What a row of a card shows: all there is of a window with one shell, or a line of one with several.
pub fn row(group: &Group, row: &Row, area: [i32; 4], is_chosen: bool, now: u64, look: &mut Look) -> Vec<Mark> {
    match row.item {
        Item::Split(_) => split(row, area, is_chosen, now, look),
        _ if row.entry.is_split() => window(group, row, area, is_chosen, look),
        _ => card(group, row, area, is_chosen, now, look),
    }
}

/// The first line of a window with several shells. What goes on is in the lines of those.
fn window(group: &Group, row: &Row, [x, y, wide, _]: [i32; 4], is_chosen: bool, look: &mut Look) -> Vec<Mark> {
    let first = [y + look.px(ABOVE_SPLITS), look.px(FIRST)];
    let room = [f64::from(x) + look.far(LEFT), f64::from(x + wide) - look.far(RIGHT)];
    let named = names(group, row, room, first, colors(&row.entry, is_chosen), look);
    let mut marks: Vec<_> = strike(&named, first, look).filter(|_| row.entry.ended).into_iter().collect();
    marks.extend(named);
    marks
}

/// The line of one of its shells: the mark, the picture, what goes on there and since when.
fn split(row: &Row, [x, y, wide, _]: [i32; 4], is_chosen: bool, now: u64, look: &mut Look) -> Vec<Mark> {
    let entry = &row.entry;
    let line = [y, look.px(SPLIT)];
    let mark = mark_of(entry, false).filter(|_| !entry.ended);
    let mut marks = mark.map_or_else(Vec::new, |mark| write_mark(mark, f64::from(x), line, look));
    let ink = tint(strength(entry, is_chosen));
    let (picture, start) = draw_picture(entry, x, line, if entry.ended { ink } else { tint(DIM) }, look);
    marks.push(picture);
    let (time, end) = write_time(entry, f64::from(x + wide) - look.far(RIGHT), line, now, look);
    marks.extend(time);
    let baseline = look.words.baseline(line[0], line[1]);
    let (text, lit) = says(row);
    // A shell says nothing, and then this is what runs there.
    let what_runs = [&entry.name, &entry.folder].into_iter().filter(|part| !part.is_empty());
    let what_runs = what_runs.map(String::as_str).collect::<Vec<_>>().join(" · ");
    let is_quiet = lit.is_empty() && entry.words.is_empty() && entry.title.is_empty();
    let text = if is_quiet { what_runs.as_str() } else { text };
    let write = if row.lit.folder.is_empty() { write_text } else { write_end };
    let said = write(text, lit, [start, end], baseline, ink, &mut look.words);
    marks.extend(strike(&said, line, look).filter(|_| entry.ended));
    marks.extend(said);
    marks
}

/// Of the first line of a card: the address, and the rest.
fn colors(entry: &Entry, is_chosen: bool) -> [[u8; 3]; 2] {
    match (is_chosen, entry.here, entry.awake && !entry.away) {
        _ if entry.ended => [tint(OVER); 2],
        (true, ..) => [tint(1.0), tint(TITLE_OF_CHOSEN)],
        (_, true, _) => [on_panel(4, NAME_STANDS_OUT); 2],
        (_, _, true) => [tint(1.0), tint(DIM)],
        _ => [tint(DIM), tint(FAINT)],
    }
}

/// How strong the text is that says what goes on there.
const fn strength(entry: &Entry, is_chosen: bool) -> f32 {
    match entry.sign {
        _ if entry.ended => OVER,
        Some(Sign::Needs) => 1.0,
        Some(Sign::Ended) => ANSWER,
        _ if is_chosen => TITLE_OF_CHOSEN,
        _ if entry.awake && !entry.away => DIM,
        _ => FAINT,
    }
}

/// The picture of what runs there, and where the text after it starts.
fn draw_picture(entry: &Entry, x: i32, [y, high]: [i32; 2], ink: [u8; 3], look: &Look) -> (Mark, f64) {
    let left = x + look.px(LEFT);
    let picture = look.pictures.of(entry.agent);
    let side = i32::from(picture.size[0]);
    let image = Some(Part { image: picture.clone(), from: [0, 0] });
    let mark = Mark { image, ..solid([left, y + (high - side) / 2], [side, side], ink) };
    (mark, f64::from(left + side) + look.far(AFTER_PICTURE))
}

/// Since when it is so, at the end of a line, and where the room before that ends.
fn write_time(entry: &Entry, end: f64, [y, high]: [i32; 2], now: u64, look: &mut Look) -> (Vec<Mark>, f64) {
    let Some(since) = entry.since.filter(|_| !entry.ended) else { return (vec![], end) };
    let (time, needs) = (ago(since, now), entry.sign == Some(Sign::Needs));
    let from = end - look.small.width(&time);
    let ink = if needs { on_panel(3, MARK_STANDS_OUT) } else { tint(DIM) };
    let marks = look.small.start(&time, [from, end + 1.0], look.small.baseline(y, high), ink);
    (marks, from.min(end - look.small.width(ROOM_FOR_TIME)) - look.far(BETWEEN))
}

fn card(
    group: &Group,
    row: &Row,
    [x, y, wide, high]: [i32; 4],
    is_chosen: bool,
    now: u64,
    look: &mut Look,
) -> Vec<Mark> {
    let entry = &row.entry;
    let first = [y + look.px(ABOVE), look.px(FIRST)];
    let mark = mark_of(entry, false).filter(|_| !entry.ended);
    let mut marks = mark.map_or_else(Vec::new, |mark| write_mark(mark, f64::from(x), first, look));
    let ink = match (entry.ended, entry.here && !is_chosen) {
        (true, _) => tint(OVER),
        (_, true) => on_panel(4, NAME_STANDS_OUT),
        _ => tint(TITLE_OF_CHOSEN),
    };
    let (picture, start) = draw_picture(entry, x, first, ink, look);
    marks.push(picture);
    let right = f64::from(x + wide) - look.far(RIGHT);
    let room = [start, right];
    let (time, end) = write_time(entry, right, first, now, look);
    marks.extend(time);
    let named = names(group, row, [start, end], first, colors(entry, is_chosen), look);
    marks.extend(strike(&named, first, look).filter(|_| entry.ended));
    marks.extend(named);

    let second = [first[0] + first[1], (y + high - first[0] - first[1]).min(look.px(SECOND))];
    let share = strength(entry, is_chosen);
    let baseline = look.words.baseline(second[0], second[1]);
    let (text, lit) = says(row);
    let write = if row.lit.folder.is_empty() { write_text } else { write_end };
    marks.extend(write(text, lit, room, baseline, tint(share), &mut look.words));
    marks
}

/// The second line: where a search found the pane, if the first line doesn't show that, or else what goes on there.
fn says(row: &Row) -> (&str, &[usize]) {
    let Row { entry: Entry { number, name, title, folder, path, words, .. }, lit, .. } = row;
    if !lit.folder.is_empty() {
        (folder, &lit.folder)
    } else if !lit.title.is_empty() {
        (title, &lit.title)
    } else if *number == 0 && !lit.name.is_empty() {
        (name, &lit.name)
    } else {
        let known = [words, title].into_iter().find(|text| !text.is_empty());
        (known.unwrap_or(path), &[])
    }
}

/// `session:number · machine ¶ name`, in one line. If it doesn't fit, the name is dropped first.
fn names(
    group: &Group,
    row: &Row,
    [from, to]: [f64; 2],
    [y, high]: [i32; 2],
    [color, dim]: [[u8; 3]; 2],
    look: &mut Look,
) -> Vec<Mark> {
    let Entry { name, tells, .. } = &row.entry;
    let baseline = look.text.baseline(y, high);
    if matches!(row.item, Item::Split(_)) {
        return write_text(name, &row.lit.name, [from, to], baseline, color, &mut look.text);
    }
    let (mut marks, end) = write_address(group, row, [from, to], baseline, [color, dim], look);
    let end = end + look.far(BETWEEN);
    if *tells && to - end > look.far(LEAST_NAME) {
        marks.extend(write_text(name, &row.lit.name, [end, to], baseline, dim, &mut look.text));
    }
    marks
}

/// A pane that sleeps or a folder, as a search shows it.
pub fn line(group: &Group, row: &Row, [x, y, wide, high]: [i32; 4], is_chosen: bool, look: &mut Look) -> Vec<Mark> {
    let is_folder = matches!(row.item, Item::Folder(_));
    let has_mark = !is_folder && !row.entry.ended && !row.entry.is_split();
    let mark = mark_of(&row.entry, group.is_below).filter(|_| has_mark);
    let mut marks = mark.map_or_else(Vec::new, |mark| write_mark(mark, f64::from(x), [y, high], look));
    let colors = match (is_chosen, is_folder) {
        _ if row.entry.ended => [tint(OVER); 2],
        (true, _) => [tint(1.0), tint(TITLE_OF_CHOSEN)],
        (_, true) => [tint(1.0), tint(DIM)],
        _ => [tint(DIM), tint(FAINT)],
    };
    let mut room = [f64::from(x) + look.far(BEFORE_NAMES), f64::from(x + wide) - look.far(RIGHT)];
    let (text, lit) = says(row);
    if !lit.is_empty() {
        // Where it was found is at the end, or its user would wonder why it's in the list.
        let start = (room[1] - look.words.width(text)).max(f64::midpoint(room[0], room[1]));
        let baseline = look.text.baseline(y, high);
        marks.extend(write_end(text, lit, [start, room[1] + 1.0], baseline, colors[1], &mut look.words));
        room[1] = start - look.far(BETWEEN);
    }
    let named = names(group, row, room, [y, high], colors, look);
    marks.extend(strike(&named, [y, high], look).filter(|_| row.entry.ended));
    marks.extend(named);
    marks
}

/// The line that says how many panes sleep. It's always at the bottom, so that a pane that wakes doesn't move it.
pub fn fold(shown: &Shown<'_>, frame: &Frame, look: &mut Look) -> Vec<Mark> {
    let Some(fold) = shown.rows.fold() else { return vec![] };
    let [left, _, width, _] = frame.area;
    let [top, bottom] = frame.fold;
    let (side, line) = (look.px(PADDING[0]), border(look.scale));
    let (x, wide) = (left + side, width - 2 * side);
    let mut marks = vec![];
    let is_chosen = shown.field.typing && shown.rows.cursor() == Some(&Item::Fold);
    let is_under = shown.hover == Some(&Item::Fold);
    if let Some(under) = if is_chosen { Some(chosen()) } else { is_under.then(|| shown.lines()) } {
        let gap = look.px(IN_FOLD);
        marks.extend(rounded([x, top + line + gap], [wide, bottom - top - line - 2 * gap], &look.discs[1], under));
    }
    marks.push(solid([x, top], [wide, line], shown.lines()));
    let box_of = [top + line, bottom - top - line];
    marks.extend(write_mark(State::Asleep, f64::from(x), box_of, look));
    let several = |count: usize, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
    let text = format!("{} asleep, in {}", several(fold.windows, "window"), several(fold.sessions, "session"));
    // While the line is closed, nothing else tells that the user is in one of these.
    let ink = match (is_chosen, fold.has_here && !fold.is_open) {
        (true, _) => tint(1.0),
        (_, true) => on_panel(4, NAME_STANDS_OUT),
        _ => tint(DIM),
    };
    let baseline = look.words.baseline(box_of[0], box_of[1]);
    let end = f64::from(left + width) - look.far(EDGE);
    let arrow = if fold.is_open { "⌄" } else { "›" };
    let start = end - look.words.width(arrow);
    let mut arrow = look.words.start(arrow, [start, end + 1.0], baseline, ink);
    halfway(&mut arrow, box_of);
    marks.extend(arrow);
    let room = [f64::from(x) + look.far(BEFORE_SESSION), start - look.far(BETWEEN)];
    marks.extend(look.words.start(&text, room, baseline, ink));
    marks
}

/// Says that the search found nothing, and on which machines: one that is off may be why.
pub fn lost(shown: &Shown<'_>, [x, y, wide, _]: [i32; 4], look: &mut Look) -> Vec<Mark> {
    let room = [f64::from(x) + look.far(BEFORE_SESSION), f64::from(x + wide) - look.far(RIGHT)];
    let [first, second] = LOST_LINES.map(|line| y + look.px(line));
    let baseline = look.text.baseline(first, look.px(FIRST));
    let mut marks = look.text.start(&format!("Nothing is called “{}”", shown.rows.query()), room, baseline, tint(1.0));
    let baseline = look.words.baseline(second, look.px(SECOND));
    marks.extend(look.words.start(&format!("Looked on {}", shown.looked), room, baseline, tint(DIM)));
    marks
}

/// Offers a session with that name. It shows the key, since Enter alone does nothing here.
pub fn new(shown: &Shown<'_>, [x, y, wide, high]: [i32; 4], look: &mut Look) -> Vec<Mark> {
    let mut marks = vec![];
    if shown.hover == Some(&Item::New) {
        marks.extend(rounded([x, y], [wide, high], &look.discs[1], shown.lines()));
    }
    let left = f64::from(x);
    let baseline = look.text.baseline(y, high);
    marks.extend(look.text.center("+", [left, left + look.far(MARK)], baseline, tint(1.0)));
    let end = f64::from(x + wide) - look.far(RIGHT);
    let start = end - look.small.width(HINTS[0]);
    marks.extend(look.small.start(HINTS[0], [start, end + 1.0], baseline, tint(DIM)));
    let text = format!("New session “{}”", shown.rows.query());
    let room = [left + look.far(BEFORE_SESSION), start - look.far(BETWEEN)];
    marks.extend(look.text.start(&text, room, baseline, tint(1.0)));
    let from = room[0] + look.text.width(&text) + look.far(BETWEEN);
    let folder = shown.rows.here().map_or("", |here| here.path.as_str());
    if room[1] - from > look.far(LEAST_NAME) {
        marks.extend(write_text(folder, &[], [from, room[1]], baseline, tint(DIM), &mut look.words));
    }
    marks
}

/// The picture of each agent, and that of any other program, in one color. With their own colors, pictures would stand
/// out as much as a question.
pub struct Pictures {
    agents: [(&'static Agent, Arc<Image>); AGENTS.len()],
    any: Arc<Image>,
}

impl Pictures {
    pub fn new(scale: f32) -> Self {
        const THICK: f32 = 0.75;
        let drawn = |lines: &[_]| Arc::new(drawn(lines, THICK, scale));
        Self {
            agents: AGENTS.map(|agent| (agent, drawn(&(agent.sign)()))),
            any: drawn(&[[[2.0, 3.5], [5.5, 7.0]], [[5.5, 7.0], [2.0, 10.5]], [[7.5, 11.0], [12.0, 11.0]]]),
        }
    }

    fn of(&self, agent: Option<&Agent>) -> &Arc<Image> {
        self.agents.iter().find(|(one, _)| Some(*one) == agent).map_or(&self.any, |(_, picture)| picture)
    }
}

/// Draws these lines with round ends, `thick` to each side.
fn drawn(lines: &[[[f32; 2]; 2]], thick: f32, scale: f32) -> Image {
    let side = whole(PICTURE * scale).unsigned_abs();
    let ink = |x: u16, y: u16| {
        let at = [x, y].map(|at| (f32::from(at) + 0.5) / scale);
        let far = lines.iter().map(|line| from_line(at, *line)).fold(f32::INFINITY, f32::min) - thick;
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "it's clamped")]
        let ink = (far.mul_add(-scale, 0.5).clamp(0.0, 1.0) * 255.0).round() as u8;
        ink
    };
    let pixels = (0..side).flat_map(|y| (0..side).map(move |x| [x, y])).map(|[x, y]| ink(x, y)).collect();
    Image { offset: [0, 0], size: [side, side], colored: false, pixels }
}
