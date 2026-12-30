//! When to call its user, who is elsewhere: an agent that they gave something to has an answer, or needs them. It knows
//! no window, no server and no clock.
//!
//! An agent is a program that says how it is (OSC 7501), so a build is none. It's its user's once an Enter from the
//! keyboard, by this app, gave it something. What a command types never passes by here, so an agent that only others give
//! something to is no reason to call, and of two apps that show a window only the one where its user typed calls.
//!
//! An Enter is worth two calls at most: for the first answer that comes after it, and for the end of all that came of it, if
//! that's another. What the agent says between the two, or goes on with by itself after them, only has a mark. A question
//! always calls: nobody else can answer it.
//!
//! An agent that left something running says that it works until all of that is done, though its answer is there. So a
//! bell or a notification of one that works is taken for an answer. Claude Code also reports when its turn is over and only
//! commands go on, as a server or a watcher that may never end: that's an answer too, and nobody works there.

mod follower;

use std::{
    collections::HashMap,
    mem,
    time::{Duration, Instant},
};

pub use follower::{Heard, follow};
use sofya_wire::{Activity, Details, Doing, Past, Stop};

use crate::{limiter::Limiter, link::News, signs::State, tab::one_line};

/// After an Enter, for its user to see the end by themselves: a chat goes on faster than this. A question doesn't wait.
/// And what a rest is over for later than this has nothing to do with that Enter.
const CHAT: Duration = Duration::from_mins(1);
/// How long whoever has the window in front of them may leave it alone, from when it stopped. A person who reads moves
/// something by then, and one who went away, or to another machine, doesn't.
const READING: Duration = Duration::from_mins(2);
/// What happens within this of something else didn't come of it. Whoever leaves as it ends was already leaving, an end
/// right after an Enter that came while it worked is of what it did before, and an agent that rings may be about to say
/// that it's done.
const MOMENT: Duration = Duration::from_secs(1);

/// An agent that says that it's done so soon after its first answer had nothing else to do: it may only have waited for its
/// hooks to end.
const LAG: Duration = Duration::from_secs(10);

/// Whether an agent that says that it works, in these words, only left commands behind. They're those of Claude Code in its own
/// report (`1 shell, 2 monitors still running`), once its turn is over. While a subagent works it has none, so its turn goes on.
/// The reports of the parts wouldn't do: a subagent there looks as a shell does. If the words change, it works as before.
fn only_left_commands(words: &str) -> bool {
    let is_command = |one: &str| {
        one.split_once(' ').is_some_and(|(count, what)| {
            count.parse::<u32>().is_ok() && ["shell", "shells", "monitor", "monitors"].contains(&what)
        })
    };
    words.strip_suffix(" still running").is_some_and(|all| all.split(", ").all(is_command))
}

/// What there is to say of a window, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// It waits for its user.
    Needs,
    /// It has an answer, or stopped, and nobody has seen it yet.
    Ended,
    Works,
}

impl Sign {
    /// What shows of it. Nothing waits for its user or works in a window that sleeps, whatever was last heard of it.
    pub fn state(self, is_awake: bool) -> Option<State> {
        match self {
            Self::Ended => Some(State::Answered),
            Self::Needs => is_awake.then_some(State::Needs),
            Self::Works => is_awake.then_some(State::Works),
        }
    }

    pub const fn calls(self) -> bool {
        matches!(self, Self::Needs | Self::Ended)
    }
}

/// What a list says of an agent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub sign: Option<Sign>,
    /// What it asks, does or did, in its own words. Empty if it has none.
    pub words: String,
    /// Since when it's so, in milliseconds since 1970. None if nobody knows, or if it's at rest.
    pub since: Option<u64>,
}

/// Where to go from the window `here`: to who needs its user, the one that waits for longest first, and then to who
/// answered. From one of them it's to the one after it, and after the last to the first, so nobody stays between two.
pub fn next_call(told: &HashMap<u32, Told>, here: u32) -> Option<u32> {
    let mut all: Vec<_> = told.iter().filter(|(_, told)| told.sign.is_some_and(Sign::calls)).collect();
    // With no time it's of an older build, and who knows for how long.
    all.sort_by_key(|(pane, told)| (told.sign != Some(Sign::Needs), told.since, **pane));
    let after = all.iter().position(|(pane, _)| **pane == here).map_or(0, |at| at + 1);
    let next = all.iter().cycle().skip(after).take(all.len()).map(|(pane, _)| **pane);
    next.into_iter().find(|pane| *pane != here)
}

