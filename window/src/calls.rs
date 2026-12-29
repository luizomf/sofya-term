//! When to call its user, who is elsewhere: an agent that they gave something to is done with it, or needs them. It knows
//! no window, no server and no clock.
//!
//! An agent is a program that says how it is (OSC 7501), so a build is none. What it does is for its user if the last
//! Enter came from the keyboard, by this app. What a command types never passes by here, so another agent that gives it
//! something is no reason to call, and of two apps that show a window only the one where its user typed calls.
//!
//! An end is told once. Whoever was there since then has seen it, and hears nothing.

mod follower;

use std::{
    collections::HashMap,
    mem,
    time::{Duration, Instant},
};

pub use follower::follow;
use sofya_wire::{Activity, Details, Stop};

use crate::limiter::Limiter;

/// A chat goes on faster than this, and its user is still around. A question calls however soon it comes.
const QUICK: Duration = Duration::from_secs(60);
/// How long whoever has the window in front of them may leave it alone, from when it stopped. A person who reads moves
/// something by then, and one who went away, or to another machine, doesn't.
const READING: Duration = Duration::from_secs(120);
/// Whoever does something this soon after it stopped, such as going to another window, was already doing it.
const GLANCE: Duration = Duration::from_secs(1);
/// What begins this long after an Enter wasn't begun by it. An agent may take a while to start.
const START: Duration = Duration::from_secs(5);
/// A key that answers nothing has the server take the question for answered, for 5 seconds. After that it's the same one.
const UNANSWERED: Duration = Duration::from_secs(6);

/// What there is to say of a window, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// It waits for its user.
    Needs,
    /// It stopped, and nobody has seen it yet.
    Ended,
    Works,
}

impl Sign {
    pub const fn calls(self) -> bool {
        matches!(self, Self::Needs | Self::Ended)
    }
}

/// What its user knows of how it stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum News {
    /// All of it, or it's none of theirs.
    Seen,
    /// It has just stopped, and they may be looking. If they aren't, it may be worth a call.
    Fresh { calls: bool },
    /// Nobody was there.
    Missed,
}

struct Agent {
    /// The program there says how it is.
    reports: bool,
    /// How it stopped. None while it goes on.
    stop: Option<Stop>,
    /// Since when it goes on, or doesn't.
    since: Instant,
    /// How it had stopped before it went on, if that wasn't by an Enter.
    before: Option<Stop>,
    /// The last Enter of its user, if what it does or did is what they asked for.
    given: Option<Instant>,
    news: News,
    limiter: Limiter,
}

impl Agent {
    fn new(now: Instant) -> Self {
        Self {
            reports: false,
            stop: None,
            since: now,
            before: None,
            given: None,
            news: News::Seen,
            limiter: Limiter::default(),
        }
    }

    const fn is_blocked(&self) -> bool {
        matches!(self.stop, Some(Stop::Blocked { .. }))
    }

    fn hear(&mut self, Details { at_prompt, activity }: Details, now: Instant) {
        let is_told = activity != Activity::Untold;
        let stop = match activity {
            Activity::Stopped(stop) => Some(stop),
            Activity::Untold => Some(Stop::Idle),
            Activity::Working => None,
        };
        let died = self.reports && self.stop.is_none() && matches!(stop, Some(Stop::Ended(_)));
        self.reports = match &stop {
            _ if at_prompt == Some(true) => false,
            Some(Stop::Ended(_) | Stop::Gone) => false,
            Some(_) => is_told,
            None => self.reports,
        };
        if stop == self.stop {
            return;
        }
        let rested = now.saturating_duration_since(self.since);
        // After a rest, what goes on is for whoever has just asked for it. After a question it's what it was.
        if self.stop.is_some() && !self.is_blocked() {
            self.given = self.given.filter(|given| now.saturating_duration_since(*given) <= START);
        }
        let is_same = rested < UNANSWERED && matches!(stop, Some(Stop::Blocked { .. })) && stop == self.before;
        let entered = self.given.is_some_and(|given| given > self.since);
        self.before = mem::replace(&mut self.stop, stop).filter(|_| !entered);
        (self.since, self.news) = (now, News::Seen);
        let is_long = self.given.is_some_and(|given| now.saturating_duration_since(given) >= QUICK);
        let calls = match self.stop {
            Some(Stop::Blocked { .. }) => !is_same,
            Some(Stop::Done(_) | Stop::Error(_)) => is_long,
            Some(Stop::Ended(_)) if died => is_long,
            Some(Stop::Ended(_) | Stop::Gone) => return self.given = None,
            Some(Stop::Idle) | None => return,
        };
        if self.given.is_some() {
            self.news = News::Fresh { calls };
        }
    }

