//! Whether a person or a command gave a program what it does. The app that shows the window knows that by the keys that
//! go through it. This is for the next app, which begins in the middle.

use std::time::{Duration, Instant};

use sofya_wire::{Activity, Stop};

use crate::turn::{Record, Turn};

/// What an agent begins this long after it was opened doesn't come from the line that opened it.
const CHAT: Duration = Duration::from_mins(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Opening {
    #[default]
    Over,
    /// The last Enter began the program in front, which hasn't reported yet.
    Begins,
    /// It has reported, and had nothing to do since.
    Rests(Instant),
}

#[derive(Debug, Default)]
pub struct Hands {
    pub theirs: bool,
    opening: Opening,
}

impl Hands {
    /// An Enter is about to go to the program in front. An agent that a person gave something to stays theirs, whatever
    /// commands give it later. One that they only opened is of whoever gives it the first thing to do. One that works
    /// for a command stays so when a person only answers its question.
    pub fn enter(&mut self, by_hand: bool, turn: &Turn, now: Instant) {
        let is_agent = !turn.reports().is_empty();
        let asks = matches!(turn.activity(now), Activity::Stopped(Stop::Blocked { .. }));
        if by_hand && (self.theirs || !(is_agent && asks)) {
            *self = Self { theirs: true, opening: if is_agent { Opening::Over } else { Opening::Begins } };
        } else if !by_hand && (!is_agent || matches!(self.opening, Opening::Rests(_))) {
            *self = Self::default();
        }
    }

    pub fn follow(&mut self, turn: &Turn, now: Instant) {
        // By its own word, since the turn may still be in doubt about the line that opened it.
        let rests = !turn.reports().is_empty() && turn.reports().iter().all(|report| report.record == Record::Idle);
        self.opening = match self.opening {
            Opening::Begins if rests => Opening::Rests(now),
            Opening::Rests(since) if rests => Opening::Rests(since),
            Opening::Rests(since) => {
                self.theirs &= now <= since + CHAT;
                Opening::Over
            }
            Opening::Begins | Opening::Over => Opening::Over,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turn::{Mark, Report, Runs};

    struct Stage {
        turn: Turn,
        hands: Hands,
        now: Instant,
    }

    impl Stage {
        fn new() -> Self {
            let now = Instant::now();
            let mut turn = Turn::new(Runs::MarkedShell, now);
            turn.mark(Mark::Prompt, now);
            Self { turn, hands: Hands::default(), now }
        }

        fn wait(&mut self, seconds: u64) -> &mut Self {
            self.now += Duration::from_secs(seconds);
            self
        }

        fn enter(&mut self, by_hand: bool) -> &mut Self {
            self.hands.enter(by_hand, &self.turn, self.now);
            self.turn.enter(true, self.now);
            self
        }

        /// Runs a program, which gets the terminal.
        fn opens(&mut self, by_hand: bool) -> &mut Self {
            self.enter(by_hand);
            self.turn.mark(Mark::Output, self.now);
            self
        }

        fn says(&mut self, record: Record) -> &mut Self {
            let report = Report { id: String::new(), record, title: String::new(), message: String::new() };
            self.turn.report(report, self.now);
            self.hands.follow(&self.turn, self.now);
            self.wait(2)
        }

        fn asks(&mut self) -> &mut Self {
            self.says(Record::Blocked("permission".into()))
        }
    }

    #[test]
    fn an_agent_is_of_who_gave_it_something_by_hand() {
        for by_hand in [false, true] {
            let mut stage = Stage::new();
            stage.opens(false).says(Record::Idle).wait(300).enter(by_hand).says(Record::Working);
            assert_eq!(stage.hands.theirs, by_hand);
            stage.asks().enter(true).says(Record::Working).says(Record::Done);
            assert_eq!(stage.hands.theirs, by_hand, "an answer doesn't make it theirs");
            stage.wait(300).enter(false).says(Record::Working).asks();
            assert_eq!(stage.hands.theirs, by_hand, "nor does a command take it from them");
        }
    }

    #[test]
    fn one_opened_with_something_to_do_is_of_who_opened_it() {
        for by_hand in [false, true] {
            for rests in [false, true] {
                let mut stage = Stage::new();
                stage.opens(by_hand);
                if rests {
                    stage.wait(30).says(Record::Idle);
                }
                stage.says(Record::Working).wait(300).asks();
                assert_eq!(stage.hands.theirs, by_hand, "{rests}");
            }
        }
    }

    #[test]
    fn one_that_was_only_opened_by_hand_is_of_who_gives_it_something() {
        for (rested, hasty) in [(0, false), (0, true), (300, false)] {
            let mut stage = Stage::new();
            if hasty {
                stage.opens(true); // and the next line was typed while this ran
            }
            stage.opens(true).says(Record::Idle).wait(rested).enter(false).says(Record::Working);
            assert!(!stage.hands.theirs, "{rested}, {hasty}");
            stage.says(Record::Done).enter(true).says(Record::Working);
            assert!(stage.hands.theirs, "{rested}, {hasty}");
        }
    }
}
