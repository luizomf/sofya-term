//! Whether what got the last Enter is done with it, by what programs say of themselves and never by a guess.
//!
//! Three can tell, and the first that speaks is the one that counts: the program in front, by its reports (OSC 7501);
//! the shell, by the marks around each command (OSC 133); and the end of the command that the window was opened with.
//! What nobody tells is `Untold`, for whoever waits to choose another way.
//!
//! An Enter and the answer to the one before it may cross on their way. So after an Enter that came while something
//! went on, a stop counts only once it lasted, and nobody has more to read.

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use sofya_wire::{Activity, Stop};

/// How long a stop has to last after an Enter that didn't wait for its turn. A shell takes milliseconds to begin the
/// next command and Claude Code a twentieth of a second, on a machine that isn't busy.
const DOUBT: Duration = Duration::from_secs(1);
/// A program says that it's done, and then shows the last of it. So the stop counts when nothing is printed for
/// so long, or after `LONGEST_PAINT` with one that never stops drawing.
const PAINT: Duration = Duration::from_millis(200);
const LONGEST_PAINT: Duration = Duration::from_secs(2);
/// A question that somebody answered, and whose program says nothing about it, is still there after this.
const UNANSWERED: Duration = Duration::from_secs(5);
/// A program that reports takes a new thing to do by saying so. One that says nothing of it for so long did it, as with
/// a command of its own, or didn't take it, and nothing will tell which.
const UNHEARD: Duration = Duration::from_secs(15);
/// For who has yet to speak for the first time: a shell that was told to, with all that its user has it do as it
/// starts, and any other.
const LONGEST_START: Duration = Duration::from_secs(20);
const START: Duration = Duration::from_secs(3);
/// As many as a program may have. The one that it said nothing of for longest goes first.
const REPORTS: usize = 256;
/// Of what it says that it does, in characters. No list shows more.
const LONGEST_WORDS: usize = 256;

/// A shell that wants the rest of a line may have more of it to read.
const REST: Duration = Duration::from_millis(200);

/// What a program says of one of the things that it does (OSC 7501).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Empty for the program itself. `build/test` is a part of `build`.
    pub id: String,
    pub record: Record,
    /// What it's called, to people.
    pub title: String,
    /// What it does, or waits for, or did.
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Idle,
    Working,
    Done,
    /// It says what it needs, as in `Stop::Blocked`.
    Blocked(String),
    Error,
}

/// What a shell says as it goes (OSC 133).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Prompt,
    /// The prompt of a line that goes on, as after a quote that nothing closes.
    Rest,
    /// A command begins, and what comes is what it prints.
    Output,
    /// It ended, with this code if the shell says it.
    End(Option<i32>),
}

/// What runs in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// A shell that was started so that it marks its commands, and it's yet to be seen if it does.
    MarkedShell,
    /// The same, and nothing comes between its mark and its prompt.
    MarkedBash,
    /// Any other shell, which may do so by itself.
    Shell,
    /// The command that the window was opened with, whose end shows.
    Command,
}

/// Where the shell is, by its marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Unmarked,
    /// It shows its prompt.
    Prompt,
    /// It got an Enter there, and said nothing yet.
    Given,
    /// It wants the rest of a line.
    Open,
    Running,
    /// The command ended, and the prompt has yet to come.
    Over,
}

/// Whether to go on waiting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Stopped(Stop),
    /// Not before this, whatever happens. None if only something new can tell.
    Later(Option<Duration>),
    Untold,
    /// The shell waits for the rest of a line.
    Open,
}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Turn {
    /// How many Enters there were.
    pub number: u64,
    pub runs: Runs,
    stage: Stage,
    reports: Vec<Report>,
    /// The last command had some as it ended.
    reported: bool,
    stop: Option<Stop>,
    /// Since when it goes, or doesn't.
    pub since: Instant,
    /// Since when something works. An Enter for what comes after that, or for what it asked, is no new beginning.
    began: Instant,
    /// The last question, and since when it's there. Whoever moves in it answers nothing yet, though that's an Enter too.
    question: Option<(Stop, Instant)>,
    /// When the last Enter was, or when it began.
    pub entered: Instant,
    /// The Enter came while something went on.
    hasty: bool,
    /// When somebody last saw that there was something typed that nobody had read.
    unread: Instant,
    /// Whether a command typed something for the last Enter to give.
    has_text: bool,
    /// How the program was when it came, and whether it worked since.
    before: Option<Stop>,
    worked: bool,
    said: Said,
    /// The question that somebody just answered.
    answered: Option<(Stop, Instant)>,
    /// Until when somebody may speak for the first time.
    starts: Option<Instant>,
}

/// What the program said of this turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Nothing,
    Something,
    /// Nothing for so long that nobody can tell what came of it.
    NothingEver,
}

