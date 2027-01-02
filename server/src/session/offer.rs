//! The offer to go on with a conversation: a line typed at the prompt of a shell that somebody opened by going there,
//! and never sent. It isn't a draft of anybody, so it goes away when something else is typed there.

use std::time::{Duration, Instant, SystemTime};

use rustix::{
    process::{Pid, getpgid, test_kill_process},
    termios::{LocalModes, tcgetattr, tcgetpgrp},
};
use sofya_panes::{Conversation, Running};

use super::{Giver, Line, Session, commands::since_1970};
use crate::{
    Outcome,
    conversation::Offer,
    resume::{self, Way},
    turn::Runs,
};

/// Control U, which drops the whole line in every shell that edits it.
const ERASE: &[u8] = b"\x15";
/// How long the shell has to be silent before the line comes. One that has just read an Enter still seems to be at its
/// prompt, and would show the line twice.
const STILL: Duration = Duration::from_millis(50);

impl Session<'_> {
    /// Types the line if it's due and the shell reads.
    pub(super) fn offer(&mut self) -> Outcome<()> {
        if self.talk.offer != Offer::Due || self.printed.elapsed() < STILL || !self.reads_a_line() {
            return Ok(());
        }
        let is_open = self.talk.conversation.as_ref().is_some_and(|conversation| self.kept.list.is_open(conversation));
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
        let looks = self.talk.waits_for_an_agent() || self.may_be_late();
        let left = if looks { left.max(STILL) } else { left };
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
            && !self.may_be_late()
    }

    /// Whether the shell may have read an Enter from before its prompt and not have shown it yet, as on a busy machine.
    /// One that never marks its commands doesn't tell.
    fn may_be_late(&self) -> bool {
        !self.turn.is_unmarked() && self.turn.is_in_doubt(Instant::now())
    }

    /// Notes which conversation goes on there.
    pub(super) fn follow_talk(&mut self, now: Instant) {
        // A command that ran one ends with it, or says why it didn't, so its output tells.
        let says_how = self.turn.runs == Runs::Command || self.turn.marks();
        self.talk.look(self.leader, tcgetpgrp(&self.pty).ok(), says_how, now);
    }

    /// Takes the way back that a program reported. One that isn't in front only has a say about its own, and any other
    /// changes nothing, not even the time of the last one that counts. After some of those, no report is read any more.
    ///
    /// Only what was started here can sign a report, but any of that can, so this trusts no more of it than it needs.
    /// See `resume` for what is true to the token, and `Conversation::reported` for what is taken from the command.
    ///
    /// While an agent that tells by its files is in front, none counts: that agent never reports, and whatever it runs
    /// has the token and could name it.
    pub(super) fn hear_way_back(&mut self, body: &[u8]) {
        let now = since_1970(SystemTime::now()) / 1000;
        let Some(report) = self.token.as_ref().and_then(|token| resume::read(body, token, now)) else { return };
        let tells_by_files = |front: Pid| Running::of(front.as_raw_nonzero().get().unsigned_abs()).is_some();
        if tcgetpgrp(&self.pty).is_ok_and(tells_by_files) {
            return;
        }
        let Some(process) = Pid::from_raw(report.process).filter(|_| report.time >= self.reported) else { return };
        let is_in_front = self.runs_in_front(process);
        if !is_in_front && !self.talk.is_of(process) {
            // One that only says that it's over may be an agent that has just left, and changes nothing.
            self.strangers = self.strangers.saturating_add(u8::from(report.way.is_some()));
            if self.strangers >= resume::STRANGERS {
                self.token = None;
            }
            return;
        }
        self.reported = report.time;
        let conversation = report
            .way
            .filter(|way| is_in_front && self.is_in_its_folder(process, way))
            .and_then(|way| Conversation::reported(&way.command, process.as_raw_nonzero().get().unsigned_abs()));
        self.talk.report(process, conversation);
        self.kept.note_conversation(self.talk.conversation.as_ref());
    }

    /// Whether this is a process of this user, in front. The shell that was started here is no agent, though it's in
    /// front at its prompt: what was said of it would stay through every command, since it's never gone.
    fn runs_in_front(&self, process: Pid) -> bool {
        let is_shell = self.turn.runs != Runs::Command && self.leader == Some(process);
        let is_of_user = test_kill_process(process).is_ok(); // nobody may send a signal to another's
        let is_in_front =
            || getpgid(Some(process)).is_ok_and(|group| tcgetpgrp(&self.pty).is_ok_and(|front| front == group));
        !is_shell && is_of_user && is_in_front()
    }

    /// Whether its conversation is of the folder where the next shell will open, since an agent looks for it there.
    fn is_in_its_folder(&self, process: Pid, way: &Way) -> bool {
        let folder = |process: Pid| sofya_kernel::cwd(process.as_raw_nonzero().get().unsigned_abs());
        let its = way.folder.clone().or_else(|| folder(process));
        its.is_some_and(|its| self.leader.and_then(folder) == Some(its))
    }

    /// Whether this is an Enter from before the line was there: whoever woke the window with one Enter may press
    /// another.
    fn is_hasty(&self, bytes: &[u8]) -> bool {
        self.talk.offer == Offer::Due && self.line == Line::None && bytes == b"\r"
    }

    /// Whether an Enter now sends the line as it came. Whoever does that goes on with the conversation and isn't done with
    /// it: the agent takes a moment to be there, and if the server ends before that, the next shell has the line again.
    pub(super) fn is_offered(&self) -> bool {
        self.talk.offer == Offer::Shown
    }

    /// Somebody sent another line by hand or dropped one, unless it was such an early Enter.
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
