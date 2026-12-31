//! What a program takes for itself while it runs, and gives back when it ends: the whole screen, and the keys written as
//! Kitty's protocol has them. One that is killed gives nothing back, and what is typed at the prompt after it would come
//! out as codes.
//!
//! Ghostty leaves it all as it is, and so do most terminals: they only see what is printed. The server also sees which
//! programs there are. By their end alone it would be wrong, though: `tput smcup` changes the screen for the function of a
//! shell that called it, and ends. So what counts is a program that read the keys by itself when it took something.
//!
//! The shell has its screen as it was, as when a program leaves by itself. Of what was on the whole one, only the last words
//! of the program go there, as the reason why an ssh ended, and what came after them: a prompt, if it came before anybody
//! could tell. `last_words.rs` tells these from the picture. To stay on the whole screen would be worse than it looks: the
//! next program that has it takes away all that was printed since.
//!
//! Who took it is who is in front when the server looks. With every core busy that may be late: a function that calls
//! `tput smcup` and then a program that reads keys may lose its screen when that one ends.

use std::{borrow::Cow, mem};

use libghostty_vt::{key::KittyKeyFlags, mode::Mode, screen::Screen};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    termios::{LocalModes, OutputModes, tcgetattr, tcgetpgrp},
};

use super::{Asker, Effects, Session, TIDY, Told};
use crate::{
    Outcome,
    last_words::{LastWords, Left, at_the_left, ends_at_the_left, to_show_again},
    watched::LAST_LOOK,
};

/// Who took each, if it's known. Each of the two screens has its own keys, and here they are those of the shell's: the
/// others go with the whole screen.
#[derive(Default)]
pub(super) struct Taken {
    screen: Option<Asker>,
    keys: Option<Asker>,
    /// The whole screen was somebody's at the last look.
    is_whole: bool,
    /// What was printed there since then.
    words: LastWords,
    /// There was nothing more to read after the last of it.
    pub(super) is_all_read: bool,
    /// The one that had the whole screen was killed, and may have left the terminal so that a line goes on right below where the
    /// last one ended. What comes meanwhile is of a shell that has yet to undo that.
    is_uneven: bool,
}