impl Turn {
    pub fn new(runs: Runs, now: Instant) -> Self {
        let is_told_to = matches!(runs, Runs::MarkedShell | Runs::MarkedBash);
        Self {
            number: 0,
            runs,
            stage: Stage::Unmarked,
            reports: vec![],
            reported: false,
            stop: None,
            since: now,
            began: now,
            question: None,
            entered: now,
            hasty: false,
            unread: now,
            has_text: false,
            before: None,
            worked: false,
            said: Said::Nothing,
            answered: None,
            starts: Some(now + if is_told_to { LONGEST_START } else { START }),
        }
    }

    /// Something was given to whoever is in front, which now has to say how that goes.
    ///
    /// `has_text` is whether a command typed something before it.
    pub fn enter(&mut self, has_text: bool, now: Instant) {
        self.number += 1;
        let goes_on = self.stage == Stage::Open;
        // One in doubt may still be for the Enter before.
        self.hasty = !goes_on && (self.stop.is_none() || self.is_in_doubt(now));
        self.has_text = has_text || goes_on && self.has_text;
        (self.worked, self.said) = (false, Said::Nothing);
        self.before = self.stop.take();
        (self.since, self.entered) = (now, now);
        if !goes_on && !self.hasty {
            self.began = now;
        }
        self.answered = None;
        if [Stage::Prompt, Stage::Over, Stage::Open].contains(&self.stage) {
            self.stage = Stage::Given;
        } else if let Some(question @ Stop::Blocked { .. }) = &self.before {
            self.answered = Some((question.clone(), now));
        }
    }

    /// Whether what just stopped may be what went on when the last Enter came, with that one still to be read.
    fn is_in_doubt(&self, now: Instant) -> bool {
        self.hasty && (self.stop.is_none() || self.stage == Stage::Over || now < self.settles())
    }

    /// When what stopped after such an Enter is what that one did. A shell reads nothing until its prompt is there, and
    /// that may take long.
    fn settles(&self) -> Instant {
        self.since.max(self.unread) + DOUBT
    }

    /// Whether to look if there's something that nobody read, and tell `see_unread`.
    pub fn wants_to_know(&self, now: Instant) -> bool {
        self.stage == Stage::Open || self.hasty && self.stop.is_some() && self.is_in_doubt(now)
    }

    pub const fn see_unread(&mut self, now: Instant) {
        self.unread = now;
    }

    /// Whether the shell took the last line, which had something in it, and ran nothing.
    pub fn ran_nothing(&self) -> bool {
        self.has_text && self.is_the_shells() && self.stop == Some(Stop::Idle)
    }

    /// A letter was typed, or Escape: without an Enter, that only means something to a program with a question. True if
    /// it's one.
    pub fn choose(&mut self, now: Instant) -> bool {
        let asks = self.is_blocked();
        if asks {
            self.enter(false, now);
        }
        asks
    }

    pub fn mark(&mut self, mark: Mark, now: Instant) {
        match mark {
            // The next line of the same text.
            Mark::Output if self.stage == Stage::Running => {}
            Mark::Output => {
                if self.stage != Stage::Given && !self.is_in_doubt(now) {
                    // By something else than an Enter, as a key that repeats the last command.
                    self.number += 1;
                    self.hasty = self.stop.is_none();
                }
                self.stage = Stage::Running;
                self.before = None; // that was the shell
                self.go(now);
                self.began = now; // though it was typed while another ran
            }
            Mark::End(code) => {
                // An empty line has no beginning, nor has one that somebody let go of, and no command had typed that.
                self.has_text &= self.stage != Stage::Prompt || self.hasty;
                // Nobody gave it anything, and bash says the last code again, or the one of its own start.
                let is_first = self.stage == Stage::Unmarked && self.number == 0;
                let code = code.filter(|_| self.stage != Stage::Prompt && !is_first);
                self.stage = Stage::Over;
                self.reported = !self.reports.is_empty();
                self.reports.clear(); // who said it isn't in front any more
                self.question = None;
                self.halt(code.map_or(Stop::Idle, Stop::Ended), now);
            }
            // A shell also draws its prompt again, when the size changes or whenever it likes. So an Enter there is
            // answered only by an `End`.
            Mark::Prompt if [Stage::Given, Stage::Prompt, Stage::Open].contains(&self.stage) => {}
            Mark::Rest if [Stage::Unmarked, Stage::Open].contains(&self.stage) => {}
            Mark::Rest => {
                self.stage = Stage::Open;
                self.stop = None;
                self.since = now;
            }
            Mark::Prompt => {
                // The first one, or that of a shell inside, as with an ssh.
                if self.stage != Stage::Over {
                    self.halt(Stop::Idle, now);
                }
                self.stage = Stage::Prompt;
            }
        }
    }

