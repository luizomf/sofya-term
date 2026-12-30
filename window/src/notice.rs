//! How macOS tells the user something, by where they may be and by who else would see and hear it.

use std::time::{Duration, Instant};

use crate::{system, tab::one_line};

/// A Mac that nobody touched for so long makes no sound: its user is asleep, or in another room.
const EMPTY_ROOM: Duration = Duration::from_mins(30);
/// Longer than a recording. A screen that's watched for all of this may only seem to be, as nothing public tells.
const LONGEST: Duration = Duration::from_hours(3);
/// Between two looks at whether it still is.
const PACE: Duration = Duration::from_secs(5);

/// No window has this number.
pub const NOWHERE: u32 = 0;

/// Something to show, for a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    /// Where a click on it goes, or `NOWHERE`.
    pub pane: u32,
    pub title: String,
    pub subtitle: String,
    pub body: String,
    /// It's a call, and not something that a program says.
    pub calls: bool,
}

/// What else goes on around this Mac.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// A program takes the screen, or listens to a microphone. What's shown or heard then is there for good.
    is_watched: bool,
    is_heard: bool,
    untouched: Duration,
}

impl Room {
    /// It may take a moment to find out.
    pub fn now() -> Self {
        let [is_watched, is_heard] = system::recorded();
        Self { is_watched, is_heard, untouched: system::untouched() }
    }
}

/// What waits for the screen to be its user's alone.
#[derive(Default)]
pub struct Board {
    /// All that came while somebody looks at the room. Of what came in a recording only the newest: whoever records for an hour
    /// has no use for all of it, one after the other.
    held: Vec<(Notice, Instant)>,
    /// Since when something waits, or would.
    since: Option<Instant>,
    /// Somebody looks at the room, and will come with it.
    looks: bool,
    /// When to look again. None for at once.
    next: Option<Instant>,
}

impl Board {
    pub fn add(&mut self, notice: Notice, now: Instant) {
        self.held.push((notice, now));
        self.next = None;
    }

    /// Its user was in this window at this time, and has seen what came before.
    pub fn see(&mut self, pane: u32, then: Instant) {
        self.held.retain(|(notice, since)| notice.pane != pane || then <= *since);
    }

    /// The room is only looked at if there's something to show, or was since it began to be watched: when that ends has to be
    /// known, or the next recording would seem a part of it.
    const fn waits(&self) -> bool {
        !self.held.is_empty() || self.since.is_some()
    }

    /// Whether somebody has to go and look at the room now, for `take`.
    pub fn sends(&mut self, now: Instant) -> bool {
        let sends = self.waits() && !self.looks && self.next.is_none_or(|next| next <= now);
        self.looks |= sends;
        sends
    }

    /// What there is to show in this room, and whether with a sound.
    pub fn take(&mut self, room: Room, now: Instant) -> Vec<(Notice, bool)> {
        (self.looks, self.next) = (false, Some(now + PACE));
        if !self.waits() {
            return vec![];
        }
        let Room { is_watched, is_heard, untouched } = room;
        let holds = is_watched && now < *self.since.get_or_insert(now) + LONGEST;
        if holds || !is_watched && self.since.take().is_some() {
            self.held.drain(..self.held.len().saturating_sub(1));
        }
        if holds {
            return vec![];
        }
        let loud = !is_watched && !is_heard && untouched < EMPTY_ROOM;
        self.held.drain(..).map(|(notice, _)| (notice, loud)).collect()
    }

    /// When to look again.
    pub fn due(&self) -> Option<Instant> {
        self.next.filter(|_| self.waits() && !self.looks)
    }
}

pub fn show(Notice { pane, title, subtitle, body, .. }: &Notice, loud: bool) {
    system::notify(&pane.to_string(), title, subtitle, body, loud);
}

