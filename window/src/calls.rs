//! Decides when to call the user, who is elsewhere: an agent that they gave something to has an answer, or needs them.
//! This knows no window, no server and no clock.
//!
//! An agent is a program that reports how it is (OSC 7501), so a build isn't one. It belongs to the user once an Enter
//! from the keyboard of this app gave it something. What a command types doesn't come by here, so an agent that works
//! for another agent never calls. It only has signs of its own, or nobody would see that it stands still. The Enter that
//! opened it may have given it something too, unless its server says that a command did. And of two apps that show a
//! pane, only the one where the user typed calls.
//!
//! An Enter is worth two calls at most: the first answer after it, and the end of everything that came of it. What the
//! agent says in between, or later by itself, only gets a mark. A question always calls, since only the user can answer
//! it. And so does the question of another agent that it was told of, if it ends its turn with that still open: see
//! `calls/asked.rs`.
//!
//! An agent that left something running says that it works until all of that is done, though its answer is there. So if
//! it rings or notifies while it works, that counts as an answer. Claude Code also reports when its turn is over and
//! only commands go on, such as a server that may never end. That's an answer too.
//!
//! One glance at a pane is enough for its answer to count as seen. So its user can mark it as not seen, and then it
//! stays so until they come back to it from elsewhere, give it something, or take the mark off. That's no news, so it
//! calls nobody.

mod asked;
mod follower;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    mem,
    time::{Duration, Instant},
};

use asked::Brings;
pub use follower::{Heard, follow};
use sofya_cli::Question;
use sofya_panes::agents::AGENTS;
use sofya_wire::{Activity, Details, Doing, Past, Stop};

use crate::{limiter::Limiter, link::News, signs::State, tab::one_line};

/// In a chat the answer comes sooner than this, and the user is still there to see it. A question doesn't wait for
/// this. And if an agent goes on after resting longer than this, it isn't because of that Enter.
const CHAT: Duration = Duration::from_mins(1);
/// How long the user may leave the pane in front of them alone after it stopped, until they count as gone. Somebody who
/// reads scrolls or moves the mouse within this time.
const READING: Duration = Duration::from_mins(2);
/// Two events closer than this aren't cause and effect. Somebody who leaves as it ends was already leaving. An end
/// right after an Enter that came while it worked is of the work before. And an agent that rings may be about to say
/// that it's done.
const MOMENT: Duration = Duration::from_secs(1);

/// If an agent says that it's done this soon after its first answer, it did nothing else: it may only have waited for
/// its hooks.
const LAG: Duration = Duration::from_secs(10);

/// The first asks most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sign {
    Needs,
    /// It has an answer, or stopped, and nobody has seen that yet.
    Ended,
    Works,
    /// The same of an agent that somebody else gave something to, such as another agent. These only show how it is: they
    /// call nobody, move nothing in a list, and no key goes there.
    OtherAsks,
    OtherEnded,
    OtherWorks,
}

impl Sign {
    /// The mark to show. None in a pane that sleeps, where nothing works or waits, whatever was last heard.
    pub fn state(self, is_awake: bool) -> Option<State> {
        match self {
            Self::Ended => Some(State::Answered),
            Self::Needs => is_awake.then_some(State::Needs),
            Self::Works => is_awake.then_some(State::Works),
            Self::OtherAsks => is_awake.then_some(State::OtherAsks),
            Self::OtherEnded => Some(State::OtherAnswered),
            Self::OtherWorks => is_awake.then_some(State::OtherWorks),
        }
    }

    pub const fn calls(self) -> bool {
        matches!(self, Self::Needs | Self::Ended)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub sign: Option<Sign>,
    /// What it asks, does or did, in its own words. May be empty.
    pub words: String,
    /// Since when, in milliseconds since 1970. None if that isn't known, or if it's at rest.
    pub since: Option<u64>,
    /// Its user marked it as not seen.
    pub marked: bool,
}

impl Told {
    /// Whether it counts as not seen, so that its user can say the other. None if it needs them, which no mark changes.
    /// An answer `in_front` of them has been seen, even if its check is still there for a moment.
    pub fn unseen(&self, in_front: bool) -> Option<bool> {
        (self.sign != Some(Sign::Needs)).then(|| self.marked || !in_front && self.sign == Some(Sign::Ended))
    }
}

/// The next pane to go to from `here`: first those that need their user, the longest waiting one first, and then those
/// that answered. From one of them it's the next, and after the last comes the first.
pub fn next_call(told: &HashMap<u32, Told>, here: u32) -> Option<u32> {
    let mut all: Vec<_> = told.iter().filter(|(_, told)| told.sign.is_some_and(Sign::calls)).collect();
    // An older build gives no time, so it may have waited for long.
    all.sort_by_key(|(pane, told)| (told.sign != Some(Sign::Needs), told.since, **pane));
    let after = all.iter().position(|(pane, _)| **pane == here).map_or(0, |at| at + 1);
    let next = all.iter().cycle().skip(after).take(all.len()).map(|(pane, _)| **pane);
    next.into_iter().find(|pane| *pane != here)
}

/// How many call their user and aren't in front of them, in `eyes`. One that still needs them counts again once they
/// leave.
pub fn count_calls(told: &HashMap<u32, Told>, eyes: &HashMap<u32, Instant>) -> usize {
    told.iter().filter(|(pane, told)| told.sign.is_some_and(Sign::calls) && !eyes.contains_key(pane)).count()
}

/// Whom the agent works for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    User,
    Others,
    /// It was there before this app, and its server is too old to tell. Its question may be for the user, since a
    /// missed one costs more than a mark too many. For the rest, what it says to its user decides.
    Unknown,
    /// The same, but it has begun something since then that nobody here gave it. Only a question may be for the user.
    Unsure,
}

/// An end that nobody has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unseen {
    since: Instant,
    /// When to call for it. None if that's done, or if it only gets a mark.
    call: Option<Instant>,
    /// Nobody had the pane in front of them.
    alone: bool,
    /// It's of something that the user gave it.
    is_theirs: bool,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Agent {
    /// It was there before this app, which hasn't heard from it yet.
    is_met: bool,
    /// Whether somebody saw its last state before this app started, if its server tells.
    seen: bool,
    /// The program there reports how it is.
    reports: bool,
    /// It was already at work when it began to report, and hasn't rested since.
    found: bool,
    /// Since when it no longer reports, though its server thinks that something goes on: it left an ssh, or it's
    /// between two screens and will soon report again.
    left: Option<Instant>,
    owner: Owner,
    stop: Option<Stop>,
    /// Since when it goes on, or has stopped.
    since: Instant,
    began: Instant,
    /// The last Enter of its user, until everything that came of it is over.
    enter: Option<Instant>,
    /// That Enter opened it, and it has had nothing to do since.
    is_opened: bool,
    /// What its server said last of who began what goes on there.
    by_hand: Option<bool>,
    /// When the first answer after that Enter came.
    answered: Option<Instant>,
    word: String,
    /// What its server says of its work. None if the server is too old for that.
    doing: Option<Doing>,
    /// Its turn is over, and only commands go on.
    is_waiting: bool,
    /// Its own notification went to the user, while it isn't known whose it is.
    has_told: bool,
    unseen: Option<Unseen>,
    /// When its turn ended, until somebody has looked whether it brings a question of another agent.
    rested: Option<Instant>,
    /// The questions of others that it was told of, when its state changed last.
    asked: Vec<Question>,
    /// The call is for such questions.
    brings: Option<Brings>,
    /// Since when it asks what its user was called for by way of another agent.
    brought: Option<u64>,
    /// When it called last.
    called: Option<Instant>,
    due: Option<Instant>,
    limiter: Limiter,
}

impl Agent {
    fn new(owner: Owner, now: Instant) -> Self {
        Self {
            is_met: owner == Owner::Unknown,
            seen: true,
            reports: false,
            found: false,
            left: None,
            owner,
            stop: None,
            since: now,
            began: now,
            enter: None,
            is_opened: false,
            by_hand: None,
            answered: None,
            word: String::new(),
            doing: None,
            is_waiting: false,
            has_told: false,
            unseen: None,
            rested: None,
            asked: vec![],
            brings: None,
            brought: None,
            called: None,
            due: None,
            limiter: Limiter::default(),
        }
    }

    const fn tells(&self) -> bool {
        self.reports && self.left.is_none()
    }

    const fn may_ask_them(&self) -> bool {
        !matches!(self.owner, Owner::Others)
    }

    const fn is_blocked(&self) -> bool {
        matches!(self.stop, Some(Stop::Blocked { .. }))
    }

    fn give(&mut self, now: Instant) {
        // An Enter in a question of an agent that works for somebody else is only an answer.
        if self.is_blocked() && self.left.is_none() && self.owner == Owner::Others {
            return;
        }
        (self.enter, self.is_opened, self.answered, self.unseen) = (Some(now), false, None, None);
        if self.reports {
            self.owner = Owner::User;
        }
    }