    pub fn report(&mut self, report: Report, now: Instant) {
        // Something that a shell left behind may speak while the shell is the one in front.
        if self.is_the_shells() {
            return;
        }
        self.reports.retain(|other| other.id != report.id);
        if self.reports.len() >= REPORTS {
            self.reports.remove(0);
        }
        self.reports.push(report);
        self.follow_reports(now);
    }

    /// Forgets a report, with those of its parts. An empty one is all.
    pub fn clear(&mut self, id: &str, now: Instant) {
        if self.is_the_shells() || self.reports.is_empty() {
            return;
        }
        let is_part = |other: &str| other.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        self.reports.retain(|report| !id.is_empty() && !is_part(&report.id));
        self.follow_reports(now);
    }

    /// The command that the window was opened with ended.
    pub fn end(&mut self, code: i32, now: Instant) {
        self.reports.clear();
        self.question = None;
        self.stage = Stage::Unmarked;
        self.hasty = false;
        self.halt(Stop::Ended(code), now);
    }

    /// It runs again.
    pub fn restart(&mut self, now: Instant) {
        *self = Self { number: self.number, ..Self::new(self.runs, now) };
    }

    fn follow_reports(&mut self, now: Instant) {
        self.answered = None;
        let summary = summary(&self.reports);
        if !matches!(summary, Some(Record::Blocked(_))) {
            self.question = None;
        }
        match summary {
            // It left, or it's between two screens.
            None => {
                self.said = Said::Something;
                self.go(now);
            }
            Some(Record::Working) => {
                (self.worked, self.said) = (true, Said::Something);
                self.go(now);
            }
            Some(record) => {
                let said = self.reports.iter().rfind(|report| report.record == record);
                let why = said.map_or_default(|report| report.message.clone());
                let stop = match record {
                    Record::Done => Stop::Done(why),
                    Record::Error => Stop::Error(why),
                    Record::Blocked(kind) => Stop::Blocked { kind, why },
                    Record::Idle | Record::Working => Stop::Idle,
                };
                // One that was done becomes idle after a time, which answers nothing.
                let rests = |stop: &Option<Stop>| {
                    matches!(stop, Some(Stop::Idle | Stop::Done(_) | Stop::Error(_) | Stop::Ended(_)))
                };
                let is_old = stop == Stop::Idle && (rests(&self.stop) || rests(&self.before) && !self.worked);
                if !is_old {
                    self.said = Said::Something;
                    self.halt(stop, now);
                }
            }
        }
    }

    fn go(&mut self, now: Instant) {
        let was_sure = !self.is_in_doubt(now);
        if self.stop.take().is_some() {
            self.since = now;
            if was_sure {
                self.began = now;
            }
        }
    }

    fn halt(&mut self, stop: Stop, now: Instant) {
        if self.stop.as_ref() != Some(&stop) {
            if matches!(stop, Stop::Blocked { .. }) && self.question.as_ref().is_none_or(|(asked, _)| *asked != stop) {
                self.question = Some((stop.clone(), now));
            }
            self.stop = Some(stop);
            self.since = now;
        }
    }

    /// What time alone tells: a question that nothing was said about since it was answered is still there, and who
    /// didn't speak for so long never will.
    pub fn look_again(&mut self, now: Instant) {
        if let Some((question, _)) = self.answered.take_if(|(_, then)| now >= *then + UNANSWERED) {
            self.halt(question, now);
        }
        if self.unheard().is_some_and(|end| now >= end) {
            self.halt(Stop::Idle, now);
            self.said = Said::NothingEver;
        }
        self.starts = self.starts.filter(|end| now < *end && self.is_silent());
    }

    /// When it's too late for a program that was at rest to say that it took the last Enter, if it has yet to.
    fn unheard(&self) -> Option<Instant> {
        let waits = self.stop.is_none() && self.before.is_some() && self.answered.is_none();
        (waits && self.said == Said::Nothing && !self.hasty && !self.reports.is_empty()).then(|| self.entered + UNHEARD)
    }

    /// When to, if ever.
    pub fn next_look(&self, now: Instant) -> Option<Duration> {
        let answered = self.answered.as_ref().map(|(_, then)| *then + UNANSWERED);
        let doubt = (self.stop.is_some() && self.is_in_doubt(now)).then(|| now + PAINT);
        [answered, self.unheard(), self.starts, doubt]
            .into_iter()
            .flatten()
            .min()
            .map(|then| then.saturating_duration_since(now))
    }

    const fn is_the_shells(&self) -> bool {
        matches!(self.stage, Stage::Prompt | Stage::Given | Stage::Over | Stage::Open)
    }

    pub const fn is_at_prompt(&self) -> bool {
        matches!(self.stage, Stage::Prompt)
    }

    /// Whether what's typed is for a line of the shell, or for the rest of one.
    pub const fn edits(&self) -> bool {
        matches!(self.stage, Stage::Prompt | Stage::Open)
    }

