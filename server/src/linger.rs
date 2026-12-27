//! Whether to stay awake for the rest of what a program prints.
//!
//! A PTY holds 1 KB, and sleeping until the program refills it takes longer than the program does. But
//! with every core taken, whoever stays awake may have the very one that the program needs: then nothing
//! comes, however long the wait. So one in vain makes the next ones rare, until one pays.

use std::time::Duration;

/// How long to stay awake.
pub const LINGER: Duration = Duration::from_micros(50);
/// How many times in a row to go straight to sleep, at most. It's little to pay for a wait in vain, and
/// 64 KB are soon printed when there's a core for the program again.
const MOST: u8 = 64;

#[derive(Debug, Default)]
pub struct Linger {
    /// How many times to go straight to sleep after a wait in vain.
    pause: u8,
    /// How many of them are left.
    left: u8,
}

impl Linger {
    /// The program has nothing more for now: whether to wait for it awake.
    pub const fn begins(&mut self) -> bool {
        let begins = self.left == 0;
        self.left = self.left.saturating_sub(1);
        begins
    }

    /// It did, and more came meanwhile, or not.
    pub fn ends(&mut self, paid: bool) {
        self.pause = if paid { 0 } else { (self.pause * 2).clamp(1, MOST) };
        self.left = self.pause;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many times it waits awake, of so many that it could, when they pay or don't.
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
