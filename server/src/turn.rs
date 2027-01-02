//! Whether a program is done with the last Enter, by what programs report and never by a guess.
//!
//! Three can tell, and the first that speaks counts: the program in front, by its reports (OSC 7501); the shell, by the
//! marks around each command (OSC 133); and the end of the command that the window was opened with. If none does, the
//! answer is `Untold`, and whoever waits can choose another way.
//!
//! An Enter may cross with the answer to the one before it. So after an Enter that came while something ran, a stop
//! counts only once it has lasted and nothing typed is left unread.

use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use rustix::process::Pid;
use sofya_wire::{Activity, Stop};

/// How long a stop has to last after an Enter that came while something ran. On an idle machine a shell takes
/// milliseconds to begin the next command, and Claude Code 50 ms.
const DOUBT: Duration = Duration::from_secs(1);
/// A program says that it's done, and then shows the last of its output. So the stop counts after this long without
/// output, or after `LONGEST_PAINT` if it never stops drawing.
const PAINT: Duration = Duration::from_millis(200);
const LONGEST_PAINT: Duration = Duration::from_secs(2);
/// If a program says nothing for this long after an answer, its question is still there.
const UNANSWERED: Duration = Duration::from_secs(5);
/// A program that reports says when it takes something new to do. After this long without a word it either did it, as
/// with one of its own commands, or didn't take it, and nobody can tell which.
const UNHEARD: Duration = Duration::from_secs(15);
/// Work shorter than this is no answer. Qwen Code says that it works while it clears its conversation, for up to 110 ms,
/// or 220 on a busy machine, and `OpenCode` when its user rejects what it asked. With a model that answers in 300 ms, a
/// whole turn of `OpenCode` takes some 430.
const ANSWER: Duration = Duration::from_millis(300);
/// For the first word: of a shell that was started to mark its commands, with all that its user has it run at the
/// start, and of any other.
const LONGEST_START: Duration = Duration::from_secs(20);
const START: Duration = Duration::from_secs(3);
/// The most reports of one program. The oldest one goes first.
const REPORTS: usize = 256;
/// The most characters kept of what a program says that it does. No list shows more.
const LONGEST_WORDS: usize = 256;

/// A shell that asks for the rest of a line may still have some of it to read.
const REST: Duration = Duration::from_millis(200);

