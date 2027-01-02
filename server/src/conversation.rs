//! The conversation that somebody has with an agent in this shell: which one it is, whether it's over once the agent is
//! gone, and whether the line that goes on with it is at the prompt.
//!
//! It's over when the agent leaves because it was told to, and not when it's killed. A Mac that is turned off kills it
//! a moment before the shell or the server, and its user wasn't done with it.

use std::{
    mem,
    time::{Duration, Instant},
};

use rustix::process::{Pid, test_kill_process};
use sofya_panes::{Conversation, Running};

/// For a shell that doesn't tell how a command ended: the time that a Mac may take from one program to the next as it's
/// turned off.
const GRACE: Duration = Duration::from_secs(3);
/// Nobody reads the line this fast: such an Enter is one more from somebody who taps it while the shell opens.
const TO_READ: Duration = Duration::from_millis(400);

/// How long an agent may take to leave after its shell did. One that is still there after that goes on elsewhere.
const TO_LEAVE: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offer {
    #[default]
    None,
    /// It comes once the shell is ready.
    Due,
    Shown,
}

#[derive(Debug, Default)]
pub struct Talk {
    pub conversation: Option<Conversation>,
    pub offer: Offer,
    /// When the line came to the prompt, or when the last Enter came that was too early to be for it.
    pub shown: Option<Instant>,
    /// The last agent in front, and what its files said. None for one that reports by itself: that one also says when
    /// it's over, so if it leaves without a word it was killed.
    agent: Option<(Pid, Option<Running>)>,
    gone: Option<Instant>,
    /// Since when the line waits for an agent that still has the conversation.
    held: Option<Instant>,
    /// An Enter sent the line as it came, and what it runs hasn't ended yet.
    went_on: bool,
}

impl Talk {
    /// Begins with the conversation that was left there. `may_offer` is for a shell opened by somebody who goes there.
    pub fn new(conversation: Option<Conversation>, may_offer: bool) -> Self {
        let offer = if may_offer && conversation.is_some() { Offer::Due } else { Offer::None };
        Self { conversation, offer, ..Self::default() }
    }

    /// Looks at who is in front of this shell. `says_how` tells whether it will report how the command ended.
    pub fn look(&mut self, shell: Option<Pid>, front: Option<Pid>, says_how: bool, now: Instant) {
        if let Some((front, running)) = front.and_then(|front| Some((front, Running::of(number(front))?))) {
            let agent = (front, Some(running));
            if self.agent.as_ref() != Some(&agent) {
                self.conversation =
                    agent.1.as_ref().and_then(|running| running.conversation(number(front), shell.map(number)));
                self.agent = Some(agent);
            }
            self.gone = None;
        } else if !says_how && !self.reports() && self.is_gone() {
            let gone = *self.gone.get_or_insert(now);
            if now.saturating_duration_since(gone) >= GRACE {
                (self.conversation, self.agent, self.gone) = (None, None, None);
            }
        }
    }

    /// This process reported the way back to its conversation, or that there's none any more.
    pub fn report(&mut self, process: Pid, conversation: Option<Conversation>) {
        if conversation.is_some() {
            (self.conversation, self.agent, self.gone) = (conversation, Some((process, None)), None);
        } else if self.is_of(process) {
            (self.conversation, self.agent) = (None, None);
        }
    }

    /// Whether this process reported the conversation.
    pub fn is_of(&self, process: Pid) -> bool {
        self.agent == Some((process, None))
    }

    /// Whether the line has to wait. `is_open` tells whether an agent still has the conversation: the one from the
    /// shell before this.
    pub fn is_held(&mut self, is_open: bool, now: Instant) -> bool {
        self.held = is_open.then(|| self.held.unwrap_or(now));
        self.held.is_some_and(|since| now.saturating_duration_since(since) < TO_LEAVE)
    }

    pub const fn waits_for_an_agent(&self) -> bool {
        self.held.is_some()
    }

    pub fn wait(&self) -> Option<Duration> {
        self.gone.map(|gone| GRACE.saturating_sub(gone.elapsed()))
    }