    /// Whether to call its user now, who has it in front of them since `touched` if they do.
    fn look(&mut self, touched: Option<Instant>, now: Instant) -> bool {
        if touched.is_some_and(|touched| touched > self.since + GLANCE) {
            self.news = News::Seen;
        }
        let News::Fresh { calls } = self.news else { return false };
        if touched.is_some() && now < self.since + READING {
            return false;
        }
        self.news = News::Missed;
        calls && self.limiter.may_say(&said(self.stop.as_ref()), now)
    }

    /// When there may be something to do, if nothing happens before.
    fn due(&self) -> Option<Instant> {
        matches!(self.news, News::Fresh { .. }).then(|| self.since + READING)
    }

    const fn sign(&self) -> Option<Sign> {
        match self.stop {
            Some(Stop::Blocked { .. }) if self.given.is_some() => Some(Sign::Needs),
            Some(_) if matches!(self.news, News::Missed) => Some(Sign::Ended),
            None if self.reports && self.given.is_some() => Some(Sign::Works),
            _ => None,
        }
    }
}

/// All those that anyone heard of, by their panes.
#[derive(Default)]
pub struct Calls(HashMap<u32, Agent>);

impl Calls {
    /// Its user pressed Enter there. In a question of an agent that works for somebody else that's only an answer.
    pub fn give(&mut self, pane: u32, now: Instant) {
        let agent = self.0.entry(pane).or_insert_with(|| Agent::new(now));
        if agent.given.is_some() || !agent.is_blocked() {
            agent.given = Some(now);
        }
    }

    pub fn hear(&mut self, pane: u32, details: Details, now: Instant) {
        self.0.entry(pane).or_insert_with(|| Agent::new(now)).hear(details, now);
    }

    /// Its user was there until now.
    pub fn see(&mut self, pane: u32, now: Instant) {
        if let Some(agent) = self.0.get_mut(&pane).filter(|agent| now > agent.since + GLANCE) {
            agent.news = News::Seen;
        }
    }

    /// Its shell is gone, and what its user waited for with it.
    pub fn forget(&mut self, pane: u32) {
        self.0.remove(&pane);
    }

    /// Which ones to call for now, with what there is to say. `eyes` are the windows that somebody has in front of them, and
    /// when they last did something there.
    pub fn look(&mut self, eyes: &HashMap<u32, Instant>, now: Instant) -> Vec<(u32, String)> {
        let calls = self.0.iter_mut().filter_map(|(pane, agent)| {
            agent.look(eyes.get(pane).copied(), now).then(|| (*pane, said(agent.stop.as_ref())))
        });
        calls.collect()
    }

    pub fn due(&self) -> Option<Instant> {
        self.0.values().filter_map(Agent::due).min()
    }

    pub fn signs(&self) -> HashMap<u32, Sign> {
        self.0.iter().filter_map(|(pane, agent)| Some((*pane, agent.sign()?))).collect()
    }

    /// Whether a bell or a notification of the program there says nothing that a call doesn't, or is for whoever gave it
    /// something to do: agents ring and notify when they stop too, some of them a minute later.
    pub fn speaks_for(&self, pane: u32) -> bool {
        self.0.get(&pane).is_some_and(|agent| agent.reports && !(agent.given.is_some() && agent.stop.is_none()))
    }
}

