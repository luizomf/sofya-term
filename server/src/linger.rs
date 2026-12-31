//! Whether to wait awake for more output of a program.
//!
//! A PTY holds 1 KB, and going to sleep until the program refills it takes longer than the program does. But when every
//! core is busy, this thread may hold the one that the program needs, and nothing comes. So after a wait in vain the
//! next ones are rare, until one pays.

use std::time::Duration;

pub const LINGER: Duration = Duration::from_micros(50);
/// The most times in a row to go straight to sleep. A wait in vain once in so many costs little, and it soon notices
/// when there's a free core again.
const MOST: u8 = 64;

#[derive(Debug, Default)]
pub struct Linger {
    /// How many times to go straight to sleep after the next wait in vain.
    pause: u8,
    left: u8,
}

impl Linger {
    /// Whether to wait awake now that the program has nothing more.
    pub const fn begins(&mut self) -> bool {
        let begins = self.left == 0;
        self.left = self.left.saturating_sub(1);
        begins
    }

    /// Ends such a wait. `paid` tells whether more output came.
    pub fn ends(&mut self, paid: bool) {
        self.pause = if paid { 0 } else { (self.pause * 2).clamp(1, MOST) };
        self.left = self.pause;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many of `times` chances it waits awake.
    fn waits(linger: &mut Linger, times: u32, paid: bool) -> u32 {
        (0..times)
            .map(|_| {
                u32::from(
                    linger.begins() && {
                        linger.ends(paid);
                        true
                    },
                )
            })
            .sum()
    }

    #[test]
    fn it_waits_each_time_that_pays_and_seldom_in_vain() {
        let mut linger = Linger::default();
        assert_eq!(waits(&mut linger, 1000, true), 1000);
        assert!(waits(&mut linger, 1000, false) <= 22, "on a machine with every core taken");
        assert!(waits(&mut linger, 1000, true) >= 1000 - u32::from(MOST), "and one is free again");
    }
}
