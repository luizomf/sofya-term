//! What the last command printed, copied by a key, and the few words that a window says for a moment.

use std::time::{Duration, Instant};

use sofya_wire::{Capture, Part, Request};

use super::TerminalWindow;
use crate::{system, tab::one_line};

/// How long those words stay, unless a key is pressed before.
const READING: Duration = Duration::from_secs(2);

impl TerminalWindow {
    /// Asks for it. It's in the clipboard once it comes.
    pub(super) fn copy_output(&mut self) {
        if self.view().knows_commands() {
            self.send(&Request::Capture(Capture { part: Part::Output, joined: true, colored: false }));
        } else if self.view().notice().is_none() {
            self.remark("nothing to copy: this shell is from an older Sofya, until sofya respawn-window".into());
        }
    }

    /// It came, or why there's none did. What's in the clipboard stays when there's nothing to put in its place.
    pub(super) fn take_output(&mut self, output: &Result<(String, bool), String>, shows: bool) {
        let copied = output.as_ref().ok().filter(|(text, _)| !text.trim().is_empty());
        let took = copied.is_none_or(|(text, _)| system::copy(text));
        if shows {
            self.remark(if took { describe(output) } else { "the clipboard didn't take it".into() });
        }
    }

    /// Says this where the window says why there's nothing to type in, for a moment.
    pub(super) fn remark(&mut self, words: String) {
        self.remark = Some((words, Instant::now() + READING));
        self.show_notice();
    }

    /// Takes it away if it was there for long enough, or `now`.
    pub fn end_remark(&mut self, now: bool) {
        if self.remark.take_if(|(_, until)| now || *until <= Instant::now()).is_some() {
            self.show_notice();
        }
    }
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