/// In a few words, the program's own after them.
fn said(stop: Option<&Stop>) -> String {
    let (what, why) = match stop {
        Some(Stop::Blocked { kind, why }) if why.is_empty() => {
            return match kind.as_str() {
                "permission" => "Needs your permission",
                "question" => "Asks you something",
                "auth" => "Needs you to sign in",
                _ => "Needs you",
            }
            .into();
        }
        Some(Stop::Blocked { why, .. }) => ("Needs you", why.as_str()),
        Some(Stop::Error(why)) => ("Failed", why.as_str()),
        Some(Stop::Ended(code)) => return format!("Ended in the middle of it, with {code}"),
        Some(Stop::Done(why)) => ("Done", why.as_str()),
        Some(Stop::Idle | Stop::Gone) | None => return String::new(),
    };
    if why.is_empty() { what.into() } else { format!("{what}: {why}") }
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
            self.calls.hear(PANE, Details { at_prompt, activity }, self.now);
            self.look();
            self
        }

        fn says(&mut self, stop: Stop) -> &mut Self {
            self.hear(Some(false), Activity::Stopped(stop))
        }

        fn works(&mut self) -> &mut Self {
            self.hear(Some(false), Activity::Working)
        }

        fn give(&mut self) -> &mut Self {
            self.calls.give(PANE, self.now);
            self.works()
        }

        /// Somebody goes there, or does something there.
        fn touch(&mut self) -> &mut Self {
            self.now += GLANCE + Duration::from_millis(1);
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
            self.calls.signs().get(&PANE).copied()
        }

        fn heard(&mut self) -> Vec<String> {
            mem::take(&mut self.heard)
        }
    }

    fn done() -> Stop {
        Stop::Done(String::new())
    }

    fn asks() -> Stop {
        Stop::Blocked { kind: "permission".into(), why: "run it".into() }
    }

    const NOBODY: [&str; 0] = [];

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
    fn the_end_of_a_quick_one_is_marked_and_calls_nobody() {
        let mut stage = Stage::new();
        stage.give().wait(59).says(done()).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], Some(Sign::Ended)));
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
        assert!(!stage.calls.speaks_for(PANE), "what it has to say itself still comes");
        // Nor does one that says nothing of itself, such as an ssh.
        stage.calls.give(PANE, stage.now);
        stage.hear(None, Activity::Untold).wait(600);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
    }

    #[test]
    fn what_another_agent_gave_it_calls_nobody() {
        let mut stage = Stage::new();
        stage.works().wait(300).says(asks()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // An answer by hand doesn't make it one's own.
        stage.touch().give().leave().wait(300).says(done()).wait(300);
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // Nor does what one gave it before.
        stage.give().wait(300).says(done());
        assert_eq!(stage.heard(), ["Done"]);
        stage.works().wait(300).says(done()).works().wait(300).says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        stage.give().says(Stop::Idle).wait(6).works().wait(300).says(done());
        assert_eq!(stage.heard(), NOBODY, "one that was stopped by hand");
        // One that nobody saw end was theirs, and what comes next isn't.
        stage.give().wait(9).says(done()).wait(9).works().wait(300).says(done()).says(asks());
        assert_eq!((stage.heard(), stage.sign()), (vec![], None));
        // Nor what one gave to a shell that says nothing of itself, or to the agent, as a command of its own.
        for activity in [Activity::Untold, Activity::Stopped(Stop::Idle)] {
            stage.hear(None, activity).wait(9);
            stage.calls.give(PANE, stage.now);
            stage.wait(6).says(done()).works().wait(300).says(done()).wait(300);
            assert_eq!((stage.heard(), stage.sign()), (vec![], None));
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
        let mut stage = Stage::new();
        stage.hear(Some(true), Activity::Stopped(Stop::Ended(0))).give();
        stage.wait(1).says(Stop::Idle).wait(1).works().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"]);
        stage.hear(None, Activity::Untold).wait(300).give().wait(100).says(done());
        assert_eq!(stage.heard(), ["Done"], "in a shell that says nothing of itself");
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

    #[test]
    fn what_the_agent_says_by_itself_when_it_stops_is_the_same_news() {
        let mut stage = Stage::new();
        assert!(stage.calls.speaks_for(PANE), "nobody gave it anything");
        stage.give();
        assert!(!stage.calls.speaks_for(PANE), "something that it wants to say on the way");
        stage.says(asks());
        assert!(stage.calls.speaks_for(PANE));
        stage.works().wait(100).says(done());
        assert!(stage.calls.speaks_for(PANE));
        stage.works();
        assert!(stage.calls.speaks_for(PANE), "that's for another");
        assert!(!stage.calls.speaks_for(PANE + 1));
    }

    #[test]
    fn a_question_that_a_key_did_not_answer_is_no_other_one() {
        let mut stage = Stage::new();
        stage.give().says(asks()).touch().works().leave().wait(5).says(asks()).wait(300);
        assert_eq!((stage.heard().len(), stage.sign()), (1, Some(Sign::Needs)));
        stage.touch().give().leave().wait(2).says(asks());
        assert_eq!(stage.heard().len(), 1, "and one that comes after an answer is another, whatever it says");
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
