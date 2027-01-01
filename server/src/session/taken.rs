//! Gives back what a program took and left when it was killed: the whole screen, and the keys in the form of Kitty's
//! protocol. Without this, what is typed at the next prompt would come out as codes.
//!
//! Most terminals, Ghostty too, leave it all as it is, since they only see what is printed. The server also sees the
//! processes. The end of one isn't enough, though: `tput smcup` changes the screen for the shell function that called
//! it, and ends. So only a program counts that was reading the keys itself when it took something.
//!
//! The shell then has its screen as it was. From the whole screen it only gets the last words of the program, such as
//! why an ssh ended, and what came after them, such as a prompt. `last_words.rs` tells them from the picture. Staying
//! on the whole screen would be worse than it looks: the next program to use it would erase all that was printed since.
//!
//! Who took something is whoever is in front when the server looks, which on a busy machine may be late. A function
//! that calls `tput smcup` and then a program that reads keys may lose its screen when that program ends.
//!
//! A shell may also ask for the keys itself, as bash does with ble.sh, and then run something before its prompt. If the
//! shell marks its commands, whoever comes in front after that took nothing. If the server only looks once that is there,
//! it still takes it for the one that asked, and `tidy` undoes what the shell asked for until its next prompt.

use std::{borrow::Cow, mem};

use libghostty_vt::{key::KittyKeyFlags, mode::Mode, screen::Screen};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    process::Pid,
    termios::{LocalModes, OutputModes, tcgetattr, tcgetpgrp},
};

use super::{Asker, Effects, Session, TIDY, Told, is_gone};
use crate::{
    Outcome,
    last_words::{LastWords, Left, at_the_left, ends_at_the_left, to_show_again},
    watched::LAST_LOOK,
};

/// How a program says that it can tell a paste from typing.
const PASTES: &[u8] = b"\x1b[?2004h";

/// Who took each, if it's known. Each screen has its own state of the keys. Here it's that of the shell's screen, since
/// the other one goes with the whole screen.
#[derive(Default)]
pub(super) struct Taken {
    screen: Option<Asker>,
    keys: Option<Asker>,
    /// Who else may have asked for the keys that are on.
    otherwise: Otherwise,
    /// At the last look, a program had the whole screen.
    is_whole: bool,
    words: LastWords,
    /// The group that was in front when marked pastes were asked for, while they're on. Output that stays behind a
    /// program that ended says nothing of the next one.
    pastes: Option<Pid>,
    /// Nothing more was left to read after that.
    pub(super) is_all_read: bool,
    /// The program that had the whole screen was killed, and may have left the terminal in a mode where a line feed
    /// doesn't go back to the left. The shell hasn't undone that yet.
    pub(super) is_uneven: bool,
}

/// Whose the keys are when no program is known to have taken them.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Otherwise {
    #[default]
    Unknown,
    /// The shell was in front when they were seen with nobody to have taken them, and nothing says otherwise yet.
    Shells,
    /// They were still on when a command began. Shells that ask for them turn them off before that, so a program may have
    /// asked and died before the server looked. They go with the next program that ends.
    Abandoned,
}