/// For whom it does what it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    /// The user of this app, who gave it something since it began.
    User,
    Others,
    /// It was there before this app, and its server is of a build that doesn't say. Its question may be for them, and one that
    /// nobody sees costs more than a mark too many. What it says to its user by itself tells of the rest.
    Unknown,
    /// The same, and it began something else since then that nobody here gave it: only a question may be for them.
    Unsure,
}

/// An end that nobody has seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unseen {
    since: Instant,
    /// When to call for it. None if that's done, or if it's only worth a mark.
    call: Option<Instant>,
    /// Nobody had the window in front of them.
    alone: bool,
}

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
struct Agent {
    /// It was there before this app, which has yet to hear how it is.
    is_met: bool,
    /// Whether somebody saw how it is before this app did, if its server tells.
    seen: bool,
    /// The program there says how it is.
    reports: bool,
    /// It was at work already when it began to say so, and hasn't rested since.
    found: bool,
    /// Since when it doesn't any more, though for all that its server knows something goes on: it left an ssh, or it's between
    /// two screens, and then it soon speaks again.
    left: Option<Instant>,
    owner: Owner,
    /// How it stopped. None while it goes on.
    stop: Option<Stop>,
    /// Since when it goes on, or doesn't.
    since: Instant,
    /// When it last began to work.
    began: Instant,
    /// The last Enter of its user, until all that came of it is over.
    enter: Option<Instant>,
    /// When the first answer after that came.
    answered: Option<Instant>,
    /// What it said last while it worked.
    word: String,
    /// What its server says of that. None if it's of a build that doesn't.
    doing: Option<Doing>,
    /// Its turn is over, and only commands go on.
    is_waiting: bool,
    /// Its user got what it said by itself, for as long as nobody knows whose it is.
    has_told: bool,
    unseen: Option<Unseen>,
    /// When to look again, though nothing happens.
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
            answered: None,
            word: String::new(),
            doing: None,
            is_waiting: false,
            has_told: false,
            unseen: None,
            due: None,
            limiter: Limiter::default(),
        }
    }

    /// Whether a program there says how it is by now.
    const fn tells(&self) -> bool {
        self.reports && self.left.is_none()
    }

    /// Whether a question of it is for its user, as far as anyone knows.
    const fn may_ask_them(&self) -> bool {
        !matches!(self.owner, Owner::Others)
    }

    const fn is_blocked(&self) -> bool {
        matches!(self.stop, Some(Stop::Blocked { .. }))
    }

    fn give(&mut self, now: Instant) {
        // In a question of an agent that works for somebody else it's only an answer.
        if self.is_blocked() && self.left.is_none() && self.owner == Owner::Others {
            return;
        }
        (self.enter, self.answered, self.unseen) = (Some(now), None, None);
        if self.reports {
            self.owner = Owner::User;
        }
    }

    /// Its server knows what came before this app.
    const fn learn(&mut self, Past { by_hand, seen }: Past) {
        if matches!(self.owner, Owner::Unknown) {
            self.owner = if by_hand { Owner::User } else { Owner::Others };
            self.seen = seen;
        }
    }

    /// The first that this app hears of it is no news: the one before called for that, or its user has just come and has the
    /// marks before them.
    fn meet(&mut self, now: Instant) {
        let is_theirs = self.owner == Owner::User;
        self.is_waiting = self.waits();
        let has_ended = self.is_waiting || matches!(self.stop, Some(Stop::Done(_) | Stop::Error(_)));
        let is_unseen = is_theirs && !self.seen && has_ended;
        self.unseen = is_unseen.then_some(Unseen { since: now, call: None, alone: true });
        // What it goes on with came of an Enter, and nobody knows of when.
        self.enter = self.enter.or_else(|| (is_theirs && (self.stop.is_none() || self.is_blocked())).then_some(now));
    }

    /// `says` tells whether a program there says how it is. None if its server doesn't tell.
    fn hear(&mut self, details: Details, says: Option<bool>, now: Instant) {
        self.take(details, says, now);
        if mem::take(&mut self.is_met) {
            self.meet(now);
        }
        self.look_for_a_wait(now);
    }

    /// Whether nobody works there, though something that it began does.
    fn waits(&self) -> bool {
        self.stop.is_none() && self.tells() && self.doing.as_ref().is_some_and(|doing| only_left_commands(&doing.words))
    }

    /// It has an answer when that begins. What it does and in what words come one by one, so this is looked at after both.
    fn look_for_a_wait(&mut self, now: Instant) {
        if self.is_met {
            return;
        }
        let waits = self.waits();
        let waited = mem::replace(&mut self.is_waiting, waits);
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
        let is_there = left.is_none_or(|left| now <= left + LAG); // it may take a moment to be sure that it ended
        let died = self.reports && is_there && self.stop.is_none() && matches!(stop, Some(Stop::Ended(_)));
        let reports = match &stop {
            _ if at_prompt == Some(true) => false,
            Some(Stop::Ended(_) | Stop::Gone) => false,
            Some(_) => is_told,
            None => self.reports || says == Some(true), // the app may begin in the middle of its work
        };
        let is_another = left.is_some_and(|left| self.enter.is_some_and(|enter| enter > left));
        let begins = reports && (!self.reports || is_another);
        let is_first_stop = stop.is_some() && mem::take(&mut self.found);
        self.found |= begins && stop.is_none();
        self.reports = reports;
        // What it was asked, or asked, was over when it fell silent. So what it says now is new, though it's the same.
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
        // It has something to do since before it could rest, and that's what they typed.
        if begins && self.stop.is_none() && self.enter.is_some() {
            self.owner = Owner::User;
        }
        if (begins || is_first_stop) && self.stop == Some(Stop::Idle) {
            self.enter = self.enter.map(|_| now); // it began by that one, however long it took
        }
        if !reports && (self.stop.is_some() || self.owner == Owner::User) {
            self.owner = Owner::Others; // whoever comes next is another
        }
    }

    /// What it said last stands, but for a question: nobody asks that any more, and one that comes back with it calls again.
    /// However long it's silent it stays whose it was, until an Enter of its user begins something else.
    fn leave(&mut self, now: Instant) {
        self.left = self.left.or(Some(now));
        if self.is_blocked() {
            self.unseen = None;
        }
    }

    fn change(&mut self, stop: Option<Stop>, now: Instant) {
        // What goes on after a rest is for whoever has just asked for it. After a question it's what it was.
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
        (self.stop, self.since) = (stop, now);
        match &self.stop {
            None => return self.began = now,
            Some(Stop::Blocked { .. }) if self.may_ask_them() => self.miss(Some(now), now),
            Some(Stop::Done(_) | Stop::Error(_)) => self.answer(true, now),
            Some(Stop::Idle | Stop::Ended(_) | Stop::Gone) => self.unseen = None,
            Some(Stop::Blocked { .. }) => {}
        }
        self.word.clear();
    }

    /// It rang, or notified, with these words if it gave any.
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

    /// The first after an Enter is worth a call, and so is the last, when all of it `is_over`.
    fn answer(&mut self, is_over: bool, now: Instant) {
        if self.owner != Owner::User {
            return;
        }
        let enter = self.enter.filter(|enter| *enter <= self.began || *enter + MOMENT < now);
        let is_another = self.answered.is_none_or(|answered| is_over && now > answered + LAG);
        let call = enter.filter(|_| is_another).map(|enter| now.max(enter + CHAT));
        self.answered = self.answered.or_else(|| enter.map(|_| now));
        self.enter = self.enter.filter(|_| !is_over || enter.is_none());
        self.miss(call, now);
    }

    /// Nobody has seen this one yet. A call that's still to come isn't forgotten because of one that needs none.
    fn miss(&mut self, call: Option<Instant>, now: Instant) {
        self.unseen = match self.unseen {
            Some(before) if call.is_none() => Some(before),
            before => {
                let first = before.and_then(|before| before.call).into_iter().chain(call).min();
                Some(Unseen { since: now, call: first, alone: false })
            }
        };
    }

    /// Whether to call its user now, who has it in front of them since `touched` if they do.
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
        let calls = self.limiter.may_say(&self.said(), now);
        if calls {
            self.unseen = self.unseen.map(|unseen| Unseen { call: None, ..unseen });
        } else {
            self.due = Some(now + MOMENT); // it only waits: this one is another
        }
        calls
    }

    /// Its user was there at this time.
    fn see(&mut self, then: Instant) {
        self.unseen = self.unseen.filter(|unseen| then <= unseen.since + MOMENT);
    }

    const fn sign(&self) -> Option<Sign> {
        // That it works calls nobody, so it's said of one that may be theirs too.
        let works_for_them = self.tells() && self.may_ask_them() && !self.is_waiting;
        match (&self.stop, self.unseen) {
            (Some(Stop::Blocked { .. }), _) if self.tells() && self.may_ask_them() => Some(Sign::Needs),
            (_, Some(Unseen { alone: true, .. })) => Some(Sign::Ended),
            (None, _) if works_for_them => Some(Sign::Works),
            _ => None,
        }
    }

    /// In a few words, the program's own after them.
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
    /// What a list says of it. None if there's nothing.
    fn told(&self) -> Option<Told> {
        let sign = self.sign();
        if !self.tells() && sign.is_none() {
            return None;
        }
        let words = match &self.stop {
            Some(Stop::Blocked { kind, why }) if why.is_empty() => needs(kind).into(),
            // Claude Code says it so, and the mark tells as much.
            Some(Stop::Blocked { why, .. }) => why.strip_prefix("answer: ").unwrap_or(why).into(),
            Some(Stop::Done(why)) => why.clone(),
            // It answered, and works on: what it said then is what its user has yet to see.
            None if sign == Some(Sign::Ended) => self.said(),
            None => self.doing.as_ref().map_or_default(|doing| doing.words.clone()),
            Some(Stop::Error(_) | Stop::Ended(_)) => self.said(),
            Some(Stop::Idle | Stop::Gone) => String::new(),
        };
        // That it works since long ago isn't since when its answer waits.
        let is_known = sign.is_some() || !matches!(self.stop, Some(Stop::Idle | Stop::Done(_)));
        let since = self.doing.as_ref().filter(|_| is_known && !(sign == Some(Sign::Ended) && self.stop.is_none()));
        Some(Told { sign, words: one_line(&words), since: since.map(|doing| doing.since) })
    }
}

