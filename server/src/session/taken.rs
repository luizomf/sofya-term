//! What a program takes for itself while it runs, and gives back when it ends: the whole screen, and the keys written as
//! Kitty's protocol has them. One that is killed gives nothing back, and what is typed at the prompt after it would come
//! out as codes.
//!
//! Ghostty leaves it all as it is, and so do most terminals: they only see what is printed. The server also sees which
//! programs there are. By their end alone it would be wrong, though: `tput smcup` changes the screen for the function of a
//! shell that called it, and ends. So what counts is a program that read the keys by itself when it took something.
//!
//! What was on the whole screen goes to that of the shell, above the prompt: the reason why an ssh ended is there, and the
//! prompt too, if it came before anybody could tell. To stay there would be worse than it looks: the next program that has
//! the whole screen takes away all that was printed since.
//!
//! Who took it is who is in front when the server looks. With every core busy that may be late: a function that calls
//! `tput smcup` and then a program that reads keys may lose its screen when that one ends.

use libghostty_vt::{key::KittyKeyFlags, mode::Mode, screen::Screen};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    termios::{LocalModes, tcgetattr, tcgetpgrp},
};

use super::{Asker, Session, TIDY};
use crate::{Outcome, words};

/// Who took each, if it's known. Each of the two screens has its own keys, and here they are those of the shell's: the
/// others go with the whole screen.
#[derive(Default)]
pub(super) struct Taken {
    screen: Option<Asker>,
    keys: Option<Asker>,
    /// The whole screen was somebody's at the last look.
    is_whole: bool,
}

impl Session<'_> {
    /// Writes down who took what since the last look.
    pub(super) fn note_taken(&mut self) -> Outcome<()> {
        let is_whole = self.terminal.active_screen()? == Screen::Alternate;
        let takes_screen = is_whole && !self.taken.is_whole;
        self.taken.is_whole = is_whole;
        if !is_whole {
            self.taken.screen = None;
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
    /// shell, which then go below what the program left: `next` are those that have yet to be shown, if they were read.
    pub(super) fn give_back(&mut self, next: Option<&[u8]>) -> Outcome<()> {
        if self.taken.screen.is_none() && self.taken.keys.is_none() {
            return Ok(());
        }
        let is_whole = self.terminal.active_screen()? == Screen::Alternate;
        let taker = if is_whole { self.taken.screen } else { self.taken.keys };
        let Some(taker) = taker.filter(|taker| self.has_ended(taker.group)) else { return Ok(()) };
        // The last words of the program may be there too, and give it all back.
        let may_leave = next.map_or_else(|| self.has_words(), |words| is_whole && leaves(words));
        if may_leave {
            return Ok(());
        }
        let heir = self.heir(taker);
        if is_whole {
            self.taken.screen = heir;
        } else {
            self.taken.keys = heir;
        }
        if heir.is_some() {
            return Ok(());
        }
        let left = if is_whole { words::before_cursor(&self.terminal)? } else { String::new() };
        let (column, is_full) = (self.terminal.cursor_x()?, self.terminal.is_cursor_pending_wrap()?);
        self.leave_screen()?;
        // Who had the keys before it, if it's still there, has the rest too.
        if self.taken.keys.is_none_or(|taker| self.has_ended(taker.group)) {
            self.tidy()?;
        }
        if !left.is_empty() {
            let begin = if self.terminal.cursor_x()? == 0 { "" } else { "\r\n" };
            // A prompt goes on where it was.
            let end = if column == 0 || next.is_some() {
                "\r\n".into()
            } else if is_full {
                String::new()
            } else {
                format!("\x1b[{}G", column + 1)
            };
            self.terminal.vt_write(format!("{begin}{}\x1b[0m{end}", left.replace('\n', "\r\n")).as_bytes());
        }
        self.stale = true;
        self.watched.stir();
        Ok(())
    }

    /// Back to the screen of the shell. The one that had it whole keeps no keys for the next program there.
    pub(super) fn leave_screen(&mut self) -> Outcome<()> {
        if self.terminal.active_screen()? == Screen::Alternate {
            // Only the first of these goes back to where the cursor was. On the other screen it would still move it.
            let modes = if self.terminal.mode(Mode::ALT_SCREEN_SAVE)? { "1049" } else { "47;1047" };
            self.terminal.vt_write(format!("\x1b[=0u\x1b[?{modes}l").as_bytes());
            self.bring_title_back()?;
        }
        self.taken.is_whole = false;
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
