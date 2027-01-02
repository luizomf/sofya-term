//! What a window far away gets ahead of time: the rows above and below its screen. So it scrolls at once, and not when
//! the answer comes. They go while nothing else does, a screen of them at a time.
//!
//! Only rows that have scrolled away count, since nothing changes those any more but what makes a new age.

use std::ops::Range;

use libghostty_vt::{
    Terminal,
    error::Result,
    grid_ref::TrackedGridRef,
    point::{Coordinate, Point, Space},
    render::Colors,
    screen::{RowSemanticPrompt, Screen},
    terminal::ScrollViewport,
};
use sofya_wire::{Line, Rows, Stand, most_rows};

use crate::{screen::GridReader, words::first_row};

/// How many screens the window has above its own and below it, once all have come. A flick of two fingers goes some
/// three screens far, and the next ones come while it does.
const ABOVE: u64 = 6;
const BELOW: u64 = 2;
/// How many screens it keeps on each side, unless they are very large.
const KEPT: u64 = 8;

/// The rows that the terminal has now, by the numbers that `Stand` counts with.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    /// Those that have scrolled away.
    away: Range<u64>,
    /// The first and the last of the screen that shows, which may have scrolled away too.
    shown: Range<u64>,
    /// How many screens the window may keep on each side.
    screens: u64,
}

#[derive(Default)]
pub struct Ahead {
    pub age: u32,
    /// The last row that had scrolled away when somebody last looked, and its number. Older ones may be dropped since.
    last: Option<(TrackedGridRef<'static>, u64)>,
    /// Each row comes with its colors, and wraps at this width.
    look: Option<(Box<Colors>, u16)>,
    /// The rows that the window has.
    held: Range<u64>,
}

impl Ahead {
    /// The rows are no longer what they were, or nobody has any.
    pub fn forget(&mut self) {
        self.age = self.age.wrapping_add(1);
        (self.last, self.held) = (None, 0..0);
    }

    /// Where the screen is, for a window that was answered so many `moves`, and with the colors that it has now.
    pub fn stand(&mut self, terminal: &Terminal<'static>, colors: &Colors, moves: u64) -> Result<Stand> {
        // A program may change the width too, without the window.
        let look = Some((Box::new(Colors { cursor: None, ..*colors }), terminal.cols()?)); // no row has the cursor's
        if self.look != look {
            self.look = look;
            self.forget();
        }
        let kept = self.look(terminal)?;
        let scrolls = kept.is_some() && !terminal.is_mouse_tracking()?;
        Ok(Stand { age: self.age, top: kept.map_or(0, |kept| kept.shown.start), moves, scrolls })
    }

    /// None in the alternate screen, where nothing scrolls away.
    fn look(&mut self, terminal: &Terminal<'static>) -> Result<Option<Kept>> {
        if terminal.active_screen()? == Screen::Alternate {
            if self.last.is_some() {
                self.forget();
            }
            return Ok(None);
        }
        let away = first_row(terminal)?;
        // How many rows are gone from the top.
        let mut gone = 0;
        if let Some((last, number)) = &self.last {
            let at = last.point(Space::Screen)?.map(|at| at.y).filter(|at| *at < away);
            match at.and_then(|at| number.checked_sub(at.into())) {
                Some(more) => gone = more,
                None => self.forget(), // it was erased, or so much was printed that even this one was dropped
            }
        }
        self.last = match away.checked_sub(1) {
            Some(y) => Some((terminal.track_grid_ref(Point::Screen(Coordinate { x: 0, y }))?, gone + u64::from(y))),
            None => None,
        };
        let (top, rows) = (gone + terminal.scrollbar()?.offset, u64::from(terminal.rows()?));
        let most = most_rows(terminal.cols()?.into()) as u64 / rows.max(1);
        let screens = (most.saturating_sub(1) / 2).min(KEPT);
        Ok(Some(Kept { away: gone..gone + u64::from(away), shown: top..top + rows, screens }))
    }

