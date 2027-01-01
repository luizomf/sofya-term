//! The commands that change how the shells of a window show together, with the names and the options of tmux.

use std::{
    ffi::OsString,
    io::{self, IsTerminal as _},
};

use sofya_panes::{List, Pane, Shape, Side, Spot, Window as Tiles, Windows};

use super::{Done, Failure, New, SIZE, check_read, format, is_person, pane, parse, parse_alone, print, window};
use crate::options::Given;

/// The least columns and rows that a shell can be used with. A window of the app shows no less.
const LEAST: [f64; 2] = [10.0, 2.0];

/// Opens a shell beside another, in the same window. As with `new-window`, the keyboard goes there only if a person
/// typed this.
pub fn split_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("split-window", arguments, "hvbfdP", "tceFlp")?;
    let new = New::read(&given)?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let (spot, size) = spot(list, &windows, &given, None)?;
    begin_again(list)?;
    let pane = list.split(spot, |_| new.pane(size))??;
    new.begin(list, &given, &pane)
}

/// Takes a shell to a place beside another of its session, from wherever it is.
pub fn join_pane(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("join-pane", arguments, "hvbfd", "stlp")?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let joins = pane(list, &windows, &given, 's')?;
    check_read(joins)?;
    let (spot, _) = spot(list, &windows, &given, Some(joins.number))?;
    begin_again(list)?;
    list.join(joins.number, spot)??;
    let (comes, other) = (goes_there(&given), windows.of_pane(spot.of));
    if !comes && other.is_some_and(|other| other.session() != joins.session) {
        list.keep(joins)?; // no user of that session asked for it, so it doesn't end with a tab there
    }
    Ok(comes.then_some(joins.number))
}

/// If the file that says which windows are split makes no sense, a person begins another one with their split. A script
/// doesn't: a later version may have left it, and nobody would know where their windows went.
fn begin_again(list: &List) -> io::Result<()> {
    if io::stdin().is_terminal() { list.set_splits_aside() } else { Ok(()) }
}

/// Makes a shell a window of its own, the last of its session.
pub fn break_pane(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("break-pane", arguments, "dP", "snF")?;
    let format = format(&given)?;
    let name = given.text('n').map_err(Failure::Usage)?;
    let (panes, splits) = list.read_windows()?;
    let broken = pane(list, &Windows::of(&panes, &splits), &given, 's')?;
    list.break_off(broken.number)??;
    if let Some(name) = name {
        list.name_window(broken.number, name)?;
    }
    if given.has('P') {
        print(list, broken, format.as_ref())?;
    }
    Ok(goes_there(&given).then_some(broken.number))
}

/// Moves a line beside a shell, by columns and rows or to a size. tmux moves the one after it, or the one before the
/// last.
pub fn resize_pane(list: &List, arguments: &[OsString]) -> Done {
    let given = parse("resize-pane", arguments, "LRUDZ", "txy")?;
    if given.has('Z') {
        return Err(Failure::Usage("only a person gives one shell all the room, with Control B z".into()));
    }
    let by = match given.rest.as_slice() {
        [] => 1.0,
        [by] => by.to_str().and_then(|by| by.parse::<u16>().ok()).map(f64::from).ok_or_else(|| {
            Failure::Usage(format!("resize-pane takes a number of columns or rows, and not {}", by.display()))
        })?,
        _ => return Err(Failure::Usage("resize-pane takes one number".into())),
    };
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let pane = pane(list, &windows, &given, 't')?;
    let window = windows.of_pane(pane.number).ok_or_else(|| format!("%{} has just ended", pane.number))?;
    let sides = [('L', -by, false), ('R', by, false), ('U', -by, true), ('D', by, true)];
    let steps = sides.into_iter().filter(|(side, ..)| given.has(*side));
    let mut all: Vec<_> = steps.map(|(_, by, down)| (down, Change::By(by))).collect();
    for (option, down) in [('x', false), ('y', true)] {
        if let Some(size) = given.text(option).map_err(Failure::Usage)? {
            all.push((down, Change::To(Size::read(size)?)));
        }
    }
    if all.is_empty() {
        return Err(Failure::Usage("resize-pane wants a side, as in -L 5, or a size, as in -x 80 or -x 30%".into()));
    }
    for (down, how) in all {
        let axis = usize::from(down);
        let line = window.shape.line_of(pane.number, down);
        let line = line.ok_or_else(|| {
            format!(
                "nothing is {} %{}, so it has all of that",
                if down { "above or below" } else { "beside" },
                pane.number
            )
        })?;
        let whole = whole(window, pane)[axis];
        let room = whole * line.room;
        let share = match how {
            Change::By(cells) => line.share + cells / room,
            Change::To(size) => {
                let own = window.shape.places().into_iter().find(|(one, _)| *one == pane.number);
                let now = whole * own.map_or(1.0, |(_, place)| place[axis].1);
                // All that is at its side of the line grows as much as it does.
                let part = if line.is_after { line.share } else { 1.0 - line.share } * size.of(whole) / now;
                if line.is_after { part } else { 1.0 - part }
            }
        };
        let least = (LEAST[axis] / room).min(0.5);
        let [one, other] = line.between;
        list.share(one, other, share.clamp(least, 1.0 - least))??;
    }
    Ok(None)
}

/// What becomes of a line, in columns or rows.
enum Change {
    By(f64),
    To(Size),
}