    /// Whether the shell says how each command ended.
    pub const fn marks(&self) -> bool {
        !matches!(self.stage, Stage::Unmarked)
    }

    pub const fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open)
    }

    /// Whether another program than a shell has the terminal, as far as anyone says.
    pub fn has_program(&self) -> bool {
        self.stage == Stage::Running || self.runs == Runs::Command || !self.reports.is_empty()
    }

    /// Whether a command of the shell runs, and says nothing of itself.
    pub fn is_running(&self) -> bool {
        self.stage == Stage::Running && self.reports.is_empty()
    }

    /// Whether the shell waits for a line, for who would end it if it does. It has no mark for an Enter that chose from a
    /// list of its own, nor may another shell for one with no command, and then nobody can tell.
    pub fn waits_by_marks(&self, now: Instant) -> Option<bool> {
        match self.stage {
            Stage::Unmarked => None,
            Stage::Prompt => Some(!self.is_in_doubt(now)),
            Stage::Running | Stage::Open => Some(false),
            Stage::Given | Stage::Over => (now < self.since.max(self.entered) + DOUBT).then_some(false),
        }
    }

    /// Between a command and the next prompt.
    pub const fn is_between(&self) -> bool {
        matches!(self.stage, Stage::Given | Stage::Over)
    }

    /// The shell says that it marks nothing, right before its first prompt.
    pub fn expect_nothing(&mut self, now: Instant) {
        self.starts = self.starts.map(|_| now + PAINT);
    }

    /// Nobody spoke yet, and somebody may.
    pub fn is_starting(&self) -> bool {
        self.starts.is_some() && self.is_silent()
    }

    fn is_silent(&self) -> bool {
        self.stage == Stage::Unmarked && self.reports.is_empty() && self.stop.is_none()
    }

    /// Whether its command ended, and the window stayed.
    pub fn is_over(&self) -> bool {
        self.runs == Runs::Command && self.stage == Stage::Unmarked && matches!(self.stop, Some(Stop::Ended(_)))
    }

    /// Whether the program has a question for somebody.
    pub const fn is_blocked(&self) -> bool {
        matches!(self.stop, Some(Stop::Blocked { .. }))
    }

    /// Whether who gets the next Enter would say when it's done with it.
    pub const fn will_tell(&self) -> bool {
        self.is_the_shells() || !self.reports.is_empty()
    }

    /// How long until it's fair to say that it won't, or None if it is: a command that has just begun may be about to end,
    /// or to say its first word.
    pub fn may_tell(&self, now: Instant) -> Option<Duration> {
        let left = START.saturating_sub(now.saturating_duration_since(self.since));
        (self.stage == Stage::Running && !self.will_tell() && !left.is_zero()).then_some(left)
    }

    /// The code that the command of the window ended with.
    pub fn code(&self) -> Option<i32> {
        match self.stop {
            Some(Stop::Ended(code)) if self.is_over() => Some(code),
            _ => None,
        }
    }

    pub fn activity(&self, now: Instant) -> Activity {
        match &self.stop {
            Some(_) if self.is_in_doubt(now) => Activity::Working,
            Some(stop) => Activity::Stopped(stop.clone()),
            // Until the program says that it's answered: a key may have done nothing.
            None if let Some((question, _)) = &self.answered => Activity::Stopped(question.clone()),
            None if self.will_end() => Activity::Working,
            None => Activity::Untold,
        }
    }

    /// Since when it's as `activity` says, and in what words, if it works and has any.
    pub fn doing(&self, now: Instant) -> (String, Instant) {
        match (self.activity(now), &self.question) {
            (Activity::Stopped(Stop::Blocked { .. }), Some((_, since))) => (String::new(), *since),
            (Activity::Stopped(_), _) => (String::new(), self.since),
            (Activity::Working | Activity::Untold, _) => (words(&self.reports), self.began),
        }
    }

    fn will_end(&self) -> bool {
        !self.is_silent() || self.runs == Runs::Command || self.is_starting()
    }

    /// Whether it stopped, for who waits for that. `printed` is when something last was.
    pub fn verdict(&self, printed: Instant, now: Instant) -> Verdict {
        let lasted = now.saturating_duration_since(self.since);
        if self.stage == Stage::Open {
            let settles = self.since.max(self.unread) + if self.hasty { DOUBT } else { REST };
            let left = settles.saturating_duration_since(now);
            return if left.is_zero() { Verdict::Open } else { Verdict::Later(Some(left.min(REST))) };
        }
        let Some(stop) = &self.stop else {
            if !self.will_end() {
                return Verdict::Untold;
            }
            return Verdict::Later(self.unheard().map(|end| end.saturating_duration_since(now)));
        };
        if self.said == Said::NothingEver {
            return Verdict::Untold;
        }
        // At a prompt that has yet to come, the shell didn't look at what was typed.
        if self.is_in_doubt(now) {
            let left = self.settles().saturating_duration_since(now);
            return Verdict::Later(Some(if left.is_zero() { PAINT } else { left.min(PAINT) }));
        }
        if !self.reports.is_empty() && lasted < LONGEST_PAINT {
            let still = now.saturating_duration_since(printed.max(self.since));
            if still < PAINT {
                return Verdict::Later(Some(PAINT.saturating_sub(still)));
            }
        }
        Verdict::Stopped(stop.clone())
    }

    /// Whether a program says how it is. One that ended does until its end is sure, or it would seem that it took back what it
    /// said and something else goes on.
    pub fn is_told(&self, now: Instant) -> bool {
        !self.reports.is_empty() || self.reported && self.stop.is_some() && self.is_in_doubt(now)
    }

    pub fn reports(&self) -> &[Report] {
        &self.reports
    }
}