    /// The next rows for the window, if it needs any. None too when a new age begins with this, of which the window has
    /// to hear first. The screen has to be read before: this leaves nothing that says what has changed.
    pub fn next(&mut self, terminal: &mut Terminal<'static>, cell: [u16; 2]) -> Result<Option<Rows>> {
        let age = self.age;
        let Some(kept) = self.look(terminal)?.filter(|_| self.age == age) else { return Ok(None) };
        // The oldest rows may have been dropped since. The terminal has none with those numbers any more.
        self.held =
            self.held.start.clamp(kept.away.start, kept.away.end)..self.held.end.clamp(kept.away.start, kept.away.end);
        let Some(wanted) = wanted(&kept, &self.held) else { return Ok(None) };
        let bar = terminal.scrollbar()?;
        let y = |number: u64| usize::try_from(number.saturating_sub(kept.away.start)).unwrap_or(usize::MAX);
        terminal.scroll_viewport(ScrollViewport::Row(y(wanted.start)))?;
        let lines = read(terminal, cell);
        terminal.scroll_viewport(if bar.offset + bar.len >= bar.total {
            ScrollViewport::Bottom
        } else {
            ScrollViewport::Row(y(kept.shown.start))
        })?;
        let mut lines = lines?;
        lines.truncate(usize::try_from(wanted.end - wanted.start).unwrap_or(usize::MAX));
        let mut prompts = vec![];
        for number in wanted.clone() {
            let y = u32::try_from(y(number)).unwrap_or(u32::MAX);
            let row = terminal.grid_ref(Point::Screen(Coordinate { x: 0, y }))?.row()?;
            if row.semantic_prompt()? == RowSemanticPrompt::Prompt {
                prompts.push(number);
            }
        }
        let touches = self.held.start == wanted.end || self.held.end == wanted.start;
        let all =
            if touches { self.held.start.min(wanted.start)..self.held.end.max(wanted.end) } else { wanted.clone() };
        let far = kept.screens * (kept.shown.end - kept.shown.start);
        let keep = all.start.max(kept.shown.start.saturating_sub(far))..all.end.min(kept.shown.end + far);
        self.held = keep.clone();
        Ok(Some(Rows { age: self.age, first: wanted.start, lines, prompts, keep }))
    }
}

/// With a reader of its own each time: one that stays would trust the marks of what has changed, which the screen's
/// reader takes away.
fn read(terminal: &Terminal<'_>, cell: [u16; 2]) -> Result<Vec<Line>> {
    let mut lines = GridReader::new()?.read(terminal, cell, true)?.screen.lines;
    for line in &mut lines {
        line.selected = None;
    }
    Ok(lines)
}

/// Which rows to send next, a screen of them at most: those that show before all others, then those above.
fn wanted(kept: &Kept, held: &Range<u64>) -> Option<Range<u64>> {
    let Kept { away, shown, screens } = kept;
    let rows = shown.end - shown.start;
    let all = away.start.max(shown.start.saturating_sub(ABOVE.min(*screens) * rows))
        ..away.end.min(shown.end + BELOW.min(*screens) * rows);
    let from = shown.start.min(all.end);
    // Those that it has may end a little before this, since more was printed meanwhile.
    let near = held.start.saturating_sub(2 * rows)..=held.end + 2 * rows;
    let held = if near.contains(&from) && !held.is_empty() { held.clone() } else { from..from };
    let above = || (all.start < held.start).then(|| all.start.max(held.start.saturating_sub(rows))..held.start);
    let below = |end: u64| (held.end < end).then(|| held.end..end.min(held.end + rows));
    below(all.end.min(shown.end)).or_else(above).or_else(|| below(all.end))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: [u16; 2] = [10, 20];

    /// A terminal of four rows, which keeps up to a hundred more.
    fn terminal(lines: u32) -> Terminal<'static> {
        let mut terminal = Terminal::new(10, 4).unwrap();
        terminal.set_scrollback_max_bytes(Some(usize::MAX)).unwrap();
        terminal.set_scrollback_max_lines(100).unwrap();
        print(&mut terminal, 0..lines);
        terminal
    }

    fn print(terminal: &mut Terminal<'_>, lines: Range<u32>) {
        for line in lines {
            terminal.vt_write(format!("{line}\r\n").as_bytes());
        }
    }

    /// As the session does for each screen.
    fn stand_of(ahead: &mut Ahead, terminal: &Terminal<'static>, moves: u64) -> Result<Stand> {
        ahead.stand(terminal, &GridReader::new()?.colors(terminal)?, moves)
    }

    fn all(ahead: &mut Ahead, terminal: &mut Terminal<'static>) -> Vec<Rows> {
        std::iter::from_fn(|| ahead.next(terminal, CELL).unwrap()).collect()
    }