    /// Takes what its server knows from before this app. It also knows when a command gave something to an agent that
    /// was only opened. That's news only once it was otherwise: another machine says all of this again with whatever
    /// changes there, and may not know of the last Enter yet.
    const fn learn(&mut self, Past { by_hand, seen }: Past) {
        let is_news = !matches!(self.by_hand.replace(by_hand), Some(false));
        if self.is_opened && !by_hand && is_news {
            (self.owner, self.enter, self.is_opened) = (Owner::Others, None, false);
        }
        if matches!(self.owner, Owner::Unknown) {
            self.owner = if by_hand { Owner::User } else { Owner::Others };
            self.seen = seen;
        }
    }

    /// The first state that this app hears is no news: the app before called for it, or its user has just come and sees
    /// the marks.
    fn meet(&mut self, now: Instant) {
        let is_theirs = self.owner == Owner::User;
        self.rested = None;
        self.is_waiting = self.waits();
        let has_ended = self.is_waiting || matches!(self.stop, Some(Stop::Done(_) | Stop::Error(_)));
        let is_unseen = !self.seen && has_ended;
        self.unseen = is_unseen.then_some(Unseen { since: now, call: None, alone: true, is_theirs });
        // Its work came of an Enter, though it isn't known when that was.
        self.enter = self.enter.or_else(|| (is_theirs && (self.stop.is_none() || self.is_blocked())).then_some(now));
    }

    /// `says` tells whether the program there reports. None if its server doesn't say.
    fn hear(&mut self, details: Details, says: Option<bool>, now: Instant) {
        self.take(details, says, now);
        if mem::take(&mut self.is_met) {
            self.meet(now);
        }
        self.look_for_a_wait(now);
    }

    /// Whether its turn is over, and only what it began goes on.
    fn waits(&self) -> bool {
        let only_left_commands = |doing: &Doing| AGENTS.iter().any(|agent| (agent.only_left_commands)(&doing.words));
        self.stop.is_none() && self.tells() && self.doing.as_ref().is_some_and(only_left_commands)
    }

    /// Its answer is there when this begins. How it is and its words come one after the other, so this is called after
    /// both.
    fn look_for_a_wait(&mut self, now: Instant) {
        if self.is_met {
            return;
        }
        let waits = self.waits();
        let waited = mem::replace(&mut self.is_waiting, waits);
        if waits != waited && self.stop.is_none() {
            self.rested = waits.then_some(now);
            self.take_back();
        }
        if self.is_waiting && !waited {
            self.answer(false, now);
        }
    }

    fn take(&mut self, Details { at_prompt, activity }: Details, says: Option<bool>, now: Instant) {
        if self.reports && says == Some(false) && activity == Activity::Working {
            return self.leave(now);
        }
        let left = self.left.take();
        let (stop, is_told) = match activity {
            Activity::Stopped(stop) => (Some(stop), true),
            Activity::Untold => (Some(Stop::Idle), false),
            Activity::Working => (None, true),
        };
        let is_there = left.is_none_or(|left| now <= left + LAG);
        let died = self.reports && is_there && self.stop.is_none() && matches!(stop, Some(Stop::Ended(_)));
        let reports = match &stop {
            _ if at_prompt == Some(true) => false,
            Some(Stop::Ended(_) | Stop::Gone) => false,
            Some(_) => is_told,
            None => self.reports || says == Some(true), // the app may start in the middle of its work
        };
        let is_another = left.is_some_and(|left| self.enter.is_some_and(|enter| enter > left));
        let begins = reports && (!self.reports || is_another);
        let is_first_stop = stop.is_some() && mem::take(&mut self.found);
        self.found |= begins && stop.is_none();
        self.reports = reports;
        // What it asked, or was asked, was over when it fell silent. So what it says now is new, even in the same
        // words.
        if let Some(left) = left.filter(|_| self.is_blocked() || self.enter.is_some_and(|enter| enter >= self.since)) {
            self.change(None, left);
        }
        if stop != self.stop {
            self.change(stop, now);
            // Unless its user has just told it to leave.
            if died && self.enter.is_none_or(|enter| enter + CHAT <= now) {
                self.answer(true, now);
            }
        }
        // It has been working since before it could rest, so on what they typed.
        if begins && self.stop.is_none() && self.enter.is_some() {
            self.owner = Owner::User;
        }
        if (begins || is_first_stop) && self.stop == Some(Stop::Idle) {
            self.enter = self.enter.map(|_| now); // it began by that Enter, however long that took
            self.is_opened = true;
        }
        if !reports && (self.stop.is_some() || self.owner == Owner::User) {
            self.owner = Owner::Others; // the next agent there is another
        }
    }

    /// It no longer reports. What it last said stays, except for a question, which would call again if it came back. It
    /// keeps its owner until an Enter of the user begins something else.
    fn leave(&mut self, now: Instant) {
        self.left = self.left.or(Some(now));
        self.rested = None;
        if self.is_blocked() {
            self.unseen = None;
        }
    }

    fn change(&mut self, stop: Option<Stop>, now: Instant) {
        // Work after a rest belongs to whoever asked for it. After a question it goes on as before.
        if self.stop.is_some() && !self.is_blocked() {
            self.enter = self.enter.filter(|enter| *enter + MOMENT >= self.since && now <= *enter + CHAT);
            if self.enter.is_none() && self.owner == Owner::Unknown {
                self.owner = Owner::Unsure;
            }
        }
        if self.reports && self.enter.is_some() && stop != Some(Stop::Idle) {
            self.owner = Owner::User;
        }
        if self.is_blocked() {
            self.unseen = None; // somebody answered
        }
        (self.stop, self.since, self.is_opened) = (stop, now, false);
        self.rested = matches!(self.stop, Some(Stop::Done(_) | Stop::Error(_))).then_some(now);
        self.take_back();
        match &self.stop {
            None => return self.began = now,
            Some(Stop::Blocked { .. }) if self.may_ask_them() => self.miss(Some(now), now),
            Some(Stop::Done(_) | Stop::Error(_)) => self.answer(true, now),
            Some(Stop::Idle | Stop::Ended(_) | Stop::Gone) => self.unseen = None,
            Some(Stop::Blocked { .. }) => {}
        }
        self.word.clear();
    }

    /// It rang, or notified with these words.
    fn speak(&mut self, word: String, now: Instant) {
        let is_unknown = self.owner == Owner::Unknown;
        if self.stop.is_some() && (!is_unknown || self.is_blocked() || self.has_told) {
            return; // that's known
        }
        if !word.is_empty() {
            self.word = word;
        }
        self.has_told = true;
        if is_unknown { self.miss(Some(now), now) } else { self.answer(false, now) }
    }

    /// The first answer after an Enter calls, and so does the end of all, which is when `is_over`.
    fn answer(&mut self, is_over: bool, now: Instant) {
        match self.owner {
            Owner::User => {}
            Owner::Others => return self.miss(None, now),
            Owner::Unknown | Owner::Unsure => return,
        }
        let enter = self.enter.filter(|enter| *enter <= self.began || *enter + MOMENT < now);
        let is_another = self.answered.is_none_or(|answered| is_over && now > answered + LAG);
        let call = enter.filter(|_| is_another).map(|enter| now.max(enter + CHAT));
        self.answered = self.answered.or_else(|| enter.map(|_| now));
        self.enter = self.enter.filter(|_| !is_over || enter.is_none());
        self.miss(call, now);
    }

    /// Notes an end that nobody has seen. If it needs no call, one that is still due stays.
    fn miss(&mut self, call: Option<Instant>, now: Instant) {
        if call.is_some() {
            self.take_back(); // this one tells of that end too, when it's due
        }
        self.unseen = match self.unseen {
            Some(before) if call.is_none() => Some(before),
            before => {
                let first = before.and_then(|before| before.call).into_iter().chain(call).min();
                Some(Unseen { since: now, call: first, alone: false, is_theirs: self.owner != Owner::Others })
            }
        };
    }

    /// Whether to call its user now. `touched` is when they last did something there, if they have it in front of them.
    fn look(&mut self, touched: Option<Instant>, now: Instant) -> bool {
        self.due = None;
        if let Some(touched) = touched {
            self.see(touched);
        }
        let Some(unseen) = &mut self.unseen else { return false };
        unseen.alone |= touched.is_none() || now >= unseen.since + READING;
        let Some(call) = unseen.call else { return false };
        let least = match touched {
            Some(_) => READING,
            None if self.stop.is_none() => MOMENT,
            None => Duration::ZERO,
        };
        let call = call.max(unseen.since + least);
        if now < call {
            self.due = Some(call);
            return false;
        }
        let calls = self.limiter.may_say(&self.call(), now);
        if calls {
            self.unseen = self.unseen.map(|unseen| Unseen { call: None, ..unseen });
            self.called = Some(now);
        } else {
            self.due = Some(now + MOMENT);
        }
        calls
    }

    fn call(&self) -> String {
        self.brings.as_ref().map_or_else(|| self.said(), |brings| brings.words.clone())
    }