impl Session<'_> {
    /// Notes who took what since the last look.
    pub(super) fn note_taken(&mut self) -> Outcome<()> {
        // For one that asked in other words than `PASTES`, or whose words came in two parts.
        if !self.terminal.mode(Mode::BRACKETED_PASTE)? {
            self.taken.pastes = None;
        } else if self.taken.pastes.is_none() {
            self.taken.pastes = tcgetpgrp(&self.pty).ok();
        }
        let is_whole = self.terminal.active_screen()? == Screen::Alternate;
        let takes_screen = is_whole && !self.taken.is_whole;
        self.taken.is_whole = is_whole;
        if !is_whole {
            (self.taken.screen, self.taken.words) = (None, LastWords::default());
        }
        let has_keys = self.terminal.kitty_keyboard_flags()? != KittyKeyFlags::DISABLED;
        if !is_whole && !has_keys {
            (self.taken.keys, self.taken.otherwise) = (None, Otherwise::Unknown);
        }
        let is_free = self.taken.keys.is_none() && self.taken.otherwise != Otherwise::Shells;
        let takes_keys = !is_whole && has_keys && is_free;
        let reads_keys = || tcgetattr(&self.pty).is_ok_and(|tty| !tty.local_modes.contains(LocalModes::ICANON));
        // Asked first: once the shell is back in front, it reads the keys too.
        if !(takes_screen || takes_keys) || !reads_keys() {
            return Ok(());
        }
        let front = tcgetpgrp(&self.pty).ok();
        let taker = self.asker(front);
        if takes_screen {
            self.taken.screen = taker;
        } else {
            self.taken.keys = taker;
            // In a shell that never marks where a command begins, nothing would tell later that they were abandoned. One
            // that only marks its prompt isn't told apart here.
            let may_be_shells = self.taken.otherwise == Otherwise::Unknown && self.turn.marks();
            if may_be_shells && front.is_some() && front == self.leader {
                self.taken.otherwise = Otherwise::Shells;
            }
        }
        Ok(())
    }

    /// The shell says that a command begins.
    pub(super) fn note_command(&mut self) -> Outcome<()> {
        let has_keys = self.terminal.kitty_keyboard_flags()? != KittyKeyFlags::DISABLED;
        self.taken.otherwise = if has_keys { Otherwise::Abandoned } else { Otherwise::Unknown };
        Ok(())
    }

    /// Gives the shell back what a program took, once that is gone. If possible before the first words of the shell:
    /// `next` has output that was read and not shown yet. Returns what is left of it to show.
    pub(super) fn give_back<'b>(&mut self, next: Option<&'b [u8]>) -> Outcome<Cow<'b, [u8]>> {
        let words = next.unwrap_or_default();
        let as_they_are = Ok(words.into());
        if self.taken.screen.is_none() && self.taken.keys.is_none() {
            return as_they_are;
        }
        let is_whole = self.terminal.active_screen()? == Screen::Alternate;
        let taker = if is_whole { self.taken.screen } else { self.taken.keys };
        let Some(taker) = taker.filter(|taker| self.has_ended(taker.group)) else { return as_they_are };
        // The last output of the program may be in there, and give it all back.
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
        let Left { reason, rest, is_apart } = self.taken.words.take(self.size.rows.into());
        self.leave_screen()?;
        // If the program that had the keys before is still there, it keeps the rest too.
        if self.taken.keys.is_none_or(|taker| self.has_ended(taker.group)) {
            self.tidy()?;
        }
        self.stale = true;
        self.watched.stir();
        if !is_whole {
            return as_they_are;
        }
        if is_apart {
            self.go_to_new_line()?;
        }
        self.say_last(&reason)?;
        // Some of it was shown on the whole screen already, and some may be new.
        let seen = rest.len().saturating_sub(words.len());
        let (seen, new) = rest.split_at_checked(seen).unwrap_or_default();
        self.taken.is_uneven = true;
        let seen = self.put_at_the_left(seen.into());
        self.say_again(&seen)?;
        Ok(new.to_vec().into())
    }

    /// Has each line begin at the left after a program that left the terminal otherwise: see `at_the_left`. In the
    /// usual mode this changes nothing.
    pub(super) fn put_at_the_left<'b>(&mut self, words: Cow<'b, [u8]>) -> Cow<'b, [u8]> {
        if !self.taken.is_uneven {
            return words;
        }
        self.taken.is_uneven = ends_at_the_left(&words).is_none();
        at_the_left(&words).into()
    }

    /// Whether the shell has undone that, for one that doesn't mark its prompts. Nothing is left to read, so everything
    /// from before was read too. From now on, a program that uses that mode did ask for it.
    pub(super) fn is_even_again(&self) -> bool {
        let goes_left = OutputModes::OPOST | OutputModes::ONLCR;
        self.taken.is_uneven && tcgetattr(&self.pty).is_ok_and(|tty| tty.output_modes.contains(goes_left))
    }

    /// Writes the last words of a program on the shell's screen, in lines of their own.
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

    /// Shows on the shell's screen what was on the whole one, with its marks in their new places. Its reports were
    /// taken the first time.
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

    /// Keeps what is printed on the whole screen: see `LastWords::add`.
    pub(super) fn note_words(&mut self, bytes: &[u8], is_still: bool) {
        // A shell that knows pastes asks at each prompt, and so takes them over from a program that left them on.
        if bytes.windows(PASTES.len()).any(|part| part == PASTES) {
            self.taken.pastes = tcgetpgrp(&self.pty).ok();
        }
        let starts = mem::take(&mut self.taken.is_all_read);
        if self.taken.is_whole {
            self.taken.words.add(bytes, starts, is_still);
        }
    }

    /// Nothing more was left to read. Whether the program is still there counts now, since the shell may print a moment
    /// later.
    pub(super) fn note_all_read(&mut self) {
        if !mem::replace(&mut self.taken.is_all_read, true) {
            self.own_words();
        }
    }

    /// Whether the program in front can tell a paste from typing: it's the one that said so. The code for that is on
    /// until somebody turns it off, and any output can have it: a file that was printed, an ssh that ended badly.
    pub(super) fn knows_pastes(&self) -> Outcome<bool> {
        let is_front = |group| tcgetpgrp(&self.pty) == Ok(group);
        Ok(self.terminal.mode(Mode::BRACKETED_PASTE)? && self.taken.pastes.is_some_and(is_front))
    }

    fn is_taker_there(&self) -> bool {
        let taker = self.taken.screen.map(|taker| taker.group).or(self.leader);
        self.taken.is_whole && taker.is_some_and(|taker| tcgetpgrp(&self.pty) == Ok(taker) && !is_gone(taker))
    }

    /// While the program is there, or has ended and the shell doesn't know yet, all that was read is its own. Not checked
    /// at each read, which would take longer than reading.
    pub(super) fn own_words(&mut self) {
        if self.is_taker_there() {
            self.taken.words.own();
        }
    }

    /// What a program said wasn't its last words if it went on for a while.
    pub(super) fn forget_words(&mut self) {
        if self.printed.elapsed() >= LAST_LOOK && self.is_taker_there() {
            self.taken.words = LastWords::default();
        }
    }

    pub(super) fn last_words(&mut self) -> Vec<u8> {
        self.taken.words.own();
        self.taken.words.take(self.size.rows.into()).reason
    }

    /// Goes back to the shell's screen, where the next program finds the usual keys.
    pub(super) fn leave_screen(&mut self) -> Outcome<()> {
        if self.terminal.active_screen()? == Screen::Alternate {
            // Only the first of these puts the cursor back. In the others that would still move it.
            let modes = if self.terminal.mode(Mode::ALT_SCREEN_SAVE)? { "1049" } else { "47;1047" };
            self.terminal.vt_write(format!("\x1b[=0u\x1b[?{modes}l").as_bytes());
            self.bring_title_back()?;
            self.image_files.drop_images(&mut self.terminal)?;
        }
        (self.taken.is_whole, self.taken.words) = (false, LastWords::default());
        Ok(())
    }

    /// Undoes the rest, and leaves the cursor where it is. The saved cursor is the program's, which may still use it.
    pub(super) fn tidy(&mut self) -> Outcome<()> {
        let [column, row] = [self.terminal.cursor_x()?, self.terminal.cursor_y()?].map(|place| place + 1);
        self.terminal.vt_write(format!("{TIDY}\x1b[{row};{column}H").as_bytes());
        self.held_since = None;
        Ok(())
    }

    pub(super) fn has_words(&self) -> bool {
        let mut waiting = [PollFd::new(&self.pty, PollFlags::IN)];
        poll(&mut waiting, Some(&Timespec::default())).is_ok_and(|ready| ready > 0)
    }
}

/// Whether the last output of a program gives the whole screen back. What it draws before that isn't for the shell's
/// screen.
fn leaves(words: &[u8]) -> bool {
    [&b"1049l"[..], b"1047l", b"?47l", b"\x1bc"].iter().any(|end| words.windows(end.len()).any(|word| word == *end))
}