impl Session<'_> {
    /// Writes down who took what since the last look.
    pub(super) fn note_taken(&mut self) -> Outcome<()> {
        let is_whole = self.terminal.active_screen()? == Screen::Alternate;
        let takes_screen = is_whole && !self.taken.is_whole;
        self.taken.is_whole = is_whole;
        if !is_whole {
            (self.taken.screen, self.taken.words) = (None, LastWords::default());
        }
        let has_keys = self.terminal.kitty_keyboard_flags()? != KittyKeyFlags::DISABLED;
        if !is_whole && !has_keys {
            self.taken.keys = None;
        }
        let takes_keys = !is_whole && has_keys && self.taken.keys.is_none();
        let reads_keys = || tcgetattr(&self.pty).is_ok_and(|tty| !tty.local_modes.contains(LocalModes::ICANON));
        // Asked before who it is: the shell reads the keys too, once it's back in front.
        if !(takes_screen || takes_keys) || !reads_keys() {
            return Ok(());
        }
        let taker = self.asker(tcgetpgrp(&self.pty).ok());
        if takes_screen {
            self.taken.screen = taker;
        } else {
            self.taken.keys = taker;
        }
        Ok(())
    }

    /// Gives the shell back what a program took and is no longer there to give. If it can, before the first words of the
    /// shell: `next` are those that have yet to be shown, if they were read. Returns what's left of them to show.
    pub(super) fn give_back<'b>(&mut self, next: Option<&'b [u8]>) -> Outcome<Cow<'b, [u8]>> {
        let words = next.unwrap_or_default();
        let as_they_are = Ok(words.into());
        if self.taken.screen.is_none() && self.taken.keys.is_none() {
            return as_they_are;
        }
        let is_whole = self.terminal.active_screen()? == Screen::Alternate;
        let taker = if is_whole { self.taken.screen } else { self.taken.keys };
        let Some(taker) = taker.filter(|taker| self.has_ended(taker.group)) else { return as_they_are };
        // The last words of the program may be there too, and give it all back.
        let may_leave = next.map_or_else(|| self.has_words(), |words| is_whole && leaves(words));
        if may_leave {
            return as_they_are;
        }
        // The next program has the whole screen only if it asked for it too.
        let heir = if is_whole && !self.taken.words.is_taken_again() { None } else { self.heir(taker) };
        if is_whole {
            self.taken.screen = heir;
        } else {
            self.taken.keys = heir;
        }
        if heir.is_some() {
            return as_they_are;
        }
        let Left { reason, rest } = self.taken.words.take(self.size.rows.into());
        self.leave_screen()?;
        // Who had the keys before it, if it's still there, has the rest too.
        if self.taken.keys.is_none_or(|taker| self.has_ended(taker.group)) {
            self.tidy()?;
        }
        self.stale = true;
        self.watched.stir();
        if !is_whole {
            return as_they_are;
        }
        self.say_last(&reason)?;
        // Some of it was on the whole screen already, and some may have yet to be seen for the first time.
        let seen = rest.len().saturating_sub(words.len());
        let (seen, new) = rest.split_at_checked(seen).unwrap_or_default();
        self.taken.is_uneven = true;
        let seen = self.put_at_the_left(seen.into());
        self.say_again(&seen)?;
        Ok(new.to_vec().into())
    }

    /// Has each line of a shell begin at the left, after a program that left it otherwise. See `at_the_left`: where a line goes
    /// there by itself nothing changes.
    pub(super) fn put_at_the_left<'b>(&mut self, words: Cow<'b, [u8]>) -> Cow<'b, [u8]> {
        if !self.taken.is_uneven {
            return words;
        }
        self.taken.is_uneven = ends_at_the_left(&words).is_none();
        at_the_left(&words).into()
    }

    /// Whether that was undone, for a shell that doesn't mark its prompts. Asked before a look at what it says: all that was
    /// printed until then is in that look, if nothing is left to read after it.
    pub(super) fn is_even_again(&self) -> bool {
        let goes_left = OutputModes::OPOST | OutputModes::ONLCR;
        self.taken.is_uneven && tcgetattr(&self.pty).is_ok_and(|tty| tty.output_modes.contains(goes_left))
    }

    /// From now on a program that has a line go on below the last one did ask for that.
    pub(super) const fn note_even(&mut self) {
        if self.taken.is_all_read {
            self.taken.is_uneven = false;
        }
    }

    /// Writes the last words of a program on the screen of the shell, in lines of their own.
    pub(super) fn say_last(&mut self, reason: &[u8]) -> Outcome<()> {
        if !reason.is_empty() {
            self.go_to_new_line()?;
            self.terminal.vt_write(reason);
            self.terminal.vt_write(b"\x1b[0m");
            self.go_to_new_line()?;
        }
        Ok(())
    }

    fn go_to_new_line(&mut self) -> Outcome<()> {
        if self.terminal.cursor_x()? > 0 {
            self.terminal.vt_write(b"\r\n");
        }
        Ok(())
    }

    /// Shows what was on the whole screen on that of the shell, with the marks at their places there. What they say was heard then.
    fn say_again(&mut self, bytes: &[u8]) -> Outcome<()> {
        let bytes = to_show_again(bytes);
        let mut bytes = &*bytes;
        while !bytes.is_empty() {
            bytes = self.image_files.write(&mut self.terminal, bytes)?;
            for told in mem::take(&mut self.terminal.effect_handler_mut::<Effects>()?.told) {
                if let Told::Mark(mark) = told {
                    self.place_mark(mark)?;
                }
            }
        }
        Ok(())
    }

    /// Keeps what's printed on the whole screen, before it's shown there. See `LastWords::add`.
    pub(super) fn note_words(&mut self, bytes: &[u8], is_still: bool) {
        let starts = mem::take(&mut self.taken.is_all_read);
        if self.taken.is_whole {
            self.taken.words.add(bytes, starts, is_still);
        }
    }

    /// Whether the program that has the whole screen is still the one in front.
    fn is_taker_there(&self) -> bool {
        let taker = self.taken.screen.map(|taker| taker.group).or(self.leader);
        self.taken.is_whole && tcgetpgrp(&self.pty).ok() == taker
    }

    /// If the program is still there after something was read, that's its own. Not asked for each thing that's read: that takes
    /// longer than to read it.
    pub(super) fn own_words(&mut self) {
        if self.is_taker_there() {
            self.taken.words.own();
        }
    }

    /// What a program said and then went on for a while weren't its last words.
    pub(super) fn forget_words(&mut self) {
        if self.printed.elapsed() >= LAST_LOOK && self.is_taker_there() {
            self.taken.words = LastWords::default();
        }
    }

    /// Those of the command that ran instead of a shell, which has ended.
    pub(super) fn last_words(&mut self) -> Vec<u8> {
        self.taken.words.own();
        self.taken.words.take(self.size.rows.into()).reason
    }

    /// Back to the screen of the shell. The one that had it whole keeps no keys for the next program there.
    pub(super) fn leave_screen(&mut self) -> Outcome<()> {
        if self.terminal.active_screen()? == Screen::Alternate {
            // Only the first of these goes back to where the cursor was. On the other screen it would still move it.
            let modes = if self.terminal.mode(Mode::ALT_SCREEN_SAVE)? { "1049" } else { "47;1047" };
            self.terminal.vt_write(format!("\x1b[=0u\x1b[?{modes}l").as_bytes());
            self.bring_title_back()?;
            self.drop_images()?;
        }
        (self.taken.is_whole, self.taken.words) = (false, LastWords::default());
        Ok(())
    }

    /// Undoes the rest, with the cursor where it is. The one that was saved is the program's, which may have yet to use it.
    pub(super) fn tidy(&mut self) -> Outcome<()> {
        let [column, row] = [self.terminal.cursor_x()?, self.terminal.cursor_y()?].map(|place| place + 1);
        self.terminal.vt_write(format!("{TIDY}\x1b[{row};{column}H").as_bytes());
        self.held_since = None;
        Ok(())
    }

    /// Whether something was printed that nobody has read.
    fn has_words(&self) -> bool {
        let mut waiting = [PollFd::new(&self.pty, PollFlags::IN)];
        poll(&mut waiting, Some(&Timespec::default())).is_ok_and(|ready| ready > 0)
    }
}

/// Whether these words, the last ones of a program, give the whole screen back. What it draws before that isn't for the
/// screen of the shell.
fn leaves(words: &[u8]) -> bool {
    [&b"1049l"[..], b"1047l", b"?47l", b"\x1bc"].iter().any(|end| words.windows(end.len()).any(|word| word == *end))
}
