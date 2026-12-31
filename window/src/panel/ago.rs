//! How long something has been so, in a word that changes once a minute.

use std::time::Duration;

const MINUTE: u64 = 60_000;

/// The time between two moments in milliseconds since 1970, as `4m` or `3h 43m`, and nothing in the first minute. The
/// clocks may be of two machines, so a moment that is still to come counts as now.
pub fn ago(since: u64, now: u64) -> String {
    let minutes = now.saturating_sub(since) / MINUTE;
    let (hours, days) = (minutes / 60, minutes / (24 * 60));
    let two = |large: u64, unit: char, small: u64, less: char| match small {
        0 => format!("{large}{unit}"),
        _ => format!("{large}{unit} {small}{less}"),
    };
    match minutes {
        0 => String::new(),
        1..60 => format!("{minutes}m"),
        60..1440 => two(hours, 'h', minutes % 60, 'm'),
        _ => two(days, 'd', hours % 24, 'h'),
    }
}

/// How long until that text changes. After a day this still says a minute, which costs nothing.
pub fn changes_in(since: u64, now: u64) -> Duration {
    Duration::from_millis(now.checked_sub(since).map_or_else(|| since - now + MINUTE, |past| MINUTE - past % MINUTE))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_no_more_than_two_of_them() {
        let after = |minutes: u64| ago(1_000_000, 1_000_000 + minutes * MINUTE + 59_999);
        let said = [0, 1, 59, 60, 223, 1439, 1440, 1500, 4380].map(after);
        assert_eq!(said, ["", "1m", "59m", "1h", "3h 43m", "23h 59m", "1d", "1d 1h", "3d 1h"]);
        assert_eq!(ago(2_000_000, 1_000_000), "", "by the clock of a machine that is ahead");
    }

    #[test]
    fn it_changes_when_it_says() {
        for (since, now) in [(0, 0), (0, 59_999), (30, 123_456), (500_000, 1_000)] {
            let next = now + u64::try_from(changes_in(since, now).as_millis()).unwrap();
            assert_eq!(ago(since, next - 1), ago(since, now), "{since} {now}: not before");
            assert_ne!(ago(since, next), ago(since, now), "{since} {now}");
        }
    }
}