    pub fn end(&mut self, code: Option<i32>) {
        let left_unseen = mem::take(&mut self.went_on) && self.agent.is_none();
        // A command that is only stopped is still there. And one that reports may end well when it's killed.
        if self.is_gone() && !self.reports() {
            (self.agent, self.gone) = (None, None);
            if code == Some(0) {
                self.conversation = None;
            }
        } else if left_unseen && code == Some(0) {
            // Whoever quits an agent before it was seen here is as done with it as after.
            self.conversation = None;
        }
    }

    /// Somebody sent the line as it came, so the conversation stays until what that runs tells more: an agent that is
    /// seen, or an end.
    pub const fn go_on(&mut self) {
        self.went_on = true;
    }

    /// Somebody sent another line to the shell, or dropped this one. If they never saw it, the next shell still offers
    /// it.
    pub fn move_on(&mut self) {
        if if self.agent.is_some() { self.is_gone() } else { self.shown.is_some() } {
            (self.conversation, self.agent, self.gone) = (None, None, None);
        }
    }

    /// Whether an Enter by hand comes too soon after the line to be for it. Of several in a row, all of them are.
    pub fn is_too_soon(&mut self, now: Instant) -> bool {
        let since = |shown| now.saturating_duration_since(shown);
        let is_so = self.offer == Offer::Shown && self.shown.is_some_and(|shown| since(shown) < TO_READ);
        if is_so {
            self.shown = Some(now);
        }
        is_so
    }

    const fn reports(&self) -> bool {
        matches!(self.agent, Some((_, None)))
    }

    fn is_gone(&self) -> bool {
        self.agent.as_ref().is_some_and(|(process, _)| test_kill_process(*process).is_err())
    }
}

const fn number(process: Pid) -> u32 {
    process.as_raw_nonzero().get().unsigned_abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_enter_is_for_the_line_once_it_was_there_for_a_moment_with_none_before() {
        let shown = Instant::now();
        let mut talk = Talk { offer: Offer::Shown, shown: Some(shown), ..Talk::default() };
        let mut last = shown;
        for _ in 0..8 {
            last += Duration::from_millis(399);
            assert!(talk.is_too_soon(last), "somebody taps it");
        }
        assert!(!talk.is_too_soon(last + TO_READ));
        let mut none = Talk { shown: Some(shown), ..Talk::default() };
        assert!(!none.is_too_soon(shown), "there's no line");
    }

    #[test]
    fn what_the_line_ran_is_over_if_it_ends_well_and_nothing_else_that_ends_is() {
        let mut talk = Talk { conversation: Some(Conversation::default()), ..Talk::default() };
        talk.end(Some(0));
        assert!(talk.conversation.is_some(), "the line never went on");
        talk.go_on();
        talk.end(Some(127));
        assert!(talk.conversation.is_some(), "it failed");
        talk.end(Some(0));
        assert!(talk.conversation.is_some(), "that was another command");
        talk.go_on();
        talk.report(rustix::process::getpid(), Some(Conversation::default()));
        talk.end(Some(0));
        assert!(talk.conversation.is_some(), "an agent that reports says so when it's over");
        talk.end(Some(0));
        assert!(talk.conversation.is_some(), "that was another command too");
        (talk.agent, talk.went_on) = (None, true);
        talk.end(Some(0));
        assert!(talk.conversation.is_none());
    }

    #[test]
    fn the_line_waits_for_an_agent_that_leaves_and_not_for_one_that_stays() {
        let (mut talk, begin) = (Talk::default(), Instant::now());
        assert!(!talk.is_held(false, begin));
        assert!(talk.is_held(true, begin));
        assert!(talk.is_held(true, begin + TO_LEAVE / 2));
        assert!(!talk.is_held(false, begin + TO_LEAVE / 2), "it left");
        assert!(talk.is_held(true, begin + TO_LEAVE));
        assert!(!talk.is_held(true, begin + TO_LEAVE * 2), "it goes on elsewhere");
    }
}