/// What a question is about, of an agent that says no more of it.
fn needs(kind: &str) -> &'static str {
    match kind {
        "permission" => "Needs your permission",
        "question" => "Asks you something",
        "auth" => "Needs you to sign in",
        _ => "Needs you",
    }
}

/// All those that anyone heard of, by their panes.
#[derive(Default)]
pub struct Calls(HashMap<u32, Agent>);

impl Calls {
    /// There's a window here from now on, for this app. If somebody `was_there` before, what goes on in it may be theirs.
    pub fn meet(&mut self, pane: u32, was_there: bool, now: Instant) {
        let owner = if was_there { Owner::Unknown } else { Owner::Others };
        self.0.entry(pane).or_insert_with(|| Agent::new(owner, now));
    }

    fn agent(&mut self, pane: u32, now: Instant) -> &mut Agent {
        self.0.entry(pane).or_insert_with(|| Agent::new(Owner::Others, now))
    }

    /// Its user pressed Enter there.
    pub fn give(&mut self, pane: u32, now: Instant) {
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
            Heard::Word(word) if self.takes_words(pane) => self.agent(pane, now).speak(word, now),
            Heard::Word(_) => {}
        }
    }

    /// Hears what an agent rings and notifies for. Gives back all the rest, and what's of a window with no tab, whose `pane`
    /// is None: its follower brings it too.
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
        if let Some(agent) = self.0.get_mut(&pane) {
            agent.has_told = true; // as any program
        }
        Some(news)
    }

    /// Its user was there until now.
    pub fn see(&mut self, pane: u32, now: Instant) {
        if let Some(agent) = self.0.get_mut(&pane) {
            agent.see(now);
        }
    }

    /// Its shell is gone, and what its user waited for with it.
    pub fn forget(&mut self, pane: u32) {
        self.0.remove(&pane);
    }

    /// Which ones to call for now, with what there is to say. `eyes` are the windows that somebody has in front of them, and
    /// when they last did something there.
    pub fn look(&mut self, eyes: &HashMap<u32, Instant>, now: Instant) -> Vec<(u32, String)> {
        let calls = self
            .0
            .iter_mut()
            .filter_map(|(pane, agent)| agent.look(eyes.get(pane).copied(), now).then(|| (*pane, agent.said())));
        calls.collect()
    }

    pub fn due(&self) -> Option<Instant> {
        self.0.values().filter_map(|agent| agent.due).min()
    }

    /// What a list says of each, if there's anything.
    pub fn told(&self) -> HashMap<u32, Told> {
        self.0.iter().filter_map(|(pane, agent)| Some((*pane, agent.told()?))).collect()
    }

    /// Whether bells and notifications of this window are for `hear`. Those of an agent that rests, with nothing that came of
    /// it, may be of something else: it may have left, where no shell says so.
    fn takes_words(&self, pane: u32) -> bool {
        self.0.get(&pane).is_some_and(|agent| agent.tells() && agent.stop != Some(Stop::Idle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: u32 = 7;

    /// An agent in a window, and the seconds that go by.
    struct Stage {
        calls: Calls,
        start: Instant,
        now: Instant,
        /// The window that somebody has in front of them, and when they last touched it.
        eyes: HashMap<u32, Instant>,
        heard: Vec<String>,
    }

    impl Stage {
        /// Nobody looks at it.
        fn new() -> Self {
            let now = Instant::now();
            let mut stage = Self { calls: Calls::default(), start: now, now, eyes: HashMap::new(), heard: vec![] };
            stage.says(Stop::Idle);
            stage
        }

        /// An app that begins, with a window that was there before it.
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

        /// The same, by a server that says whether a program there reports.
        fn told(&mut self, at_prompt: Option<bool>, activity: Activity, reports: Option<bool>) -> &mut Self {
            self.calls.hear(PANE, Heard::Does(Details { at_prompt, activity }, reports), self.now);
            self.look();
            self
        }

        /// The agent takes back all that it said, where no shell says what goes on, as in an ssh.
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

        /// It works, and says so in these words.
        fn does(&mut self, words: &str) -> &mut Self {
            let doing = Doing { words: words.into(), since: 0 };
            self.calls.hear(PANE, Heard::Doing(doing), self.now);
            self.look();
            self
        }

        /// It rings, or notifies.
        fn speaks(&mut self, word: &str) -> &mut Self {
            self.calls.hear(PANE, Heard::Word(word.into()), self.now);
            self.look();
            self
        }

        fn give(&mut self) -> &mut Self {
            self.calls.give(PANE, self.now);
            self.works()
        }

        /// Somebody goes there, or does something there.
        fn touch(&mut self) -> &mut Self {
            self.now += MOMENT + Duration::from_millis(1);
            self.eyes = HashMap::from([(PANE, self.now)]);
            self.look();
            self
        }

        fn leave(&mut self) -> &mut Self {
            if !self.eyes.is_empty() {
                self.calls.see(PANE, self.now);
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

    /// With no more words than it has, and since when only for what goes on, is asked or waits to be read.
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
        let works = Told { sign: Some(Sign::Works), words: "Listing files".into(), since: Some(100) };
        assert_eq!(told(&stage), works);
        doing(&mut stage, "", 200);
        stage.wait(300).says(asks());
        assert_eq!(told(&stage), Told { sign: Some(Sign::Needs), words: "run it".into(), since: Some(200) });
        for (why, words) in [("", "Asks you something"), ("answer: Green or black?", "Green or black?")] {
            stage.says(Stop::Blocked { kind: "question".into(), why: why.into() });
            assert_eq!(told(&stage).words, words);
        }
        stage.works();
        doing(&mut stage, "", 300);
        stage.wait(300).says(Stop::Done("Both are fixed".into())).wait(600);
        assert_eq!(told(&stage), Told { sign: Some(Sign::Ended), words: "Both are fixed".into(), since: Some(300) });
        stage.touch();
        assert_eq!((told(&stage).sign, told(&stage).since), (None, None), "its user was there");
        let mut stage = Stage::new();
        stage.give();
        assert_eq!(told(&stage).since, None, "its server is of a build that doesn't say");
        doing(&mut stage, "", 400);
        stage.wait(300).speaks("Two of three are done").wait(600);
        let answered = Told { sign: Some(Sign::Ended), words: "Two of three are done".into(), since: None };
        assert_eq!(told(&stage), answered, "that it works since long ago isn't since when that waits");
    }

    #[test]
    fn the_next_that_calls_is_who_needs_its_user_for_longest_and_then_who_answered() {
        let told = |sign, since| Told { sign: Some(sign), words: String::new(), since };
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
    fn only_commands_are_no_work() {
        for (words, wanted) in [
            ("1 shell still running", true),
            ("2 shells still running", true),
            ("1 shell, 12 monitors still running", true),
            ("1 background agent still running", false),
            ("1 shell, 1 background agent still running", false),
            ("the shell still running", false),
            (" still running", false),
            ("Run the tests", false),
            ("", false),
        ] {
            assert_eq!(only_left_commands(words), wanted, "{words:?}");
        }
    }

    /// As Claude Code reports a turn that leaves a server running, and then the end of that.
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

        // What it says and that it works come in any order, and with a hook of its own it's the same answer.
        let mut stage = Stage::new();
        stage.does(LEFT).give().speaks("At rest").wait(300);
        assert_eq!((stage.sign(), stage.heard()), (Some(Sign::Ended), vec!["At rest".into()]));
        stage.does("1 shell").wait(20);
        assert_eq!(stage.touch().leave().sign(), Some(Sign::Works), "in other words it's work");

        let mut stage = Stage::new();
        stage.works().does(LEFT).wait(300);
        assert_eq!((stage.sign(), stage.heard()), (None, vec![]), "somebody else gave it that");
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

    /// The app may begin, or a way there come back, while it works.
    #[test]
    fn an_agent_found_at_work_is_an_agent() {
        let mut stage = Stage { calls: Calls::default(), ..Stage::new() };
        stage.told(None, Activity::Working, Some(true));
        stage.calls.hear(PANE, Heard::Doing(Doing { words: "Tests".into(), since: 100 }), stage.now);
        let told = stage.calls.told().remove(&PANE).unwrap();
        assert_eq!(told, Told { sign: None, words: "Tests".into(), since: Some(100) }, "nobody here gave it that");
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
        // The minute is from the answer to a question too, and nothing is lost by it.
        stage.give().wait(300).says(asks()).touch().give().leave().wait(45).says(done()).heard();
        assert_eq!(stage.wait(14).heard(), NOBODY);
        assert_eq!(stage.wait(1).heard(), ["Done"]);
        // However quick it was, and unlike the end of what it did when they pressed Enter.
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
        // Nor does one that says nothing of itself, such as an ssh.
        stage.calls.give(PANE, stage.now);
        stage.hear(None, Activity::Untold).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    #[test]
    fn an_agent_that_only_others_give_something_to_calls_nobody() {
        let mut stage = Stage::new();
        stage.works().wait(300).speaks("").wait(9).says(asks()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // An answer by hand doesn't make it one's own.
        stage.touch().give().leave().wait(300).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        stage.works().wait(300).says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // Nor does what one gave to a shell that says nothing of itself, long before the agent.
        let mut stage = Stage::new();
        stage.hear(None, Activity::Untold).wait(9);
        stage.calls.give(PANE, stage.now);
        stage.wait(61).works().wait(9).says(done()).works().wait(300).says(asks()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    /// As when it wakes because something that it had left is done, or a command types in it.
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
        // Nor is it for a command of the agent's own, which it says nothing of.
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
        // Two of the three that it left are done, and it says something of each.
        stage.wait(300).speaks("").wait(300).speaks("").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
        stage.speaks("").says(done()).wait(300);
        assert_eq!(stage.heard(), ["Done"]);
        stage.works().wait(300).speaks("").says(done()).wait(300);
        assert_eq!(stage.heard(), NOBODY, "that was all of it");
        // It rings as it's done, and that's one.
        stage.give().wait(120).speaks("").says(done()).wait(300);
        assert_eq!(stage.heard(), ["Done"]);
        // Or a little later, when its hooks have ended.
        stage.give().wait(120).speaks("").wait(9).says(done()).wait(300);
        assert_eq!(stage.heard(), [STILL]);
        // Its question, with the others still at work.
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
            // And one who was there for that too isn't.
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
        // All of it is over before that minute is, and it's one call.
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

    /// The server says that it's done only once that lasts, so between the two nothing is heard.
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

    /// As by `agent "do this"`, where the first that it says may be that it works.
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
            // It may rest for a moment before what it was given.
            let mut stage = at_work();
            stage.says(Stop::Idle).wait(1).works_again().wait(100).says(done());
            assert_eq!(stage.heard(), ["Done"], "{slow}");
        }
    }

    /// What a server says to an app that starts, by its build: whether a program there reports, and what came before.
    const BUILDS: [(Option<bool>, Option<Past>); 3] =
        [(None, None), (Some(true), None), (Some(true), Some(Past { by_hand: true, seen: true }))];

    impl Stage {
        /// An app that starts, and hears first that this goes on there.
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
            // It asked before: the app that was there called.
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
        // One that works for somebody else asks them.
        let others = (Some(true), Some(Past { by_hand: false, seen: false }));
        for found in [Activity::Working, Activity::Stopped(asks())] {
            let mut stage = Stage::found(found, others);
            stage.wait(300).works().says(asks()).wait(6).speaks("It waits for you").wait(300);
            assert_eq!((stage.sign(), stage.heard()), (None, vec![]));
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
        let mut stage = Stage::found(Activity::Stopped(done()), (Some(true), None));
        assert_eq!((stage.sign(), stage.wait(300).heard()), (None, vec![]), "one from before doesn't say whose it was");
    }

    /// A server lives as long as its shell, and may be of a build from before it could tell whose the work is.
    #[test]
    fn after_a_restart_one_that_works_has_its_mark_whether_or_not_its_server_tells_whose_it_is() {
        let mut stage = Stage::found(Activity::Working, (Some(true), None));
        assert_eq!((stage.sign(), stage.wait(300).heard()), (Some(Sign::Works), vec![]));
        stage.says(done()).wait(9);
        assert_eq!(stage.sign(), None);
        assert_eq!(stage.works().sign(), Some(Sign::Works), "what it goes on with by itself, too");
        let others = (Some(true), Some(Past { by_hand: false, seen: false }));
        assert_eq!(Stage::found(Activity::Working, others).sign(), None, "it's known to be of somebody else");
    }

    /// Where its server doesn't tell whose it was, an answer calls by what the agent says to its user.
    #[test]
    fn after_a_restart_the_agent_speaks_for_itself() {
        let mut stage = Stage::again(true);
        stage.works().wait(300).says(done()).wait(60);
        assert_eq!((stage.heard(), stage.calls.takes_words(PANE)), (vec![], true));
        assert_eq!(stage.speaks("It waits for you").wait(300).heard(), ["Done"]);
        assert_eq!(stage.speaks("It still does").wait(300).heard(), NOBODY);
        for stop in [done(), asks()] {
            let mut stage = Stage::again(true);
            stage.works().wait(300).says(stop.clone()).wait(60).heard();
            stage.touch().give().leave().wait(300).says(done()).wait(60).speaks("It waits for you").wait(300);
            assert_eq!(stage.heard(), ["Done"], "and from their next Enter on it's as always");
            // One where nobody ever was is of whoever began it.
            let mut stage = Stage::again(false);
            stage.works().wait(300).says(stop).wait(60).speaks("It waits for you").wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        }
        // By then it may have said so already.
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

    /// The panel hears of those by links of its own.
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
        stage.calls.give(PANE, stage.now); // that it leaves
        assert_eq!(stage.works_again().sign(), Some(Sign::Works));
        assert_eq!(stage.clears().sign(), None);
        // A build, which may take long.
        stage.calls.give(PANE, stage.now);
        assert_eq!(stage.leave().wait(300).sign(), None);
        assert_eq!(stage.calls.take(Some(PANE), News::Bell, stage.now), Some(News::Bell), "as that of any program");
        stage.speaks("built").wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // The ssh ends by itself, and no agent does with it.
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
        // The same words as before, for another thing: it fell silent before anybody heard that it was at work.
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
        // Before there was a call for the first, since its user was there.
        let mut stage = Stage::new();
        stage.touch().give().wait(9).says(asks()).clears().leave().wait(20).says(asks());
        assert_eq!(stage.heard(), ["Needs you: run it"]);
        // It ends right after it took that back, as with an error of its own.
        let mut stage = Stage::new();
        stage.give().wait(100).clears().told(Some(false), Activity::Stopped(Stop::Ended(1)), Some(false));
        assert_eq!(stage.heard(), ["Ended in the middle of it, with 1"]);
    }

    #[test]
    fn the_next_agent_in_that_ssh_is_of_whoever_began_it() {
        let mut stage = Stage::new();
        stage.give().wait(100).clears().wait(300).give().works_again().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"], "its user");
        // Its user's too after one that asked something of somebody else, and left.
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