    fn texts(rows: &Rows) -> Vec<String> {
        rows.lines.iter().map(|line| line.cells.iter().map(|cell| &*cell.text).collect()).collect()
    }

    #[test]
    fn what_shows_goes_first_then_what_is_above_and_then_below() {
        let kept = |away, top| Kept { away, shown: top..top + 4, screens: KEPT };
        let all = |kept: &Kept, mut held: Range<u64>| {
            let mut came = vec![];
            while let Some(next) = wanted(kept, &held) {
                held = if held.end == next.start {
                    held.start..next.end
                } else if held.start == next.end {
                    next.start..held.end
                } else {
                    next.clone()
                };
                came.push(next);
            }
            came
        };
        assert_eq!(all(&kept(0..0, 0), 0..0), [], "nothing has scrolled away");
        assert_eq!(all(&kept(0..6, 6), 0..0), [2..6, 0..2]);
        assert_eq!(all(&kept(90..100, 100), 0..0), [96..100, 92..96, 90..92], "older ones are gone");
        assert_eq!(
            all(&kept(0..100, 50), 0..0),
            [50..54, 46..50, 42..46, 38..42, 34..38, 30..34, 26..30, 54..58, 58..62]
        );
        assert_eq!(all(&kept(0..103, 103), 76..100)[0], 100..103, "what was printed since");
        assert_eq!(all(&kept(0..100, 50), 90..100)[0], 50..54, "those that are too far away are of no use");
    }

    #[test]
    fn a_window_gets_each_row_once_with_its_number() {
        let (mut terminal, mut ahead) = (terminal(13), Ahead::default()); // and the cursor is in an empty one
        let stand = stand_of(&mut ahead, &terminal, 7).unwrap();
        assert_eq!(stand, Stand { age: stand.age, top: 10, moves: 7, scrolls: true });
        let rows = all(&mut ahead, &mut terminal);
        let found: Vec<_> = rows.iter().map(|rows| (rows.first, texts(rows), rows.keep.clone())).collect();
        let lines = |range: Range<u32>| range.map(|line| line.to_string()).collect::<Vec<_>>();
        assert_eq!(found, [(6, lines(6..10), 6..10), (2, lines(2..6), 2..10), (0, lines(0..2), 0..10)]);
        assert!(rows.iter().all(|rows| rows.age == stand.age));
        print(&mut terminal, 13..15);
        assert_eq!(stand_of(&mut ahead, &terminal, 7).unwrap(), Stand { top: 12, ..stand });
        let rows = all(&mut ahead, &mut terminal);
        assert_eq!(rows.iter().map(texts).collect::<Vec<_>>(), [lines(10..12)], "only what has scrolled away since");
    }

    #[test]
    fn a_row_keeps_its_number_when_older_ones_are_dropped() {
        let (mut terminal, mut ahead) = (terminal(90), Ahead::default());
        let before = stand_of(&mut ahead, &terminal, 0).unwrap();
        for more in 9..40 {
            print(&mut terminal, more * 10..more * 10 + 10);
            let stand = stand_of(&mut ahead, &terminal, 0).unwrap();
            assert_eq!(stand, Stand { top: u64::from(more * 10 + 10 - 3), ..before });
        }
        let rows = ahead.next(&mut terminal, CELL).unwrap().unwrap();
        assert_eq!((rows.first, texts(&rows)[0].as_str()), (393, "393"));
        for more in [1000, 100_000] {
            print(&mut terminal, 0..more);
            let (stand, all) = (stand_of(&mut ahead, &terminal, 0).unwrap(), before.top + 310 + u64::from(more));
            assert!(stand.age != before.age || stand.top == all, "{more}: {stand:?}");
        }
        assert_ne!(stand_of(&mut ahead, &terminal, 0).unwrap().age, before.age, "nobody knows how many were printed");
    }

