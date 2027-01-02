//! When the terminal takes a new size.
//!
//! At a prompt the terminal erases what the shell drew there, since the shell draws it again when it hears of the size.
//! But a shell doesn't if it has a line to run by then, or if the size is back to the old one before it looked, and the
//! prompt would be lost. So the next size waits until the shell is done with what it got last.
//!
//! A shell that read its line ends the row, and then may be long in saying that it runs it: a hook of its user comes
//! first, and on a busy machine anything does. It draws nothing again then, and what would be erased is the line itself.
//! So the size waits much longer for that word, but only of a shell that has one: the last that it said of a command is
//! that one ended. A shell whose marks tell of prompts alone never says so, nor does one inside a command of another,
//! and for those the size would be late for nothing, and erase what the command printed meanwhile. Nor is there a word
//! to wait for once the shell draws on in that row: it's back in its line editor, which took the Enter for itself.

use std::time::{Duration, Instant};

use sofya_wire::Size;

/// A shell that has said nothing after this long won't.
const LONGEST: Duration = Duration::from_millis(500);
/// One that ended the row has read its line, and says that it runs it after whatever it does first. Past this it has
/// no such word to say, as with marks of somebody else's that tell of an end and of no beginning.
const SLOWEST: Duration = Duration::from_secs(10);
/// A quick command may be over, with the shell at its next prompt, before the terminal has read that it began. A size
/// in between would leave two prompts.
const SETTLING: Duration = Duration::from_millis(50);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Owes {
    #[default]
    Nothing,
    /// To run its line, or ask for the rest of it, since then.
    Line(Instant),
    /// To say that it runs the line, which it has read.
    Word(Instant),
    /// To draw its prompt again for the size that it got then.
    Prompt(Instant),
}

#[derive(Debug, Default)]
pub struct Fit {
    next: Option<Size>,
    owes: Owes,
    marked: Option<Instant>,
    /// The last that the shell said of a command is that it ended, so the prompt in front is of one that tells of its
    /// commands. Not of a shell inside one of them, which the shell around it said that it runs.
    tells: bool,
    /// It let the longer wait run out whole, so it has no word for a line that it runs, until it says one.
    silent: bool,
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
        if !self.left(now).is_zero() {
            return None;
        }
        if matches!(self.owes, Owes::Word(_)) {
            (self.owes, self.silent) = (Owes::Nothing, true);
        }
        self.next.take()
    }

    pub const fn change(&mut self, now: Instant) {
        self.owes = Owes::Prompt(now);
    }

    /// One that still owes its word for the line before keeps that time: a line after another makes no wait longer.
    pub const fn enter(&mut self, now: Instant) {
        if !matches!(self.owes, Owes::Word(_)) {
            self.owes = Owes::Line(now);
        }
    }

    pub const fn print(&mut self) {
        if matches!(self.owes, Owes::Prompt(_)) {
            self.owes = Owes::Nothing;
        }
    }

    /// The cursor is at the start of a row while the shell is still at its prompt: after an Enter, the shell ended
    /// the row of the line, so it has read it. That is only worth a longer wait if it has a word to say then.
    pub const fn end_row(&mut self) {
        if let Owes::Line(since) = self.owes
            && self.tells
            && !self.silent
        {
            self.owes = Owes::Word(since);
        }
    }

    /// The cursor is elsewhere in a row, with the shell still at its prompt. If it had ended the row of its line, it
    /// drew on without a word: its line editor took the Enter for itself, as a key that asks something does, and shows
    /// its prompt again. It runs no line, and draws once more for a size, which waits no longer than for any line.
    pub const fn draw_on(&mut self) {
        if let Owes::Word(since) = self.owes {
            self.owes = Owes::Line(since);
        }
    }

    /// The shell said that it runs a line: it has that word. What comes until it says that the command ended may be
    /// of another shell, inside.
    pub const fn run(&mut self, now: Instant) {
        (self.tells, self.silent) = (false, false);
        self.go_on(now);
    }

    /// The shell said that a command ended.
    pub const fn end(&mut self, now: Instant) {
        self.tells = true;
        self.go_on(now);
    }

    /// The shell said something else: that it's at its prompt, or wants more of a line.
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
            Owes::Word(since) => settling.max(left(since, SLOWEST)),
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

    /// A shell at its prompt that said last that a command ended, and got a line with a size beside it.
    fn with_a_line(fit: &mut Fit, cols: u16, now: Instant) {
        fit.end(now);
        fit.settle();
        fit.enter(now);
        fit.ask(size(cols));
    }

    #[test]
    fn a_size_waits_much_longer_for_a_shell_that_read_its_line_to_say_that_it_runs_it() {
        let (mut fit, now) = (Fit::default(), Instant::now());
        fit.end(now);
        fit.settle();
        fit.end_row(); // a prompt that is empty says nothing of a line
        fit.ask(size(80));
        assert_eq!(fit.take(true, now), Some(size(80)));
        fit.change(now);
        fit.end_row(); // nor does a prompt that is drawn again
        fit.ask(size(85));
        assert_eq!(fit.take(true, now + LONGEST), Some(size(85)));

        with_a_line(&mut fit, 90, now);
        fit.end_row();
        let late = now + LONGEST;
        assert_eq!(
            (fit.take(true, late), fit.wait(late)),
            (None, Some(SLOWEST.checked_sub(LONGEST).unwrap())),
            "a hook of its own is slow"
        );
        fit.enter(late); // typed for later
        assert_eq!(fit.wait(late), Some(SLOWEST.checked_sub(LONGEST).unwrap()), "a line more makes no wait longer");
        fit.run(late);
        assert_eq!(fit.take(false, late + SETTLING), Some(size(90)), "and then it says so");

        with_a_line(&mut fit, 110, now);
        fit.end_row();
        assert_eq!(fit.take(false, late + SETTLING), Some(size(110)), "a program waits for nothing");

        with_a_line(&mut fit, 120, now);
        fit.draw_on(); // the line as it was typed
        fit.end_row();
        assert_eq!(fit.take(true, late), None);
        fit.draw_on();
        assert_eq!(fit.take(true, late), Some(size(120)), "its line editor took the Enter, and shows its prompt again");
    }

    #[test]
    fn no_size_waits_longer_for_a_shell_that_never_says_that_it_runs_a_line() {
        let (mut fit, now) = (Fit::default(), Instant::now());
        let late = now + LONGEST;
        // Its marks tell of prompts alone.
        fit.go_on(now);
        fit.settle();
        fit.enter(now);
        fit.ask(size(80));
        fit.end_row();
        assert_eq!((fit.take(true, now), fit.take(true, late)), (None, Some(size(80))));

        // It's inside a command of a shell that tells of each.
        fit.end(now);
        fit.run(now);
        fit.go_on(now);
        fit.settle();
        fit.enter(now);
        fit.ask(size(90));
        fit.end_row();
        assert_eq!((fit.take(true, now), fit.take(true, late)), (None, Some(size(90))));

        // It tells when a command ends and not when one begins: the longer wait runs out once.
        with_a_line(&mut fit, 100, now);
        fit.end_row();
        assert_eq!((fit.take(true, late), fit.take(true, now + SLOWEST)), (None, Some(size(100))));
        with_a_line(&mut fit, 110, now);
        fit.end_row();
        assert_eq!(fit.take(true, late), Some(size(110)), "and no more");
        fit.run(now);
        with_a_line(&mut fit, 120, now);
        fit.end_row();
        assert_eq!(fit.take(true, late), None, "until it says that it runs one");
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
