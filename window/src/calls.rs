//! Decides when to call the user, who is elsewhere: an agent that they gave something to has an answer, or needs them.
//! This knows no window and no server.
//!
//! An agent is a program that reports how it is (OSC 7501), so a build isn't one. It belongs to the user once an Enter
//! from the keyboard of this app gave it something. What a command types doesn't come by here, so an agent that works
//! for another agent never calls. It only has signs of its own, or nobody would see that it stands still. The Enter that
//! opened it may have given it something too, unless its server says that a command did. And of two apps that show a
//! pane, only the one where the user typed calls.
//!
//! Each turn of theirs that ends calls once, and at once: then it's the user's turn, whatever began that one and
//! whatever of it still runs. An agent that they took over from another one calls only for what they gave it. A
//! question always calls, since only the user can answer it. And so does the question of another agent that it was
//! told of, if it ends its turn with that still open: see `calls/asked.rs`.
//!
//! An agent that left something running says that it works until all of that is done, though its turn is over. Some
//! say so in their words, and then that's the end of a turn: no ring, and what still runs is told beside it. So is a
//! bell or a notification of one that works, as its hooks may send: the turn is over until another begins, which shows
//! in what it does, or in the next end. When the rest ends and nothing else is said, that's no news.
//!
//! One that is known to say what it answered, as by a hook, is silent for a turn that it began by itself and ended
//! with no words. A turn that its user began calls anyway, since they wait for its end. One that they stopped with a
//! key doesn't: they know.
//!
//! What it says comes with the picture of its pane, and how it is by another connection, a little later. So neither
//! order means anything, and what comes right after its user answered a question may be of what the agent did next.
//!
//! One glance at a pane is enough for its answer to count as seen. So its user can mark it as not seen, and then it
//! stays so until they come back to it from elsewhere, give it something, or take the mark off. That's no news, so it
//! calls nobody.

mod asked;
mod follower;

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    mem,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use asked::Brings;
pub use follower::{Heard, Moment, Since, follow};
use sofya_cli::Question;
use sofya_panes::agents::AGENTS;
use sofya_wire::{Activity, Details, Doing, Past, Stop};

use crate::{limiter::Limiter, link::News, signs::State, tab::one_line};

/// If an agent goes on after resting longer than this, it isn't because of the last Enter.
const CHAT: Duration = Duration::from_mins(1);
/// How long the user may leave the pane in front of them alone after it stopped, until they count as gone. Somebody who
/// reads scrolls or moves the mouse within this time.
const READING: Duration = Duration::from_mins(2);
/// Two events closer than this aren't cause and effect. Somebody who leaves as it ends was already leaving. An end
/// right after an Enter that came while it worked is of the work before. And an agent that rings may be about to say
/// that it's done.
const MOMENT: Duration = Duration::from_secs(1);

/// What an agent says of the end of a turn this soon after it said so in another way is the same end: it may only have
/// waited for its hooks.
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
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Unseen {
    since: Instant,
    /// When to call for it. None if that's done, or if it only gets a mark.
    call: Option<Instant>,
    /// There was another one before it, which nobody has seen either.
    is_second: bool,
    /// And nobody was called for that one yet.
    owes: bool,
    /// Nobody had the pane in front of them.
    alone: bool,
    /// It's of something that the user gave it.
    is_theirs: bool,
}

/// When something last was so, for what belongs together though it comes by two ways, in either order: that counts only
/// within a moment of it.
#[derive(Clone, Copy)]
struct Lately(Option<Instant>);

impl Lately {
    const NEVER: Self = Self(None);

    fn now_if(is_so: bool, now: Instant) -> Self {
        Self(is_so.then_some(now))
    }

