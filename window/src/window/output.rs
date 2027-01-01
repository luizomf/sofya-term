//! Copies the output of the last command, and shows a remark for a moment.

use std::time::{Duration, Instant};

use sofya_wire::{Capture, Part, Request};

use super::TerminalWindow;
use crate::{
    keys::{HINTS, MAC},
    link::OLDER,
    system,
    tab::one_line,
};

/// How long a remark stays, unless a key is pressed.
const READING: Duration = Duration::from_secs(2);
/// For who opens Sofya for the first time. There's no second time, so it waits for somebody to be there, and goes with
/// their first key.
const GREETING: Duration = Duration::from_hours(24);
/// How long somebody waits for what they copied.
const LONGEST: Duration = Duration::from_secs(5);

impl TerminalWindow {
    /// Asks for the output of the last command. The answer goes to the clipboard.
    pub(super) fn copy_output(&mut self) {
        if self.view().knows_outputs() {
            self.view_mut().owes_output = Some(Instant::now());
            self.send(&Request::Capture(Capture { part: Part::Output, joined: true, colored: false }));
        } else if self.view().notice().is_none() {
            self.remark(describe(&Err(OLDER.into())));
        }
    }

    /// Copies the output, or says why there is none, if its user still waits. Without an output the clipboard stays as
    /// it is.
    pub(super) fn take_output(&mut self, output: &Result<(String, bool), String>, since: Option<Instant>, shows: bool) {
        if !waits(since, shows) {
            return;
        }
        let copied = output.as_ref().ok().filter(|(text, _)| !text.trim().is_empty());
        let took = copied.is_none_or(|(text, _)| system::copy(text));
        self.remark(if took { describe(output) } else { "the clipboard didn't take it".into() });
    }

    /// Shows these words for a moment, where the reason shows when a pane has no shell.
    pub fn remark(&mut self, words: String) {
        self.remark_for(words, READING);
    }

    fn remark_for(&mut self, words: String, time: Duration) {
        self.remark = Some((words, Instant::now() + time));
        self.show_notice();
    }

    /// Tells somebody new what Sofya does that other terminals don't, and where the rest is.
    pub fn greet(&mut self) {
        self.remark_for(greeting(), GREETING);
    }

    /// Takes the remark away if it was there long enough, or at once if `now`.
    pub fn end_remark(&mut self, now: bool) {
        if self.remark.take_if(|(_, until)| now || *until <= Instant::now()).is_some() {
            self.show_notice();
        }
    }
}

/// Whether somebody who asked for a copy then still waits for it. After a while they may have copied something else
/// elsewhere.
pub fn waits(since: Option<Instant>, shows: bool) -> bool {
    shows && since.is_some_and(|since| since.elapsed() < LONGEST)
}

fn greeting() -> String {
    let [_, panel, _] = HINTS;
    let rest = if MAC { "The menus have the rest." } else { "For all the keys, type sofya list-keys." };
    format!("Close this window, and what runs in it goes on. {panel} finds it again. {rest}")
}

fn describe(output: &Result<(String, bool), String>) -> String {
    match output {
        Err(why) => format!("nothing to copy: {}", one_line(why)),
        Ok((text, _)) if text.trim().is_empty() => "nothing to copy: the last command printed nothing".into(),
        Ok((text, is_cut)) => {
            let lines = match text.lines().count() {
                1 => "1 line".into(),
                lines => format!("{lines} lines"),
            };
            let lost = if *is_cut { ", without the beginning, which is lost" } else { "" };
            format!("copied {lines} of the last command{lost}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_late_or_when_its_user_went_elsewhere_is_copied_no_more() {
        let now = Instant::now();
        assert!(waits(Some(now), true));
        assert!(!waits(Some(now), false) && !waits(None, true) && !waits(now.checked_sub(LONGEST), true));
    }

    #[test]
    fn whoever_copies_an_output_reads_what_came_of_it() {
        for (output, said) in [
            (Ok(("one".into(), false)), "copied 1 line of the last command"),
            (
                Ok(("one\n\ntwo".into(), true)),
                "copied 3 lines of the last command, without the beginning, which is lost",
            ),
            (Ok((" \n".into(), false)), "nothing to copy: the last command printed nothing"),
            (Err("a program\nhas the screen".into()), "nothing to copy: a program has the screen"),
        ] {
            assert_eq!(describe(&output), said);
        }
    }
}
