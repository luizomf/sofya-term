//! Whose is what a program does: of who types in a window, or of whoever has commands type there. The app that shows the window
//! knows by the keys that go through it, and this is for the next one, which begins in the middle of it.

use std::time::{Duration, Instant};

use sofya_wire::{Activity, Stop};

use crate::turn::Turn;

/// What an agent begins this long after it was opened didn't come of the line that opened it.
const CHAT: Duration = Duration::from_mins(1);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Opening {
    #[default]
    Over,
    /// The last Enter began the program that is in front, which said nothing of itself yet.
    Begins,
    /// It did, and has had nothing to do since then.
    Rests(Instant),
}

#[derive(Debug, Default)]
pub struct Hands {
    pub theirs: bool,
    opening: Opening,
}

impl Hands {
    /// An Enter is about to go to who is in front. An agent stays with who gave it something by hand, whatever commands give it
    /// after that, and one that works for others does when somebody only answers its question.
    pub fn enter(&mut self, by_hand: bool, turn: &Turn, now: Instant) {
        let is_agent = !turn.reports().is_empty();
        let asks = matches!(turn.activity(now), Activity::Stopped(Stop::Blocked { .. }));
        if by_hand && (self.theirs || !(is_agent && asks)) {
            *self = Self { theirs: true, opening: if is_agent { Opening::Over } else { Opening::Begins } };
        } else if !by_hand && !is_agent {
            *self = Self::default();
        }
    }

    /// The program said how it is.
    pub fn follow(&mut self, turn: &Turn, now: Instant) {
        let rests = turn.activity(now) == Activity::Stopped(Stop::Idle);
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
    use crate::turn::{Mark, Record, Report, Runs};

    /// A shell with marks, and the seconds that go by.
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

        /// By the shell, which gives it the terminal.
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
        let mut stage = Stage::new();
        stage.opens(true).says(Record::Idle).wait(300).enter(false).says(Record::Working);
        assert!(!stage.hands.theirs);
        stage.says(Record::Done).enter(true).says(Record::Working);
        assert!(stage.hands.theirs);
    }
}