/// What a program reports of one of the things that it does (OSC 7501).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    /// Empty for the program itself. `build/test` is a part of `build`.
    pub id: String,
    pub record: Record,
    pub title: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Record {
    Idle,
    Working,
    Done,
    /// With what it needs, as in `Stop::Blocked`.
    Blocked(String),
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Prompt,
    /// The prompt for the rest of a line, as after a quote that isn't closed.
    Rest,
    /// A command begins, and its output follows.
    Output,
    /// A command ended, with its code if the shell tells it.
    End(Option<i32>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Runs {
    /// A shell that was started to mark its commands. Whether it does isn't known yet.
    MarkedShell,
    /// The same, for one that prints nothing between its mark and its prompt.
    MarkedBash,
    /// Any other shell, which may mark its commands by itself.
    Shell,
    Command,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Unmarked,
    Prompt,
    /// It got an Enter, and has said nothing yet.
    Given,
    Open,
    Running,
    /// The command ended, and the prompt hasn't come yet.
    Over,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Stopped(Stop),
    /// Not before this time. None if only something new can tell.
    Later(Option<Duration>),
    Untold,
    Open,
}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Turn {
    pub number: u64,
    pub runs: Runs,
    stage: Stage,
    reports: Vec<Report>,
    /// Since when it says that it works, with no question between.
    works: Option<Instant>,
    /// There were reports when the last command ended.
    reported: bool,
    stop: Option<Stop>,
    pub since: Instant,
    /// Since when something works. An Enter that comes while it does, or that answers its question, doesn't change
    /// this.
    began: Instant,
    /// The last question, and since when it's there. Moving in it isn't an answer yet, even with an Enter.
    question: Option<(Stop, Instant)>,
    /// When the last Enter came, or when this began.
    pub entered: Instant,
    hasty: bool,
    /// When there was last something typed that no program had read.
    unread: Instant,
    /// A command typed something that the next Enter sends.
    has_text: bool,
    /// How the program had stopped when the Enter came. None once it has worked since.
    before: Option<Stop>,
    worked: bool,
    /// A key that has a program stop was pressed since this turn began.
    called_off: bool,
    said: Said,
    /// The question that was just answered.
    answered: Option<(Stop, Instant)>,
    /// Until when a first word may come.
    starts: Option<Instant>,
    /// The program that reported has ended and its shell hasn't said how, which somebody waits for since then.
    pub ending: Option<(Option<Pid>, Instant)>,
}

/// What the program said since the last Enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Nothing,
    Something,
    /// Nothing for so long that nobody can tell any more.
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
            works: None,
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
            called_off: false,
            said: Said::Nothing,
            answered: None,
            starts: Some(now + if is_told_to { LONGEST_START } else { START }),
            ending: None,
        }
    }

    /// An Enter went to the program in front, which now has to say how it goes.
    ///
    /// `has_text` tells whether a command typed something before it.
    pub fn enter(&mut self, has_text: bool, now: Instant) {
        self.number += 1;
        let goes_on = self.stage == Stage::Open;
        // The Enter before this one got no word yet, so the program is still known by how it had stopped before that
        // one: it may say as little of this one, as when both went to a menu of its own.
        let is_unheard = self.unheard().is_some();
        // The same of a question: the Enter before this one may have answered nothing, and neither may this one.
        let is_unanswered = self.answered.is_some();
        // A stop in doubt may still be for the Enter before.
        self.hasty = !goes_on && (self.stop.is_none() || self.is_in_doubt(now));
        self.has_text = has_text || goes_on && self.has_text;
        (self.worked, self.said) = (false, Said::Nothing);
        self.called_off &= !is_rest(self.stop.as_ref());
        self.before = self.stop.take().or_else(|| self.before.take().filter(|_| is_unheard || is_unanswered));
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

    /// Whether the last stop may be of what ran when the Enter came, with that one still unread.
    pub fn is_in_doubt(&self, now: Instant) -> bool {
        self.hasty && (self.stop.is_none() || self.stage == Stage::Over || now < self.settles())
    }

    /// When a stop after such an Enter is sure to be its own. A shell reads nothing until its prompt is there, which
    /// may take long.
    fn settles(&self) -> Instant {
        self.since.max(self.unread) + DOUBT
    }

    /// Whether to check for unread input now, and pass it to `see_unread`.
    pub fn wants_to_know(&self, now: Instant) -> bool {
        self.stage == Stage::Open || self.hasty && self.stop.is_some() && self.is_in_doubt(now)
    }

    pub const fn see_unread(&mut self, now: Instant) {
        self.unread = now;
    }

    /// Whether the shell took a line that had text, and ran nothing.
    pub fn ran_nothing(&self) -> bool {
        self.has_text && self.is_the_shells() && self.stop == Some(Stop::Idle)
    }

    /// A letter or Escape was typed. Without an Enter, only a program with a question may act on it. True if it has
    /// one.
    pub fn choose(&mut self, now: Instant) -> bool {
        let asks = self.is_blocked();
        if asks {
            self.enter(false, now);
        }
        asks
    }

    /// Escape or Control C was pressed, so what the program does may end with no answer.
    pub const fn call_off(&mut self) {
        self.called_off = true;
    }

    pub fn mark(&mut self, mark: Mark, now: Instant) {
        match mark {
            // The next line of the same text.
            Mark::Output if self.stage == Stage::Running => {}
            Mark::Output => {
                if self.stage != Stage::Given && !self.is_in_doubt(now) {
                    // Something other than an Enter ran it, such as a key that repeats the last command.
                    self.number += 1;
                    self.hasty = self.stop.is_none();
                }
                self.stage = Stage::Running;
                self.before = None; // that was the shell's
                self.go(now);
                self.began = now; // even if it was typed while another one ran
            }
            Mark::End(code) => {
                // An empty line, or one that was dropped, marks no beginning, and no command typed it.
                self.has_text &= self.stage != Stage::Prompt || self.hasty;
                // At a prompt where nobody gave it anything, bash repeats the last code, or gives the one of its
                // startup files. An end that is said twice, as by marks of the user's besides ours, is still that end.
                let is_first = self.stage == Stage::Unmarked && self.number == 0;
                let is_again = code.is_some_and(|code| self.stop == Some(Stop::Ended(code)));
                let code = code.filter(|_| is_again || self.stage != Stage::Prompt && !is_first);
                self.stage = Stage::Over;
                self.reported = !self.reports.is_empty();
                self.reports.clear(); // that program isn't in front any more
                self.works = None;
                self.question = None;
                self.halt(code.map_or(Stop::Idle, Stop::Ended), now);
            }
            // A shell also draws its prompt again when the size changes, or whenever it likes. So only an `End` answers
            // an Enter there.
            Mark::Prompt if [Stage::Given, Stage::Prompt, Stage::Open].contains(&self.stage) => {}
            Mark::Rest if [Stage::Unmarked, Stage::Open].contains(&self.stage) => {}
            Mark::Rest => {
                self.stage = Stage::Open;
                self.stop = None;
                self.since = now;
            }
            Mark::Prompt => {
                // The first prompt, or one of a shell inside, as in an ssh.
                if self.stage != Stage::Over {
                    self.halt(Stop::Idle, now);
                }
                self.stage = Stage::Prompt;
            }
        }
    }

    pub fn report(&mut self, report: Report, now: Instant) {
        // A program that the shell left in the background may report too.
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

    /// Drops a report and its parts. An empty id drops all.
    pub fn clear(&mut self, id: &str, now: Instant) {
        if self.is_the_shells() || self.reports.is_empty() {
            return;
        }
        let is_part = |other: &str| other.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        self.reports.retain(|report| !id.is_empty() && !is_part(&report.id));
        self.follow_reports(now);
    }

    /// Whether the shell has never marked anything, so that only the kernel knows when a program ended.
    pub fn is_unmarked(&self) -> bool {
        self.stage == Stage::Unmarked
    }

    /// The program that reported isn't there any more, and nobody says how it ended.
    pub fn leave(&mut self, now: Instant) {
        self.reports.clear();
        self.works = None;
        self.question = None;
        self.stop = None;
        self.since = now;
    }

    pub fn end(&mut self, code: i32, now: Instant) {
        self.reports.clear();
        self.works = None;
        self.question = None;
        self.stage = Stage::Unmarked;
        self.hasty = false;
        self.halt(Stop::Ended(code), now);
    }

    pub fn restart(&mut self, now: Instant) {
        *self = Self { number: self.number, ..Self::new(self.runs, now) };
    }

    fn follow_reports(&mut self, now: Instant) {
        self.answered = None;
        let summary = summary(&self.reports);
        let worked = self.works.is_some_and(|since| now >= since + ANSWER);
        self.works = (summary == Some(Record::Working)).then(|| self.works.unwrap_or(now));
        if !matches!(summary, Some(Record::Blocked(_))) {
            self.question = None;
        }
        match summary {
            // It left, or is between two screens.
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
                    // Some never say that they're done.
                    Record::Idle if worked && !self.called_off => Stop::Done(why),
                    Record::Idle | Record::Working => Stop::Idle,
                };
                // A program that was done and later says that it's idle answers nothing with that.
                let rests = is_rest(self.stop.as_ref()) || is_rest(self.before.as_ref()) && !self.worked;
                let is_old = stop == Stop::Idle && rests;
                if !is_old {
                    self.said = Said::Something;
                    self.halt(stop, now);
                }
            }
        }
    }

    fn go(&mut self, now: Instant) {
        let was_sure = !self.is_in_doubt(now);
        self.called_off &= !is_rest(self.stop.as_ref());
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

    /// Notes what only time tells: a question with no word since its answer is still there, and a program silent for
    /// this long won't speak.
    pub fn look_again(&mut self, now: Instant) {
        if let Some((question, _)) = self.answered.take_if(|(_, then)| now >= *then + UNANSWERED) {
            self.halt(question, now);
        }
        if self.unheard().is_some_and(|end| now >= end) {
            self.halt(Stop::Idle, now);
            // No answer crossed with an Enter: it said nothing at all.
            (self.said, self.hasty) = (Said::NothingEver, false);
        }
        self.starts = self.starts.filter(|end| now < *end && self.is_silent());
    }

    /// Until when a program that was at rest may still say that it took the last Enter, if it hasn't. One that got an
    /// Enter while it worked has no stop from before, and says nothing more until it's done.
    fn unheard(&self) -> Option<Instant> {
        let waits = self.stop.is_none() && self.before.is_some() && self.answered.is_none();
        (waits && self.said == Said::Nothing && !self.reports.is_empty()).then(|| self.entered + UNHEARD)
    }

    /// When to call `look_again`, if ever.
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

    /// Whether typed text goes to the line editor of the shell.
    pub const fn edits(&self) -> bool {
        matches!(self.stage, Stage::Prompt | Stage::Open)
    }

    pub const fn marks(&self) -> bool {
        !matches!(self.stage, Stage::Unmarked)
    }

    pub const fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open)
    }

    /// Whether something other than a shell has the terminal, as far as anything tells.
    pub fn has_program(&self) -> bool {
        self.stage == Stage::Running || self.runs == Runs::Command || !self.reports.is_empty()
    }

    /// Whether a command of the shell runs that doesn't report.
    pub fn is_running(&self) -> bool {
        self.stage == Stage::Running && self.reports.is_empty()
    }

    /// Whether the shell waits for a line, for somebody who wants to end it. None when nobody can tell: a shell sends
    /// no mark for an Enter in a list of its own, nor may it for an empty line.
    pub fn waits_by_marks(&self, now: Instant) -> Option<bool> {
        match self.stage {
            Stage::Unmarked => None,
            Stage::Prompt => Some(!self.is_in_doubt(now)),
            Stage::Running | Stage::Open => Some(false),
            Stage::Given | Stage::Over => (now < self.since.max(self.entered) + DOUBT).then_some(false),
        }
    }

    pub const fn is_between(&self) -> bool {
        matches!(self.stage, Stage::Given | Stage::Over)
    }

    /// The shell reported, right before its first prompt, that it won't mark its commands.
    pub fn expect_nothing(&mut self, now: Instant) {
        self.starts = self.starts.map(|_| now + PAINT);
    }

    /// Nothing has reported yet, and something still may.
    pub fn is_starting(&self) -> bool {
        self.starts.is_some() && self.is_silent()
    }

    fn is_silent(&self) -> bool {
        self.stage == Stage::Unmarked && self.reports.is_empty() && self.stop.is_none()
    }

    pub fn is_over(&self) -> bool {
        self.runs == Runs::Command && self.stage == Stage::Unmarked && matches!(self.stop, Some(Stop::Ended(_)))
    }

    pub const fn is_blocked(&self) -> bool {
        matches!(self.stop, Some(Stop::Blocked { .. }))
    }

    /// Whether the program that gets the next Enter would tell when it's done.
    pub const fn will_tell(&self) -> bool {
        self.is_the_shells() || !self.reports.is_empty()
    }

    /// How long until it's fair to say that the program won't tell. None when it is already: a command that has just
    /// begun may be about to end, or to report for the first time.
    pub fn may_tell(&self, now: Instant) -> Option<Duration> {
        let left = START.saturating_sub(now.saturating_duration_since(self.since));
        (self.stage == Stage::Running && !self.will_tell() && !left.is_zero()).then_some(left)
    }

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
            // Until the program says that it was answered: the key may have done nothing.
            None if let Some((question, _)) = &self.answered => Activity::Stopped(question.clone()),
            None if self.will_end() => Activity::Working,
            None => Activity::Untold,
        }
    }

    /// Since when it's as `activity` says, and what a program that works says that it does.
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

    /// Whether it's done, for whoever waits. `printed` is when the last output came.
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
        // The shell didn't read what was typed, since its prompt hasn't come yet.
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

    /// Whether a program reports how it is. It still counts until its end is certain, or it would seem that it took its
    /// report back and something else runs.
    pub fn is_told(&self, now: Instant) -> bool {
        !self.reports.is_empty() || self.reported && self.stop.is_some() && self.is_in_doubt(now)
    }

    pub fn reports(&self) -> &[Report] {
        &self.reports
    }
}

