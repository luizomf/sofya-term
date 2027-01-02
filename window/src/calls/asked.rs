//! A question of one agent that another one brings to the user.
//!
//! An agent that works for another one never calls. But if the other one was told of its question and then ended a turn
//! with it still open, nobody is left to answer but the user, who talks with that other one. The end of that turn calls
//! them for what it had to say, and a while later the question does, if it's still open and they haven't been there.
//!
//! What the other one said then isn't known, and neither is whether it was about that. So each question calls once. Only
//! this app remembers that: after it starts again, a question that is still open may call once more.

use std::{mem, time::Instant};

use sofya_cli::Question;
use sofya_wire::Stop;

use super::{Agent, Calls, LAG, Owner};

/// The questions that a call is for.
pub(super) struct Brings {
    /// Who asks, and since when.
    asked: Vec<(u32, u64)>,
    /// What to call with.
    pub(super) words: String,
    /// When the call would be without them, if at all.
    before: Option<Instant>,
}

impl Agent {
    /// It goes on, maybe since those questions have their answers. So a call for them that didn't go yet has to wait for
    /// the next end.
    pub(super) fn take_back(&mut self) {
        if let Some(Brings { before, .. }) = self.brings.take()
            && let Some(unseen) = self.unseen.as_mut().filter(|unseen| unseen.call.is_some())
        {
            unseen.call = before;
        }
    }

    /// Since when it asks the one that it works for something. An older server doesn't say, and then nobody knows which
    /// question this is.
    fn asks_since(&self) -> Option<u64> {
        let asks = self.is_blocked() && self.tells() && self.owner == Owner::Others;
        self.doing.as_ref().filter(|_| asks).map(|doing| doing.since)
    }
}

impl Calls {
    /// Looks at each turn that ended a moment ago. Who goes on at once hasn't ended it, and an answer that was just
    /// given takes a moment to be taken.
    pub(super) fn bring(&mut self, now: Instant) {
        let is_over = |agent: &mut Agent| agent.rested.take_if(|rested| *rested + LAG <= now);
        let ended: Vec<_> = self.agents.iter_mut().filter_map(|(pane, agent)| Some((*pane, is_over(agent)?))).collect();
        for (pane, rested) in ended {
            let asked = self.left_open(pane);
            let words = self.words(&asked);
            let Some(agent) = self.agents.get_mut(&pane) else { continue };
            let Some(words) = words else { continue };
            // It had nothing to say at that end, and nobody has been there since.
            if agent.unseen.is_none() && agent.hushed.take().is_some() {
                agent.miss(Some(now), now);
            }
            let Some(unseen) = &mut agent.unseen else { continue }; // somebody saw that end
            let has_called = agent.called.is_some_and(|called| called >= rested);
            // One that is still to come is for this now. After one that went, the question is still news.
            let before = unseen.call.replace(now).filter(|_| !has_called);
            agent.brings = Some(Brings { asked, words, before });
        }
    }

    /// While somebody may be reading what this one says its call waits, and the answer may come meanwhile, or a call by
    /// another one.
    pub(super) fn look_again(&mut self, pane: u32) {
        let Some(brings) = self.agents.get(&pane).and_then(|agent| agent.brings.as_ref()) else { return };
        let words = self.words(&brings.asked);
        let Some(agent) = self.agents.get_mut(&pane) else { return };
        match (words, &mut agent.brings) {
            (Some(words), Some(brings)) => brings.words = words,
            _ => agent.take_back(),
        }
    }

    /// The questions that this agent of the user was told of, and that nobody was called for.
    fn left_open(&self, pane: u32) -> Vec<(u32, u64)> {
        let agent = self.agents.get(&pane).filter(|agent| agent.owner == Owner::User);
        let is_open = |Question { pane: other, told }: &Question| {
            let asks = self.agents.get(other).filter(|_| *other != pane)?;
            let since = asks.asks_since().filter(|since| since <= told && asks.brought != Some(*since))?;
            Some((*other, since))
        };
        agent.into_iter().flat_map(|agent| &agent.asked).filter_map(is_open).collect()
    }

    /// Says the first of these that is still open, if nobody was called for it.
    fn words(&self, asked: &[(u32, u64)]) -> Option<String> {
        let mut agents = asked.iter().filter_map(|(pane, since)| Some((self.agents.get(pane)?, Some(*since))));
        let (agent, _) = agents.find(|(agent, since)| agent.asks_since() == *since && agent.brought != *since)?;
        let Some(Stop::Blocked { why, .. }) = &agent.stop else { return None };
        let why = if why.is_empty() { String::new() } else { format!(": {}", why.trim_start_matches("answer: ")) };
        Some(format!("Another agent waits for an answer{why}"))
    }