    /// Its user was there at this time.
    fn see(&mut self, then: Instant) {
        self.unseen = self.unseen.filter(|unseen| then <= unseen.since + MOMENT);
    }

    const fn sign(&self) -> Option<Sign> {
        // Work calls nobody, so one that may be the user's has the sign of theirs.
        let may_be_theirs = self.may_ask_them();
        match (&self.stop, self.unseen) {
            (Some(Stop::Blocked { .. }), _) if self.tells() => {
                Some(if may_be_theirs { Sign::Needs } else { Sign::OtherAsks })
            }
            (_, Some(Unseen { alone: true, is_theirs: true, .. })) => Some(Sign::Ended),
            (None, _) if self.tells() && !self.is_waiting => {
                Some(if may_be_theirs { Sign::Works } else { Sign::OtherWorks })
            }
            // Whoever gave it something else since then has read that answer.
            (_, Some(Unseen { alone: true, .. })) => Some(Sign::OtherEnded),
            _ => None,
        }
    }

    fn said(&self) -> String {
        let (what, why) = match &self.stop {
            None if self.word.is_empty() && self.left.is_some() => return "Answered".into(),
            None if self.word.is_empty() => return "Answered, and something of it still runs".into(),
            None => return self.word.clone(),
            Some(Stop::Blocked { kind, why }) if why.is_empty() => return needs(kind).into(),
            Some(Stop::Blocked { why, .. }) => ("Needs you", why.as_str()),
            Some(Stop::Error(why)) => ("Failed", why.as_str()),
            Some(Stop::Ended(code)) => return format!("Ended in the middle of it, with {code}"),
            Some(Stop::Done(why)) => ("Done", why.as_str()),
            Some(Stop::Idle | Stop::Gone) => return String::new(),
        };
        if why.is_empty() { what.into() } else { format!("{what}: {why}") }
    }
}

impl Agent {
    fn told(&self, is_unseen: bool) -> Option<Told> {
        let sign = self.sign();
        if !self.tells() && sign.is_none() && !is_unseen {
            return None;
        }
        let has_answered = matches!(sign, Some(Sign::Ended | Sign::OtherEnded));
        let words = match &self.stop {
            Some(Stop::Blocked { kind, why }) if why.is_empty() && !self.may_ask_them() => asks(kind).into(),
            Some(Stop::Blocked { kind, why }) if why.is_empty() => needs(kind).into(),
            // Claude Code begins like this, and the mark already says so.
            Some(Stop::Blocked { why, .. }) => why.strip_prefix("answer: ").unwrap_or(why).into(),
            Some(Stop::Done(why)) => why.clone(),
            // It answered and works on. The answer is what its user hasn't seen yet.
            None if has_answered => self.said(),
            None => self.doing.as_ref().map_or_default(|doing| doing.words.clone()),
            Some(Stop::Error(_) | Stop::Ended(_)) => self.said(),
            Some(Stop::Idle | Stop::Gone) => String::new(),
        };
        // Since when it works says nothing of how long its answer waits.
        let is_known = sign.is_some() || is_unseen || !matches!(self.stop, Some(Stop::Idle | Stop::Done(_)));
        let since = self.doing.as_ref().filter(|_| is_known && !(has_answered && self.stop.is_none()));
        Some(Told { sign, words: one_line(&words), since: since.map(|doing| doing.since), marked: false })
    }
}

/// What to say of a question when the agent only gives its kind.
fn needs(kind: &str) -> &'static str {
    match kind {
        "permission" => "Needs your permission",
        "question" => "Asks you something",
        "auth" => "Needs you to sign in",
        _ => "Needs you",
    }
}

/// The same of one that asks somebody else.
fn asks(kind: &str) -> &'static str {
    match kind {
        "permission" => "Asks for a permission",
        "auth" => "Asks somebody to sign in",
        _ => "Asks something",
    }
}

#[derive(Default)]
pub struct Calls {
    agents: HashMap<u32, Agent>,
    /// Those that their user marked as not seen, with an agent or without one.
    marked: BTreeSet<u32>,
    /// Those with an answer that nobody had seen when the last app ended. Unlike a mark, it goes with one look.
    answers: BTreeSet<u32>,
    /// The panes that their user had in front of them last, even if they're in another app since.
    last: HashSet<u32>,
    /// Its user has done something here since its windows opened.
    is_used: bool,
}

impl Calls {
    /// A pane is here for the first time. If somebody `was_there` before, its work may be the user's.
    pub fn meet(&mut self, pane: u32, was_there: bool, now: Instant) {
        let owner = if was_there { Owner::Unknown } else { Owner::Others };
        self.agents.entry(pane).or_insert_with(|| Agent::new(owner, now));
    }

    fn agent(&mut self, pane: u32, now: Instant) -> &mut Agent {
        self.agents.entry(pane).or_insert_with(|| Agent::new(Owner::Others, now))
    }

    pub fn give(&mut self, pane: u32, now: Instant) {
        self.marked.remove(&pane);
        self.answers.remove(&pane);
        self.agent(pane, now).give(now);
    }

    pub fn hear(&mut self, pane: u32, heard: Heard, now: Instant) {
        match heard {
            Heard::Does(details, says) => self.agent(pane, now).hear(details, says, now),
            Heard::Doing(doing) => {
                let agent = self.agent(pane, now);
                agent.doing = Some(doing);
                agent.look_for_a_wait(now);
            }
            Heard::Past(past) => self.agent(pane, now).learn(past),
            Heard::Asked(asked) => self.agent(pane, now).asked = asked,
            Heard::Word(word) if self.takes_words(pane) => self.agent(pane, now).speak(word, now),
            Heard::Word(_) => {}
        }
    }

    /// Takes the bells and the notifications of an agent, and gives back everything else. Also gives back those of a
    /// pane with no tab, whose `pane` is None, since its follower brings them too.
    pub fn take(&mut self, pane: Option<u32>, news: News, now: Instant) -> Option<News> {
        let word = match &news {
            News::Bell => Heard::Word(String::new()),
            News::Notice(notice) => Heard::notice(notice.clone()),
            _ => return Some(news),
        };
        let Some(pane) = pane else { return Some(news) };
        if self.takes_words(pane) {
            self.hear(pane, word, now);
            return None;
        }
        if let Some(agent) = self.agents.get_mut(&pane) {
            agent.has_told = true; // the notification is shown as for any program
        }
        Some(news)
    }

    /// Their user had all of these in front of them until now, even if they only went through there.
    pub fn see(&mut self, panes: &[u32], now: Instant) {
        self.arrive(panes.iter().copied().collect());
        for pane in panes {
            if let Some(agent) = self.agents.get_mut(pane) {
                agent.see(now);
            }
        }
    }

    /// Its user has these in front of them now. Those that weren't there before lose their mark. Whoever was in another
    /// app meanwhile, and finds the same pane, didn't go there.
    fn arrive(&mut self, now: HashSet<u32>) {
        if now.is_empty() {
            return;
        }
        if self.is_used {
            self.answers.retain(|pane| !now.contains(pane));
        }
        if self.is_used && !self.last.is_empty() {
            self.marked.retain(|pane| !now.contains(pane) || self.last.contains(pane));
        }
        self.last = now;
    }

    /// Its user did something in the app. Until then nobody went anywhere: as the windows of the last time open, each is
    /// in front for a moment.
    pub const fn use_it(&mut self) {
        self.is_used = true;
    }

    /// Marks it as not seen, or as seen.
    pub fn mark(&mut self, pane: u32, is_seen: bool) {
        if !is_seen {
            self.marked.insert(pane);
            return;
        }
        self.marked.remove(&pane);
        self.answers.remove(&pane);
        if let Some(agent) = self.agents.get_mut(&pane) {
            agent.unseen = None;
        }
    }

    /// The marks, to keep for the next start.
    pub fn marked(&self) -> Vec<u32> {
        self.marked.iter().copied().collect()
    }

    /// The same of the answers that nobody has seen: an app that starts can't tell those from the others.
    pub fn answers(&self) -> Vec<u32> {
        let unseen = self.agents.iter().filter(|(_, agent)| agent.sign() == Some(Sign::Ended)).map(|(pane, _)| pane);
        self.answers.iter().chain(unseen).copied().collect::<BTreeSet<_>>().into_iter().collect()
    }

    /// Takes these back as the windows of the last time open.
    pub fn take_back(&mut self, marked: &[u32], answers: &[u32]) {
        self.marked.extend(marked);
        self.answers.extend(answers);
        self.last.clear();
        self.is_used = false;
    }

    pub fn drop_marks(&mut self, is_gone: impl Fn(u32) -> bool) {
        self.marked.retain(|pane| !is_gone(*pane));
        self.answers.retain(|pane| !is_gone(*pane));
    }

    pub fn forget(&mut self, pane: u32) {
        self.agents.remove(&pane);
    }

