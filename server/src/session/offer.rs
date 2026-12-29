//! The line that goes on with a conversation, typed at the prompt of a shell that somebody opened by going there, and
//! never sent. It's nobody's draft: whoever types something else there, by hand or by a command, has it go away first.

use std::time::{Duration, Instant};

use rustix::termios::{LocalModes, tcgetattr, tcgetpgrp};
use sofya_panes::Conversation;

use super::{Giver, Line, Session};
use crate::{Outcome, conversation::Offer, turn::Runs};

/// Control U, which every shell that edits its line takes for "none of this".
const ERASE: &[u8] = b"\x15";
/// Nobody has read the line so soon: an Enter is one more of somebody who taps it while the shell opens.
const TO_READ: Duration = Duration::from_millis(400);

impl Session<'_> {
    /// Types it once the shell reads, if it's still due.
    pub(super) fn offer(&mut self) -> Outcome<()> {
        if self.talk.offer != Offer::Due || !self.reads_a_line() {
            return Ok(());
        }
        let Some(line) = self.talk.conversation.as_ref().and_then(Conversation::line) else {
            // It goes on elsewhere, or there's nothing left of it.
            (self.talk.offer, self.talk.conversation) = (Offer::None, None);
            self.kept.note_conversation(None);
            return Ok(());
        };
        self.write_text(&line, Giver::Command)?;
        (self.talk.offer, self.talk.shown) = (Offer::Shown, Some(Instant::now()));
        Ok(())
    }

    /// Whether the shell itself is at its prompt, and reads each key. What's typed before that shows twice.
    fn reads_a_line(&self) -> bool {
        let is_shell = tcgetpgrp(&self.pty).ok() == self.leader;
        let edits = || tcgetattr(&self.pty).is_ok_and(|tty| !tty.local_modes.contains(LocalModes::ICANON));
        is_shell
            && (self.turn.is_at_prompt() || self.turn.runs == Runs::Shell)
            && self.line == Line::None
            && self.outgoing.is_empty()
            && edits()
            && !self.is_unread()
    }

    /// Looks at which conversation goes on there.
    pub(super) fn follow_talk(&mut self, now: Instant) {
        // The command of a window that began with one ends with it, or says why it didn't, and that stays there.
        let says_how = self.turn.runs == Runs::Command || self.turn.marks();
        self.talk.look(tcgetpgrp(&self.pty).ok(), says_how, now);
    }

    /// An Enter before the line is there says nothing of it: it's the second of who woke the window with the first.
    fn is_hasty(&self, bytes: &[u8]) -> bool {
        self.talk.offer == Offer::Due && self.line == Line::None && bytes == b"\r"
    }

    /// Whether an Enter by hand comes too soon after the line to be for it. One after another, none of them is.
    pub(super) fn is_too_soon(&mut self) -> bool {
        let is_so = self.talk.offer == Offer::Shown && self.talk.shown.is_some_and(|shown| shown.elapsed() < TO_READ);
        if is_so {
            self.talk.shown = Some(Instant::now());
        }
        is_so
    }

    /// Somebody sent a line by hand, or let go of one, but for a hasty Enter.
    pub(super) fn move_on(&mut self) {
        if self.talk.offer == Offer::Due {
            return;
        }
        self.talk.move_on();
        self.kept.note_conversation(self.talk.conversation.as_ref());
    }

    /// Somebody types these by hand, and nothing of them is on its way yet. A letter right after the line would only spoil
    /// it, so that's the beginning of another one. A space goes on with it, and an Enter, an arrow or the like is for it.
    pub(super) fn touch_offer(&mut self, bytes: &[u8]) {
        if self.is_hasty(bytes) {
            return;
        }
        let begins = bytes.first().is_some_and(|first| *first > b' ' && *first != 0x7f);
        if self.talk.offer == Offer::Shown && begins {
            self.outgoing.push(ERASE);
        }
        self.talk.offer = Offer::None;
    }

    /// A command is about to type there, or somebody pastes something, which is a text of its own however it begins.
    pub(super) fn withdraw_offer(&mut self) {
        if self.talk.offer == Offer::Shown {
            self.outgoing.push(ERASE);
        }
        self.talk.offer = Offer::None;
    }
}