    /// The user was called for what this one brings.
    pub(super) fn note_brought(&mut self, pane: u32) {
        let brings = self.agents.get_mut(&pane).and_then(|agent| mem::take(&mut agent.brings));
        for (other, since) in brings.into_iter().flat_map(|brings| brings.asked) {
            if let Some(other) = self.agents.get_mut(&other) {
                other.brought = Some(since);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, time::Duration};

    use sofya_wire::{Activity, Details, Doing};

    use std::time::UNIX_EPOCH;

    use super::{
        super::{CHAT, Heard, Moment, Sign},
        *,
    };

    /// The one that the user talks with, and one that works for it.
    const FIRST: u32 = 1;
    const WORKER: u32 = 2;
    const SECOND: Duration = Duration::from_secs(1);

    struct Stage {
        calls: Calls,
        now: Instant,
        eyes: HashMap<u32, Instant>,
        /// The clock of the files, in milliseconds.
        clock: u64,
        heard: Vec<(u32, String)>,
    }

    impl Stage {
        /// The first one was given something, called for its first answer, and waits for the other.
        fn new() -> Self {
            let mut stage = Self {
                calls: Calls::default(),
                now: Instant::now(),
                eyes: HashMap::new(),
                clock: 1_000_000,
                heard: vec![],
            };
            for pane in [FIRST, WORKER] {
                stage.says(pane, Some(Stop::Idle));
            }
            stage.calls.give(FIRST, Moment { steady: stage.now, clock: UNIX_EPOCH });
            stage.works(FIRST).passes(SECOND).works(WORKER).waits(FIRST);
            assert_eq!(stage.takes(), ["Answered, and something of it still runs"]);
            stage
        }

        fn tells(&mut self, pane: u32, stop: Option<Stop>, words: &str) -> &mut Self {
            let activity = stop.map_or(Activity::Working, Activity::Stopped);
            self.calls.hear(pane, Heard::Doing(Doing { words: words.into(), since: self.clock }), self.now);
            let details = Details { at_prompt: Some(false), activity };
            self.calls.hear(pane, Heard::Does(details, Some(true), None), self.now);
            self.passes(Duration::ZERO)
        }

        fn says(&mut self, pane: u32, stop: Option<Stop>) -> &mut Self {
            self.tells(pane, stop, "")
        }

        fn works(&mut self, pane: u32) -> &mut Self {
            self.says(pane, None)
        }

        /// Its turn is over, and commands of it go on.
        fn waits(&mut self, pane: u32) -> &mut Self {
            self.tells(pane, None, "2 shells still running")
        }

        fn asks(&mut self, why: &str) -> &mut Self {
            self.says(WORKER, Some(Stop::Blocked { kind: "permission".into(), why: why.into() }))
        }

        /// The first one hears that the other one asks, and goes on with that.
        fn is_told(&mut self) -> &mut Self {
            self.passes(SECOND);
            let asked = vec![Question { pane: WORKER, told: self.clock }];
            self.passes(SECOND);
            self.calls.hear(FIRST, Heard::Asked(asked), self.now);
            self.works(FIRST).passes(SECOND)
        }

        fn passes(&mut self, time: Duration) -> &mut Self {
            let end = self.now + time;
            loop {
                let calls = self.calls.look(&self.eyes, self.now);
                self.heard.extend(calls);
                let due = self.calls.due().filter(|due| *due > self.now && *due <= end);
                let next = due.unwrap_or(end);
                self.clock += u64::try_from((next - self.now).as_millis()).unwrap();
                self.now = next;
                if due.is_none() {
                    return self;
                }
            }
        }

        fn takes(&mut self) -> Vec<String> {
            self.passes(Duration::from_hours(1));
            let heard = mem::take(&mut self.heard);
            assert!(heard.iter().all(|(pane, _)| *pane == FIRST), "never for a worker: {heard:?}");
            heard.into_iter().map(|(_, words)| words).collect()
        }
    }

    const BRINGS: &str = "Another agent waits for an answer: approve rm";
    const STILL: &str = "Answered, and something of it still runs";

    /// First for what the first one had to say, and then for the question, if that's still open a while later.
    #[test]
    fn the_end_of_a_turn_that_leaves_a_question_open_calls_for_it_too() {
        const ASKS: &str = "Another agent waits for an answer: approve rm";
        let goes_on: fn(&mut Stage) = |stage| _ = stage.waits(FIRST);
        let is_done: fn(&mut Stage) = |stage| _ = stage.says(FIRST, Some(Stop::Done("may I?".into())));
        for (ends, own) in [(goes_on, STILL), (is_done, "Done: may I?")] {
            let mut stage = Stage::new();
            stage.asks("approve rm");
            assert_eq!(stage.takes(), [""; 0], "nobody was told of it");
            ends(stage.is_told());
            assert_eq!(stage.takes(), [own, ASKS]);
            assert_eq!(stage.calls.told()[&FIRST].sign, Some(Sign::Ended));
            assert_eq!(stage.calls.told()[&WORKER].sign, Some(Sign::OtherAsks));
            ends(stage.works(FIRST).passes(SECOND));
            assert_eq!(stage.takes(), [own], "the next end is no news of that question");
        }
    }

    /// The user reads what the first one says, so its end doesn't call them. Then they go, and the question is still
    /// there.
    #[test]
    fn a_question_that_the_first_agent_leaves_open_calls_once_whoever_was_there() {
        let mut stage = Stage::new();
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("approve rm").is_told().waits(FIRST);
        assert_eq!(stage.passes(119 * SECOND).heard, [], "they may be reading");
        assert_eq!(stage.takes(), [BRINGS]);
        stage.eyes.clear();
        stage.works(WORKER).passes(SECOND).asks("approve rm").works(FIRST).passes(SECOND).waits(FIRST);
        assert_eq!(stage.takes(), [STILL], "a new one, and nobody was told of that");
    }

    /// One that says what it answered, and had no words at the end of that turn.
    #[test]
    fn a_question_calls_after_a_turn_that_ended_with_no_words() {
        let mut stage = Stage::new();
        stage.works(FIRST).passes(SECOND);
        stage.calls.hear(FIRST, Heard::Word("Two of them are done".into()), stage.now);
        assert_eq!(stage.waits(FIRST).takes(), ["Two of them are done"]);
        stage.works(FIRST).passes(2 * SECOND);
        stage.calls.hear(FIRST, Heard::Word(String::new()), stage.now);
        assert_eq!(stage.takes(), [""; 0], "it had nothing to say");
        stage.asks("approve rm").is_told();
        stage.calls.hear(FIRST, Heard::Word(String::new()), stage.now);
        assert_eq!(stage.passes(9 * SECOND).heard, []);
        assert_eq!(stage.takes(), [BRINGS]);
    }

    #[test]
    fn a_question_that_the_first_agent_answers_calls_nobody() {
        let mut stage = Stage::new();
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("approve rm").is_told().works(WORKER).waits(FIRST);
        assert_eq!(stage.takes(), [STILL], "nobody touched it for long");
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("approve rm").is_told().waits(FIRST).passes(SECOND).works(WORKER);
        assert_eq!(stage.takes(), [STILL], "the answer takes a moment to be taken");
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("approve rm").is_told().waits(FIRST).passes(SECOND).works(FIRST).passes(CHAT).works(WORKER);
        assert_eq!(stage.waits(FIRST).takes(), [STILL], "it only took a breath");
    }

    /// The user reads what the first one says, or has just read it.
    #[test]
    fn whoever_saw_that_end_is_not_called() {
        let mut stage = Stage::new();
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("approve rm").is_told().waits(FIRST).passes(2 * SECOND);
        stage.eyes.insert(FIRST, stage.now);
        assert_eq!(stage.takes(), [""; 0]);
        let mut stage = Stage::new();
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("approve rm").is_told().waits(FIRST).passes(110 * SECOND);
        assert_eq!(stage.heard, [], "they may be reading");
        stage.works(FIRST).passes(SECOND).works(WORKER).waits(FIRST);
        assert_eq!(stage.takes(), [STILL], "and it has its answer before they were gone");
    }

    #[test]
    fn a_question_that_two_agents_bring_calls_once() {
        const THIRD: u32 = 3;
        let mut stage = Stage::new();
        stage.says(THIRD, Some(Stop::Idle));
        stage.calls.give(THIRD, Moment { steady: stage.now, clock: UNIX_EPOCH });
        stage.works(THIRD).passes(2 * CHAT).asks("approve rm").is_told();
        let asked = stage.calls.agents[&FIRST].asked.clone();
        stage.calls.hear(THIRD, Heard::Asked(asked), stage.now);
        stage.eyes = HashMap::from([(FIRST, stage.now), (THIRD, stage.now)]);
        stage.waits(FIRST).waits(THIRD).passes(Duration::from_hours(1));
        let brought = stage.heard.iter().filter(|(_, words)| words == BRINGS).count();
        assert_eq!((brought, stage.heard.len()), (1, 2), "{:?}", stage.heard);
    }

    /// A worker that has workers of its own is no reason to call, and neither is a question of an agent of the user.
    #[test]
    fn only_the_agent_of_the_user_brings_a_question() {
        let mut stage = Stage::new();
        stage.calls.agents.get_mut(&FIRST).unwrap().owner = Owner::Others;
        stage.asks("approve rm").is_told().waits(FIRST);
        assert_eq!(stage.takes(), [""; 0]);
        let mut stage = Stage::new();
        stage.eyes.insert(FIRST, stage.now);
        stage.asks("").is_told().waits(FIRST);
        assert_eq!(stage.takes(), ["Another agent waits for an answer"], "one with no words");
    }
}
