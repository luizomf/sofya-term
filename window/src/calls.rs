//! How often a program may call its user, who is elsewhere: any may ring in a loop, or be fed to `cat`.

use std::time::{Duration, Instant};

/// Between two calls, and between two that say the same. Both are Ghostty's.
const BETWEEN: Duration = Duration::from_secs(1);
const BETWEEN_EQUALS: Duration = Duration::from_secs(5);

/// The last one that went through.
#[derive(Debug, Default)]
pub struct Calls(Option<(Instant, String)>);

impl Calls {
    /// Whether this one goes through at this time.
    pub fn allow(&mut self, what: &str, now: Instant) -> bool {
        let early = self.0.as_ref().is_some_and(|(last, said)| {
            now.duration_since(*last) < if said == what { BETWEEN_EQUALS } else { BETWEEN }
        });
        if !early {
            self.0 = Some((now, what.into()));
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
        let mut at = |tenths: u64, what: &str| calls.allow(what, start + Duration::from_millis(100 * tenths));
        assert!(at(0, "done"));
        assert!(!at(5, "failed"), "too soon");
        assert!(at(10, "failed"));
        assert!(!at(30, "failed"), "again?");
        assert!(at(31, "done"));
        assert!(at(81, "done"));
    }
}
