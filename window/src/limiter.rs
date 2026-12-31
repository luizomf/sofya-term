//! Limits how often a program may ring or notify, since it may do that in a loop, or a file with bells may be printed.

use std::time::{Duration, Instant};

/// Between two of them, and between two notifications with the same text. Both are Ghostty's.
const BETWEEN: Duration = Duration::from_secs(1);
const BETWEEN_EQUALS: Duration = Duration::from_secs(5);

/// When the last bell and the last notifications passed. Many programs ring and notify at once, so the two are counted
/// apart.
#[derive(Debug, Default)]
pub struct Limiter {
    ring: Option<Instant>,
    notice: Option<(Instant, String)>,
}

impl Limiter {
    pub fn may_ring(&mut self, now: Instant) -> bool {
        let early = self.ring.is_some_and(|last| now.duration_since(last) < BETWEEN_EQUALS);
        if !early {
            self.ring = Some(now);
        }
        !early
    }

    pub fn may_say(&mut self, what: &str, now: Instant) -> bool {
        let early = self.notice.as_ref().is_some_and(|(last, said)| {
            now.duration_since(*last) < if said == what { BETWEEN_EQUALS } else { BETWEEN }
        });
        if !early {
            self.notice = Some((now, what.into()));
        }
        !early
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_that_never_shuts_up_is_heard_now_and_then() {
        let (mut limiter, start) = (Limiter::default(), Instant::now());
        let mut at = |tenths: u64, what: &str| limiter.may_say(what, start + Duration::from_millis(100 * tenths));
        assert!(at(0, "done"));
        assert!(!at(5, "failed"), "too soon");
        assert!(at(10, "failed"));
        assert!(!at(30, "failed"), "again?");
        assert!(at(31, "done"));
        assert!(at(81, "done"));
    }

    #[test]
    fn a_program_that_rings_may_say_why() {
        let (mut limiter, now) = (Limiter::default(), Instant::now());
        assert!(limiter.may_ring(now) && limiter.may_say("done", now));
        assert!(!limiter.may_ring(now) && !limiter.may_say("done", now));
    }
}