    /// Each of these leaves other rows at the same numbers.
    #[test]
    fn what_changes_the_rows_begins_a_new_age() {
        type Does = fn(&mut Terminal<'static>, &mut Ahead);
        let all_of_them: [(&str, Does); 6] = [
            ("erased", |terminal, _| terminal.vt_write(b"\x1b[3J")),
            ("erased, with as many since", |terminal, _| {
                terminal.vt_write(b"\x1b[3J");
                print(terminal, 50..90);
            }),
            ("a reset", |terminal, _| terminal.vt_write(b"\x1bc")),
            ("another color for the same number", |terminal, _| terminal.vt_write(b"\x1b]4;1;#123456\x07more\r\n")),
            ("another width, which the program chose", |terminal, _| terminal.vt_write(b"\x1b[?40h\x1b[?3h")),
            ("the other screen", |terminal, ahead| {
                terminal.vt_write(b"\x1b[?1049h");
                assert!(!stand_of(ahead, terminal, 0).unwrap().scrolls);
                assert_eq!(ahead.next(terminal, CELL).unwrap(), None);
                terminal.vt_write(b"\x1b[?1049l");
            }),
        ];
        for (what, does) in all_of_them {
            let (mut terminal, mut ahead) = (terminal(40), Ahead::default());
            let before = stand_of(&mut ahead, &terminal, 0).unwrap().age;
            assert_ne!(all(&mut ahead, &mut terminal), []);
            does(&mut terminal, &mut ahead);
            assert_ne!(stand_of(&mut ahead, &terminal, 0).unwrap().age, before, "{what}");
        }
    }

    #[test]
    fn another_color_of_the_cursor_changes_no_row() {
        let (mut terminal, mut ahead) = (terminal(40), Ahead::default());
        let before = stand_of(&mut ahead, &terminal, 0).unwrap();
        terminal.vt_write(b"\x1b]12;#123456\x07");
        assert_eq!(stand_of(&mut ahead, &terminal, 0).unwrap(), before);
    }

    #[test]
    fn the_screen_stays_where_it_is_and_still_says_what_changed() {
        let (mut terminal, mut ahead) = (terminal(60), Ahead::default());
        for up in [0, 20] {
            terminal.scroll_viewport(ScrollViewport::Delta(-up)).unwrap();
            let mut reader = GridReader::new().unwrap();
            reader.read(&terminal, CELL, true).unwrap();
            let place = |terminal: &Terminal<'_>| terminal.scrollbar().map(|bar| [bar.offset, bar.total]).unwrap();
            let before = place(&terminal);
            assert!(all(&mut ahead, &mut terminal).len() > 2);
            assert_eq!(place(&terminal), before);
            assert_eq!(reader.read(&terminal, CELL, false).unwrap().screen.lines, [], "{up}: nothing has changed");
        }
        terminal.scroll_viewport(ScrollViewport::Bottom).unwrap();
        let mut reader = GridReader::new().unwrap();
        reader.read(&terminal, CELL, true).unwrap();
        print(&mut terminal, 60..61);
        all(&mut ahead, &mut terminal);
        assert_ne!(reader.read(&terminal, CELL, false).unwrap().screen.lines, []);
    }

    #[test]
    fn a_prompt_is_known_and_a_selection_is_not_part_of_a_row() {
        let (mut terminal, mut ahead) = (terminal(2), Ahead::default());
        terminal.vt_write(b"\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07");
        print(&mut terminal, 3..20);
        terminal.set_selection(terminal.select_all().unwrap()).unwrap();
        let rows = all(&mut ahead, &mut terminal);
        assert_eq!(rows.iter().flat_map(|rows| rows.prompts.clone()).collect::<Vec<_>>(), [2]);
        assert!(rows.iter().flat_map(|rows| &rows.lines).all(|line| line.selected.is_none()));
    }

    /// What a window has for each row is what the row is, whatever is printed and erased, and whenever it was shown.
    #[test]
    fn what_was_erased_never_goes() {
        let (mut terminal, mut ahead, mut screen) = (terminal(6), Ahead::default(), GridReader::new().unwrap());
        let mut show = |terminal: &Terminal<'static>, ahead: &mut Ahead| {
            screen.read(terminal, CELL, false).unwrap(); // takes the marks away
            stand_of(ahead, terminal, 0).unwrap();
        };
        show(&terminal, &mut ahead);
        assert_eq!(texts(&all(&mut ahead, &mut terminal)[0]), ["0", "1", "2"]);
        terminal.vt_write(b"\x1b[H\x1b[2J\x1b[3J");
        show(&terminal, &mut ahead);
        for line in 20..27 {
            print(&mut terminal, line..line + 1);
            show(&terminal, &mut ahead);
        }
        assert_eq!(texts(&all(&mut ahead, &mut terminal)[0]), ["20", "21", "22", "23"]);
    }

