//! How macOS tells the user something, by where they may be and by who else would see and hear it.

use std::time::{Duration, Instant};

use crate::system;

/// A Mac that nobody touched for so long makes no sound: its user is asleep, or in another room.
const EMPTY_ROOM: Duration = Duration::from_mins(30);
/// Longer than a recording. A screen that's watched for all of this may only seem to be, as nothing public tells.
const LONGEST: Duration = Duration::from_hours(3);
/// Between two looks at whether it still is.
const PACE: Duration = Duration::from_secs(5);

/// Something to show, for a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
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
    pub fn now() -> Self {
        Self { is_watched: system::is_screen_watched(), is_heard: system::is_heard(), untouched: system::untouched() }
    }
}

/// What waits for the screen to be its user's alone: the newest, as whoever records for an hour has no use for all that came
/// meanwhile, one after the other.
#[derive(Default)]
pub struct Board {
    held: Option<(Notice, Instant)>,
    /// Since when something waits, or would.
    since: Option<Instant>,
}

impl Board {
    pub fn add(&mut self, notice: Notice, now: Instant) {
        self.held = Some((notice, now));
    }

    /// Its user was in this window at this time, and has seen what came before.
    pub fn see(&mut self, pane: u32, then: Instant) {
        self.held.take_if(|(notice, since)| notice.pane == pane && then > *since);
    }

    /// What there is to show now, and whether with a sound. The `room` is only looked at if there's something, or was since it
    /// began to be watched: when that ends has to be known, or the next recording would seem a part of it.
    pub fn take(&mut self, room: impl FnOnce() -> Room, now: Instant) -> Option<(Notice, bool)> {
        if self.held.is_none() && self.since.is_none() {
            return None;
        }
        let Room { is_watched, is_heard, untouched } = room();
        if !is_watched {
            self.since = None;
        } else if now < *self.since.get_or_insert(now) + LONGEST {
            return None;
        }
        let loud = !is_watched && !is_heard && untouched < EMPTY_ROOM;
        self.held.take().map(|(notice, _)| (notice, loud))
    }

    /// When to look again.
    pub fn due(&self, now: Instant) -> Option<Instant> {
        (self.held.is_some() || self.since.is_some()).then(|| now + PACE)
    }
}

pub fn show(Notice { pane, title, subtitle, body, .. }: &Notice, loud: bool) {
    system::notify(&pane.to_string(), title, subtitle, body, loud);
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
            assert_eq!(board.take(|| room, now), Some((notice(1), loud)), "{room:?}");
            assert_eq!((board.take(|| room, now), board.due(now)), (None, None), "once");
        }
    }

    #[test]
    fn the_newest_comes_when_the_recording_ends_unless_it_was_seen() {
        let (mut board, start) = (Board::default(), Instant::now());
        let after = |minutes| start + Duration::from_mins(minutes);
        for (minute, pane) in [(0, 1), (5, 2)] {
            board.add(notice(pane), after(minute));
            assert_eq!(board.take(|| WATCHED, after(minute)), None);
        }
        assert!(board.due(after(5)).is_some());
        board.see(1, after(6));
        assert_eq!(board.take(|| ALONE, after(60)), Some((notice(2), true)));
        board.add(notice(1), after(61));
        assert_eq!(board.take(|| WATCHED, after(61)), None);
        board.see(1, after(62));
        assert!(board.due(after(62)).is_some(), "to know when it ends");
        assert_eq!((board.take(|| ALONE, after(63)), board.due(after(63))), (None, None));
        // Another one, hours later.
        board.add(notice(1), after(300));
        assert_eq!(board.take(|| WATCHED, after(300)), None);
    }

    #[test]
    fn a_screen_that_is_watched_for_hours_holds_nothing_back_but_the_sound() {
        let (mut board, start) = (Board::default(), Instant::now());
        let after = |minutes| start + Duration::from_mins(minutes);
        board.add(notice(1), start);
        assert_eq!(board.take(|| WATCHED, start), None);
        assert_eq!(board.take(|| WATCHED, after(179)), None);
        assert_eq!(board.take(|| WATCHED, after(180)), Some((notice(1), false)));
        board.add(notice(2), after(200));
        assert_eq!(board.take(|| WATCHED, after(200)), Some((notice(2), false)), "nor any that comes next");
        board.add(notice(3), after(300));
        assert_eq!(board.take(|| ALONE, after(300)), Some((notice(3), true)));
        board.add(notice(4), after(301));
        assert_eq!(board.take(|| WATCHED, after(301)), None, "that's another recording");
    }
}
