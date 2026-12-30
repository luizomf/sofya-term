//! When the terminal takes a new size. At a prompt it takes away what the shell drew there, since that one draws it again as soon as
//! it hears of the size. But it doesn't if it has a line to run by then, nor if the size is the old one again before it
//! looked, and then the prompt would be gone for good. So the next size waits until the shell is done with what it got last.

use std::time::{Duration, Instant};

use sofya_wire::Size;

/// A shell that says nothing for so long won't.
const LONGEST: Duration = Duration::from_millis(500);
/// A quick command is over, and the shell at its next prompt, before the terminal has read that it began. A size that came in between
/// would have two prompts drawn.
const SETTLING: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Owes {
    #[default]
    Nothing,
    /// To run the line that it was given then, or to ask for the rest of it.
    Line(Instant),
    /// To draw its prompt again, for the size that it got then.
    Prompt(Instant),
}

#[derive(Debug, Default)]
pub struct Fit {
    next: Option<Size>,
    owes: Owes,
    /// When it last said where it is.
    marked: Option<Instant>,
}

impl Fit {
    /// The terminal is to have this size.
    pub const fn ask(&mut self, size: Size) {
        self.next = Some(size);
    }

    /// The size to take now, if there's one, by whether the shell is at its prompt.
    pub fn take(&mut self, at_prompt: bool, now: Instant) -> Option<Size> {
        if !at_prompt {
            self.owes = Owes::Nothing;
        }
        if self.left(now).is_zero() { self.next.take() } else { None }
    }

    /// The shell at its prompt has another size now.
    pub const fn change(&mut self, now: Instant) {
        self.owes = Owes::Prompt(now);
    }

    /// Somebody ended a line.
    pub const fn enter(&mut self, now: Instant) {
        self.owes = Owes::Line(now);
    }

    /// The shell printed something.
    pub const fn print(&mut self) {
        if matches!(self.owes, Owes::Prompt(_)) {
            self.owes = Owes::Nothing;
        }
    }

    /// It said that it runs a line, or wants another.
    pub const fn go_on(&mut self, now: Instant) {
        (self.owes, self.marked) = (Owes::Nothing, Some(now));
    }

    /// Whoever types saw the prompt already: nothing of what it said is on its way.
    pub const fn settle(&mut self) {
        self.marked = None;
    }

    /// How long until the size that waits won't any more.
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