    fn is(self, now: Instant) -> bool {
        self.0.is_some_and(|then| now <= then + MOMENT)
    }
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
    /// It has worked for somebody else.
    served: bool,
    /// Its user gave it something after that. Only what comes of their Enter is theirs, and the rest is of whoever
    /// gave it the work before.
    lent: bool,
    stop: Option<Stop>,
    /// Since when it goes on, or has stopped.
    since: Instant,
    /// The same by the clock of its machine, as that one last said it: see `Since`.
    at: Option<u64>,
    began: Instant,
    /// When the turn that goes on began by itself, in milliseconds since 1970. Its server only knows since when
    /// something there works.
    turn: Option<u64>,
    /// The last Enter of its user, until everything that came of it is over.
    enter: Option<Instant>,
    /// That Enter opened it, and it has had nothing to do since.
    is_opened: bool,
    /// What its server said last of who began what goes on there.
    by_hand: Option<bool>,
    /// When it last said that a turn ended, until another one begins.
    answered: Option<Instant>,
    /// When it rang or notified while it said that it works, which ends a turn until another begins.
    over: Option<Instant>,
    /// The same, while it asks something after that: what the turn left running asks, and then goes on.
    paused: Option<Instant>,
    /// The turn that just ended was told by a bell alone.
    rang: bool,
    /// It was at work when its user last pressed Enter, as far as was known.
    was_busy: bool,
    /// Whose it was, and whether it was lent, before that Enter changed it: news from before the Enter is taken with
    /// these, as if the Enter hadn't come yet.
    was: Option<(Owner, bool)>,
    /// What the clock said at their last Enter, which also counts the time that this machine slept since.
    clock: Option<SystemTime>,
    /// It was heard to work since that Enter, by a time that its machine gave. So no stop after that is older than the
    /// Enter, whatever its time seems to say: see `Since::is_before`.
    took_it: bool,
    /// Its user gave it something since the end before this turn, so they wait for the end of this one.
    given: bool,
    /// The turn that just ended is such a one.
    wanted: bool,
    /// Its user pressed a key that stops it, or that closes a menu: only what comes of it tells.
    stopped: Lately,
    /// That key went to what it asked.
    refused: Lately,
    /// The turn that just ended did so by such a key, so its user knows.
    halted: bool,
    /// A key of its user went to what it asks. Its server says a little later whether it went on with that.
    replied: Lately,
    /// What it rang or said in the moment after that key, while it still counts as asking, and when.
    late: Vec<(String, Lately)>,
    /// It went on after what it asked.
    resumed: Lately,
    /// It rang with nothing new to tell, as it seemed: its report of another end may be on its way.
    tolled: Lately,
    /// The app before this one knew its turn to be over with something of it still running, which the first state
    /// that this one hears doesn't tell.
    waited: bool,
    /// What it said of the turn that goes on, or has just ended.
    word: String,
    /// What it said of the end before, which nobody has seen yet.
    unread: String,
    /// It has said so at the end of a turn, as by a hook. So a turn that ends without a word had none for its user.
    speaks: bool,
    /// The end of such a turn, which called nobody, until somebody is there.
    hushed: Option<Instant>,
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
            served: false,
            lent: false,
            stop: None,
            since: now,
            at: None,
            began: now,
            turn: None,
            enter: None,
            is_opened: false,
            by_hand: None,
            answered: None,
            over: None,
            paused: None,
            rang: false,
            was_busy: false,
            was: None,
            clock: None,
            took_it: false,
            given: false,
            wanted: false,
            stopped: Lately::NEVER,
            refused: Lately::NEVER,
            halted: false,
            replied: Lately::NEVER,
            late: vec![],
            resumed: Lately::NEVER,
            tolled: Lately::NEVER,
            waited: false,
            word: String::new(),
            unread: String::new(),
            speaks: false,
            hushed: None,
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
        self.reply(now);
        // Its server may have said already that it went on with this answer.
        let answers = self.is_blocked() || self.resumed.is(now);
        // An Enter in a question of an agent that works for somebody else is only an answer.
        if answers && self.left.is_none() && self.owner == Owner::Others {
            return;
        }
        (self.enter, self.is_opened, self.answered, self.unseen) = (Some(now), false, None, None);
        (self.was_busy, self.took_it) = (self.tells() && self.stop.is_none(), false);
        self.was = self.reports.then_some((self.owner, self.lent));
        self.word.clear();
        if self.reports {
            self.lent = self.served && (self.lent || self.owner == Owner::Others);
            self.owner = Owner::User;
        }
        // The answer to what a turn left asking begins no other turn, and nobody waits for one by it.
        if answers && (self.over.is_some() || self.paused.is_some()) {
            return;
        }
        if self.over.take().is_some() {
            self.look_for_a_wait(now);
        }
        self.given = true;
    }

    /// Its user pressed a key that stops it, if that's what it does there.
    fn halt(&mut self, now: Instant) {
        self.refused = Lately::now_if(self.is_blocked() || self.resumed.is(now), now);
        self.stopped = Lately::now_if(true, now);
        self.reply(now);
    }

    /// A key of its user went there, maybe to what it asks.
    fn reply(&mut self, now: Instant) {
        self.replied = Lately::now_if(self.is_blocked(), now);
        self.late.clear();
    }

    /// Another turn begins, by itself or by what somebody gave it.
    fn begin(&mut self) {
        (self.answered, self.hushed, self.over, self.paused) = (None, None, None, None);
        (self.rang, self.wanted, self.halted) = (false, false, false);
        self.turn_the_page();
    }

    /// The words of a turn aren't those of the next, which may have none. Until then they're what nobody has seen.
    fn turn_the_page(&mut self) {
        let word = mem::take(&mut self.word);
        if self.unseen.is_none() {
            self.unread.clear();
        } else if !word.is_empty() {
            self.unread = word;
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
        match self.stop {
            None if self.waited => self.over = Some(now),
            Some(Stop::Blocked { .. }) if self.waited => self.paused = Some(now),
            _ => {}
        }
        self.is_waiting = self.waits();
        let has_ended = self.is_waiting || matches!(self.stop, Some(Stop::Done(_) | Stop::Error(_)));
        let is_unseen = !self.seen && has_ended;
        self.unseen = is_unseen.then_some(Unseen {
            since: now,
            call: None,
            is_second: false,
            owes: false,
            alone: true,
            is_theirs,
        });
        // Its work came of an Enter, though it isn't known when that was.
        self.enter = self.enter.or_else(|| (is_theirs && (self.stop.is_none() || self.is_blocked())).then_some(now));
    }

    /// `says` tells whether the program there reports. None if its server doesn't say.
    fn hear(&mut self, details: Details, says: Option<bool>, so: Option<Since>, now: Instant) {
        // A stop that is only heard now, and began before their last Enter, as in a tab that has just gone to another
        // machine: it's taken as it happened, before that Enter, or it would pass for the answer to it. One that was
        // known to work when the Enter came has `was_busy` for that.
        // By more than a moment: each of the two clocks may be off by a little.
        let clock = self.clock;
        let is_before = |enter: &Instant| {
            // With no word of the clock at that Enter, by the other one alone.
            so.is_some_and(|so| {
                so.is_before(&Moment { steady: *enter, clock: clock.unwrap_or(so.heard.clock) }, MOMENT)
            })
        };
        let is_news = match &details.activity {
            Activity::Stopped(stop) => self.stop.as_ref() != Some(stop) || self.is_another(so),
            Activity::Working => {
                self.took_it |= self.enter.is_some_and(|enter| so.is_some() && !is_before(&enter));
                false
            }
            Activity::Untold => false,
        };
        let is_old = is_news && !self.was_busy && !self.took_it;
        if let Some(enter) = self.enter.filter(|enter| is_old && is_before(enter)) {
            self.enter = None;
            if let Some((owner, lent)) = self.was.take() {
                (self.owner, self.lent) = (owner, lent);
            }
            self.take(details, says, so, now);
            // It stopped before that Enter, however late that is heard: work that follows is for whoever pressed it.
            self.since = self.since.min(enter);
            self.give(enter);
        } else {
            self.take(details, says, so, now);
        }
        if mem::take(&mut self.is_met) {
            self.meet(now);
        }
        self.look_for_a_wait(now);
    }

    /// Whether an app that starts now should know that its turn is over: nothing would tell.
    const fn rests(&self) -> bool {
        let is_over = self.stop.is_none() && self.over.is_some() || self.is_blocked() && self.paused.is_some();
        self.tells() && is_over
    }

    /// Whether its turn is over, and only what it began goes on.
    fn waits(&self) -> bool {
        self.stop.is_none() && self.tells() && (self.over.is_some() || self.says_that_it_waits())
    }

    /// In the words of its report, which stand until that's over or another turn begins.
    fn says_that_it_waits(&self) -> bool {
        let is_over = |doing: &Doing| AGENTS.iter().any(|agent| (agent.only_left_commands)(&doing.words));
        self.doing.as_ref().is_some_and(is_over)
    }

    /// What it does changed. After a turn that a bell or a notification ended, that's how another one shows: what
    /// the first one left has ended, or something new runs. Its own report of that end may come right after it.
    fn does(&mut self, doing: Doing, now: Instant) {
        let is_other = self.doing.as_ref().is_some_and(|before| before.words != doing.words);
        self.doing = Some(doing);
        if is_other && self.over.is_some_and(|over| now > over + MOMENT) {
            self.over = None;
        }
        self.look_for_a_wait(now);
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
        } else if waited && !waits && self.stop.is_none() {
            self.began = now;
            self.begin();
            // Its server still counts from when the first of all this began.
            let clock = SystemTime::now().duration_since(UNIX_EPOCH).ok();
            self.turn = clock.and_then(|clock| clock.as_millis().try_into().ok());
        }
    }

    /// Whether what is heard now began at another time than what was heard last, if both times are known.
    fn is_another(&self, so: Option<Since>) -> bool {
        so.zip(self.at).is_some_and(|(so, before)| so.at != before)
    }

    fn take(&mut self, details: Details, says: Option<bool>, so: Option<Since>, now: Instant) {
        let Details { at_prompt, activity } = details;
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
        // The same stop since another time is another one: what went on between the two was too short to be told, or
        // came while nothing of that machine was heard. So it went on, as far as anything here is concerned.
        if stop.is_some() && stop == self.stop && self.is_another(so) {
            self.change(None, now);
        }
        self.at = so.map(|so| so.at);
        if stop != self.stop {
            let late = mem::take(&mut self.late);
            self.change(stop, now);
            // Unless its user has just told it to leave.
            if died && self.enter.is_none_or(|enter| enter + CHAT <= now) {
                self.answer(true, now);
            }
            // It said this after it went on, which is only known now: its words come by another way than how it is.
            for (word, at) in late {
                if at.is(now) {
                    self.speak(word, now);
                }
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
            // The next agent there is another.
            (self.owner, self.served, self.lent, self.speaks, self.over) = (Owner::Others, false, false, false, None);
        }
        self.served |= self.tells() && self.stop.is_none() && self.owner == Owner::Others;
    }

    /// It no longer reports. What it last said stays, except for a question, which would call again if it came back. It
    /// keeps its owner until an Enter of the user begins something else.
    fn leave(&mut self, now: Instant) {
        self.left = self.left.or(Some(now));
        (self.rested, self.over, self.paused, self.speaks) = (None, None, None, false);
        if self.is_blocked() {
            self.unseen = None;
        }
    }

    fn change(&mut self, stop: Option<Stop>, now: Instant) {
        let asked = self.is_blocked();
        self.turn = self.turn.filter(|_| asked && stop.is_none() || matches!(stop, Some(Stop::Blocked { .. })));
        // Work after a rest belongs to whoever asked for it. After a question it goes on as before.
        if self.stop.is_some() && !self.is_blocked() {
            self.enter = self.enter.filter(|enter| *enter + MOMENT >= self.since && now <= *enter + CHAT);
            if self.enter.is_none() && self.owner == Owner::Unknown {
                self.owner = Owner::Unsure;
            }
            self.given &= self.enter.is_some(); // that one gave it nothing, as in an empty box
        }
        if self.reports && self.enter.is_some() && stop != Some(Stop::Idle) {
            self.owner = Owner::User;
        }
        if self.is_blocked() {
            self.unseen = None; // somebody answered
        }
        (self.stop, self.since, self.is_opened) = (stop, now, false);
        self.resumed = Lately::now_if(asked && self.stop.is_none(), now);
        // What a turn left running may ask something, and goes on with the answer: no other turn began.
        match &self.stop {
            Some(Stop::Blocked { .. }) => {
                self.paused = self.over.take().or(self.paused);
                self.replied = Lately::NEVER;
            }
            Some(_) => (self.over, self.paused) = (None, None),
            None if asked && self.paused.is_some() => (self.over, self.is_waiting) = (self.paused.take(), self.tells()),
            None => {}
        }
        self.rested = matches!(self.stop, Some(Stop::Done(_) | Stop::Error(_))).then_some(now);
        self.take_back();
        match &self.stop {
            None => {
                self.began = now;
                // After a question the same turn goes on.
                if !asked {
                    self.begin();
                }
            }
            Some(Stop::Blocked { .. }) if self.may_ask_them() => self.miss(Some(now), now),
            Some(Stop::Done(_) | Stop::Error(_)) => self.answer(true, now),
            Some(Stop::Idle | Stop::Ended(_) | Stop::Gone) => self.unseen = None,
            Some(Stop::Blocked { .. }) => {}
        }
    }

    /// It rang, or notified with these words.
    fn speak(&mut self, word: String, now: Instant) {
        if self.is_blocked() {
            // Whatever it says while it asks is a reminder of that, unless its user has just answered: then its
            // server may be about to say that it went on.
            if self.replied.is(now) {
                self.late.push((word, Lately::now_if(true, now)));
            }
            return;
        }
        // Its user has just refused what it asked. So what it says is no answer, but at most a reminder of that.
        let word = if self.refused.is(now) { String::new() } else { word };
        let is_unknown = self.owner == Owner::Unknown;
        // One that ended a turn in this way has ended another, which didn't show when it began: long after, or with
        // other words.
        let is_other = !word.is_empty() && !self.word.is_empty() && word != self.word;
        let since = if is_other { MOMENT } else { LAG };
        if self.stop.is_none() && !self.says_that_it_waits() && self.over.is_some_and(|over| now > over + since) {
            (self.over, self.answered) = (None, None);
            self.look_for_a_wait(now);
        }
        // The words of an end that had none a moment ago.
        if !word.is_empty() && self.hushed.take_if(|since| now <= *since + LAG).is_some() {
            self.word.clone_from(&word);
            return self.miss(Some(now), now);
        }
        // It said so in its report, and some say a minute later that they still wait.
        let is_known = self.is_waiting || self.stop.is_some() && (!is_unknown || self.has_told);
        // The words of a turn that ends with them, or that it has just said to be over.
        let is_of_the_end = self.stop.is_none() && !is_known || self.has_just_answered(now);
        if !is_known {
            self.has_told = true;
            if is_unknown {
                self.miss(Some(now), now);
            } else if self.stop.is_none() {
                (self.over, self.rang) = (Some(now), word.is_empty());
                self.halted = self.rang && self.stopped.is(now);
                self.look_for_a_wait(now);
            } else {
                self.answer(false, now);
            }
        }
        if is_of_the_end && !word.is_empty() {
            (self.word, self.speaks, self.rang) = (word, true, false);
        } else if word.is_empty() && is_known {
            // The bell of an end that its report told first, or is about to tell.
            self.rang |= is_of_the_end && self.word.is_empty();
            self.tolled = Lately::now_if(true, now);
        }
    }

    fn has_just_answered(&self, now: Instant) -> bool {
        self.answered.is_some_and(|answered| now <= answered + LAG)
    }

    /// A turn ended, which calls its user once, however it's told and whatever began it. Nothing of it goes on when
    /// `is_over`.
    fn answer(&mut self, is_over: bool, now: Instant) {
        match self.owner {
            Owner::User => {}
            Owner::Others => return self.miss(None, now),
            Owner::Unknown | Owner::Unsure => return,
        }
        // An end right after an Enter that came while it worked is of the work before, and that Enter is for the next.
        // If it was at rest, this is the end of what that Enter gave it, though it was never seen at work.
        let is_before = self.was_busy && self.enter.is_some_and(|enter| enter > self.began && now <= enter + MOMENT);
        // What it does after the answer to what its user gave it is for whoever it worked for before.
        let is_theirs = !self.lent || self.enter.is_some();
        let is_another = !self.has_just_answered(now);
        if is_another {
            self.turn_the_page();
            self.rang |= self.tolled.is(now);
            // Unless this one is silent, what it says is of itself.
            if !(self.rang && self.speaks) {
                self.unread.clear();
            }
            self.wanted = !is_before && mem::take(&mut self.given);
            self.halted |= is_over && !self.reports_words() && self.stopped.is(now);
        }
        let calls = !is_before && is_theirs && is_another;
        self.answered = Some(now);
        if !is_before && (is_over || self.lent) {
            self.enter = None;
        }
        self.miss(calls.then_some(now), now);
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
                let is_theirs = self.owner != Owner::Others;
                let owes = before.is_some_and(|before| before.call.is_some());
                Some(Unseen { since: now, call: first, is_second: before.is_some(), owes, alone: false, is_theirs })
            }
        };
    }

    /// Whether its report of the end has words of its own.
    const fn reports_words(&self) -> bool {
        matches!(&self.stop, Some(Stop::Done(why)) if !why.is_empty())
    }

    /// Whether nobody waits for the turn that just ended. Its user stopped it themselves. Or it began by itself and had
    /// no words for them: an agent that says them when there are some only rang. Not while an end before it is still
    /// to call.
    const fn is_silent(&self) -> bool {
        let owes = matches!(self.unseen, Some(Unseen { owes: true, .. }));
        let may_have_none = matches!(self.stop, None | Some(Stop::Done(_))) && self.tells();
        let is_expected = self.halted || self.rang && self.speaks && !self.wanted && !self.reports_words();
        is_expected && self.word.is_empty() && self.brings.is_none() && !owes && may_have_none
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
        let since = unseen.since;
        // An agent says in more than one way that a turn is over, and its words may come last.
        let least = match touched {
            Some(_) => READING,
            None if self.stop.is_none() || self.speaks && !self.is_blocked() => MOMENT,
            None => Duration::ZERO,
        };
        let call = call.max(since + least);
        if now < call {
            self.due = Some(call);
            return false;
        }
        if self.is_silent() {
            // If its words still come, that's the call.
            (self.answered, self.hushed) = (None, Some(since));
            self.unseen = self.unseen.filter(|unseen| unseen.is_second).map(|unseen| Unseen { call: None, ..unseen });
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
        self.hushed = self.hushed.filter(|since| then <= *since + MOMENT);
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

    /// What it said of the end that nobody has seen, or of the one before it if that one had no words.
    fn heard(&self) -> Option<&str> {
        let unread = Some(self.unread.as_str()).filter(|unread| !unread.is_empty() && self.unseen.is_some());
        Some(self.word.as_str()).filter(|word| !word.is_empty()).or(unread)
    }

    fn said(&self) -> String {
        let (what, why) = match &self.stop {
            None | Some(Stop::Done(_)) if !self.word.is_empty() => return self.word.clone(),
            Some(Stop::Done(why)) if !why.is_empty() => ("Done", why.as_str()),
            None | Some(Stop::Done(_)) if let Some(heard) = self.heard() => return heard.into(),
            None if self.left.is_some() => return "Answered".into(),
            None => return "Answered, and something of it still runs".into(),
            Some(Stop::Blocked { kind, why }) if why.is_empty() => return needs(kind).into(),
            Some(Stop::Blocked { why, .. }) => ("Needs you", why.as_str()),
            Some(Stop::Error(why)) => ("Failed", why.as_str()),
            Some(Stop::Ended(code)) => return format!("Ended in the middle of it, with {code}"),
            Some(Stop::Done(_)) => return "Done".into(),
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
            // What it said of that end by a notification, if its report has no words.
            Some(Stop::Done(why)) if why.is_empty() => self.heard().unwrap_or_default().into(),
            Some(Stop::Done(why)) => why.clone(),
            // It answered and works on. The answer is what its user hasn't seen yet.
            None if has_answered => self.said(),
            None => self.doing.as_ref().map_or_default(|doing| doing.words.clone()),
            Some(Stop::Error(_) | Stop::Ended(_)) => self.said(),
            Some(Stop::Idle | Stop::Gone) => String::new(),
        };
        // Since when something there works says nothing of how long its answer waits, or what it left goes on.
        let is_known = sign.is_some() || is_unseen || !matches!(self.stop, Some(Stop::Idle | Stop::Done(_)));
        let rests = self.stop.is_none() && (has_answered || self.is_waiting);
        let since = self.doing.as_ref().filter(|_| is_known && !rests).map(|doing| doing.since);
        // A turn that began by itself is younger than that.
        let since = since.map(|since| self.turn.filter(|_| self.stop.is_none()).unwrap_or(since));
        Some(Told { sign, words: one_line(&words), since, marked: false })
    }
}

/// What somebody's hand gave to a program, as far as it says what the agent there does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hand {
    /// An Enter that sends something.
    Enter,
    /// A key that has a program stop what it does: Escape and Control C, as its server takes them.
    Stop,
    /// Anything else that it reads: it may be the answer to what the program asks.
    Other,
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
    /// Those whose turn was over with something of it still running when the last app ended, until this one hears of
    /// them: a turn ends by a bell or a notification, which nothing says again.
    waited: BTreeSet<u32>,
    /// The same of those that say what they answered, which is only learned as they do.
    spoke: BTreeSet<u32>,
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

    pub fn give(&mut self, pane: u32, at: Moment) {
        self.marked.remove(&pane);
        self.answers.remove(&pane);
        let agent = self.agent(pane, at.steady);
        agent.give(at.steady);
        if agent.enter == Some(at.steady) {
            agent.clock = Some(at.clock);
        }
    }

    /// Its user typed this there.
    pub fn press(&mut self, pane: u32, hand: Hand, at: Moment) {
        if hand == Hand::Enter {
            return self.give(pane, at);
        }
        let now = at.steady;
        let Some(agent) = self.agents.get_mut(&pane) else { return };
        match hand {
            Hand::Stop => agent.halt(now),
            Hand::Enter | Hand::Other => agent.reply(now),
        }
    }

    pub fn hear(&mut self, pane: u32, heard: Heard, now: Instant) {
        match heard {
            Heard::Does(details, says, so) => {
                let (waited, spoke) = (self.waited.remove(&pane), self.spoke.remove(&pane));
                let agent = self.agent(pane, now);
                if agent.is_met {
                    (agent.waited, agent.speaks) = (waited, spoke);
                }
                agent.hear(details, says, so, now);
            }
            Heard::Doing(doing) => {
                self.agent(pane, now).does(doing, now);
            }
            Heard::Past(past) => self.agent(pane, now).learn(past),
            Heard::Asked(asked) => {
                let agent = self.agent(pane, now);
                // It was told of another one, which is a turn for it, though nothing else may show that.
                if asked.len() > agent.asked.len() && agent.over.take().is_some() {
                    agent.look_for_a_wait(now);
                }
                agent.asked = asked;
            }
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
        if let Some(agent) = self.agents.get_mut(&pane) {
            agent.unseen = None; // either way they know of it, so it calls no more
        }
        if !is_seen {
            self.marked.insert(pane);
            return;
        }
        self.marked.remove(&pane);
        self.answers.remove(&pane);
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

    /// Those whose turn is over while something of it still runs, and those that say what they answered: the next
    /// app can't tell either by itself.
    pub fn known(&self) -> [Vec<u32>; 2] {
        let of = |is_so: fn(&Agent) -> bool, before: &BTreeSet<u32>| {
            let now = self.agents.iter().filter(|(_, agent)| is_so(agent)).map(|(pane, _)| *pane);
            // Not heard yet by this app.
            let still = before.iter().copied().filter(|pane| self.agents.get(pane).is_none_or(|agent| agent.is_met));
            now.chain(still).collect::<BTreeSet<_>>().into_iter().collect()
        };
        [of(Agent::rests, &self.waited), of(|agent| agent.speaks, &self.spoke)]
    }

    /// Takes these back as the windows of the last time open.
    pub fn take_back(&mut self, marked: &[u32], answers: &[u32], [waiting, speaking]: [&[u32]; 2]) {
        self.marked.extend(marked);
        self.answers.extend(answers);
        self.waited.extend(waiting);
        self.spoke.extend(speaking);
        self.last.clear();
        self.is_used = false;
    }

    pub fn drop_marks(&mut self, is_gone: impl Fn(u32) -> bool) {
        for panes in [&mut self.marked, &mut self.answers, &mut self.waited, &mut self.spoke] {
            panes.retain(|pane| !is_gone(*pane));
        }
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
        /// How far the clock went on while the machine slept, and the time here stood still.
        slept: Duration,
    }

    impl Stage {
        fn new() -> Self {
            let now = Instant::now();
            let (eyes, slept) = (HashMap::new(), Duration::ZERO);
            let mut stage = Self { calls: Calls::default(), start: now, now, eyes, heard: vec![], slept };
            stage.says(Stop::Idle);
            stage
        }

        /// An app that starts, with a pane that was there before it.
        fn again(was_there: bool) -> Self {
            let now = Instant::now();
            let mut calls = Calls::default();
            calls.meet(PANE, was_there, now);
            Self { calls, start: now, now, eyes: HashMap::new(), heard: vec![], slept: Duration::ZERO }
        }

        /// Now, by both clocks.
        fn moment(&self) -> Moment {
            let clock = UNIX_EPOCH + Duration::from_secs(1 << 30) + (self.now - self.start) + self.slept;
            Moment { steady: self.now, clock }
        }

        /// The machine sleeps for so long: only its clock goes on.
        fn sleeps(&mut self, seconds: u64) -> &mut Self {
            self.slept += Duration::from_secs(seconds);
            self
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
            self.calls.hear(PANE, Heard::Does(Details { at_prompt, activity }, reports, None), self.now);
            self.look();
            self
        }

        /// As a server says it that also tells since when: `at` by its clock, and `ago` seconds before now.
        fn stops(&mut self, stop: Option<Stop>, at: u64, ago: u64) -> &mut Self {
            self.stopped(stop, at, Duration::from_secs(ago))
        }

        fn stopped(&mut self, stop: Option<Stop>, at: u64, lasted: Duration) -> &mut Self {
            let so = Since { at, lasted, heard: self.moment() };
            let details =
                Details { at_prompt: Some(false), activity: stop.map_or(Activity::Working, Activity::Stopped) };
            self.calls.hear(PANE, Heard::Does(details, Some(true), Some(so)), self.now);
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
            self.enters().works()
        }

        /// Their Enter alone, before its server says what came of it.
        fn enters(&mut self) -> &mut Self {
            self.calls.give(PANE, self.moment());
            self
        }

        /// Their Escape.
        fn halts(&mut self) -> &mut Self {
            self.calls.press(PANE, Hand::Stop, self.moment());
            self
        }

        /// Any other key of theirs.
        fn types(&mut self) -> &mut Self {
            self.calls.press(PANE, Hand::Other, self.moment());
            self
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
        stage.touch().give().leave().wait(300).speaks("All three are").says(done()).wait(600);
        assert_eq!(told(&stage).words, "All three are", "its report of the end has no words");
        stage.touch().give().leave().wait(300).says(done()).wait(600);
        assert_eq!(told(&stage).words, "", "and neither has this end");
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
        stage.calls.give(PANE, stage.moment());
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

    /// A turn shorter than what a machine tells of, or one that fell whole in a time with no connection: the same end,
    /// in the same words, and only its time says that it's another.
    #[test]
    fn the_same_end_since_another_time_is_another_end() {
        let mut stage = Stage::new();
        stage.enters().stops(None, 10, 0).wait(30).stops(Some(done()), 40, 0);
        assert_eq!(stage.wait(300).heard(), ["Done"]);
        stage.stops(Some(done()), 40, 300);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec![], Some(Sign::Ended)), "said again, as it was");
        assert_eq!(stage.touch().leave().sign(), None);
        stage.touch().enters().leave().wait(5).stops(Some(done()), 900, 2);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        // A question that was answered and is asked again in the same words is another question.
        stage.touch().give().stops(Some(asks()), 1000, 0);
        assert_eq!(stage.wait(300).heard(), ["Needs you: run it"]);
        stage.stops(Some(asks()), 1200, 0);
        assert_eq!(stage.wait(300).heard(), ["Needs you: run it"]);
    }

    /// What it does comes before how it is, and with another machine something may be read between the two. So the
    /// time that counts is the one that came with the state, and never the newest that was heard.
    #[test]
    fn a_new_time_is_of_the_state_that_comes_with_it() {
        let mut stage = Stage::new();
        stage.enters().stops(None, 10, 0).wait(30).stops(Some(done()), 40, 0);
        assert_eq!(stage.wait(300).heard(), ["Done"]);
        stage.touch().enters().leave();
        stage.calls.hear(PANE, Heard::Doing(Doing { words: String::new(), since: 900 }), stage.now);
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec![], None), "the time of what it begins now");
        stage.stops(None, 900, 30).wait(30).stops(Some(done()), 960, 0);
        assert_eq!(stage.wait(300).heard(), ["Done"]);
    }

    /// In a tab that has just gone to another machine, an Enter may come before anything was heard of the agent there.
    /// What comes then may be how it was before that Enter.
    #[test]
    fn an_answer_from_before_an_enter_is_not_the_answer_to_it() {
        let mut stage = Stage::again(true);
        stage.calls = Calls::default(); // nothing was heard of it
        stage.enters().wait(1).stops(Some(done()), 40, 600);
        assert_eq!(stage.wait(30).heard(), [""; 0], "it was done long before");
        stage.stops(None, 700, 0);
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec![], Some(Sign::Works)), "on what they gave it");
        stage.stops(Some(done()), 760, 0);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// The same, with an agent that was known to be done: a turn there passed while nothing of that machine was heard.
    #[test]
    fn the_same_end_from_before_an_enter_is_not_the_answer_to_it() {
        let mut stage = Stage::new();
        stage.enters().stops(None, 10, 0).wait(30).stops(Some(done()), 40, 0);
        assert_eq!(stage.wait(300).heard(), ["Done"]);
        stage.touch().enters().leave().wait(1).stops(Some(done()), 900, 300);
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec![], None), "another end, from before the Enter");
        stage.stops(None, 950, 0);
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec![], Some(Sign::Works)));
        stage.stops(Some(done()), 990, 0);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// A machine with an older Sofya doesn't say since when, and the first answer is taken for the one to the Enter.
    #[test]
    fn an_answer_with_no_time_is_the_answer_to_the_enter_before_it() {
        let mut stage = Stage::again(true);
        stage.calls = Calls::default();
        stage.enters().wait(1).says(done());
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// Over a slow link the old news may come seconds after the Enter. The work that follows is still what that Enter
    /// gave it: here an agent that says its words ends the turn with a bell alone, which calls only for a turn that
    /// somebody waits for.
    #[test]
    fn old_news_that_comes_late_leaves_the_enter_to_the_work_after_it() {
        let mut stage = Stage::new();
        stage.give().stops(None, 10, 0).wait(30).speaks("Ready").wait(2).stops(Some(done()), 40, 0);
        assert_eq!(stage.wait(300).heard(), ["Ready"]);
        stage.touch().enters().leave().wait(5).stops(Some(done()), 900, 300);
        assert_eq!((stage.wait(3).heard(), stage.sign()), (vec![], None));
        stage.stops(None, 950, 0).wait(30).speaks("").wait(2).stops(Some(done()), 990, 0);
        assert_eq!(stage.wait(300).heard(), ["Answered, and something of it still runs"]);
    }

    /// One that was known to work when the Enter came ends what it did before, and that end is new: its user waits for
    /// it, though it began before they pressed the key.
    #[test]
    fn the_end_of_work_that_was_known_when_an_enter_came_still_calls() {
        let mut stage = Stage::new();
        stage.enters().stops(None, 10, 0).wait(100);
        stage.touch().enters().leave().wait(3).stops(Some(done()), 900, 5);
        assert_eq!((stage.wait(20).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        stage.stops(None, 950, 0).wait(30).stops(Some(done()), 990, 0);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// Only a stop is another one by its time. Work that is said again since another time goes on as it was: here an
    /// Enter came while it worked, so the end right after it is of the work before.
    #[test]
    fn work_since_another_time_is_the_same_work() {
        let mut stage = Stage::new();
        stage.give().stops(None, 10, 0).wait(100);
        stage.touch().enters().leave().stops(None, 50, 0).stops(Some(done()), 60, 0);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec![], Some(Sign::Ended)));
    }

    /// The time here stands still while this machine sleeps, and the agent of another one goes on: its answer then
    /// seems older than the Enter that began it. Work that was heard to begin after that Enter says that it isn't.
    #[test]
    fn an_answer_to_work_that_began_after_the_enter_is_never_from_before_it() {
        let mut stage = Stage::new();
        stage.stops(Some(Stop::Idle), 5, 0).wait(100);
        stage.touch().enters().leave().wait(1).stops(None, 10, 0).wait(30).stops(Some(done()), 40, 300);
        assert_eq!((stage.wait(300).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// Work that is said with no time, or since before the Enter, may be old news too, and says nothing of what comes
    /// after it.
    #[test]
    fn work_from_before_an_enter_does_not_make_an_old_answer_new() {
        for timed in [false, true] {
            let mut stage = Stage::again(true);
            stage.calls = Calls::default();
            stage.enters();
            if timed {
                stage.stops(None, 10, 300)
            } else {
                stage.works()
            };
            stage.wait(30).stops(Some(done()), 40, 200);
            assert_eq!(stage.wait(30).heard(), [""; 0], "{timed}: it was done before");
            stage.stops(None, 700, 0).wait(30).stops(Some(done()), 760, 0);
            assert_eq!((stage.wait(300).heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)), "{timed}");
        }
    }

    /// Each of the first with each of the others.
    fn each_with_both<T>(first: &[T], second: [bool; 2], third: [bool; 2]) -> impl Iterator<Item = (&T, bool, bool)> {
        first.iter().flat_map(move |one| second.into_iter().flat_map(move |two| third.map(|three| (one, two, three))))
    }

    /// Old news is taken as it happened: all is as if it had been heard before the Enter.
    #[test]
    fn a_stop_from_before_an_enter_ends_as_if_it_had_been_heard_first() {
        let stops = [done(), asks(), Stop::Error("no".into()), Stop::Idle];
        // With an agent that speaks and only rang at that end, it began by itself: nobody waits for it.
        for (stop, is_theirs, rings) in each_with_both(&stops, [false, true], [false, true]) {
            let run = |is_late: bool| {
                let mut stage = Stage::new();
                stage.stops(Some(Stop::Idle), 5, 0);
                if is_theirs {
                    stage.touch().enters().leave().stops(None, 10, 0).wait(30).stops(Some(done()), 40, 0);
                }
                if rings {
                    stage.speaks("It is there");
                }
                stage.wait(400).heard();
                let ends = |stage: &mut Stage| {
                    if rings {
                        stage.speaks("");
                    }
                    stage.stops(Some(stop.clone()), 900, 300);
                };
                if is_late {
                    stage.touch().enters().leave().wait(1);
                    ends(&mut stage);
                } else {
                    stage.touch();
                    ends(&mut stage);
                    stage.enters().leave().wait(1);
                }
                let first = (stage.wait(30).heard(), stage.sign());
                stage.stops(None, 950, 0);
                let second = (stage.wait(30).heard(), stage.sign());
                stage.stops(Some(done()), 990, 0);
                (first, second, (stage.wait(300).heard(), stage.sign()))
            };
            assert_eq!(run(true), run(false), "{stop:?}, of their own agent: {is_theirs}, it rings: {rings}");
        }
    }

    /// Another machine goes on while this one sleeps, and the time here stands still: an answer that began there
    /// meanwhile would seem older than the Enter. The clock tells that this machine slept, and that nothing is old.
    #[test]
    fn an_answer_from_while_this_machine_slept_is_the_answer_to_the_enter() {
        let mut stage = Stage::new();
        stage.stops(Some(Stop::Idle), 5, 0).wait(60);
        stage.touch().enters().leave().sleeps(600).wait(1).stopped(Some(done()), 900, Duration::from_secs(200));
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec!["Done".to_owned()], Some(Sign::Ended)));
        // A clock that somebody set back says nothing: the time here still does.
        let mut stage = Stage::new();
        stage.stops(Some(Stop::Idle), 5, 0).wait(60);
        stage.touch().enters().leave().wait(5);
        stage.start += Duration::from_secs(3600);
        stage.stopped(Some(done()), 900, Duration::from_secs(2));
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec!["Done".to_owned()], Some(Sign::Ended)));
    }

    /// An app that starts doesn't know whose the work of an agent is until its server says who began it, which comes
    /// with the first news, after that Enter. What the Enter didn't change isn't taken back.
    #[test]
    fn an_old_question_of_an_agent_that_works_for_another_stays_the_others() {
        let mut stage = Stage::again(true);
        stage.touch().enters().leave().wait(1);
        stage.calls.hear(PANE, Heard::Past(Past { by_hand: false, seen: true }), stage.now);
        stage.stops(Some(asks()), 40, 300);
        assert_eq!((stage.wait(30).heard(), stage.sign()), (vec![], Some(Sign::OtherAsks)));
    }

    /// The same first news, when it is the answer: the agent was fast. One that seems to be from a moment before the
    /// Enter is the answer too, since two clocks tell when it was.
    #[test]
    fn an_answer_that_is_heard_first_and_came_after_the_enter_is_the_answer_to_it() {
        for lasted in [2000, 5900] {
            let mut stage = Stage::again(true);
            stage.calls = Calls::default();
            stage.enters().wait(5).stopped(Some(done()), 40, Duration::from_millis(lasted));
            let called = (stage.wait(300).heard(), stage.sign());
            assert_eq!(called, (vec!["Done".into()], Some(Sign::Ended)), "{lasted}");
        }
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

    /// A day with an agent that leads three others, as it comes with hooks that notify with the first words of each
    /// answer, and ring for a turn that had none. All the while its own report says that it works.
    #[test]
    fn a_conversation_with_an_agent_that_leads_others_calls_when_it_is_the_users_turn() {
        let mut stage = Stage::new();
        stage.touch().give().does("").wait(3).does("a · b · c").wait(7).leave();
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Works), vec![]));
        stage.speaks("Three are at it").does("Run the tests").does("a · b · c");
        assert_eq!((stage.heard(), stage.wait(1).heard()), (vec![], vec!["Three are at it".into()]), "in a second");
        assert_eq!(stage.wait(600).sign(), Some(Sign::Ended));
        assert_eq!((stage.touch().sign(), stage.heard()), (None, vec![]), "no ring: it's their turn");
        let told = stage.calls.told().remove(&PANE).unwrap();
        assert_eq!((told.words.as_str(), told.since), ("a · b · c", None), "what goes on is said beside");
        // One of them ends, and it has something to say of that, which nobody could expect.
        stage.leave().wait(600).does("b · c");
        let told = stage.calls.told().remove(&PANE).unwrap();
        assert!(told.sign == Some(Sign::Works) && told.since > Some(0), "a turn of its own, since now: {told:?}");
        stage.wait(20).speaks("The first is done").wait(2);
        assert_eq!((stage.heard(), stage.sign()), (vec!["The first is done".into()], Some(Sign::Ended)));
        // The next one ends, and it has nothing to say.
        stage.wait(600).does("c").wait(3).speaks("").wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)), "nothing is new");
        assert_eq!(stage.calls.told()[&PANE].words, "The first is done", "and that's still to read");
        assert_eq!(stage.touch().leave().sign(), None);
        // They give it something, and it asks in the middle of that.
        stage.touch().give().leave().wait(3);
        assert_eq!(stage.sign(), Some(Sign::Works));
        stage.says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Needs you: run it".into()], Some(Sign::Needs)));
        stage.touch().give().leave().wait(5);
        assert_eq!(stage.sign(), Some(Sign::Works), "the same turn goes on");
        stage.speaks("That's removed").wait(2);
        assert_eq!(stage.heard(), ["That's removed"]);
        // They stop it in the middle of the next.
        stage.touch().give().wait(5).halts().speaks("").leave().wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // The last one ends: its words, and then its report that nothing is left.
        stage.does("").wait(9).speaks("All three are done").says(done()).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec!["All three are done".into()], Some(Sign::Ended)));
        assert_eq!((stage.touch().leave().wait(9000).sign(), stage.heard()), (None, vec![]));
    }

    /// Its own report of an end comes right after the hook's, and a turn may begin before anything shows it.
    #[test]
    fn a_turn_that_nothing_showed_to_begin_calls_at_its_end() {
        let mut stage = Stage::new();
        stage.give().does("a · b").wait(30).speaks("Two are at it").wait(2);
        assert_eq!(stage.heard(), ["Two are at it"]);
        assert_eq!(stage.wait(60).speaks("One more thing").wait(2).heard(), ["One more thing"]);
        assert_eq!(stage.touch().leave().sign(), None);
    }

    /// Without them it says that it works until the last of the others is done, and nobody can tell its turns apart.
    #[test]
    fn an_agent_that_says_nothing_of_its_turns_calls_for_a_question_and_at_the_end_of_it_all() {
        let mut stage = Stage::new();
        stage.give().does("a · b · c").wait(3000).does("b · c").wait(3000).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
        stage.touch().give().does("").leave().wait(3000);
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Works), vec![]));
        stage.says(done());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// The command that a turn left may never end. When it does, the agent takes a turn for that.
    #[test]
    fn what_a_turn_left_running_is_no_work_and_its_end_is_another_turn() {
        let mut stage = Stage::new();
        stage.give().wait(30).does("1 shell still running").wait(2);
        assert_eq!(stage.heard(), [STILL]);
        assert_eq!(stage.wait(60).speaks("It waits for your input").wait(300).heard(), NOBODY, "that's known");
        assert_eq!(stage.touch().leave().wait(300).sign(), None);
        stage.does("");
        assert_eq!(stage.sign(), Some(Sign::Works));
        stage.wait(5).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    /// Two ends may come close to each other, and the second one without anything that showed it to begin.
    #[test]
    fn the_words_of_another_end_call_again_and_those_of_the_same_end_dont() {
        let mut stage = Stage::new();
        stage.give().does("a · b").wait(30).speaks("One is done").wait(3).speaks("And so is the other").wait(2);
        assert_eq!(stage.heard(), ["One is done", "And so is the other"]);
        stage.wait(60).speaks("The same words").wait(3).speaks("The same words").wait(30);
        assert_eq!(stage.heard(), ["The same words"]);
    }

    /// One that only rings when it's done has nothing else to say it with. One that says what it answered had no words
    /// for a turn that it began by itself, as when one of those that it left ends.
    #[test]
    fn a_bell_is_silent_only_for_an_agent_that_would_have_sent_words() {
        let mut stage = Stage::new();
        stage.give().does("a · b").wait(30).speaks("").wait(2);
        assert_eq!(stage.heard(), [STILL]);
        stage.touch().give().leave().wait(30).speaks("Here it is").wait(2);
        assert_eq!(stage.heard(), ["Here it is"]);
        stage.touch().leave().does("b").wait(5).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // Its words may come after the bell, and an end that it only reports isn't one that it rang for.
        stage.does("").wait(5).speaks("").wait(3).speaks("Late words").wait(2);
        assert_eq!(stage.heard(), ["Late words"]);
        stage.touch().give().leave().wait(30).says(done()).wait(300);
        assert_eq!(stage.heard(), ["Done"]);
        // The last of them ends with no words, soon or long after the end before. The bell of that, that it does
        // nothing any more and that it's done come by two ways, in any order.
        for (gap, order) in [(5, 0), (5, 1), (5, 2), (50, 0), (50, 1), (50, 2)] {
            let mut stage = Stage::new();
            stage.give().does("a").wait(30).speaks("One is at it").wait(2).heard();
            stage.touch().leave().wait(gap);
            match order {
                0 => stage.does("").speaks("").says(done()),
                1 => stage.does("").says(done()).speaks(""),
                _ => stage.speaks("").does("").says(done()),
            };
            assert_eq!((stage.wait(300).heard(), stage.sign()), (vec![], None), "{gap}, {order}");
        }
    }

    /// A helper asks long after the turn that left it ended. The answer goes to the helper, and it's still the user's
    /// turn. Their Enter and how the agent is then come by two ways, in either order.
    #[test]
    fn the_answer_to_what_a_turn_left_asking_begins_no_other_turn() {
        for enter_first in [true, false] {
            let mut stage = Stage::new();
            stage.touch().give().does("a").leave().wait(2).speaks("One is at it").wait(9);
            assert_eq!(stage.heard(), ["One is at it"]);
            stage.wait(8).says(asks());
            assert_eq!(stage.heard(), ["Needs you: run it"]);
            stage.wait(6).speaks("It needs your permission").wait(8).touch();
            if enter_first {
                stage.enters().works()
            } else {
                stage.works().enters()
            };
            assert_eq!((stage.wait(3).sign(), stage.leave().wait(3).sign()), (None, None), "{enter_first}");
            stage.does("").wait(1).speaks("That one is back").says(done()).wait(2);
            assert_eq!(stage.heard(), ["That one is back"], "{enter_first}");
        }
    }

    /// As one that closes a menu, or comes too late.
    #[test]
    fn a_key_that_stops_no_turn_takes_no_words_from_the_next_end() {
        let mut stage = Stage::new();
        stage.touch().give().does("a").wait(30).speaks("One is at it").wait(5).touch().halts().leave();
        stage.does("").speaks("That one is back").says(done()).wait(3);
        assert_eq!(stage.heard(), ["That one is back"]);
    }

    /// Control C may end all that a turn had left.
    #[test]
    fn whoever_stops_what_a_turn_left_is_not_called_for_its_end() {
        for waits in [0, 5] {
            let mut stage = Stage::new();
            stage.touch().give().does("a · b").wait(30).speaks("Two are at it").wait(waits).touch().halts();
            stage.does("").says(done()).leave().wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec![], None), "{waits}");
            stage.touch().give().leave().wait(30).says(done()).wait(3);
            assert_eq!(stage.heard(), ["Done"], "{waits}: and the next is as any other");
        }
        // Its report may say more than that it ended.
        let mut stage = Stage::new();
        stage.touch().give().does("a").wait(30).speaks("One is at it").wait(5).touch().halts().leave();
        stage.does("").says(Stop::Done("That one is back".into())).wait(3);
        assert_eq!(stage.heard(), ["Done: That one is back"]);
    }

    /// The answer goes to a helper, so they wait for no turn of the agent by that.
    #[test]
    fn the_answer_to_a_helper_makes_nobody_wait_for_a_turn_with_no_words() {
        for enter_first in [true, false] {
            let mut stage = Stage::new();
            stage.touch().give().does("a").wait(30).speaks("One is at it").wait(5).says(asks()).wait(5).touch();
            if enter_first {
                stage.enters().works()
            } else {
                stage.works().enters()
            };
            stage.wait(5).leave().does("").wait(1).speaks("").says(done()).wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec![], None), "{enter_first}");
        }
    }

    /// They know that it stopped, since they did that. The bell only says that no turn goes on.
    #[test]
    fn a_turn_that_its_user_stopped_calls_nobody() {
        // Long in front of it, gone at once, and before it ever said what it answered.
        for (speaks, stays) in [(true, 300), (true, 0), (false, 300)] {
            let mut stage = Stage::new();
            stage.touch().give().does("a").wait(30);
            if speaks {
                stage.speaks("One is at it").wait(2).touch().give().wait(5);
            }
            stage.halts().speaks("").wait(stays).leave().wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec![], None), "{speaks}, {stays}");
            let told = stage.calls.told().remove(&PANE).unwrap();
            assert_eq!((told.words.as_str(), told.since), ("a", None), "no ring, and what still runs");
            // Nor is what it says as they refuse what it asks, and the next turn is as any other.
            stage.touch().give().wait(5).says(asks()).halts().works().speaks("It needs your permission");
            assert_eq!((stage.leave().wait(300).heard(), stage.sign()), (vec![], None), "{speaks}, {stays}");
            stage.touch().give().leave().wait(30).speaks("").wait(2);
            assert_eq!(stage.heard(), [STILL], "{speaks}, {stays}: this one they wait for");
        }
    }

    /// It closed a menu, or cleared what they had typed. Whether the turn ends right then or later, it goes on.
    #[test]
    fn a_key_that_stopped_nothing_in_a_turn_takes_no_call_from_its_end() {
        let begin = || {
            let mut stage = Stage::new();
            stage.give().wait(30).speaks("Here it is").says(done()).wait(2).heard();
            stage.touch().give().wait(20).touch().halts();
            stage
        };
        for words_first in [true, false] {
            let mut stage = begin();
            if words_first {
                stage.speaks("The answer").says(done())
            } else {
                stage.says(done()).speaks("The answer")
            };
            stage.leave().wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec!["The answer".into()], Some(Sign::Ended)), "{words_first}");
        }
        let mut stage = begin();
        stage.wait(20).leave().wait(5).speaks("").says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)), "they wait for it still");
        // Nor from the end of what that turn left.
        let mut stage = begin();
        stage.speaks("One is at it").leave().wait(30).says(done()).wait(3);
        assert_eq!(stage.heard(), ["One is at it", "Done"]);
    }

    /// An empty box, or a line of a menu. What the agent begins by itself long after that is not of that Enter.
    #[test]
    fn an_enter_that_gave_nothing_makes_nobody_wait() {
        let mut stage = Stage::new();
        stage.give().wait(30).speaks("Here it is").says(done()).wait(2).heard();
        stage.touch().enters().leave().wait(600).works().wait(30).speaks("").says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    /// Some have them there and only ring beside that.
    #[test]
    fn the_words_of_a_report_call_as_those_of_a_notification() {
        let wordy = || Stop::Done("That one is back".into());
        for bell_first in [true, false] {
            let mut stage = Stage::new();
            stage.give().does("a").wait(30).speaks("One is at it").wait(2).heard();
            stage.does("").wait(20);
            if bell_first {
                stage.speaks("").says(wordy())
            } else {
                stage.says(wordy()).speaks("")
            };
            assert_eq!(stage.wait(300).heard(), ["Done: That one is back"], "{bell_first}");
        }
    }

    /// The next one waits for its end: that Enter came too late for the one before.
    #[test]
    fn whoever_types_as_a_turn_ends_waits_for_the_next_though_it_has_no_words() {
        let mut stage = Stage::new();
        stage.touch().give().does("a").wait(30).speaks("One is at it").wait(2).touch().give().wait(30);
        stage.touch().enters().speaks("").wait(2).does("b").leave().wait(30).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![STILL.into()], Some(Sign::Ended)));
    }

    /// Two things are taken together only if they come within a moment. Later than that each is what it seems.
    #[test]
    fn what_comes_late_is_taken_for_what_it_seems() {
        let rests = || {
            let mut stage = Stage::new();
            stage.touch().give().does("a").wait(30).speaks("One is at it").wait(5);
            stage
        };
        let works = (vec![], Some(Sign::Works));
        // They answered, and its words come long before it's known to go on, or long after their key.
        let mut stage = rests();
        stage.give().wait(5).says(asks()).touch().enters().speaks("That's removed").wait(2).works().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), works, "words, and then it goes on");
        let mut stage = rests();
        stage.give().wait(5).says(asks()).touch().types().wait(2).speaks("It needs you").works().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), works, "a key, and then words");
        // A helper went on, and then there's an Enter.
        let mut stage = rests();
        stage.says(asks()).touch().works().wait(2).enters().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), works);
        // A bell, and then an end.
        let mut stage = rests();
        stage.leave().speaks("").wait(2).does("").says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        // A key at one question says nothing of the next.
        let mut stage = rests();
        stage
            .give()
            .wait(5)
            .says(asks())
            .touch()
            .types()
            .works()
            .says(Stop::Blocked { kind: "permission".into(), why: "run another".into() });
        stage.speaks("It needs your permission").works().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), works);
    }

    /// How it is may come before their Enter does.
    #[test]
    fn work_that_shows_before_the_enter_that_began_it_is_of_that_enter() {
        let mut stage = Stage::new();
        stage.touch().says(Stop::Idle).wait(30).touch().works().enters().leave().wait(30).says(done()).wait(3);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        // Unless that was the answer to a question, which doesn't make the agent theirs.
        let mut stage = Stage::new();
        stage.works().wait(30).says(asks()).wait(30).touch().works().enters().leave().wait(30).says(done()).wait(3);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherEnded)));
    }

    /// Its words come with the picture of the pane, and how it is by another way, a little later. So the end of a turn
    /// may be heard while it still counts as asking.
    #[test]
    fn what_it_says_right_after_an_answer_is_of_what_came_after_it() {
        let asking = || {
            let mut stage = Stage::new();
            stage.give().does("a").wait(30).speaks("One is at it").wait(2).heard();
            stage.touch().give().wait(5).says(asks()).wait(3);
            stage
        };
        // They allow it, with Enter or with the number of that choice, and the turn ends at once.
        for with_enter in [true, false] {
            let mut stage = asking();
            if with_enter {
                stage.enters()
            } else {
                stage.types()
            };
            stage.speaks("That's removed").works().leave().wait(2);
            assert_eq!((stage.heard(), stage.sign()), (vec!["That's removed".into()], Some(Sign::Ended)));
        }
        // They stop it there, and by chance it reminds them of its question as it goes.
        let mut stage = asking();
        stage.halts().speaks("").speaks("It needs your permission").works().wait(300).leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None), "no ring: the turn is over");
        // It reminds them while they choose, and then they allow it: those words were of the question.
        let mut stage = asking();
        stage.wait(3).types().speaks("It needs your permission").enters().works().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Works)));
        assert_eq!(stage.speaks("That's removed").wait(2).heard(), ["That's removed"]);
        // The same, and it was known to go on before their key was. What it says later is an answer.
        let mut stage = asking();
        stage.works().halts().speaks("It needs your permission").leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        let mut stage = asking();
        stage.halts().works().leave().wait(5).speaks("I left it there").wait(2);
        assert_eq!(stage.heard(), ["I left it there"]);
        // A key that didn't answer all of it, and a reminder long after.
        let mut stage = asking();
        stage.enters().wait(6).speaks("It needs your permission").wait(9).works().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Works)));
    }

    /// The pane is in front of nobody in particular: the call for the first end waits, and the next turn has no words.
    #[test]
    fn an_answer_that_still_has_to_call_does_so_though_a_silent_turn_follows() {
        let mut stage = Stage::new();
        stage.touch().give().does("a · b").wait(30).speaks("One is done").wait(20);
        assert_eq!(stage.heard(), NOBODY, "they may be reading");
        stage.does("b").wait(5).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["One is done".into()], Some(Sign::Ended)));
    }

    /// What a turn left running asks, and goes on with the answer. That's no turn of the agent.
    #[test]
    fn a_question_of_what_a_turn_left_running_brings_no_ring_back() {
        let mut stage = Stage::new();
        stage.give().does("a").wait(30).speaks("One is at it").wait(2).heard();
        stage.touch().leave().says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Needs you: run it".into()], Some(Sign::Needs)));
        assert_eq!((stage.touch().give().leave().wait(300).sign(), stage.heard()), (None, vec![]));
        stage.does("").wait(5).speaks("All done").says(done()).wait(2);
        assert_eq!(stage.heard(), ["All done"]);
    }

    /// They gave it something and went away, so they wait for its end, whatever it has to say. What it begins by
    /// itself and ends with no words leaves everything as it was.
    #[test]
    fn a_turn_that_its_user_began_calls_though_it_ends_with_no_words() {
        let mut stage = Stage::new();
        stage.touch().give().leave().wait(30).speaks("Here it is").says(done()).wait(2);
        assert_eq!(stage.heard(), ["Here it is"]);
        stage.touch().give().leave().wait(30).speaks("").says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        // The same while something of it still runs.
        stage.touch().give().does("a").leave().wait(30).speaks("One is at it").wait(2).heard();
        stage.touch().give().leave().wait(30).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![STILL.into()], Some(Sign::Ended)));
        stage.touch().leave().does("").wait(5).speaks("").says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None), "nobody gave it that");
    }

    /// As after an update. Its turn ended by a notification, which nothing says again, and its server only knows
    /// that something of it works.
    #[test]
    fn after_a_restart_a_turn_that_was_over_still_is_and_the_agent_is_known_to_say_its_words() {
        const NOTHING: [Vec<u32>; 2] = [vec![], vec![]];
        let begin = |known: [&[u32]; 2]| {
            let mut stage = Stage::again(true);
            stage.calls.take_back(&[], &[], known);
            stage.calls.hear(PANE, Heard::Past(Past { by_hand: true, seen: true }), stage.now);
            stage.does("a · b").told(Some(false), Activity::Working, Some(true));
            stage
        };
        let mut stage = Stage::again(true);
        stage.calls.take_back(&[], &[], [&[PANE], &[PANE]]);
        assert_eq!(stage.calls.known(), [[PANE], [PANE]], "it ends again before it hears of them");
        let mut stage = Stage::new();
        assert_eq!(stage.calls.known(), NOTHING);
        stage.touch().give().does("a · b").wait(30).speaks("Two are at it").wait(2);
        assert_eq!(stage.calls.known(), [[PANE], [PANE]]);
        let mut stage = begin([&[PANE], &[PANE]]);
        assert_eq!((stage.sign(), stage.calls.known()), (None, [vec![PANE], vec![PANE]]), "no ring, and once more");
        // One of those is back and it has nothing to say of that.
        stage.does("b").wait(2).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        stage.does("").wait(2).speaks("Both are back").says(done()).wait(2);
        assert_eq!((stage.heard(), stage.calls.known()), (vec!["Both are back".into()], [vec![], vec![PANE]]));
        // An app that was told nothing shows work, and takes the bell for all that such an agent has.
        let mut stage = begin([&[], &[]]);
        assert_eq!(stage.sign(), Some(Sign::Works));
        assert_eq!(stage.does("b").wait(2).speaks("").wait(300).heard(), [STILL]);
        // It asked something as the app ended, and the answer goes to what that turn left.
        let mut stage = Stage::new();
        stage.touch().give().does("a").wait(30).speaks("One is at it").wait(2).says(asks());
        assert_eq!(stage.calls.known(), [[PANE], [PANE]]);
        let mut stage = Stage::again(true);
        stage.calls.take_back(&[], &[], [&[PANE], &[PANE]]);
        stage.calls.hear(PANE, Heard::Past(Past { by_hand: true, seen: true }), stage.now);
        stage.does("a").told(Some(false), Activity::Stopped(asks()), Some(true)).touch().give();
        assert_eq!((stage.sign(), stage.heard()), (None, vec![]));
        // What ended while no app was there is as it says.
        let mut stage = Stage::again(true);
        stage.calls.take_back(&[], &[], [&[PANE], &[PANE]]);
        stage.says(done());
        assert_eq!(stage.calls.known(), [vec![], vec![PANE]]);
        stage.calls.drop_marks(|pane| pane == PANE);
        stage.calls.forget(PANE);
        assert_eq!(stage.calls.known(), NOTHING);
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
    fn an_end_calls_at_once_however_soon_it_comes() {
        let mut stage = Stage::new();
        stage.give().wait(2).says(done());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        stage.touch().give().wait(2).says(done()).touch().leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None), "they were there");
        // After the answer to a question too.
        stage.give().wait(300).says(asks()).touch().give().leave().wait(5).says(done());
        assert_eq!(stage.heard(), ["Needs you: run it", "Done"]);
        // However quick it was, unlike the end of what it did before that Enter.
        stage.give();
        stage.now += Duration::from_millis(500);
        assert_eq!(stage.says(done()).wait(5).heard(), ["Done"]);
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
        stage.calls.give(PANE, stage.moment());
        stage.hear(None, Activity::Untold).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    /// Its question is for whoever gave it the work, but anybody may look who stands still.
    #[test]
    fn an_agent_that_only_others_give_something_to_calls_nobody_and_shows_how_it_is() {
        let mut stage = Stage::new();
        assert_eq!(stage.works().sign(), Some(Sign::OtherWorks));
        stage.wait(300).speaks("").wait(9);
        assert_eq!(stage.sign(), Some(Sign::OtherEnded), "that turn is over, and the next shows by a question");
        stage.says(asks()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherAsks)));
        // An answer by hand doesn't make it the user's.
        stage.touch().give().leave();
        assert_eq!(stage.sign(), None, "as before it asked");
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
        stage.calls.give(PANE, stage.moment());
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

    /// As when a command tells it that one of those that work for it is done, and it has something to say of that.
    #[test]
    fn what_the_agent_of_its_user_goes_on_with_by_itself_calls_too() {
        let mut stage = Stage::new();
        stage.give().wait(300).says(done()).touch().leave().heard();
        stage.works().wait(300).says(done());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        stage.works().wait(300).says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Needs you: run it".into()], Some(Sign::Needs)));
        stage.works().wait(300).says(done());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        // A command of the agent itself, which it doesn't report, is no answer.
        stage.touch().give().leave().wait(15).says(Stop::Idle).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    /// Its user typed in the window of an agent that works for another one. What that one gives it later is no news.
    #[test]
    fn a_worker_that_its_user_gave_something_calls_for_that_alone() {
        let mut stage = Stage::new();
        stage.works().wait(300).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::OtherEnded)));
        stage.touch().give().leave().wait(300).says(done());
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        stage.touch().leave().works().wait(300).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)), "the other one gave it that");
        stage.works().wait(300).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"], "a question may be for them");
        stage.touch().give().leave().wait(300).says(done()).works().wait(300).says(done());
        assert_eq!(stage.heard(), ["Done"], "and the next Enter is theirs again");
        // One that they only opened, or that never worked for anybody else, is theirs in all it does.
        let mut stage = Stage::new();
        stage.give().wait(300).says(done()).works().wait(300).says(done());
        assert_eq!(stage.heard(), ["Done"; 2]);
    }

    /// It says that it works until all that it left running is done, and rings or notifies at the end of each turn.
    #[test]
    fn each_turn_that_ends_calls_though_something_still_runs() {
        let mut stage = Stage::new();
        stage.give().wait(120).speaks("");
        assert_eq!(stage.heard(), NOBODY, "it may be about to say that it's done, or what it answered");
        stage.wait(1);
        assert_eq!((stage.heard(), stage.sign()), (vec![STILL.into()], Some(Sign::Ended)));
        // Two of the three things that it left are done, and it has something to say of each.
        stage.wait(300).speaks("one is done").wait(300).speaks("two are").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec!["one is done".into(), "two are".into()], Some(Sign::Ended)));
        // It tells the last end twice, which is one call, with its words.
        stage.speaks("all built").says(done()).wait(300);
        assert_eq!(stage.heard(), ["all built"]);
        stage.give().wait(120).says(done()).speaks("built again").wait(300);
        assert_eq!(stage.heard(), ["built again"], "in any order, once it's known to say them");
        // Or a little later, once its hooks have ended.
        let mut stage = Stage::new();
        stage.give().wait(120).speaks("").wait(9).says(done()).wait(300);
        assert_eq!(stage.heard(), [STILL]);
        // The words of one end aren't those of the next.
        stage.give().wait(120).speaks("on it").wait(300).says(Stop::Error("no network".into())).wait(300);
        assert_eq!(stage.heard(), ["on it", "Failed: no network"]);
        // Its question, while the others still work.
        stage.give().wait(120).speaks("").wait(1).heard();
        stage.wait(300).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
    }

    #[test]
    fn whoever_read_one_answer_is_called_for_the_next() {
        for (answered, ended) in [(20, 900), (300, 900), (2, 30)] {
            let mut stage = Stage::new();
            stage.touch().give().wait(answered).speaks("on it").wait(5).touch().leave();
            stage.wait(ended / 2).speaks("one is done").wait(ended / 2).speaks("all built").says(done());
            assert_eq!(stage.wait(60).heard(), ["one is done", "all built"], "{answered}, {ended}");
            // Nor somebody who was there for all of them.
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

    /// Its server tells how it is a few times a second, and another machine later still. So a quick turn may only
    /// show by its end, and whoever left right after their Enter waits for it all the same.
    #[test]
    fn a_turn_too_quick_to_be_seen_at_work_calls_too() {
        let mut stage = Stage::new();
        stage.touch().says(Stop::Idle).wait(30).touch().enters().leave().says(done()).wait(3);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
        // So may the rest of one that they let go on.
        let mut stage = Stage::new();
        stage.touch().give().wait(30).says(asks()).wait(3).touch().enters().leave().says(done()).wait(3);
        assert_eq!((stage.heard(), stage.sign()), (vec!["Done".into()], Some(Sign::Ended)));
    }

    #[test]
    fn an_enter_right_as_it_ends_is_for_what_comes_next() {
        let mut stage = Stage::new();
        stage.touch().give().wait(300).says(done()).wait(1);
        stage.calls.give(PANE, stage.moment());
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
                stage.calls.give(PANE, stage.moment());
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
        stage.calls.give(PANE, stage.moment()); // to leave the agent
        assert_eq!(stage.works_again().sign(), Some(Sign::Works));
        assert_eq!(stage.clears().sign(), None);
        // As for a build, which may take long.
        stage.calls.give(PANE, stage.moment());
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
        stage.calls.give(PANE, stage.moment());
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
    fn a_question_calls_right_after_an_end_did() {
        let mut stage = Stage::new();
        stage.give().wait(5).says(done()).wait(9).works().says(asks());
        assert_eq!(stage.heard(), ["Done", "Needs you: run it"]);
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
        stage.calls.take_back(&[PANE], &[], [&[], &[]]);
        assert_eq!(stage.go_elsewhere().touch().sign(), Some(Sign::Ended), "nobody did that");
        stage.calls.take_back(&[], &[], [&[], &[]]);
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
        stage.calls.take_back(&[], &[PANE], [&[], &[]]);
        assert_eq!((stage.touch().sign(), stage.heard()), (Some(Sign::Ended), vec![]), "nobody did that");
        assert_eq!(stage.calls.answers(), [PANE], "for one more restart");
        stage.calls.use_it();
        assert_eq!((stage.touch().sign(), stage.calls.answers()), (None, vec![]), "in front of them from the start");
    }

    /// They saw that answer, or they couldn't mark it. Leaving right after that isn't leaving as it ends.
    #[test]
    fn an_answer_marked_as_not_seen_by_whoever_is_there_calls_no_more() {
        let mut stage = Stage::new();
        stage.touch().give().wait(30).says(done());
        stage.calls.mark(PANE, false);
        stage.leave().wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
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
        assert_eq!((stage.sign(), stage.wait(60).heard()), (Some(Sign::Ended), vec!["Done".into()]), "as without it");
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
        stage.give().wait(9).speaks("");
        assert_eq!((stage.mark().sign(), stage.wait(200).heard()), (None, vec![]), "it was about to call");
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