/// Gives the keyboard to another shell of a window. Only for a person: no other command needs somebody to be there.
pub fn select_pane(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_alone("select-pane", arguments, "LRUD", "t")?;
    if !io::stdin().is_terminal() {
        let why = "this moves the keyboard of a person, and nobody typed it: -t alone is enough for any other command";
        return Err(why.to_owned().into());
    }
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let from = pane(list, &windows, &given, 't')?;
    let sides = [('L', Side::Left), ('R', Side::Right), ('U', Side::Up), ('D', Side::Down)];
    let Some((_, side)) = sides.into_iter().find(|(option, _)| given.has(*option)) else {
        return Ok(Some(from.number));
    };
    let window = windows.of_pane(from.number).ok_or_else(|| format!("%{} has just ended", from.number))?;
    let there = window.shape.toward(from.number, side);
    // To the one where its user was last.
    let next = window.panes().filter(|pane| there.contains(&pane.number)).max_by_key(|pane| pane.visited);
    Ok(next.map(|pane| pane.number)) // at the edge it stays
}

/// Whether the keyboard goes along: to where a person moved something, unless they said no.
fn goes_there(given: &Given) -> bool {
    !given.has('d') && is_person()
}

/// Where the options put a shell, and the size that it has there. Of a split window that is named as a whole, it goes
/// beside the one that was used last. `joins` is a shell that is here already.
fn spot(list: &List, windows: &Windows<'_>, given: &Given, joins: Option<u32>) -> Result<(Spot, [u16; 2]), Failure> {
    let found = window(list, windows, given, 't')?;
    let beside = found.pane.unwrap_or_else(|| found.window.current());
    check_read(beside)?;
    let (is_across, is_before, is_whole) = (given.has('h'), given.has('b'), given.has('f'));
    if is_across && given.has('v') {
        return Err(Failure::Usage("-h is at its side, and -v below it: only one of them".into()));
    }
    let side = match (is_across, is_before) {
        (true, false) => Side::Right,
        (true, true) => Side::Left,
        (false, false) => Side::Down,
        (false, true) => Side::Up,
    };
    let axis = usize::from(!is_across);
    let window = whole(found.window, beside);
    // One that leaves the same window gives its room to those that stay, before it takes some of it again.
    let stays = joins.filter(|joins| found.window.shape.has(*joins));
    let stays = stays.and_then(|joins| found.window.shape.clone().with_only(&mut |one| one != joins));
    let of = match stays {
        _ if is_whole => window,
        None => size(found.window, beside),
        Some(shape) => part(&shape, beside.number, window),
    };
    let percent = given.text('p').map_err(Failure::Usage)?.map(|percent| format!("{percent}%"));
    let wanted = given.text('l').map_err(Failure::Usage)?.or(percent.as_deref());
    let share = match wanted {
        Some(wanted) => Size::read(wanted)?.of(of[axis]) / of[axis],
        None => 0.5,
    };
    let is_small = of[axis] * share.min(1.0 - share) < LEAST[axis];
    if is_small || !(0.0..1.0).contains(&share) {
        let (beside, all) = (beside.number, of[axis]);
        let what = if is_across { "columns" } else { "rows" };
        return Err(format!("there's no room for that beside %{beside}: it has {all:.0} {what}").into());
    }
    let mut new = of;
    new[axis] *= share;
    let spot = Spot { of: beside.number, whole: is_whole, with: None, side, share };
    #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a part of a size that had 16 bits")]
    let new = new.map(|size| size.round().max(1.0) as u16);
    Ok((spot, new))
}

/// The columns and rows of a shell, as it was last shown, or as it would be in a window that never was.
fn size(window: &Tiles<'_>, pane: &Pane) -> [f64; 2] {
    let guessed = || part(&window.shape, pane.number, SIZE.map(f64::from));
    pane.size.map_or_else(guessed, |size| size.map(f64::from))
}

/// What a shell has of a window of this size.
fn part(shape: &Shape, pane: u32, [columns, rows]: [f64; 2]) -> [f64; 2] {
    let place = shape.places().into_iter().find(|(one, _)| *one == pane);
    let [wide, high] = place.map_or([1.0; 2], |(_, place)| place.map(|(_, room)| room));
    [columns * wide, rows * high]
}

/// Those of its whole window, which the borders make a little larger than this says.
fn whole(window: &Tiles<'_>, pane: &Pane) -> [f64; 2] {
    let [wide, high] = part(&window.shape, pane.number, [1.0; 2]);
    let [columns, rows] = size(window, pane);
    [columns / wide, rows / high]
}

/// `30`, or `30%` of the whole.
enum Size {
    Cells(f64),
    Part(f64),
}

impl Size {
    fn read(text: &str) -> Result<Self, Failure> {
        let (number, is_part) = text.strip_suffix('%').map_or((text, false), |number| (number, true));
        let number = number.parse::<u16>().ok().filter(|number| *number > 0).map(f64::from);
        let number = number.ok_or_else(|| Failure::Usage(format!("a size is a number, or as 30%, and not {text}")))?;
        Ok(if is_part { Self::Part(number / 100.0) } else { Self::Cells(number) })
    }

    fn of(&self, whole: f64) -> f64 {
        match self {
            Self::Cells(cells) => *cells,
            Self::Part(part) => whole * part,
        }
    }
}