/// How the program is, by all that it reports: who needs somebody comes first, and it isn't done while any part of it
/// works.
fn summary(reports: &[Report]) -> Option<Record> {
    let weight = |record: &Record| match record {
        Record::Idle => 0,
        Record::Done => 1,
        Record::Error => 2,
        Record::Working => 3,
        Record::Blocked(_) => 4,
    };
    reports.iter().map(|report| &report.record).max_by_key(|record| weight(record)).cloned()
}

/// What the program says that it does. If that's nothing, what those of its parts are about that work: it may only wait for
/// them.
fn words(reports: &[Report]) -> String {
    let works = |report: &&Report| report.record == Record::Working;
    let own = reports.iter().filter(works).find(|report| report.id.is_empty() && !report.message.is_empty());
    let all = own.map_or_else(
        || {
            let parts = reports.iter().filter(works).filter(|report| !report.id.is_empty());
            let said = |part: &Report| if part.title.is_empty() { part.message.clone() } else { part.title.clone() };
            // By name: which of them spoke last is nothing to see.
            let names: BTreeSet<_> = parts.map(said).filter(|name| !name.is_empty()).collect();
            names.into_iter().collect::<Vec<_>>().join(" · ")
        },
        |own| own.message.clone(),
    );
    all.chars().take(LONGEST_WORDS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever follows would take it for another, and call its user again for the same question.
    #[test]
    fn a_question_stays_until_its_program_says_that_it_was_answered() {
        let now = Instant::now();
        let mut turn = Turn::new(Runs::Command, now);
        let report = |record| Report { id: String::new(), record, title: String::new(), message: "tea?".into() };
        turn.report(report(Record::Blocked("question".into())), now);
        let question = turn.activity(now);
        assert!(matches!(question, Activity::Stopped(Stop::Blocked { .. })));
        assert!(turn.choose(now));
        for seconds in [0, 4, 6] {
            let now = now + Duration::from_secs(seconds);
            turn.look_again(now);
            assert_eq!(turn.activity(now), question, "after {seconds} s");
        }
        turn.choose(now);
        turn.report(report(Record::Working), now);
        assert_eq!(turn.activity(now), Activity::Working);
    }

    /// What a list says of it: `… 40m`, however much its user typed meanwhile.
    #[test]
    fn it_works_since_it_began_and_a_question_waits_since_it_was_asked() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut turn = Turn::new(Runs::Command, start);
        let since = |turn: &Turn, now: u64| turn.doing(at(now)).1.duration_since(start).as_secs();
        turn.report(report("", Record::Idle), at(1));
        assert_eq!(since(&turn, 9), 1, "at rest");
        turn.enter(false, at(10));
        turn.report(report("", Record::Working), at(11));
        turn.enter(false, at(20));
        assert_eq!(since(&turn, 21), 10, "one more thing to do, for when it's done with this");
        turn.report(report("", Record::Blocked("question".into())), at(30));
        assert_eq!(since(&turn, 31), 30);
        assert!(turn.choose(at(40)));
        assert_eq!(since(&turn, 41), 30, "its user only moved in the question");
        turn.look_again(at(46));
        assert_eq!(since(&turn, 47), 30);
        turn.choose(at(50));
        turn.report(report("", Record::Working), at(51));
        assert_eq!(since(&turn, 52), 50, "it goes on");
        turn.report(report("", Record::Blocked("question".into())), at(60));
        assert_eq!(since(&turn, 61), 60, "the same question is another by now");
        turn.enter(false, at(70));
        turn.report(report("", Record::Done), at(80));
        turn.report(report("", Record::Idle), at(90));
        assert_eq!(since(&turn, 91), 80, "it had been done since before");
    }

    #[test]
    fn it_says_what_it_does_or_else_what_its_parts_do() {
        let now = Instant::now();
        let mut turn = Turn::new(Runs::Command, now);
        let part = |id: &str, record, title: &str| Report { title: title.into(), ..report(id, record) };
        turn.report(report("", Record::Working), now);
        assert_eq!(turn.doing(now).0, "", "nobody makes it up");
        for (id, title) in [("a", "Wait for a build"), ("b", "Look at the tests"), ("c", "Look at the tests")] {
            turn.report(part(id, Record::Working, title), now);
        }
        turn.report(part("d", Record::Done, "Read the docs"), now);
        assert_eq!(turn.doing(now).0, "Look at the tests · Wait for a build");
        turn.report(Report { message: "Listing files".into(), ..report("", Record::Working) }, now);
        assert_eq!(turn.doing(now).0, "Listing files");
        turn.report(Report { message: "é".repeat(1000), ..report("", Record::Working) }, now);
        assert_eq!(turn.doing(now).0.chars().count(), LONGEST_WORDS);
        turn.report(Report { message: "tea?".into(), ..report("", Record::Blocked("question".into())) }, now);
        assert_eq!(turn.doing(now).0, "", "how it stopped says that");
    }

    fn after(milliseconds: u64) -> Duration {
        Duration::from_millis(milliseconds)
    }

    /// One, and a clock that starts with it.
    fn turn(runs: Runs) -> (Turn, Instant) {
        let now = Instant::now();
        (Turn::new(runs, now), now)
    }

    fn at_prompt() -> (Turn, Instant) {
        let (mut turn, now) = turn(Runs::MarkedShell);
        turn.mark(Mark::Prompt, now);
        (turn, now)
    }

    fn report(id: &str, record: Record) -> Report {
        Report { id: id.into(), record, title: String::new(), message: String::new() }
    }

    /// With nothing printed for long, and all of it read.
    fn verdict(turn: &Turn, start: Instant, now: Instant) -> Verdict {
        turn.verdict(start, now)
    }

    fn stopped(stop: Stop) -> Verdict {
        Verdict::Stopped(stop)
    }

    #[test]
    fn a_shell_is_done_when_the_command_ends_and_not_when_it_draws_its_prompt() {
        let (mut turn, now) = at_prompt();
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Idle));
        turn.enter(true, now);
        assert_eq!(verdict(&turn, now, now), Verdict::Later(None), "it said nothing yet");
        turn.mark(Mark::Prompt, now); // drawn again
        assert_eq!(verdict(&turn, now, now + after(60_000)), Verdict::Later(None));
        turn.mark(Mark::Output, now);
        assert_eq!(verdict(&turn, now, now), Verdict::Later(None));
        turn.mark(Mark::End(Some(7)), now);
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Ended(7)), "at once");
        turn.mark(Mark::Prompt, now);
        assert_eq!((verdict(&turn, now, now), turn.number), (stopped(Stop::Ended(7)), 1));
    }

    #[test]
    fn an_enter_between_the_end_and_the_prompt_waits_for_its_own_end() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(0)), now);
        turn.enter(true, now);
        turn.mark(Mark::Prompt, now);
        assert_eq!(verdict(&turn, now, now + after(60_000)), Verdict::Later(None));
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(1)), now);
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Ended(1)));
    }

    #[test]
    fn a_command_typed_while_another_ran_is_not_done_with_that_one() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.mark(Mark::Output, now);
        turn.enter(true, now);
        turn.mark(Mark::End(Some(0)), now);
        let later = now + after(5000);
        assert!(matches!(verdict(&turn, now, later), Verdict::Later(Some(_))), "the prompt has yet to come");
        turn.mark(Mark::Prompt, now);
        // Its prompt takes five seconds to come, and nothing typed is read until then.
        turn.see_unread(later);
        assert!(matches!(verdict(&turn, now, later + after(500)), Verdict::Later(Some(_))), "it may have just read it");
        assert_eq!(turn.activity(later), Activity::Working);
        turn.mark(Mark::Output, now);
        assert_eq!((verdict(&turn, now, later), turn.number), (Verdict::Later(None), 2), "it's not yet another");
        turn.mark(Mark::End(Some(2)), later);
        turn.mark(Mark::Prompt, later);
        assert_eq!(verdict(&turn, now, later + DOUBT), stopped(Stop::Ended(2)));
    }

    #[test]
    fn another_enter_in_doubt_changes_nothing() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.enter(true, now); // before the shell says that it began the first
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(0)), now);
        turn.mark(Mark::Prompt, now);
        turn.enter(true, now); // the shell has yet to begin the second
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(1)), now);
        turn.mark(Mark::Prompt, now);
        assert!(matches!(verdict(&turn, now, now + after(500)), Verdict::Later(Some(_))), "that was the second");
    }

    /// As a program that asks something, and ends.
    #[test]
    fn what_was_typed_to_a_program_that_ends_is_done_a_little_after_it() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.mark(Mark::Output, now);
        assert!(!turn.will_tell(), "the program that runs there says nothing");
        turn.enter(true, now);
        turn.mark(Mark::End(Some(3)), now);
        turn.mark(Mark::Prompt, now);
        assert_eq!(verdict(&turn, now, now + DOUBT), stopped(Stop::Ended(3)));
    }

    #[test]
    fn a_program_is_done_when_it_says_so_and_what_it_printed_is_there() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.mark(Mark::Output, now);
        turn.report(report("", Record::Idle), now);
        assert_eq!(verdict(&turn, now, now + PAINT), stopped(Stop::Idle), "it's ready");
        assert!(turn.will_tell());
        turn.enter(true, now);
        assert_eq!(verdict(&turn, now, now), Verdict::Later(Some(UNHEARD)), "it said nothing yet");
        turn.report(report("", Record::Idle), now);
        assert_eq!(verdict(&turn, now, now), Verdict::Later(Some(UNHEARD)), "it was so before");
        turn.look_again(now + UNHEARD);
        assert_eq!(verdict(&turn, now, now + UNHEARD), Verdict::Untold, "it may have been a command of its own");
        assert_eq!(turn.activity(now), Activity::Stopped(Stop::Idle), "and it doesn't seem to work for ever");
        turn.enter(true, now);
        assert_eq!(verdict(&turn, now, now), Verdict::Later(Some(UNHEARD)), "the next one is as the first");
        turn.report(report("", Record::Working), now);
        turn.report(report("", Record::Done), now);
        let paints = now + after(300);
        assert_eq!(turn.verdict(paints, paints), Verdict::Later(Some(PAINT)));
        assert_eq!(turn.verdict(paints, paints + PAINT), stopped(Stop::Done(String::new())));
        let end = now + LONGEST_PAINT;
        assert_eq!(turn.verdict(end, end), stopped(Stop::Done(String::new())), "it may never stop drawing");
        turn.report(report("", Record::Idle), now);
        assert_eq!(verdict(&turn, now, end), stopped(Stop::Done(String::new())), "nor is this another stop");
    }

    #[test]
    fn a_program_is_not_done_while_a_part_of_it_works() {
        let (mut turn, now) = turn(Runs::Command);
        turn.report(report("", Record::Done), now);
        turn.report(report("job", Record::Working), now);
        assert_eq!(verdict(&turn, now, now + DOUBT), Verdict::Later(None));
        turn.report(report("job/test", Record::Blocked("permission".into())), now);
        let blocked = Stop::Blocked { kind: "permission".into(), why: String::new() };
        assert_eq!(verdict(&turn, now, now + PAINT), stopped(blocked));
        turn.report(report("jobs", Record::Idle), now);
        turn.clear("job", now);
        assert_eq!(turn.reports().iter().map(|report| report.id.as_str()).collect::<Vec<_>>(), ["", "jobs"]);
        assert_eq!(verdict(&turn, now, now + PAINT), stopped(Stop::Done(String::new())));
        turn.clear("", now);
        assert_eq!(turn.reports(), []);
    }

    /// Its last answer may be on the way when it gets the next prompt.
    #[test]
    fn a_prompt_typed_while_a_program_works_is_not_done_with_the_one_before() {
        let (mut turn, now) = turn(Runs::Command);
        turn.report(report("", Record::Working), now);
        turn.enter(true, now);
        turn.report(report("", Record::Done), now);
        assert!(matches!(verdict(&turn, now, now + after(900)), Verdict::Later(Some(_))));
        turn.report(report("", Record::Working), now + after(950));
        assert_eq!(verdict(&turn, now, now + after(60_000)), Verdict::Later(None));
        turn.report(report("", Record::Done), now + after(2000));
        assert_eq!(verdict(&turn, now, now + after(3000)), stopped(Stop::Done(String::new())));
    }

    #[test]
    fn a_question_is_over_when_somebody_answers_unless_nothing_comes_of_it() {
        let (mut turn, now) = turn(Runs::Command);
        turn.report(report("", Record::Working), now);
        assert!(!turn.choose(now), "a letter for no question");
        turn.report(report("", Record::Blocked("question".into())), now);
        assert!(turn.is_blocked());
        assert!(turn.choose(now));
        assert_eq!((verdict(&turn, now, now + PAINT), turn.number), (Verdict::Later(None), 1));
        turn.look_again(now + after(4000));
        assert!(!turn.is_blocked());
        turn.look_again(now + UNANSWERED);
        assert!(turn.is_blocked(), "it didn't take that for an answer");
        turn.enter(true, now);
        turn.report(report("", Record::Idle), now);
        turn.look_again(now + UNANSWERED);
        assert_eq!(verdict(&turn, now, now + PAINT), stopped(Stop::Idle), "it gave up what it did");
    }

    #[test]
    fn a_program_that_dies_leaves_no_report_behind() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.mark(Mark::Output, now);
        turn.report(report("", Record::Working), now);
        turn.mark(Mark::End(Some(137)), now);
        assert_eq!((verdict(&turn, now, now), turn.reports()), (stopped(Stop::Ended(137)), &[][..]));
        turn.report(report("", Record::Working), now);
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Ended(137)), "a program left behind isn't in front");
    }

    /// bash says a code at each prompt, and it's the one of what ran before.
    #[test]
    fn a_prompt_where_nobody_pressed_enter_has_no_code() {
        let (mut turn, now) = turn(Runs::MarkedBash);
        for code in [1, 130] {
            turn.mark(Mark::End(Some(code)), now); // of its own files, and then of a Control C
            turn.mark(Mark::Prompt, now);
            assert_eq!(verdict(&turn, now, now), stopped(Stop::Idle));
        }
        turn.enter(true, now);
        turn.mark(Mark::End(Some(2)), now); // it made no sense of the line
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Ended(2)));
    }

    #[test]
    fn what_nobody_tells_is_said_so() {
        for (runs, start) in
            [(Runs::Shell, START), (Runs::MarkedShell, LONGEST_START), (Runs::MarkedBash, LONGEST_START)]
        {
            let (mut shell, now) = turn(runs);
            assert_eq!(verdict(&shell, now, now), Verdict::Later(None), "it may still speak");
            assert_eq!((shell.is_starting(), shell.next_look(now)), (true, Some(start)));
            shell.look_again(now + start);
            assert_eq!((verdict(&shell, now, now), shell.activity(now)), (Verdict::Untold, Activity::Untold));
        }
        let (mut shell, now) = turn(Runs::MarkedBash);
        shell.expect_nothing(now);
        assert_eq!(shell.next_look(now), Some(PAINT), "and it says so");
        let (mut command, now) = turn(Runs::Command);
        assert_eq!(verdict(&command, now, now), Verdict::Later(None), "it will end");
        assert!(!command.will_tell(), "but says nothing of what is typed");
        command.end(1, now);
        assert_eq!(verdict(&command, now, now), stopped(Stop::Ended(1)));
        assert!(command.is_over());
        command.enter(true, now);
        command.restart(now);
        assert_eq!((verdict(&command, now, now), command.number), (Verdict::Later(None), 1));
    }

    #[test]
    fn a_shell_waits_only_when_its_marks_say_so_and_no_mark_is_no_answer() {
        let (mut turn, now) = turn(Runs::Shell);
        assert_eq!(turn.waits_by_marks(now), None);
        turn.mark(Mark::Prompt, now);
        assert_eq!(turn.waits_by_marks(now), Some(true));
        turn.enter(true, now);
        assert_eq!(turn.waits_by_marks(now), Some(false), "it has yet to read it");
        assert_eq!(turn.waits_by_marks(now + DOUBT), None, "it was for a list of the shell's own");
        turn.mark(Mark::Output, now);
        assert_eq!(turn.waits_by_marks(now + after(60_000)), Some(false));
        turn.mark(Mark::End(Some(0)), now);
        assert_eq!(turn.waits_by_marks(now), Some(false));
        turn.mark(Mark::Prompt, now);
        assert_eq!(turn.waits_by_marks(now), Some(true));
    }

    #[test]
    fn a_line_with_no_end_and_one_of_which_nothing_ran_are_no_answer() {
        let (mut turn, now) = at_prompt();
        turn.enter(true, now);
        turn.mark(Mark::Rest, now);
        assert!(matches!(verdict(&turn, now, now), Verdict::Later(Some(_))), "it may have more to read");
        assert_eq!(verdict(&turn, now, now + REST), Verdict::Open);
        turn.enter(true, now);
        assert_eq!(verdict(&turn, now, now + REST), Verdict::Later(None), "it got the rest");
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(4)), now);
        turn.mark(Mark::Prompt, now);
        assert_eq!((verdict(&turn, now, now), turn.ran_nothing()), (stopped(Stop::Ended(4)), false));
        turn.enter(true, now);
        turn.mark(Mark::End(None), now);
        turn.mark(Mark::Prompt, now);
        assert_eq!((verdict(&turn, now, now), turn.ran_nothing()), (stopped(Stop::Idle), true));
        turn.enter(false, now);
        turn.mark(Mark::End(None), now);
        turn.mark(Mark::Prompt, now);
        assert!(!turn.ran_nothing(), "there was nothing in it");
    }

    #[test]
    fn a_command_begun_by_another_key_than_enter_counts_too() {
        let (mut turn, now) = at_prompt();
        turn.mark(Mark::Output, now);
        assert_eq!((verdict(&turn, now, now), turn.number), (Verdict::Later(None), 1));
        turn.mark(Mark::End(None), now);
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Idle));
    }
}
