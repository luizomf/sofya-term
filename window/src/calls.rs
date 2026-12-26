//! How often a program may call its user, who is elsewhere: any may ring in a loop, or be fed to `cat`.

use std::time::{Duration, Instant};

/// Between two calls, and between two that say the same. Both are Ghostty's.
const BETWEEN: Duration = Duration::from_secs(1);
const BETWEEN_EQUALS: Duration = Duration::from_secs(5);

/// The last ones that went through. Many programs ring and say why, at once, so neither counts for
/// the other.
#[derive(Debug, Default)]
pub struct Calls {
    ring: Option<Instant>,
    notice: Option<(Instant, String)>,
}

impl Calls {
    /// Whether to do something about a bell at this time.
    pub fn may_ring(&mut self, now: Instant) -> bool {
        let early = self.ring.is_some_and(|last| now.duration_since(last) < BETWEEN_EQUALS);
        if !early {
            self.ring = Some(now);
        }
        !early
    }

    /// Whether to pass this on.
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
        let (mut calls, start) = (Calls::default(), Instant::now());
        let mut at = |tenths: u64, what: &str| calls.may_say(what, start + Duration::from_millis(100 * tenths));
        assert!(at(0, "done"));
        assert!(!at(5, "failed"), "too soon");
        assert!(at(10, "failed"));
        assert!(!at(30, "failed"), "again?");
        assert!(at(31, "done"));
        assert!(at(81, "done"));
    }

    #[test]
    fn a_program_that_rings_may_say_why() {
        let (mut calls, now) = (Calls::default(), Instant::now());
        assert!(calls.may_ring(now) && calls.may_say("done", now));
        assert!(!calls.may_ring(now) && !calls.may_say("done", now));
    }
}