    /// Whom to call for now, and with what words. `eyes` has the panes that somebody has in front of them, and when
    /// they last did something there.
    pub fn look(&mut self, eyes: &HashMap<u32, Instant>, now: Instant) -> Vec<(u32, String)> {
        self.arrive(eyes.keys().copied().collect());
        self.bring(now);
        let mut calls = vec![];
        let panes: Vec<_> = self.agents.keys().copied().collect();
        for pane in panes {
            self.look_again(pane);
            let Some(agent) = self.agents.get_mut(&pane) else { continue };
            if agent.look(eyes.get(&pane).copied(), now) {
                calls.push((pane, agent.call()));
                self.note_brought(pane);
            }
        }
        calls
    }

    pub fn due(&self) -> Option<Instant> {
        self.agents.values().flat_map(|agent| [agent.due, agent.rested.map(|rested| rested + LAG)]).flatten().min()
    }

    /// What a list says of each, if anything.
    pub fn told(&self) -> HashMap<u32, Told> {
        let of_agents = self.agents.iter().filter_map(|(pane, agent)| {
            let is_unseen = self.marked.contains(pane) || self.answers.contains(pane);
            Some((*pane, agent.told(is_unseen)?))
        });
        let mut all: HashMap<_, _> = of_agents.collect();
        for pane in self.marked.union(&self.answers) {
            let told = all.entry(*pane).or_default();
            told.marked = self.marked.contains(pane);
            // While it needs them or works, that's what its user wants to know of it. What it asks of another agent isn't
            // for them.
            if !matches!(told.sign, Some(Sign::Needs | Sign::Works | Sign::OtherWorks)) {
                told.sign = Some(Sign::Ended);
            }
        }
        all
    }

