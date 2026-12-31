//! The offer to go on with a conversation: a line typed at the prompt of a shell that somebody opened by going there,
//! and never sent. It isn't a draft of anybody, so it goes away when something else is typed there.

use std::time::{Duration, Instant};

use rustix::termios::{LocalModes, tcgetattr, tcgetpgrp};
use sofya_panes::Conversation;

use super::{Giver, Line, Session};
use crate::{Outcome, conversation::Offer, turn::Runs};

/// Control U, which drops the whole line in every shell that edits it.
const ERASE: &[u8] = b"\x15";
/// How long the shell has to be silent before the line comes. One that has just read an early Enter still seems to be
/// at its prompt, and would show the line twice.
const STILL: Duration = Duration::from_millis(50);

impl Session<'_> {
    /// Types the line if it's due and the shell reads.
    pub(super) fn offer(&mut self) -> Outcome<()> {
        if self.talk.offer != Offer::Due || self.printed.elapsed() < STILL || !self.reads_a_line() {
            return Ok(());
        }
        let is_open = self.talk.conversation.as_ref().is_some_and(Conversation::is_open);
        if self.talk.is_held(is_open, Instant::now()) {
            return Ok(());
        }
        let Some(line) = self.talk.conversation.as_ref().filter(|_| !is_open).and_then(Conversation::line) else {
            // The conversation goes on elsewhere, or is gone.
            (self.talk.offer, self.talk.conversation) = (Offer::None, None);
            self.kept.note_conversation(None);
            return Ok(());
        };
        self.write_text(&line, Giver::Command)?;
        (self.talk.offer, self.talk.shown) = (Offer::Shown, Some(Instant::now()));
        Ok(())
    }

    pub(super) fn wait_to_offer(&self) -> Option<Duration> {
        let left = STILL.saturating_sub(self.printed.elapsed());
        // Nothing tells this server when an agent elsewhere ends, so it looks now and then.
        let left = if self.talk.waits_for_an_agent() { left.max(STILL) } else { left };
        (self.talk.offer == Offer::Due && !left.is_zero()).then_some(left)
    }

    /// Whether the shell is at its prompt and reads each key. What is typed before that shows twice.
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

    /// Notes which conversation goes on there.
    pub(super) fn follow_talk(&mut self, now: Instant) {
        // A command that ran one ends with it, or says why it didn't, so its output tells.
        let says_how = self.turn.runs == Runs::Command || self.turn.marks();
        self.talk.look(tcgetpgrp(&self.pty).ok(), says_how, now);
    }

    /// Whether this is an Enter from before the line was there: whoever woke the window with one Enter may press
    /// another.
    fn is_hasty(&self, bytes: &[u8]) -> bool {
        self.talk.offer == Offer::Due && self.line == Line::None && bytes == b"\r"
    }

    /// Somebody sent a line by hand or dropped one, unless it was such an early Enter.
    pub(super) fn move_on(&mut self) {
        if self.talk.offer == Offer::Due {
            return;
        }
        self.talk.move_on();
        self.kept.note_conversation(self.talk.conversation.as_ref());
    }

    /// Before something is typed by hand: a letter right after the line would spoil it, so it begins a new one. A space
    /// adds to the line, and an Enter, an arrow or the like is for it.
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

    /// Before a command types there, or somebody pastes: that's a text of its own, however it begins.
    pub(super) fn withdraw_offer(&mut self) {
        if self.talk.offer == Offer::Shown {
            self.outgoing.push(ERASE);
        }
        self.talk.offer = Offer::None;
    }
}
