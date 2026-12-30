//! What a panel beside the terminal has in the place of the rows of a wide one: a window that is awake with two lines, the
//! second for what goes on there, those that sleep in a line at the bottom, and what to do when a search finds nothing.

use super::{
    ASLEEP, BEFORE_SESSION, DIM, EDGE, FAINT, Frame, HOST_AT_MOST, Look, MARK, MARK_STANDS_OUT, NAME_STANDS_OUT,
    PADDING, Shown, TITLE_OF_CHOSEN, border, chosen, ends, found, halfway, mark_of, on_panel, solid, tint, whole,
    write_end, write_mark, write_text,
};
use crate::{
    calls::Sign,
    font::Image,
    keys::HINTS,
    painter::{Mark, Part},
    panel::{
        ago::ago,
        rows::{Entry, Group, Item, Program, Row},
    },
    row::rounded,
};

/// In logical pixels: how high one is, and what's between two.
pub const HEIGHT: f32 = 54.0;
pub const APART: f32 = 4.0;
/// What's over its first line, and how high each line is.
const ABOVE: f32 = 7.0;
const FIRST: f32 = 21.0;
const SECOND: f32 = 19.0;
/// Where its picture is, and what's left at the end of its lines. Both start after the picture, for the marks and the pictures to
/// have columns of their own.
const LEFT: f32 = 28.0;
const RIGHT: f32 = 8.0;
/// Its picture, and what's after it.
const PICTURE: f32 = 14.0;
const AFTER_PICTURE: f32 = 7.0;
/// What's before the name of a window, and before the time.
const BETWEEN: f32 = 10.0;
/// With less room than this for a name there's none.
const LEAST_NAME: f32 = 24.0;
/// What an answer that nobody has seen is written with: less than a question, and more than the rest.
const ANSWER: f32 = 0.88;

/// The line of those that sleep.
pub const FOLD: f32 = 36.0;
/// Around it, for the light under it.
const IN_FOLD: f32 = 3.0;

/// When a search finds nothing: how high what says so is, where its lines start, and how high what can be done is.
pub const LOST: f32 = 52.0;
const LOST_LINES: [f32; 2] = [4.0, 26.0];
pub const NEW: f32 = 35.0;

/// A window that is awake.
pub fn card(
    group: &Group,
    row: &Row,
    [x, y, wide, high]: [i32; 4],
    is_chosen: bool,
    now: u64,
    look: &mut Look,
) -> Vec<Mark> {
    let entry = &row.entry;
    let blue = on_panel(4, NAME_STANDS_OUT);
    let is_there = entry.awake && !entry.away;
    let colors = match (is_chosen, entry.here, is_there) {
        (true, ..) => [tint(1.0), tint(TITLE_OF_CHOSEN)],
        (_, true, _) => [blue; 2],
        (_, _, true) => [tint(1.0), tint(DIM)],
        _ => [tint(DIM), tint(FAINT)],
    };
    let first = [y + look.px(ABOVE), look.px(FIRST)];
    let mut marks = mark_of(entry, false).map_or_else(Vec::new, |mark| write_mark(mark, f64::from(x), first, look));
    let left = x + look.px(LEFT);
    let picture = &look.pictures[usize::from(entry.runs == Program::Claude)];
    let side = i32::from(picture.size[0]);
    let image = Some(Part { image: picture.clone(), from: [0, 0] });
    let ink = if entry.here && !is_chosen { blue } else { tint(TITLE_OF_CHOSEN) };
    marks.push(Mark { image, ..solid([left, first[0] + (first[1] - side) / 2], [side, side], ink) });

    let mut end = f64::from(x + wide) - look.far(RIGHT);
    let start = f64::from(left + side) + look.far(AFTER_PICTURE);
    let room = [start, end];
    if let Some(since) = entry.since {
        let (time, needs) = (ago(since, now), entry.sign == Some(Sign::Needs));
        let from = end - look.small.width(&time);
        let ink = if needs { on_panel(3, MARK_STANDS_OUT) } else { tint(DIM) };
        marks.extend(look.small.start(&time, [from, end + 1.0], look.small.baseline(first[0], first[1]), ink));
        end = from - look.far(BETWEEN);
    }
    marks.extend(names(group, row, [start, end], first, colors, look));

    let second = [first[0] + first[1], (y + high - first[0] - first[1]).min(look.px(SECOND))];
    let share = match entry.sign {
        Some(Sign::Needs) => 1.0,
        Some(Sign::Ended) => ANSWER,
        _ if is_chosen => TITLE_OF_CHOSEN,
        _ if is_there => DIM,
        _ => FAINT,
    };
    let baseline = look.words.baseline(second[0], second[1]);
    let (text, lit) = says(row);
    let colors = [tint(share), found()];
    let write = if row.lit.folder.is_empty() { write_text } else { write_end };
    marks.extend(write(text, lit, room, baseline, colors, &mut look.words));
    marks
}

/// What the second line has: where a search found it, if the first line doesn't tell, or else what goes on there, or
/// what's known of it.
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