    /// Or it drops what the server thinks that it has.
    #[test]
    fn a_very_large_window_gets_no_more_than_it_keeps() {
        let mut terminal = Terminal::new(400, 200).unwrap();
        terminal.set_scrollback_max_bytes(Some(usize::MAX)).unwrap();
        terminal.set_scrollback_max_lines(10_000).unwrap();
        print(&mut terminal, 0..10_000);
        let (mut ahead, mut most) = (Ahead::default(), 0);
        for _ in 0..20 {
            terminal.scroll_viewport(ScrollViewport::Delta(-200)).unwrap();
            all(&mut ahead, &mut terminal);
            most = most.max(ahead.held.end - ahead.held.start);
        }
        assert!((2000..=most_rows(400) as u64).contains(&most), "{most}");
    }

    /// As after "scroll to the top" in a long log, while a program prints a line now and then. The terminal drops the
    /// oldest rows some hundreds at a time, and the window had fewer than that. An error here ends the server.
    #[test]
    fn rows_that_were_dropped_are_not_asked_of_the_terminal() {
        for (cols, rows) in [(200, 50), (120, 90), (200, 30), (80, 24)] {
            let mut terminal = Terminal::new(cols, rows).unwrap();
            terminal.set_scrollback_max_bytes(Some(usize::MAX)).unwrap();
            terminal.set_scrollback_max_lines(crate::session::SCROLLBACK_LINES).unwrap();
            print(&mut terminal, 0..45_000);
            terminal.scroll_viewport(ScrollViewport::Top).unwrap();
            terminal.scroll_viewport(ScrollViewport::Delta(100)).unwrap();
            let mut ahead = Ahead::default();
            stand_of(&mut ahead, &terminal, 0).unwrap();
            all(&mut ahead, &mut terminal);
            let before = ahead.look(&terminal).unwrap().unwrap().away.start;
            for line in 0..600 {
                print(&mut terminal, line..line + 1);
                let stand = stand_of(&mut ahead, &terminal, 0).unwrap();
                let first = ahead.look(&terminal).unwrap().unwrap().away.start;
                for rows in all(&mut ahead, &mut terminal) {
                    assert!(rows.first >= first && rows.age == stand.age, "{cols}x{rows:?}");
                    let from = usize::try_from(rows.first - first).unwrap();
                    terminal.scroll_viewport(ScrollViewport::Row(from)).unwrap();
                    let there = read(&terminal, CELL).unwrap();
                    terminal.scroll_viewport(ScrollViewport::Row(usize::try_from(stand.top - first).unwrap())).unwrap();
                    assert_eq!(rows.lines[..], there[..rows.lines.len()], "what it gets is what is there");
                }
            }
            assert_ne!(ahead.look(&terminal).unwrap().unwrap().away.start, before, "{cols}x{rows}: none was dropped");
        }
    }

    /// Whatever the window has of what is there, and wherever the screen is.
    #[test]
    fn what_goes_next_is_there_and_ends() {
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut some = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        for _ in 0..200_000 {
            let (start, rows) = (some(500), 1 + some(60));
            let away = start..start + some(400);
            let top = away.start + some(away.end - away.start + 1);
            let kept = Kept { away: away.clone(), shown: top..top + rows, screens: some(KEPT + 1) };
            // The window has rows that had scrolled away, and `next` leaves out those that were dropped since.
            let from = away.start + some(away.end - away.start + 1);
            let mut held = from..from + some(away.end - from + 1);
            for turn in 0.. {
                let Some(next) = wanted(&kept, &held) else { break };
                assert!(turn < 40, "{kept:?} never ends");
                assert!(!next.is_empty() && next.end - next.start <= rows, "{kept:?} {held:?}: {next:?}");
                assert!(away.start <= next.start && next.end <= away.end, "{kept:?} {held:?}: {next:?} isn't there");
                held = if held.end == next.start {
                    held.start..next.end
                } else if held.start == next.end {
                    next.start..held.end
                } else {
                    next
                };
            }
        }
    }

    #[test]
    fn a_window_keeps_no_more_than_some_screens() {
        let (mut terminal, mut ahead) = (terminal(100), Ahead::default());
        let mut most = 0;
        for _ in 0..20 {
            terminal.scroll_viewport(ScrollViewport::Delta(-4)).unwrap();
            most =
                all(&mut ahead, &mut terminal).iter().map(|rows| rows.keep.end - rows.keep.start).fold(most, u64::max);
        }
        assert!((40..=(2 * KEPT + 1) * 4).contains(&most), "{most}");
    }
}