    /// Whether the bells and notifications of this pane are the agent's. Not if it's at rest with nothing left to
    /// answer: it may have left, where no shell tells.
    fn takes_words(&self, pane: u32) -> bool {
        self.agents.get(&pane).is_some_and(|agent| agent.tells() && agent.stop != Some(Stop::Idle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: u32 = 7;

    struct Stage {
        calls: Calls,
        start: Instant,
        now: Instant,
        /// The pane that somebody has in front of them, and when they last did something there.
        eyes: HashMap<u32, Instant>,
        heard: Vec<String>,
    }

    impl Stage {
        fn new() -> Self {
            let now = Instant::now();
            let mut stage = Self { calls: Calls::default(), start: now, now, eyes: HashMap::new(), heard: vec![] };
            stage.says(Stop::Idle);
            stage
        }

        /// An app that starts, with a pane that was there before it.
        fn again(was_there: bool) -> Self {
            let now = Instant::now();
            let mut calls = Calls::default();
            calls.meet(PANE, was_there, now);
            Self { calls, start: now, now, eyes: HashMap::new(), heard: vec![] }
        }

        fn wait(&mut self, seconds: u64) -> &mut Self {
            for _ in 0..seconds {
                self.now += Duration::from_secs(1);
                self.look();
            }
            self
        }

        fn look(&mut self) {
            self.heard.extend(self.calls.look(&self.eyes, self.now).into_iter().map(|(_, said)| said));
        }

        fn hear(&mut self, at_prompt: Option<bool>, activity: Activity) -> &mut Self {
            self.told(at_prompt, activity, None)
        }

        /// With a server that says whether the program there reports.
        fn told(&mut self, at_prompt: Option<bool>, activity: Activity, reports: Option<bool>) -> &mut Self {
            self.calls.hear(PANE, Heard::Does(Details { at_prompt, activity }, reports), self.now);
            self.look();
            self
        }

        /// The agent takes its reports back, in an ssh where no shell tells what goes on.
        fn clears(&mut self) -> &mut Self {
            self.told(None, Activity::Working, Some(false))
        }

        fn works_again(&mut self) -> &mut Self {
            self.told(None, Activity::Working, Some(true))
        }

        fn says(&mut self, stop: Stop) -> &mut Self {
            self.hear(Some(false), Activity::Stopped(stop))
        }

        fn works(&mut self) -> &mut Self {
            self.hear(Some(false), Activity::Working)
        }

        fn does(&mut self, words: &str) -> &mut Self {
            let doing = Doing { words: words.into(), since: 0 };
            self.calls.hear(PANE, Heard::Doing(doing), self.now);
            self.look();
            self
        }

        fn speaks(&mut self, word: &str) -> &mut Self {
            self.calls.hear(PANE, Heard::Word(word.into()), self.now);
            self.look();
            self
        }

        fn give(&mut self) -> &mut Self {
            self.calls.give(PANE, self.now);
            self.works()
        }

        fn touch(&mut self) -> &mut Self {
            self.now += MOMENT + Duration::from_millis(1);
            self.eyes = HashMap::from([(PANE, self.now)]);
            self.look();
            self
        }

        fn leave(&mut self) -> &mut Self {
            if !self.eyes.is_empty() {
                self.calls.see(&[PANE], self.now);
            }
            self.eyes.clear();
            self.look();
            self
        }

        fn sign(&self) -> Option<Sign> {
            self.calls.told().get(&PANE)?.sign
        }

        fn heard(&mut self) -> Vec<String> {
            mem::take(&mut self.heard)
        }
    }

    /// It only has words if the agent gave some, and a time only for work, a question or an unread answer.
    #[test]
    fn a_list_says_what_it_asks_does_or_did_and_since_when() {
        let mut stage = Stage::new();
        let told = |stage: &Stage| stage.calls.told().remove(&PANE).unwrap_or_default();
        let doing = |stage: &mut Stage, words: &str, since| {
            let doing = Doing { words: words.into(), since };
            stage.calls.hear(PANE, Heard::Doing(doing), stage.now);
        };
        doing(&mut stage, "Listing\nfiles", 100);
        stage.give();
        let told_of =
            |sign, words: &str, since| Told { sign: Some(sign), words: words.into(), since, ..Told::default() };
        let works = told_of(Sign::Works, "Listing files", Some(100));
        assert_eq!(told(&stage), works);
        doing(&mut stage, "", 200);
        stage.wait(300).says(asks());
        assert_eq!(told(&stage), told_of(Sign::Needs, "run it", Some(200)));
        for (why, words) in [("", "Asks you something"), ("answer: Green or black?", "Green or black?")] {
            stage.says(Stop::Blocked { kind: "question".into(), why: why.into() });
            assert_eq!(told(&stage).words, words);
        }
        stage.works();
        doing(&mut stage, "", 300);
        stage.wait(300).says(Stop::Done("Both are fixed".into())).wait(600);
        assert_eq!(told(&stage), told_of(Sign::Ended, "Both are fixed", Some(300)));
        stage.touch();
        assert_eq!((told(&stage).sign, told(&stage).since), (None, None), "its user was there");
        let mut stage = Stage::new();
        stage.give();
        assert_eq!(told(&stage).since, None, "its server is of a build that doesn't say");
        doing(&mut stage, "", 400);
        stage.wait(300).speaks("Two of three are done").wait(600);
        let answered = told_of(Sign::Ended, "Two of three are done", None);
        assert_eq!(told(&stage), answered, "that it works since long ago isn't since when that waits");
    }

    #[test]
    fn the_next_that_calls_is_who_needs_its_user_for_longest_and_then_who_answered() {
        let told = |sign, since| Told { sign: Some(sign), since, ..Told::default() };
        let mut all = HashMap::from([
            (1, told(Sign::Ended, Some(10))),
            (2, told(Sign::Needs, Some(40))),
            (3, told(Sign::Works, Some(5))),
            (4, told(Sign::Needs, Some(30))),
            (5, Told::default()),
        ]);
        assert_eq!([3, 9, 4, 2, 1].map(|here| next_call(&all, here)), [4, 4, 2, 1, 4].map(Some));
        all.retain(|pane, _| *pane != 2 && *pane != 1);
        assert_eq!((next_call(&all, 9), next_call(&all, 4)), (Some(4), None), "they're there already");
        all.remove(&4);
        assert_eq!(next_call(&all, 9), None, "work calls nobody");
        assert_eq!(next_call(&HashMap::new(), 9), None);
    }

    #[test]
    fn those_that_call_are_counted_unless_their_user_is_there() {
        let signs = [Sign::Needs, Sign::Ended, Sign::Works, Sign::OtherAsks, Sign::OtherEnded, Sign::OtherWorks];
        let told = (1..).zip(signs).map(|(pane, sign)| (pane, Told { sign: Some(sign), ..Told::default() })).collect();
        let count = |eyes: &[u32]| count_calls(&told, &eyes.iter().map(|pane| (*pane, Instant::now())).collect());
        assert_eq!([&[][..], &[1], &[2, 3], &[1, 2], &[9]].map(count), [2, 1, 1, 0, 2]);
    }

    /// As in a tab that has just gone to another machine, which says everything again with each piece of news.
    #[test]
    fn news_from_before_an_enter_does_not_take_it_back() {
        let mut stage = Stage::again(true);
        stage.calls = Calls::default(); // nothing was heard of it
        stage.calls.give(PANE, stage.now);
        let says = |stage: &mut Stage, by_hand, stop| {
            stage.calls.hear(PANE, Heard::Past(Past { by_hand, seen: true }), stage.now);
            stage.told(None, Activity::Stopped(stop), Some(true));
        };
        says(&mut stage, false, Stop::Idle);
        says(&mut stage, false, Stop::Idle);
        says(&mut stage, true, done());
        assert_eq!(stage.wait(300).heard(), ["Done"]);
        assert_eq!(stage.sign(), Some(Sign::Ended), "it works for its user");
    }

    /// As Claude Code reports a turn that leaves a server running, and then the end of that server.
    #[test]
    fn an_answer_with_only_a_command_left_behind_is_an_answer() {
        const LEFT: &str = "1 shell still running";
        let mut stage = Stage::new();
        stage.give().does("Serve the docs").wait(300);
        assert_eq!(stage.sign(), Some(Sign::Works), "its turn goes on, whatever has begun");
        assert_eq!(stage.does(LEFT).wait(2).sign(), Some(Sign::Ended));
        assert_eq!(stage.heard(), ["Answered, and something of it still runs"]);
        assert_eq!(stage.touch().leave().wait(9000).sign(), None, "nobody works there");
        assert_eq!(stage.calls.told()[&PANE].words, LEFT);
        assert_eq!(stage.does("").sign(), Some(Sign::Works), "it goes on by itself");
        stage.wait(20).says(done());
        assert_eq!((stage.sign(), stage.wait(2).heard()), (Some(Sign::Ended), vec!["Done".into()]));

        // How it is and its words come in any order, and with a hook of its own it's still one answer.
        let mut stage = Stage::new();
        stage.does(LEFT).give().speaks("At rest").wait(300);
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Ended), vec!["At rest".into()]));
        stage.does("1 shell").wait(20);
        assert_eq!(stage.touch().leave().sign(), Some(Sign::Works), "in other words it's work");

        let mut stage = Stage::new();
        stage.works().does(LEFT).wait(300);
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::OtherEnded), vec![]), "somebody else gave it that");
    }

    #[test]
    fn after_a_restart_a_command_left_behind_is_no_work_either() {
        for (seen, sign) in [(false, Some(Sign::Ended)), (true, None)] {
            let mut stage = Stage::again(true);
            stage.calls.hear(PANE, Heard::Past(Past { by_hand: true, seen }), stage.now);
            stage.does("1 monitor still running").told(Some(false), Activity::Working, Some(true));
            assert_eq!((stage.sign(), stage.wait(300).heard()), (sign, vec![]), "the app before called");
        }
    }

    /// The app may start, or a connection come back, while it works.
    #[test]
    fn an_agent_found_at_work_is_an_agent() {
        let mut stage = Stage { calls: Calls::default(), ..Stage::new() };
        stage.told(None, Activity::Working, Some(true));
        stage.calls.hear(PANE, Heard::Doing(Doing { words: "Tests".into(), since: 100 }), stage.now);
        let told = stage.calls.told().remove(&PANE).unwrap();
        let works = Told { sign: Some(Sign::OtherWorks), words: "Tests".into(), since: Some(100), ..Told::default() };
        assert_eq!(told, works, "nobody here gave it that");
        stage.give();
        assert_eq!(stage.sign(), Some(Sign::Works));
    }

    fn done() -> Stop {
        Stop::Done(String::new())
    }

    fn asks() -> Stop {
        Stop::Blocked { kind: "permission".into(), why: "run it".into() }
    }

    const NOBODY: [&str; 0] = [];
    const STILL: &str = "Answered, and something of it still runs";

    #[test]
    fn it_calls_once_when_what_its_user_gave_is_done() {
        let mut stage = Stage::new();
        stage.give();
        assert_eq!(stage.sign(), Some(Sign::Works));
        stage.wait(300).says(done()).says(done()).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        assert_eq!(stage.touch().sign(), None, "somebody was there");
        stage.leave().wait(600);
        assert_eq!(stage.heard(), NOBODY);
        stage.give().wait(61).says(Stop::Error("no network".into()));
        assert_eq!(stage.heard(), ["Failed: no network"], "and the next one is another");
    }

    #[test]
    fn a_question_calls_however_soon_it_comes_and_stays_marked_until_its_answer() {
        let mut stage = Stage::new();
        stage.give().wait(1).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
        stage.wait(600).touch().leave();
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Needs)), "it was seen, and still waits");
        stage.works();
        assert_eq!(stage.sign(), Some(Sign::Works), "whoever answered it");
        stage.wait(6).says(asks()).works().wait(100).says(done());
        assert_eq!(stage.heard(), ["Needs you: run it", "Done"]);
    }

    #[test]
    fn a_quick_end_is_marked_and_calls_a_minute_after_the_enter_if_nobody_came() {
        let mut stage = Stage::new();
        stage.give().wait(20).says(done()).wait(39);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
        assert_eq!(stage.calls.due(), Some(stage.now + Duration::from_secs(1)));
        stage.wait(1);
        assert_eq!(stage.heard(), ["Done"]);
        stage.give().wait(20).says(done()).touch().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // The minute also counts from the answer to a question, and nothing is lost by it.
        stage.give().wait(300).says(asks()).touch().give().leave().wait(45).says(done()).heard();
        assert_eq!(stage.wait(14).heard(), NOBODY);
        assert_eq!(stage.wait(1).heard(), ["Done"]);
        // However quick it was, unlike the end of what it did before that Enter.
        stage.give();
        stage.now += Duration::from_millis(500);
        assert_eq!(stage.says(done()).wait(60).heard(), ["Done"]);
        stage.give().wait(100).give().says(done()).works().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"]);
    }

    #[test]
    fn a_build_never_calls_nor_has_a_mark() {
        let mut stage = Stage::new();
        stage.hear(Some(true), Activity::Stopped(Stop::Idle)).give();
        assert_eq!(stage.sign(), None);
        stage.wait(600).hear(Some(false), Activity::Stopped(Stop::Ended(1)));
        assert_eq!(stage.sign(), None);
        stage.hear(Some(true), Activity::Stopped(Stop::Ended(1))).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        assert!(!stage.calls.takes_words(PANE), "what it has to say itself still comes");
        // Nor does a program that doesn't report, such as an ssh.
        stage.calls.give(PANE, stage.now);
        stage.hear(None, Activity::Untold).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    /// Its question is for whoever gave it the work, but anybody may look who stands still.
    #[test]
    fn an_agent_that_only_others_give_something_to_calls_nobody_and_shows_how_it_is() {
        let mut stage = Stage::new();
        assert_eq!(stage.works().sign(), Some(Sign::OtherWorks));
        stage.wait(300).speaks("").wait(9);
        assert_eq!(stage.sign(), Some(Sign::OtherWorks), "its turn goes on");
        stage.says(asks()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherAsks)));
        // An answer by hand doesn't make it the user's.
        stage.touch().give().leave();
        assert_eq!(stage.sign(), Some(Sign::OtherWorks));
        stage.wait(300).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherEnded)));
        assert_eq!(stage.works().sign(), Some(Sign::OtherWorks), "whoever gave it more has read that");
        stage.wait(300).says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherAsks)));
        stage.works().wait(300).says(Stop::Error("no network".into())).wait(300);
        assert_eq!((stage.heard(), stage.sign(), stage.calls.due()), (vec![], Some(Sign::OtherEnded), None));
        assert_eq!(stage.calls.told()[&PANE].words, "Failed: no network");
        assert_eq!(stage.touch().sign(), None, "somebody was there");
        stage.leave().works().wait(300).hear(Some(false), Activity::Stopped(Stop::Ended(137))).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherEnded)), "it died");
        // Nor does an Enter in a shell with no marks, long before the agent.
        let mut stage = Stage::new();
        stage.hear(None, Activity::Untold).wait(9);
        stage.calls.give(PANE, stage.now);
        stage.wait(61).works().wait(9).says(done()).works().wait(300).says(asks()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherAsks)));
    }

    /// "Needs you" would be wrong there.
    #[test]
    fn what_an_agent_asks_another_is_not_said_to_be_for_the_user() {
        for kind in ["permission", "question", "auth", ""] {
            let asks = Stop::Blocked { kind: kind.into(), why: String::new() };
            let words = |stage: &Stage| stage.calls.told()[&PANE].words.clone();
            let mut stage = Stage::new();
            assert!(words(stage.works().says(asks.clone())).starts_with("Asks "), "{kind}");
            let mut stage = Stage::new();
            assert!(words(stage.give().says(asks)).contains("you"), "{kind}");
        }
    }

    #[test]
    fn no_key_goes_to_an_agent_that_works_for_another() {
        let told = |sign| Told { sign: Some(sign), ..Told::default() };
        let others = [Sign::OtherAsks, Sign::OtherEnded, Sign::OtherWorks];
        let mut all: HashMap<_, _> = (1..).zip(others.map(told)).collect();
        assert_eq!(next_call(&all, 9), None);
        all.insert(8, told(Sign::Ended));
        assert_eq!((next_call(&all, 9), next_call(&all, 8)), (Some(8), None));
    }

    /// As when something that it left running is done, or a command types there.
    #[test]
    fn what_goes_on_by_itself_after_an_answer_has_a_mark_and_calls_only_to_ask() {
        let mut stage = Stage::new();
        stage.give().wait(300).says(done()).touch().leave().heard();
        stage.works().wait(300).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
        stage.works().wait(300).says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Needs you: run it".into()], Some(Sign::Needs)));
        stage.works().wait(300).says(done());
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
        // Nor is a command of the agent itself, which it doesn't report.
        stage.touch().give().leave().wait(15).says(Stop::Idle).wait(6).works().wait(300).says(done()).wait(60);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
    }

    /// It says that it works until all that it left running is done, and rings at the end of each turn.
    #[test]
    fn an_answer_calls_though_something_still_runs_and_so_does_the_end_of_it_all() {
        let mut stage = Stage::new();
        stage.give().wait(120).speaks("");
        assert_eq!(stage.heard(), NOBODY, "it may be about to say that it's done");
        stage.wait(1);
        assert_eq!((stage.heard(), stage.sign()), (vec![STILL.into()], Some(Sign::Ended)));
        // Two of the three things that it left are done, and it rings for each.
        stage.wait(300).speaks("").wait(300).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
        stage.speaks("").says(done()).wait(300);
        assert_eq!(stage.heard(), ["Done"]);
        stage.works().wait(300).speaks("").says(done()).wait(300);
        assert_eq!(stage.heard(), NOBODY, "that was all of it");
        // It rings as it's done, which is one call.
        stage.give().wait(120).speaks("").says(done()).wait(300);
        assert_eq!(stage.heard(), ["Done"]);
        // Or a little later, once its hooks have ended.
        stage.give().wait(120).speaks("").wait(9).says(done()).wait(300);
        assert_eq!(stage.heard(), [STILL]);
        // Its question, while the others still work.
        stage.give().wait(120).speaks("").wait(1).heard();
        stage.wait(300).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
    }

    #[test]
    fn whoever_read_the_first_answer_is_called_for_the_result() {
        for (answered, ended) in [(20, 900), (300, 900), (20, 30)] {
            let mut stage = Stage::new();
            stage.touch().give().wait(answered).speaks("on it").wait(5).touch().leave();
            stage.wait(ended / 2).speaks("one is done").wait(ended / 2).speaks("all built").says(done());
            assert_eq!(stage.wait(60).heard(), ["Done"], "{answered}, {ended}");
            // Nor somebody who was there for the second one too.
            stage
                .touch()
                .give()
                .wait(answered)
                .speaks("on it")
                .wait(5)
                .touch()
                .wait(ended)
                .says(done())
                .wait(5)
                .touch();
            assert_eq!((stage.leave().wait(300).heard(), stage.sign()), (vec![], None));
        }
    }

    #[test]
    fn a_quick_answer_with_work_still_going_on_calls_by_the_same_minute() {
        let mut stage = Stage::new();
        stage.give().wait(20).speaks("on it").wait(39);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
        assert_eq!(stage.wait(1).heard(), ["on it"]);
        // Everything is over within that minute, which is one call.
        stage.give().wait(20).speaks("on it").wait(20).says(done()).wait(300);
        assert_eq!(stage.heard(), ["Done"]);
    }

    #[test]
    fn whoever_looks_at_it_is_not_called_unless_they_have_gone_away() {
        let mut stage = Stage::new();
        stage.touch().give().wait(300).says(done()).wait(119);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None), "they may be reading");
        stage.touch().wait(600);
        assert_eq!(stage.heard(), NOBODY, "and they were");
        stage.give().wait(300).says(asks()).wait(119);
        assert_eq!(stage.heard(), NOBODY);
        assert_eq!(stage.calls.due(), Some(stage.now + Duration::from_secs(1)));
        stage.wait(600);
        assert_eq!(stage.heard(), ["Needs you: run it"], "nobody is there");
        assert_eq!(stage.calls.due(), None);
        stage.touch().give().wait(300).leave().says(done());
        assert_eq!(stage.heard(), ["Done"], "at once for one who is in another window");
        stage.touch().give().wait(300).says(done()).leave();
        assert_eq!(stage.heard(), ["Done"], "it ended as they left");
        stage.touch().give().wait(300).says(done()).wait(30).leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None), "they read it and went on");
    }

    #[test]
    fn an_enter_right_as_it_ends_is_for_what_comes_next() {
        let mut stage = Stage::new();
        stage.touch().give().wait(300).says(done()).wait(1);
        stage.calls.give(PANE, stage.now);
        stage.touch().works().leave().wait(300).says(done());
        assert_eq!(stage.heard(), ["Done"]);
    }

    /// The server only says that it's done once that lasts, so nothing is heard in between.
    #[test]
    fn a_line_that_waits_for_its_turn_is_the_one_that_calls() {
        let mut stage = Stage::new();
        stage.give().wait(100).give().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"]);
    }

    #[test]
    fn an_agent_that_starts_with_something_to_do_works_for_whoever_typed_that() {
        for slow in [1, 30] {
            let mut stage = Stage::new();
            stage.hear(Some(true), Activity::Stopped(Stop::Ended(0))).give();
            stage.wait(slow).says(Stop::Idle).wait(1).works().wait(100).says(done());
            assert_eq!(stage.heard(), ["Done"], "{slow}");
            stage.hear(None, Activity::Untold).wait(300).give().wait(100).says(done());
            assert_eq!(stage.heard(), ["Done"], "in a shell that says nothing of itself");
        }
    }

    /// Only its server knows that a command typed something. What it said before the agent was there is of the program
    /// before that.
    #[test]
    fn one_that_was_only_opened_works_for_the_command_that_gives_it_something() {
        // The second is in doubt at first, as after an Enter that came while something ran.
        for (is_opened, in_doubt, wanted) in [(true, false, &[][..]), (true, true, &[]), (false, false, &["Done"])] {
            let mut stage = Stage::new();
            stage.hear(Some(true), Activity::Stopped(Stop::Ended(0))).give();
            if in_doubt {
                stage.works_again();
            }
            if is_opened {
                stage.says(Stop::Idle);
            }
            stage.calls.hear(PANE, Heard::Past(Past { by_hand: false, seen: true }), stage.now);
            stage.says(Stop::Idle).wait(1).works().wait(100).says(done()).wait(60);
            assert_eq!(stage.heard(), wanted, "{is_opened}, {in_doubt}");
            stage.give().wait(100).says(done());
            assert_eq!(stage.heard(), ["Done"], "this one they gave it");
        }
    }

    /// As with `agent "do this"`, which may report its work before anything else.
    #[test]
    fn an_agent_at_work_from_its_first_word_works_for_whoever_typed_that() {
        for slow in [1, 90] {
            let at_work = || {
                let mut stage = Stage::new();
                stage.told(Some(true), Activity::Stopped(Stop::Ended(0)), Some(false));
                stage.calls.give(PANE, stage.now);
                stage.told(Some(false), Activity::Working, Some(false)).wait(slow);
                stage.told(Some(false), Activity::Working, Some(true)).wait(2);
                stage
            };
            assert_eq!(at_work().sign(), Some(Sign::Works), "{slow}");
            assert_eq!(at_work().wait(100).speaks("on it").wait(60).heard(), ["on it"], "{slow}: it isn't lost");
            // It may rest for a moment before that work.
            let mut stage = at_work();
            stage.says(Stop::Idle).wait(1).works_again().wait(100).says(done());
            assert_eq!(stage.heard(), ["Done"], "{slow}");
        }
    }

    /// What servers of three builds tell an app that starts: whether the program there reports, and what came before.
    const BUILDS: [(Option<bool>, Option<Past>); 3] =
        [(None, None), (Some(true), None), (Some(true), Some(Past { by_hand: true, seen: true }))];

    impl Stage {
        fn found(activity: Activity, (reports, past): (Option<bool>, Option<Past>)) -> Self {
            let mut stage = Self::again(true);
            if let Some(past) = past {
                stage.calls.hear(PANE, Heard::Past(past), stage.now);
            }
            stage.told(Some(false), activity, reports);
            stage
        }
    }

    #[test]
    fn after_a_restart_a_question_is_one_whatever_its_server_tells() {
        let call = ["Needs you: run it"];
        for build in BUILDS {
            // It works as the app starts, and asks later.
            let mut stage = Stage::found(Activity::Working, build);
            stage.wait(300).says(asks());
            assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Needs), call.map(Into::into).into()), "{build:?}");
            stage.wait(6).speaks("It waits for you").wait(300);
            assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Needs), vec![]), "{build:?}: that's known");
            // It asked before, and the app that was there called.
            let mut stage = Stage::found(Activity::Stopped(asks()), build);
            assert_eq!(stage.sign(), Some(Sign::Needs), "{build:?}");
            stage.wait(6).speaks("It waits for you").wait(300);
            assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Needs), vec![]), "{build:?}: at once");
            stage.works().wait(100).says(asks());
            assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Needs), call.map(Into::into).into()), "{build:?}");
            // It was done, or is, and goes on by itself.
            for found in [Activity::Working, Activity::Stopped(done())] {
                let mut stage = Stage::found(found, build);
                stage.wait(300).says(done()).wait(300).heard();
                stage.works().wait(300).says(asks());
                let is = (stage.sign(), stage.heard());
                assert_eq!(is, (Some(Sign::Needs), call.map(Into::into).into()), "{build:?}: the next thing");
            }
        }
        // An agent that works for somebody else asks them.
        let others = (Some(true), Some(Past { by_hand: false, seen: false }));
        for found in [Activity::Working, Activity::Stopped(asks())] {
            let mut stage = Stage::found(found, others);
            stage.wait(300).works().says(asks()).wait(6).speaks("It waits for you").wait(300);
            assert_eq!((stage.sign(), stage.heard()), (Some(Sign::OtherAsks), vec![]));
        }
    }

    #[test]
    fn after_a_restart_an_answer_is_what_it_was_if_its_server_tells() {
        let by_hand = |seen| (Some(true), Some(Past { by_hand: true, seen }));
        let mut stage = Stage::found(Activity::Working, by_hand(false));
        assert_eq!(stage.sign(), Some(Sign::Works));
        stage.wait(300).says(done());
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Ended), vec!["Done".into()]));
        for (seen, sign) in [(false, Some(Sign::Ended)), (true, None)] {
            let mut stage = Stage::found(Activity::Stopped(done()), by_hand(seen));
            assert_eq!((stage.sign(), stage.wait(300).heard()), (sign, vec![]), "the app before called");
            assert_eq!(stage.touch().sign(), None);
        }
        for (seen, sign) in [(false, Some(Sign::OtherEnded)), (true, None)] {
            let others = (Some(true), Some(Past { by_hand: false, seen }));
            let mut stage = Stage::found(Activity::Stopped(done()), others);
            assert_eq!((stage.sign(), stage.wait(300).heard()), (sign, vec![]), "it works for somebody else");
        }
        let mut stage = Stage::found(Activity::Stopped(done()), (Some(true), None));
        assert_eq!((stage.sign(), stage.wait(300).heard()), (None, vec![]), "one from before doesn't say whose it was");
    }

    /// A server lives as long as its shell, and may be too old to tell whose the work is.
    #[test]
    fn after_a_restart_one_that_works_has_its_mark_whether_or_not_its_server_tells_whose_it_is() {
        let mut stage = Stage::found(Activity::Working, (Some(true), None));
        assert_eq!((stage.sign(), stage.wait(300).heard()), (Some(Sign::Works), vec![]));
        stage.says(done()).wait(9);
        assert_eq!(stage.sign(), None);
        assert_eq!(stage.works().sign(), Some(Sign::Works), "what it goes on with by itself, too");
        let others = (Some(true), Some(Past { by_hand: false, seen: false }));
        let sign = Stage::found(Activity::Working, others).sign();
        assert_eq!(sign, Some(Sign::OtherWorks), "it's known to be of somebody else");
    }

    /// If its server doesn't tell whose it was, an answer calls only if the agent rings or notifies.
    #[test]
    fn after_a_restart_the_agent_speaks_for_itself() {
        let mut stage = Stage::again(true);
        stage.works().wait(300).says(done()).wait(60);
        assert_eq!((stage.heard(), stage.calls.takes_words(PANE)), (vec![], true));
        assert_eq!(stage.speaks("It waits for you").wait(300).heard(), ["Done"]);
        assert_eq!(stage.speaks("It still does").wait(300).heard(), NOBODY);
        for (stop, sign) in [(done(), Sign::OtherEnded), (asks(), Sign::OtherAsks)] {
            let mut stage = Stage::again(true);
            stage.works().wait(300).says(stop.clone()).wait(60).heard();
            stage.touch().give().leave().wait(300).says(done()).wait(60).speaks("It waits for you").wait(300);
            assert_eq!(stage.heard(), ["Done"], "and from their next Enter on it's as always");
            // If nobody was ever there, it belongs to whoever began it.
            let mut stage = Stage::again(false);
            stage.works().wait(300).says(stop).wait(60).speaks("It waits for you").wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec![], Some(sign)));
        }
        // It may have rung before that.
        let mut stage = Stage::again(true);
        stage.works().wait(300);
        assert_eq!(stage.calls.take(Some(PANE), News::Bell, stage.now), Some(News::Bell));
        stage.says(done()).wait(60).speaks("It waits for you").wait(300);
        assert_eq!(stage.heard(), NOBODY);
        // What it begins after that has another owner.
        let mut stage = Stage::again(true);
        stage.works().says(done()).wait(9).works().wait(300).says(done()).speaks("It waits for you").wait(300);
        assert_eq!(stage.heard(), NOBODY);
    }

    #[test]
    fn one_that_dies_while_it_works_calls_and_one_that_leaves_does_not() {
        let mut stage = Stage::new();
        stage.give().wait(300).hear(Some(false), Activity::Stopped(Stop::Ended(137)));
        assert_eq!(stage.heard(), ["Ended in the middle of it, with 137"]);
        let mut stage = Stage::new();
        stage.give().wait(300).says(done()).touch().heard();
        stage.give().leave().wait(2).hear(Some(false), Activity::Stopped(Stop::Ended(0))).wait(300);
        assert_eq!(stage.heard(), NOBODY);
    }

    /// The panel hears of panes with no tab by links of its own.
    #[test]
    fn what_is_of_no_agent_or_of_no_tab_goes_on() {
        let mut stage = Stage::new();
        stage.give();
        for pane in [None, Some(PANE + 1)] {
            assert_eq!(stage.calls.take(pane, News::Bell, stage.now), Some(News::Bell), "{pane:?}");
        }
        assert_eq!(stage.calls.take(Some(PANE), News::NewFrame, stage.now), Some(News::NewFrame));
        assert_eq!(stage.calls.take(Some(PANE), News::Bell, stage.now), None);
    }

    #[test]
    fn what_the_agent_says_after_it_stopped_is_the_same_news() {
        let mut stage = Stage::new();
        assert!(!stage.calls.takes_words(PANE), "it may have left an ssh, and that's the bell of a build");
        stage.give().wait(100).says(done()).wait(60).speaks("It waits for you").wait(300);
        assert_eq!(stage.heard(), ["Done"]);
        assert!(stage.calls.takes_words(PANE) && !stage.calls.takes_words(PANE + 1));
        stage.give().says(asks()).wait(6).speaks("It needs you").wait(300);
        assert_eq!(stage.heard(), ["Needs you: run it"]);
    }

    #[test]
    fn an_agent_that_left_an_ssh_works_no_more_and_the_bells_there_are_of_something_else() {
        let mut stage = Stage::new();
        stage.touch().give().wait(100).says(done()).touch();
        stage.calls.give(PANE, stage.now); // to leave the agent
        assert_eq!(stage.works_again().sign(), Some(Sign::Works));
        assert_eq!(stage.clears().sign(), None);
        // As for a build, which may take long.
        stage.calls.give(PANE, stage.now);
        assert_eq!(stage.leave().wait(300).sign(), None);
        assert_eq!(stage.calls.take(Some(PANE), News::Bell, stage.now), Some(News::Bell), "as that of any program");
        stage.speaks("built").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // The ssh ends by itself, and no agent with it.
        stage.told(Some(false), Activity::Stopped(Stop::Ended(255)), Some(false)).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    #[test]
    fn what_an_agent_said_before_it_left_still_calls_but_for_a_question() {
        let mut stage = Stage::new();
        stage.give().wait(20).says(Stop::Done("built".into())).wait(1).clears().clears().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done: built".into()], Some(Sign::Ended)));
        stage.works_again().give().wait(20).speaks("").clears().wait(300);
        assert_eq!(stage.heard(), ["Answered"], "and nothing of it still runs");
        stage.works_again().give().says(asks()).clears().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Needs you: run it".into()], None));
    }

    #[test]
    fn between_two_screens_an_agent_stays_its_users() {
        for gap in [0, 5, 10, 300] {
            let mut stage = Stage::new();
            stage.give().wait(100).clears().wait(gap).works_again();
            assert_eq!(stage.sign(), Some(Sign::Works), "{gap}");
            assert_eq!(stage.wait(100).says(done()).heard(), ["Done"], "{gap}");
        }
        // The same words as before, for something else: it fell silent before it was heard at work.
        let mut stage = Stage::new();
        stage.give().wait(100).says(done()).wait(300).touch().heard();
        stage.calls.give(PANE, stage.now);
        assert_eq!(stage.leave().clears().wait(300).says(done()).heard(), ["Done"]);
        for gap in [0, 5, 300] {
            let mut stage = Stage::new();
            stage.give().wait(100).says(asks()).wait(9).clears().wait(gap).says(asks());
            let said = (stage.heard(), stage.sign());
            assert_eq!(said, (vec!["Needs you: run it".into(); 2], Some(Sign::Needs)), "{gap}");
        }
        // The first one never called, since its user was there.
        let mut stage = Stage::new();
        stage.touch().give().wait(9).says(asks()).clears().leave().wait(20).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
        // It ends right after it took that back, as with an error.
        let mut stage = Stage::new();
        stage.give().wait(100).clears().told(Some(false), Activity::Stopped(Stop::Ended(1)), Some(false));
        assert_eq!(stage.heard(), ["Ended in the middle of it, with 1"]);
    }

    #[test]
    fn the_next_agent_in_that_ssh_is_of_whoever_began_it() {
        let mut stage = Stage::new();
        stage.give().wait(100).clears().wait(300).give().works_again().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"], "its user");
        // It's the user's too after an agent that asked somebody else and left.
        let mut stage = Stage::new();
        stage.says(asks()).clears().wait(300).give().works_again().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"]);
    }

    #[test]
    fn a_question_does_not_wait_for_the_minute_of_an_end_before_it() {
        let mut stage = Stage::new();
        stage.give().wait(5).says(done()).wait(9).works().says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
        stage.wait(300);
        assert_eq!(stage.heard(), NOBODY, "and that was all of it");
    }

    #[test]
    fn the_next_question_is_another_whatever_it_says() {
        let mut stage = Stage::new();
        stage.give().wait(9).says(asks()).wait(100).works().wait(3).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"; 2]);
        stage.works().wait(2).says(asks());
        assert_eq!(stage.heard(), NOBODY, "so soon");
        assert_eq!(stage.wait(5).heard(), ["Needs you: run it"]);
    }

    #[test]
    fn one_that_never_stops_asking_is_heard_now_and_then() {
        let mut stage = Stage::new();
        stage.give();
        for turn in 0..100 {
            stage.now += Duration::from_millis(100);
            stage.says(Stop::Blocked { kind: String::new(), why: turn.to_string() }).works();
        }
        assert_eq!(stage.heard().len(), 10);
    }

    impl Stage {
        /// Its user goes to another pane, and maybe on to another app.
        fn go_elsewhere(&mut self) -> &mut Self {
            self.leave();
            self.eyes = HashMap::from([(PANE + 1, self.now)]);
            self.look();
            self.eyes.clear();
            self
        }

        fn mark(&mut self) -> &mut Self {
            let told = self.calls.told().remove(&PANE).unwrap_or_default();
            self.calls.mark(PANE, told.unseen(!self.eyes.is_empty()).unwrap());
            self.wait(1)
        }

        /// Its agent has answered, and its user has read that and is still there.
        fn read() -> Self {
            let mut stage = Self::new();
            stage.calls.use_it();
            stage.give().wait(300).says(done()).touch();
            assert_eq!((stage.sign(), stage.heard().len()), (None, 1));
            stage
        }
    }

    #[test]
    fn a_mark_stays_until_its_user_comes_back_from_another_window() {
        let mut stage = Stage::read();
        assert_eq!(stage.mark().touch().wait(9000).sign(), Some(Sign::Ended), "however long they stay");
        assert_eq!(stage.leave().touch().sign(), Some(Sign::Ended), "they were only in another app");
        assert_eq!(stage.go_elsewhere().wait(9000).sign(), Some(Sign::Ended));
        assert_eq!(next_call(&stage.calls.told(), PANE + 1), Some(PANE), "a key goes there");
        assert_eq!((stage.heard(), stage.calls.due()), (vec![], None), "it's no news");
        assert_eq!(stage.touch().sign(), None);
        stage.calls.mark(PANE, false);
        stage.calls.see(&[PANE + 1], stage.now); // they only went through there, and back
        assert_eq!(stage.touch().sign(), None, "that's coming back too");
        stage.calls.see(&[PANE, PANE + 1], stage.now);
        stage.calls.mark(PANE + 1, false);
        stage.calls.see(&[PANE, PANE + 1], stage.now);
        assert_eq!(stage.calls.marked(), [PANE + 1], "two at once, and then another app");
    }

    #[test]
    fn a_mark_is_still_there_after_the_windows_of_an_app_that_starts_came_to_the_front() {
        let mut stage = Stage::new();
        stage.calls.take_back(&[PANE], &[]);
        assert_eq!(stage.go_elsewhere().touch().sign(), Some(Sign::Ended), "nobody did that");
        stage.calls.take_back(&[], &[]);
        stage.calls.use_it();
        assert_eq!(stage.touch().leave().touch().sign(), Some(Sign::Ended), "a click on that window was the first");
        assert_eq!(stage.go_elsewhere().touch().sign(), None);
    }

    #[test]
    fn an_answer_that_nobody_saw_is_there_after_a_restart_and_goes_with_one_look() {
        let mut stage = Stage::new();
        stage.touch().give().says(done());
        assert_eq!(stage.calls.answers(), [0; 0], "they're in front of it");
        let mut stage = Stage::new();
        stage.give().says(done());
        assert_eq!(stage.calls.answers(), [PANE]);
        let mut stage = Stage::again(true);
        stage.says(done());
        assert_eq!(stage.sign(), None, "it may be an old one");
        stage.calls.take_back(&[], &[PANE]);
        assert_eq!((stage.touch().sign(), stage.heard()), (Some(Sign::Ended), vec![]), "nobody did that");
        assert_eq!(stage.calls.answers(), [PANE], "for one more restart");
        stage.calls.use_it();
        assert_eq!((stage.touch().sign(), stage.calls.answers()), (None, vec![]), "in front of them from the start");
    }

    #[test]
    fn a_mark_goes_with_the_next_enter_or_by_hand() {
        let mut stage = Stage::read();
        assert_eq!(stage.mark().give().says(done()).touch().sign(), None, "its user went on");
        assert_eq!((stage.mark().sign(), stage.mark().sign()), (Some(Sign::Ended), None));
        stage.mark().calls.drop_marks(|pane| pane == PANE);
        assert_eq!(stage.calls.marked(), [0; 0]);
        stage.mark().calls.drop_marks(|_| false);
        stage.calls.forget(PANE);
        assert_eq!((stage.calls.marked(), stage.sign()), (vec![PANE], Some(Sign::Ended)), "one that sleeps keeps it");
    }

    /// What is more urgent, or says more, shows first. What it calls for isn't any later or earlier for the mark.
    #[test]
    fn a_mark_hides_neither_work_nor_a_question_and_calls_nobody() {
        let mut stage = Stage::read();
        assert_eq!(stage.mark().works().sign(), Some(Sign::Works), "by itself");
        assert_eq!(stage.says(asks()).sign(), Some(Sign::Needs));
        assert_eq!(stage.calls.told()[&PANE].unseen(true), None, "that stays as it is");
        assert_eq!(stage.wait(200).heard(), ["Needs you: run it"]);
        assert_eq!(stage.works().says(done()).touch().sign(), Some(Sign::Ended), "they haven't come back since");

        let mut stage = Stage::new();
        stage.give().mark().says(done());
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Ended), vec![]));
        assert_eq!(stage.wait(60).heard(), ["Done"], "as without the mark");
    }

    /// A shell, or an agent that works for another one. Whoever marks it wants to come back to it.
    #[test]
    fn any_pane_takes_a_mark_and_then_it_is_its_users() {
        let mut stage = Stage::new();
        stage.calls.mark(9, false);
        assert_eq!(stage.calls.told()[&9], Told { sign: Some(Sign::Ended), marked: true, ..Told::default() });
        stage.works().says(done()).wait(2);
        assert_eq!(stage.sign(), Some(Sign::OtherEnded));
        assert_eq!(stage.mark().sign(), Some(Sign::Ended));
    }

    #[test]
    fn an_answer_that_nobody_saw_is_marked_as_seen_and_calls_no_more() {
        let mut stage = Stage::new();
        stage.give().says(done()).mark();
        assert_eq!((stage.sign(), stage.wait(200).heard()), (None, vec![]));
        stage.mark().works().says(done()).wait(2).mark();
        assert_eq!(stage.sign(), None, "nor is another sign left under the mark");

        let mut stage = Stage::new();
        stage.give().wait(300).says(done());
        stage.eyes = HashMap::from([(PANE, stage.now)]);
        stage.look();
        assert_eq!(stage.sign(), Some(Sign::Ended), "it has just come");
        assert_eq!(stage.mark().wait(300).sign(), Some(Sign::Ended), "they read that, and want it to stay");
    }

    #[test]
    fn a_window_that_ends_takes_its_mark_along() {
        let mut stage = Stage::new();
        stage.give().says(asks());
        stage.calls.forget(PANE);
        stage.wait(300);
        assert_eq!((stage.heard().len(), stage.sign(), stage.calls.due()), (1, None, None));
        assert!(stage.now > stage.start);
    }
}
