//! The conversation that somebody has with an agent in this shell: which one it is while it goes on, whether it's over
//! once the agent is gone, and whether the line that goes on with it is at the prompt.
//!
//! They're done with it when the agent leaves as it's told to, and not when it's made to end. A Mac that's turned off ends
//! it a moment before the shell or the server, and then it's still what they were at.

use std::time::{Duration, Instant};

use rustix::process::{Pid, test_kill_process};
use sofya_panes::{Agent, Conversation};

/// For a shell that doesn't say how a command ended: as long as a Mac that's turned off may take from one program to the
/// next.
const GRACE: Duration = Duration::from_secs(3);
/// Nobody has read the line so soon: an Enter is one more of somebody who taps it while the shell opens.
const TO_READ: Duration = Duration::from_millis(400);

/// How long an agent may take to leave after its shell did, and it has more to do then on a busy machine. One that is
/// still there after that goes on elsewhere.
const TO_LEAVE: Duration = Duration::from_secs(10);

/// The line that goes on with it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offer {
    #[default]
    None,
    /// Once the shell is ready for it.
    Due,
    /// It's at the prompt, and nobody touched it.
    Shown,
}

#[derive(Debug, Default)]
pub struct Talk {
    /// What there is to go on with.
    pub conversation: Option<Conversation>,
    pub offer: Offer,
    /// When its line came to the prompt of this shell, for its user to see, or the last Enter that was too early to be for it.
    pub shown: Option<Instant>,
    /// The one that was in front last, and what it said of itself.
    agent: Option<(Pid, Agent)>,
    gone: Option<Instant>,
    /// Since when its line waits for an agent that still has the conversation.
    held: Option<Instant>,
}

impl Talk {
    /// What was left there, for a shell that was opened by somebody who goes there, or not.
    pub fn new(conversation: Option<Conversation>, may_offer: bool) -> Self {
        let offer = if may_offer && conversation.is_some() { Offer::Due } else { Offer::None };
        Self { conversation, offer, ..Self::default() }
    }

    /// Looks at who is in front. `says_how` is whether the shell tells how a command ended, by `end`.
    pub fn look(&mut self, front: Option<Pid>, says_how: bool, now: Instant) {
        if let Some((front, agent)) = front.and_then(|front| Some((front, Agent::of(number(front))?))) {
            if self.agent.as_ref() != Some(&(front, agent.clone())) {
                self.conversation = agent.conversation(number(front));
                self.agent = Some((front, agent));
            }
            self.gone = None;
        } else if !says_how && self.is_gone() {
            let gone = *self.gone.get_or_insert(now);
            if now.saturating_duration_since(gone) >= GRACE {
                (self.conversation, self.agent, self.gone) = (None, None, None);
            }
        }
    }

    /// Whether its line has to wait, by whether some agent still has the conversation: the one of the shell before this.
    pub fn is_held(&mut self, is_open: bool, now: Instant) -> bool {
        self.held = is_open.then(|| self.held.unwrap_or(now));
        self.held.is_some_and(|since| now.saturating_duration_since(since) < TO_LEAVE)
    }

    pub const fn waits_for_an_agent(&self) -> bool {
        self.held.is_some()
    }

    /// How long until it's worth another look, though nothing happens.
    pub fn wait(&self) -> Option<Duration> {
        self.gone.map(|gone| GRACE.saturating_sub(gone.elapsed()))
    }

    /// A command of the shell ended, with this code.
    pub fn end(&mut self, code: Option<i32>) {
        // One that is only stopped is still there.
        if self.is_gone() {
            (self.agent, self.gone) = (None, None);
            if code == Some(0) {
                self.conversation = None;
            }
        }
    }

    /// Somebody sent a line of their own to the shell, or let go of the one that was there. One that they never saw there
    /// is still to be offered, by the next shell.
    pub fn move_on(&mut self) {
        if if self.agent.is_some() { self.is_gone() } else { self.shown.is_some() } {
            (self.conversation, self.agent, self.gone) = (None, None, None);
        }
    }

    /// Whether an Enter by hand comes too soon after the line to be for it. One after another, none of them is.
    pub fn is_too_soon(&mut self, now: Instant) -> bool {
        let since = |shown| now.saturating_duration_since(shown);
        let is_so = self.offer == Offer::Shown && self.shown.is_some_and(|shown| since(shown) < TO_READ);
        if is_so {
            self.shown = Some(now);
        }
        is_so
    }

    /// Whether there was one, and its process isn't there any more.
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
