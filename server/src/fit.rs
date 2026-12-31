//! When the terminal takes a new size.
//!
//! At a prompt the terminal erases what the shell drew there, since the shell draws it again when it hears of the size.
//! But a shell doesn't if it has a line to run by then, or if the size is back to the old one before it looked, and the
//! prompt would be lost. So the next size waits until the shell is done with what it got last.

use std::time::{Duration, Instant};

use sofya_wire::Size;

/// A shell that has said nothing after this long won't.
const LONGEST: Duration = Duration::from_millis(500);
/// A quick command may be over, with the shell at its next prompt, before the terminal has read that it began. A size
/// in between would leave two prompts.
const SETTLING: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Owes {
    #[default]
    Nothing,
    /// To run its line, or ask for the rest of it, since then.
    Line(Instant),
    /// To draw its prompt again for the size that it got then.
    Prompt(Instant),
}

#[derive(Debug, Default)]
pub struct Fit {
    next: Option<Size>,
    owes: Owes,
    marked: Option<Instant>,
}

impl Fit {
    pub const fn ask(&mut self, size: Size) {
        self.next = Some(size);
    }

    /// The size to apply now, if any. It depends on whether the shell is at its prompt.
    pub fn take(&mut self, at_prompt: bool, now: Instant) -> Option<Size> {
        if !at_prompt {
            self.owes = Owes::Nothing;
        }
        if self.left(now).is_zero() { self.next.take() } else { None }
    }

    pub const fn change(&mut self, now: Instant) {
        self.owes = Owes::Prompt(now);
    }

    pub const fn enter(&mut self, now: Instant) {
        self.owes = Owes::Line(now);
    }

    pub const fn print(&mut self) {
        if matches!(self.owes, Owes::Prompt(_)) {
            self.owes = Owes::Nothing;
        }
    }

    /// The shell said that it runs a line, or wants more of it.
    pub const fn go_on(&mut self, now: Instant) {
        (self.owes, self.marked) = (Owes::Nothing, Some(now));
    }

    /// Somebody types, so they saw the prompt, and nothing of it is still on its way.
    pub const fn settle(&mut self) {
        self.marked = None;
    }

    /// How long until a size that waits may be applied.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        self.next.map(|_| self.left(now))
    }

    fn left(&self, now: Instant) -> Duration {
        let left = |since, longest: Duration| longest.saturating_sub(now.saturating_duration_since(since));
        let settling = self.marked.map_or(Duration::ZERO, |since| left(since, SETTLING));
        match self.owes {
            Owes::Nothing => settling,
            Owes::Line(since) | Owes::Prompt(since) => settling.max(left(since, LONGEST)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn size(cols: u16) -> Size {
        Size { cols, rows: 24, cell: [10, 20] }
    }

    #[test]
    fn a_size_waits_for_the_shell_to_draw_its_prompt_for_the_one_before() {
        let (mut fit, now) = (Fit::default(), Instant::now());
        fit.ask(size(80));
        assert_eq!(fit.take(true, now), Some(size(80)));
        fit.change(now);
        fit.ask(size(100));
        fit.ask(size(90));
        assert_eq!((fit.take(true, now), fit.wait(now)), (None, Some(LONGEST)));
        fit.print();
        assert_eq!((fit.take(true, now), fit.wait(now)), (Some(size(90)), None), "only the last matters");
    }

    #[test]
    fn a_size_waits_for_the_shell_to_run_the_line_that_it_has() {
        let (mut fit, now) = (Fit::default(), Instant::now());
        fit.enter(now);
        fit.ask(size(80));
        fit.print(); // it only ends the row
        assert_eq!(fit.take(true, now), None);
        fit.go_on(now);
        assert_eq!((fit.take(false, now), fit.wait(now)), (None, Some(SETTLING)), "it may be done with it already");
        assert_eq!(fit.take(false, now + SETTLING), Some(size(80)));
    }

    #[test]
    fn a_size_that_only_waits_for_the_shell_to_settle_goes_before_a_line() {
        let (mut fit, now) = (Fit::default(), Instant::now());
        fit.go_on(now);
        fit.ask(size(80));
        assert_eq!(fit.take(true, now), None);
        fit.settle();
        assert_eq!(fit.take(true, now), Some(size(80)));
    }

    #[test]
    fn no_size_waits_for_a_program_nor_for_a_shell_that_says_nothing() {
        let (mut fit, now) = (Fit::default(), Instant::now());
        fit.enter(now);
        fit.ask(size(80));
        assert_eq!(fit.take(false, now), Some(size(80)));
        fit.enter(now);
        fit.ask(size(90));
        assert_eq!(fit.take(true, now), None);
        assert_eq!(fit.take(true, now + LONGEST), Some(size(90)));
    }
}
