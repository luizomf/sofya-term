//! Looks for text on the screen and in what scrolled away, a little at a time: what the shell prints
//! goes on meanwhile.

use std::{
    mem,
    time::{Duration, Instant},
};

use libghostty_vt::{
    Terminal,
    error::Result,
    grid_ref::TrackedGridRef,
    point::{Point, Space},
    screen::CellWide,
    search::{MatchBuffer, Scroll, Search as Engine, Status},
    terminal::ScrollViewport,
};
use sofya_wire::{Matches, Seek, Span};

/// How long to look before the shell and the window have their turn.
const TURN: Duration = Duration::from_millis(4);
/// Matches. When lines go, the engine takes each of their matches out by moving all of the older ones, and
/// nothing can stop it halfway: 50,000 at once take it half a second, and ten times as many a minute. This
/// many has room for one in every line that's kept, as a date in a log, though not while a program prints
/// as fast as it can: then the count goes over what there is.
const MOST: usize = 35_000;
/// Rows at the top of a view that the window may write over.
const COVERED: usize = 2;

pub struct Search {
    engine: Engine<'static>,
    /// Kept for its memory.
    buffer: MatchBuffer,
    /// Where the match that the user went to begins.
    current: Option<TrackedGridRef<'static>>,
    /// Where to go once there's a match.
    seek: Option<Seek>,
    /// It has been through all of it once.
    looked: bool,
    /// It knows all that there was the last time that it looked.
    pub done: bool,
}

impl Search {
    pub fn new(terminal: &Terminal<'_>) -> Result<Self> {
        let mut engine = Engine::new(terminal)?;
        engine.set_scroll(Scroll::None)?;
        Ok(Self { engine, buffer: MatchBuffer::new(), current: None, seek: None, looked: false, done: false })
    }

    /// Whether it found so many that they'd take the shell's time: a letter that's everywhere. To be asked
    /// each time that it has looked, before the shell prints more.
    pub fn is_too_much(&self) -> Result<bool> {
        Ok(self.engine.total_matches()? > MOST)
    }

    /// The same text again changes nothing, and neither do capitals.
    pub fn look_for(&mut self, terminal: &mut Terminal<'_>, text: &str) -> Result<()> {
        self.engine.set_needle(terminal, text)?;
        (self.seek, self.looked, self.done) = (None, false, false);
        Ok(())
    }

    pub const fn go(&mut self, to: Seek) {
        (self.seek, self.done) = (Some(to), false);
    }

    /// Takes its turn. True if it found something, or lost it, as lines come and the oldest ones go, or
    /// if now it's sure that there's nothing.
    pub fn go_on(&mut self, terminal: &mut Terminal<'static>) -> Result<bool> {
        let (end, before) = (Instant::now() + TURN, self.engine.total_matches()?);
        self.engine.feed(terminal)?;
        loop {
            match self.engine.status()? {
                Status::Running => {
                    self.engine.tick()?;
                }
                Status::FeedRequired => self.engine.feed(terminal)?,
                _ => {
                    self.done = true;
                    break;
                }
            }
            if Instant::now() >= end {
                break;
            }
        }
        let found = self.engine.total_matches()?;
        let goes = (self.done || found > 0) && self.seek.is_some();
        if let Some(to) = self.seek.take_if(|_| goes) {
            self.follow(terminal, to)?;
        }
        let sure = self.done && !mem::replace(&mut self.looked, true);
        Ok(goes || sure || found != before)
    }

    /// Goes to the next match, and shows it with what's around it unless it's in view.
    fn follow(&mut self, terminal: &mut Terminal<'static>, to: Seek) -> Result<()> {
        let found = match to {
            Seek::Older => self.engine.select_next(terminal)?,
            Seek::Newer => self.engine.select_prev(terminal)?,
        };
        let start = found.map(|found| found.selection()).transpose()?.map(|found| found.start());
        let start = start.map(|start| terminal.point_from_grid_ref(start, Space::Screen)).transpose()?.flatten();
        let Some(start) = start else { return Ok(()) };
        self.current = Some(terminal.track_grid_ref(Point::Screen(start))?);
        let whole = |number| usize::try_from(number).unwrap_or(usize::MAX);
        let (row, top, rows) =
            (whole(start.y.into()), whole(terminal.scrollbar()?.offset), usize::from(terminal.rows()?));
        if !(top + COVERED..top + rows).contains(&row) {
            terminal.scroll_viewport(ScrollViewport::Row(row.saturating_sub(rows / 3)))?;
        }
        Ok(())
    }