/// Whether it had nothing to do, so that work after it is another turn. After a question the same one goes on.
const fn is_rest(stop: Option<&Stop>) -> bool {
    matches!(stop, Some(Stop::Idle | Stop::Done(_) | Stop::Error(_) | Stop::Ended(_)))
}

/// How the program is, from all its reports: a part that needs somebody comes first, and it isn't done while any part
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

/// What the program says that it does. If it says nothing, the names of its parts that work, since it may only be
/// waiting for them.
fn words(reports: &[Report]) -> String {
    let works = |report: &&Report| report.record == Record::Working;
    let own = reports.iter().filter(works).find(|report| report.id.is_empty() && !report.message.is_empty());
    let all = own.map_or_else(
        || {
            let parts = reports.iter().filter(works).filter(|report| !report.id.is_empty());
            let said = |part: &Report| if part.title.is_empty() { part.message.clone() } else { part.title.clone() };
            // Sorted by name, so that they don't jump as they report.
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

    /// A follower would take it for a new question, and call its user again.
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

    /// A list shows this time, as in `… 40m`, and typing meanwhile must not change it.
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

    /// The verdict when nothing was printed for long and all input was read.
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
        // The prompt takes five seconds to come, and nothing typed is read until then.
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
        turn.enter(true, now); // before the shell says that the first one began
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(0)), now);
        turn.mark(Mark::Prompt, now);
        turn.enter(true, now); // the shell hasn't begun the second one yet
        turn.mark(Mark::Output, now);
        turn.mark(Mark::End(Some(1)), now);
        turn.mark(Mark::Prompt, now);
        assert!(matches!(verdict(&turn, now, now + after(500)), Verdict::Later(Some(_))), "that was the second");
    }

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

    #[test]
    fn a_rest_after_work_is_an_answer_unless_a_key_called_it_off() {
        let rests = |keys: &dyn Fn(&mut Turn, Instant)| {
            let (mut turn, now) = turn(Runs::Command);
            turn.report(report("", Record::Idle), now);
            turn.call_off(); // before the turn, as to close a menu
            turn.enter(true, now);
            turn.report(report("", Record::Working), now);
            keys(&mut turn, now);
            turn.report(report("", Record::Idle), now + ANSWER);
            turn.activity(now + 2 * DOUBT)
        };
        let [idle, done] = [Stop::Idle, Stop::Done(String::new())].map(Activity::Stopped);
        assert_eq!(rests(&|_, _| {}), done);
        assert_eq!(rests(&|turn, now| turn.enter(true, now)), done, "one more thing to do, typed meanwhile");
        assert_eq!(rests(&|turn, _| turn.call_off()), idle);
        let and_goes_on = |turn: &mut Turn, now| {
            turn.call_off();
            turn.enter(true, now);
        };
        assert_eq!(rests(&and_goes_on), idle);
        let asks = |turn: &mut Turn, now| {
            turn.report(report("", Record::Blocked("permission".into())), now);
            turn.enter(false, now);
        };
        assert_eq!(rests(&asks), idle, "it was told no");
        let again = |turn: &mut Turn, now| {
            turn.call_off();
            turn.report(report("", Record::Idle), now);
            turn.enter(true, now);
            turn.report(report("", Record::Working), now);
        };
        assert_eq!(rests(&again), done, "that was the turn before");
    }

    /// As with `/clear` in Qwen Code, and a permission that somebody rejects in `OpenCode`.
    #[test]
    fn a_rest_right_after_work_began_is_no_answer() {
        let (mut turn, now) = turn(Runs::Command);
        let [idle, done] = [Stop::Idle, Stop::Done(String::new())].map(Activity::Stopped);
        turn.report(report("", Record::Idle), now);
        turn.enter(true, now);
        turn.report(report("", Record::Working), now);
        turn.report(report("", Record::Idle), now + after(100));
        assert_eq!(turn.activity(now + after(100)), idle);
        for (rest, wanted) in [(4220, idle), (4400, done)] {
            turn.enter(true, now + after(1000));
            turn.report(report("", Record::Working), now + after(1000));
            turn.report(report("", Record::Blocked("permission".into())), now + after(3000));
            turn.enter(false, now + after(4000));
            turn.report(report("", Record::Working), now + after(4000));
            turn.report(report("", Record::Idle), now + after(rest));
            assert_eq!(turn.activity(now + after(rest)), wanted, "{rest}");
        }
    }

    /// As with `/clear` in Claude Code, after an answer. Until then it only seems to work, since it got an Enter.
    #[test]
    fn a_rest_with_no_work_before_it_is_no_answer() {
        let (mut turn, now) = turn(Runs::Command);
        turn.report(report("", Record::Working), now);
        turn.report(report("", Record::Done), now);
        turn.enter(true, now);
        assert_eq!(turn.activity(now), Activity::Working);
        turn.report(report("", Record::Idle), now);
        turn.look_again(now + UNHEARD);
        assert_eq!(turn.activity(now + UNHEARD), Activity::Stopped(Stop::Idle));
    }

    /// As with a command of the agent's own and then an Enter on its empty line, or an Enter that chooses in a menu
    /// which such a command opened: none begins a turn, and the agent says nothing of any.
    #[test]
    fn more_enters_that_nothing_follows_leave_it_at_rest_as_one_does() {
        let (mut turn, now) = turn(Runs::Command);
        turn.report(report("", Record::Working), now);
        turn.report(report("", Record::Done), now);
        let at = |seconds| now + Duration::from_secs(seconds);
        turn.enter(true, at(10));
        turn.enter(false, at(13));
        assert_eq!(turn.activity(at(13)), Activity::Working, "it may have taken either");
        assert_eq!(verdict(&turn, now, at(13)), Verdict::Later(Some(UNHEARD)), "counted from the last one");
        turn.enter(false, at(20));
        assert_eq!(verdict(&turn, now, at(20)), Verdict::Later(Some(UNHEARD)), "and a third is as the second");
        turn.look_again(at(34));
        assert_eq!(turn.activity(at(34)), Activity::Working, "not yet");
        turn.look_again(at(35));
        assert_eq!(turn.activity(at(35)), Activity::Stopped(Stop::Idle), "it doesn't seem to work for ever");
        assert_eq!(verdict(&turn, now, at(35)), Verdict::Untold, "and nobody waits for what it never began");
        // The next real turn is as any other.
        turn.enter(true, at(40));
        turn.report(report("", Record::Working), at(41));
        turn.report(report("", Record::Done), at(50));
        assert_eq!(verdict(&turn, now, at(53)), stopped(Stop::Done(String::new())));
    }

    /// An Enter in a question may answer nothing, as one that only goes to its next part. The question is still there
    /// after one such Enter, and after two.
    #[test]
    fn more_enters_that_answer_nothing_leave_the_question_there() {
        let (mut turn, now) = turn(Runs::Command);
        let asks = Stop::Blocked { kind: "question".into(), why: String::new() };
        turn.report(report("", Record::Working), now);
        turn.report(report("", Record::Blocked("question".into())), now);
        let at = |seconds| now + Duration::from_secs(seconds);
        turn.enter(false, at(10));
        turn.enter(false, at(12));
        assert_eq!(turn.activity(at(13)), Activity::Stopped(asks.clone()), "the keys may have done nothing");
        turn.look_again(at(16));
        assert_eq!(verdict(&turn, now, at(16)), Verdict::Later(None), "it may still say that it goes on");
        turn.look_again(at(17));
        assert_eq!(turn.activity(at(20)), Activity::Stopped(asks.clone()), "it still asks");
        assert_eq!(verdict(&turn, now, at(20)), stopped(asks));
    }

    /// One of them may have begun a turn that the agent hasn't told of yet. Its end may then be of that one, with the
    /// last Enter still to be read, so it has to last as after any Enter that came while something ran.
    #[test]
    fn an_end_after_more_enters_than_one_has_to_last() {
        let (mut turn, now) = turn(Runs::Command);
        turn.report(report("", Record::Working), now);
        turn.report(report("", Record::Done), now);
        let at = |seconds| now + Duration::from_secs(seconds);
        turn.enter(true, at(10));
        turn.enter(true, at(11));
        turn.report(report("", Record::Working), at(12));
        turn.report(report("", Record::Done), at(20));
        assert!(matches!(verdict(&turn, now, at(20) + after(900)), Verdict::Later(Some(_))), "that was the first");
        turn.report(report("", Record::Working), at(20) + after(950));
        assert_eq!(verdict(&turn, now, at(80)), Verdict::Later(None), "it says that it works, so it will say more");
        turn.report(report("", Record::Done), at(90));
        assert_eq!(verdict(&turn, now, at(93)), stopped(Stop::Done(String::new())));
    }

    /// The answer to the last prompt may still be on its way when the next one is typed.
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

    /// bash gives a code at each prompt, which is that of the last command.
    #[test]
    fn a_prompt_where_nobody_pressed_enter_has_no_code() {
        let (mut turn, now) = turn(Runs::MarkedBash);
        for code in [1, 130] {
            turn.mark(Mark::End(Some(code)), now); // from its startup files, and then from a Control C
            turn.mark(Mark::Prompt, now);
            assert_eq!(verdict(&turn, now, now), stopped(Stop::Idle));
        }
        turn.enter(true, now);
        turn.mark(Mark::End(Some(2)), now); // a syntax error
        assert_eq!(verdict(&turn, now, now), stopped(Stop::Ended(2)));
    }

    /// As with marks of its user's besides ours: each says the same end, one after the other.
    #[test]
    fn an_end_that_is_said_twice_keeps_its_code() {
        for runs in [Runs::MarkedShell, Runs::MarkedBash, Runs::Shell] {
            let (mut turn, mut now) = turn(runs);
            for code in [0, 7] {
                turn.enter(true, now);
                turn.mark(Mark::Output, now);
                for _ in 0..2 {
                    turn.mark(Mark::End(Some(code)), now);
                    turn.mark(Mark::Prompt, now);
                }
                now += 2 * DOUBT;
                assert_eq!(verdict(&turn, now, now), stopped(Stop::Ended(code)), "{runs:?}");
            }
        }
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