/// Something that nobody waits for any more, and that would take the keyboard from its user if it opened in front of them.
pub fn aside(title: &str, body: &str) -> Notice {
    let (title, body) = (title.into(), one_line(body));
    Notice { pane: NOWHERE, title, subtitle: String::new(), body, calls: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALONE: Room = Room { is_watched: false, is_heard: false, untouched: Duration::ZERO };
    const WATCHED: Room = Room { is_watched: true, ..ALONE };

    fn notice(pane: u32) -> Notice {
        Notice { pane, title: "a".into(), subtitle: String::new(), body: "done".into(), calls: true }
    }

    #[test]
    fn it_makes_no_sound_that_others_would_hear_nor_where_nobody_is() {
        let untouched = |minutes| Room { untouched: Duration::from_mins(minutes), ..ALONE };
        for (room, loud) in
            [(ALONE, true), (untouched(29), true), (untouched(30), false), (Room { is_heard: true, ..ALONE }, false)]
        {
            let (mut board, now) = (Board::default(), Instant::now());
            board.add(notice(1), now);
            assert_eq!(board.take(room, now), vec![(notice(1), loud)], "{room:?}");
            assert_eq!((board.take(room, now), board.due()), (vec![], None), "once");
        }
    }

    #[test]
    fn the_newest_comes_when_the_recording_ends_unless_it_was_seen() {
        let (mut board, start) = (Board::default(), Instant::now());
        let after = |minutes| start + Duration::from_mins(minutes);
        for (minute, pane) in [(0, 1), (5, 2)] {
            board.add(notice(pane), after(minute));
            assert_eq!(board.take(WATCHED, after(minute)), []);
        }
        assert!(board.due().is_some());
        board.see(1, after(6));
        assert_eq!(board.take(ALONE, after(60)), vec![(notice(2), true)]);
        board.add(notice(1), after(61));
        assert_eq!(board.take(WATCHED, after(61)), []);
        board.see(1, after(62));
        assert!(board.due().is_some(), "to know when it ends");
        assert_eq!((board.take(ALONE, after(63)), board.due()), (vec![], None));
        // Another one, hours later.
        board.add(notice(1), after(300));
        assert_eq!(board.take(WATCHED, after(300)), []);
    }

    #[test]
    fn a_screen_that_is_watched_for_hours_holds_nothing_back_but_the_sound() {
        let (mut board, start) = (Board::default(), Instant::now());
        let after = |minutes| start + Duration::from_mins(minutes);
        board.add(notice(1), start);
        assert_eq!(board.take(WATCHED, start), []);
        assert_eq!(board.take(WATCHED, after(179)), []);
        assert_eq!(board.take(WATCHED, after(180)), vec![(notice(1), false)]);
        board.add(notice(2), after(200));
        assert_eq!(board.take(WATCHED, after(200)), vec![(notice(2), false)], "nor any that comes next");
        board.add(notice(3), after(300));
        assert_eq!(board.take(ALONE, after(300)), vec![(notice(3), true)]);
        board.add(notice(4), after(301));
        assert_eq!(board.take(WATCHED, after(301)), [], "that's another recording");
    }

    #[test]
    fn the_room_is_looked_at_once_now_and_then_and_at_once_for_something_new() {
        let (mut board, start) = (Board::default(), Instant::now());
        assert!(!board.sends(start), "there's nothing to show");
        board.add(notice(1), start);
        assert!(board.sends(start));
        assert!(!board.sends(start + PACE), "somebody is still there");
        assert_eq!((board.take(WATCHED, start), board.due()), (vec![], Some(start + PACE)));
        assert!(!board.sends(start), "however much happens in the windows meanwhile");
        board.add(notice(2), start);
        assert!(board.sends(start));
        assert_eq!(board.take(ALONE, start), [(notice(2), true)], "the other one was of the recording");
        board.add(notice(3), start);
        assert!(board.sends(start));
        board.add(notice(4), start);
        assert_eq!(board.take(ALONE, start), [(notice(3), true), (notice(4), true)], "nobody records any more");
        assert!(!board.sends(start + PACE), "it's shown");
    }
}