    /// What there is to show of it.
    pub fn matches(&mut self, terminal: &Terminal<'_>) -> Result<Matches> {
        // The engine keeps where its matches are in the terminal's memory, and that's only good until
        // the next line. It may see that there's more to look through, too.
        self.engine.feed(terminal)?;
        self.done = self.seek.is_none() && self.engine.status()? == Status::Complete;
        self.looked |= self.done; // its turn may have ended just then, and it gets no other
        let current = self.engine.selected_index()?;
        let own = self.current.as_ref().filter(|_| current.is_some());
        let own = own.map(|own| own.point(Space::Viewport)).transpose()?.flatten();
        let (cols, rows) = (terminal.cols()?, terminal.rows()?);
        let mut spans = vec![];
        for found in self.engine.viewport_matches(terminal, &mut self.buffer)? {
            let [start, end] = [found.start(), found.end()].map(|at| terminal.point_from_grid_ref(at, Space::Viewport));
            // It may be near the view and not in it, or begin above it.
            let (start, Some(end)) = (start?, end?) else { continue };
            let from = start.map_or([0, 0], |start| [start.x.into(), start.y]);
            let last = end.x + u16::from(found.end().cell()?.wide()? == CellWide::Wide);
            for row in from[1]..=end.y {
                let Some(row) = u16::try_from(row).ok().filter(|row| *row < rows) else { break };
                let first = if u32::from(row) == from[1] { from[0] } else { 0 };
                let last = if u32::from(row) == end.y { last } else { cols - 1 };
                let first = u16::try_from(first).unwrap_or(u16::MAX);
                spans.push(Span { row, cols: [first, last], current: start.is_some() && start == own });
            }
        }
        let number = |count| u32::try_from(count).unwrap_or(u32::MAX);
        Ok(Matches {
            total: number(self.engine.total_matches()?),
            current: current.map(number),
            spans,
            looking: !self.looked,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::SCROLLBACK_LINES;

    #[test]
    fn a_search_whose_time_is_up_as_it_ends_is_over() {
        let mut terminal = Terminal::new(80, 24).unwrap();
        terminal.vt_write(b"something");
        let mut search = Search::new(&terminal).unwrap();
        search.look_for(&mut terminal, "nothing").unwrap();
        while search.engine.status().unwrap() != Status::Complete {
            search.engine.feed(&terminal).unwrap();
            search.engine.tick().unwrap();
        }
        assert!(!search.matches(&terminal).unwrap().looking && search.done);
    }

    /// How many of all that it may hold go when so many lines come at once, and how long that takes.
    fn let_go(lines: usize) -> (usize, Duration) {
        let mut terminal = Terminal::new(80, 24).unwrap();
        terminal.set_scrollback_max_bytes(Some(usize::MAX)).unwrap();
        terminal.set_scrollback_max_lines(SCROLLBACK_LINES).unwrap();
        let mut search = Search::new(&terminal).unwrap();
        search.look_for(&mut terminal, "e").unwrap();
        while !search.done {
            search.go_on(&mut terminal).unwrap();
        }
        terminal.vt_write(format!("{}\r\n", "e".repeat(50)).repeat(MOST / 50).as_bytes());
        search.matches(&terminal).unwrap();
        assert_eq!(search.engine.total_matches().unwrap(), MOST);
        assert!(!search.is_too_much().unwrap());
        terminal.vt_write("\r\n".repeat(lines).as_bytes());
        let started = Instant::now();
        search.matches(&terminal).unwrap();
        (MOST - search.engine.total_matches().unwrap(), started.elapsed())
    }

    #[test]
    #[ignore = "it takes half a minute without a release build"]
    fn one_match_in_every_line_is_not_too_much() {
        let mut terminal = Terminal::new(80, 50).unwrap();
        terminal.set_scrollback_max_bytes(Some(usize::MAX)).unwrap();
        terminal.set_scrollback_max_lines(SCROLLBACK_LINES).unwrap();
        terminal.vt_write("word\r\n".repeat(SCROLLBACK_LINES).as_bytes());
        let mut search = Search::new(&terminal).unwrap();
        search.look_for(&mut terminal, "word").unwrap();
        while !search.done {
            search.go_on(&mut terminal).unwrap();
        }
        let mut most = 0;
        for _ in 0..10 {
            terminal.vt_write("word\r\n".repeat(500).as_bytes());
            search.go_on(&mut terminal).unwrap();
            most = most.max(search.engine.total_matches().unwrap());
        }
        // The library lets go of a page of lines at a time, and how many that is depends on the system.
        assert!((SCROLLBACK_LINES * 99 / 100..MOST * 9 / 10).contains(&most), "{most}");
    }

    #[test]
    #[ignore = "it measures, and wants a release build"]
    fn letting_go_of_matches_does_not_stop_the_shell() {
        // It's slow when most of them go, and not when all do. Which lines go depends on the engine's pages.
        let worst = (29_000..30_000).step_by(100).map(let_go).max_by_key(|(_, took)| *took).unwrap();
        println!("{} matches went in {:?}", worst.0, worst.1);
        assert!(worst.0 > MOST / 2 && worst.1 < Duration::from_secs(2), "{worst:?}");
    }
}