/// `session:number · machine  name`, in one line. Of what doesn't fit the name goes first, then the end of the session's, and
/// the number and the machine stay.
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
    let (session, host) = group.parts();
    let (lit_session, lit_host) = group.lit_parts();
    let digits = if row.entry.number == 0 { String::new() } else { format!(":{}", row.entry.digits()) };
    let width = look.medium.width(&digits);
    let of_host = look.text.width(&host).min((to - from) * HOST_AT_MOST);
    let end = from + look.medium.width(session).min((to - from - width - of_host).max(0.0));
    let mut marks = look.medium.start_lit(session, [from, end + 1.0], baseline, [color, found()], &lit_session);
    let lit: Vec<_> = row.lit.number.iter().map(|place| place + 1).collect(); // after the colon
    let end = if marks.is_empty() { end } else { end.min(ends(&marks)) }; // where it was cut
    marks.extend(look.medium.start_lit(&digits, [end, end + width + 1.0], baseline, [color, found()], &lit));
    let mut end = end + width;
    marks.extend(look.text.start_lit(&host, [end, end + of_host + 1.0], baseline, [dim, found()], &lit_host));
    end += of_host + look.far(BETWEEN);
    if *tells && to - end > look.far(LEAST_NAME) {
        marks.extend(write_text(name, &row.lit.name, [end, to], baseline, [dim, found()], &mut look.text));
    }
    marks
}

/// One that sleeps, or a folder, where a search found it.
pub fn line(group: &Group, row: &Row, [x, y, wide, high]: [i32; 4], is_chosen: bool, look: &mut Look) -> Vec<Mark> {
    let is_folder = matches!(row.item, Item::Folder(_));
    let mut marks = if is_folder { vec![] } else { write_mark(ASLEEP, f64::from(x), [y, high], look) };
    let colors = match (is_chosen, is_folder) {
        (true, _) => [tint(1.0), tint(TITLE_OF_CHOSEN)],
        (_, true) => [tint(1.0), tint(DIM)],
        _ => [tint(DIM), tint(FAINT)],
    };
    let mut room = [f64::from(x) + look.far(LEFT), f64::from(x + wide) - look.far(RIGHT)];
    let (text, lit) = says(row);
    if !lit.is_empty() {
        // Where it was found is at the end, or its user would wonder why it's here.
        let start = (room[1] - look.words.width(text)).max(f64::midpoint(room[0], room[1]));
        let baseline = look.text.baseline(y, high);
        let colors = [colors[1], found()];
        marks.extend(write_end(text, lit, [start, room[1] + 1.0], baseline, colors, &mut look.words));
        room[1] = start - look.far(BETWEEN);
    }
    marks.extend(names(group, row, room, [y, high], colors, look));
    marks
}

/// How many sleep, always at the bottom: a window that wakes doesn't move it.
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
    marks.extend(write_mark(ASLEEP, f64::from(x), box_of, look));
    let several = |count: usize, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
    let text = format!("{} asleep, in {}", several(fold.windows, "window"), several(fold.sessions, "session"));
    let ink = tint(if is_chosen { 1.0 } else { DIM });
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

/// That nothing has the name that was typed, and where that was looked for: a machine that's off may be why.
pub fn lost(shown: &Shown<'_>, [x, y, wide, _]: [i32; 4], look: &mut Look) -> Vec<Mark> {
    let room = [f64::from(x) + look.far(BEFORE_SESSION), f64::from(x + wide) - look.far(RIGHT)];
    let [first, second] = LOST_LINES.map(|line| y + look.px(line));
    let baseline = look.text.baseline(first, look.px(FIRST));
    let mut marks = look.text.start(&format!("Nothing is called “{}”", shown.rows.query()), room, baseline, tint(1.0));
    let baseline = look.words.baseline(second, look.px(SECOND));
    marks.extend(look.words.start(&format!("Looked on {}", shown.looked), room, baseline, tint(DIM)));
    marks
}

/// A session by that name. The key is said here, since Enter alone does nothing.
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
        marks.extend(write_text(folder, &[], [from, room[1]], baseline, [tint(DIM); 2], &mut look.words));
    }
    marks
}

/// What a program is known by, in one color: with colors of their own they would call as loud as a question.
pub fn picture(program: Program, scale: f32) -> Image {
    /// Half of how thick its lines are.
    const THICK: f32 = 0.75;
    let lines: Vec<_> = match program {
        // As the sign that Claude Code has in the title of its window.
        Program::Claude => (0..10_u8)
            .map(|ray| {
                let (sin, cos) = (f32::from(ray) * std::f32::consts::PI / 5.0).sin_cos();
                [1.6, 6.0].map(|far| [cos.mul_add(far, 7.0), sin.mul_add(far, 7.0)])
            })
            .collect(),
        Program::Any => vec![[[2.0, 3.5], [5.5, 7.0]], [[5.5, 7.0], [2.0, 10.5]], [[7.5, 11.0], [12.0, 11.0]]],
    };
    drawn(&lines, THICK, scale)
}

/// Of who works: three dots, in the box of a picture. Those of a font are too small to see at a glance.
pub fn works(scale: f32) -> Image {
    // A line as short as that is a dot.
    drawn(&[2.5, 7.0, 11.5].map(|x| [[x, 7.0], [x + 0.01, 7.0]]), 1.25, scale)
}

/// These lines, with round ends, each `thick` to either side.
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

/// How far a point is from a line between two others.
fn from_line([x, y]: [f32; 2], [from, to]: [[f32; 2]; 2]) -> f32 {
    let [across, down] = [to[0] - from[0], to[1] - from[1]];
    let along = (x - from[0]).mul_add(across, (y - from[1]) * down) / across.mul_add(across, down * down);
    let along = along.clamp(0.0, 1.0);
    (x - along.mul_add(across, from[0])).hypot(y - along.mul_add(down, from[1]))
}
