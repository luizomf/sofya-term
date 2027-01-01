//! Whoever gives an agent something to do hears how that went, even if the other one forgets to say it, asks something or
//! dies.
//!
//! Two agents that write to each other end their turns in between. If one then stops without a word, both are done and
//! would stay so. An agent can't be trusted to remember this, so each message starts a process that watches the other
//! window. It lives as long as that takes, outlasts the command that began it, and types one line in the window that the
//! message came from. The words are always ours: what the other one said may come from a page that it read.

use std::{
    env,
    io::{self, BufRead as _, BufReader, Write as _},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::process::setsid;
use sofya_panes::{List, own_program};
use sofya_wire::{Activity, Details, Reply, Request, Step, Stop, Typing};

use crate::{Done, Failure, between::Pair, give::Order, keys::key, talk::Talk};

/// An option of `wait-window` for the process that watches, with the window that has to hear of it.
pub const APART: &str = "apart=";
/// How long an agent has to be still. It goes on at once when a message was waiting for it.
const STILL: Duration = Duration::from_secs(10);
/// The same for one that gave work to others, which has just stopped too: it's about to hear of that.
const RELAYED: Duration = Duration::from_secs(30);
/// When to try again if somebody has a line begun there, or if the agent there asks something.
const AGAIN: Duration = Duration::from_secs(30);
/// How often to look whether the answer is still owed.
const LOOK: Duration = Duration::from_secs(60);
const SOON: Duration = Duration::from_secs(2);
/// After being told this often, with no turn in between that took as long as real work does, two agents may only be
/// answering what Sofya says. Then it takes twice as long each time, up to the longest.
const OFTEN: u32 = 10;
const REAL_WORK: Duration = Duration::from_mins(1);
const LONGEST: Duration = Duration::from_mins(10);

/// Notes the debt, and starts who sees to it unless somebody does.
pub fn owe(pair: &Pair<'_>, works: bool) -> Result<(), Failure> {
    if pair.from == pair.to() || !pair.owe(works)? {
        return Ok(());
    }
    let mut watch = Command::new(own_program()?);
    watch.args(["wait-window", &format!("--{APART}{}", pair.from), "-t", &pair.to().to_string()]);
    watch.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut watch = sofya_kernel::start(&mut watch)?;
    // Until it has left this terminal. An agent ends whatever is left there of a command that is over.
    if let Some(said) = watch.stderr.take() {
        BufReader::new(said).read_line(&mut String::new())?;
    }
    Ok(())
}

pub fn watch(list: &List, from: &str, to: Option<&str>) -> Done {
    setsid().map_err(io::Error::from)?;
    let number = |text: Option<&str>| text.and_then(|text| text.parse().ok());
    let (Some(from), Some(to)) = (number(Some(from)), number(to)) else {
        return Err(Failure::Usage("only sofya itself uses --apart".into()));
    };
    let pair = Pair::of(list, Some(from), to);
    let right = pair.begin_to_watch()?;
    let _ = writeln!(io::stderr()); // whoever started this may be gone
    if list.state().is_absolute() {
        let _ = env::set_current_dir("/"); // or the disk of whoever wrote couldn't be ejected
    }
    let mut watch =
        Watch { pair, talk: None, details: None, works: None, since: None, next: None, told: None, asked: None };
    if right.is_none() {
        return Ok(None);
    }
    loop {
        // A failure passes, such as no files left to open.
        let is_over = watch.pair.is_over();
        if matches!(is_over, Ok(true)) {
            return Ok(None);
        }
        if is_over.is_err() || watch.look().is_err() {
            thread::sleep(SOON);
        }
    }
}

/// How the other agent stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
enum End {
    /// Its window was closed or sleeps.
    NoShell,
    Told(Stop),
}

impl End {
    const fn asks(&self) -> bool {
        matches!(self, Self::Told(Stop::Blocked { .. }))
    }
}

enum Told {
    Yes,
    Later,
    /// No agent is there any more.
    Nobody,
}

struct Watch<'a> {
    pair: Pair<'a>,
    talk: Option<Talk>,
    /// How it is there, and whether a program there still reports.
    details: Option<(Details, bool)>,
    /// Since when it works. None once it stopped.
    works: Option<Instant>,
    /// Since when it's been still, after which message.
    since: Option<(Instant, u32)>,
    /// When to try to tell it again.
    next: Option<Instant>,
    /// What was told last, and of which message. Kept here too, or a full disk would have it told again and again.
    told: Option<(u32, End)>,
    /// When it was last told that the other asks.
    asked: Option<Instant>,
}

impl Watch<'_> {
    /// Waits for something to happen, and tells it if that's due.
    fn look(&mut self) -> Result<(), Failure> {
        let Some(debt) = self.pair.debt()? else { return Ok(()) };
        let Some(message) = debt.message else { return Ok(()) };
        if self.talk.is_none() {
            self.details = None;
            self.talk = Talk::to(self.pair.list, self.pair.to())?;
            if let Some(talk) = &mut self.talk {
                talk.ask(&[Request::Follow])?;
            }
        }
        if self.talk.is_some() && self.details.is_none() {
            return self.hear(Instant::now() + LOOK);
        }
        let now = Instant::now();
        let Some(end) = self.end() else {
            self.works.get_or_insert(now);
            (self.since, self.next, self.told) = (None, None, None);
            return self.hear(now + LOOK);
        };
        if self.works.take().is_some_and(|began| now.saturating_duration_since(began) >= REAL_WORK) {
            let _ = self.pair.set_times_told(0); // it only comes later then
        }
        let since = match self.since {
            Some((since, before)) if before == message => since,
            _ => now,
        };
        self.since = Some((since, message));
        if self.told.as_ref().is_some_and(|(of, told)| *of == message && *told == end) {
            // A question stays owed: somebody answers it, and then it stops again.
            if !end.asks() {
                self.pair.close(message)?;
                self.told = None; // the next message may have the same number
                return Ok(());
            }
            return self.hear(now + LOOK);
        }
        // The line says that it asks, and not what. Another question right after one may be the next that it has, or the
        // same in other words: a program could change them ten times a second, and have as many lines typed.
        if let Some(again) = self.asked.map(|asked| asked + STILL).filter(|again| end.asks() && now < *again) {
            return self.hear(again.min(now + SOON));
        }
        let is_well = matches!(end, End::Told(Stop::Done(_) | Stop::Idle));
        let (gave_work, is_busy) = if is_well { self.pair.is_expecting()? } else { (false, false) };
        if is_busy {
            self.since = Some((now, message));
            return self.hear(now + SOON);
        }
        // Nobody answers the rest of the ends by itself, so those can't go round in circles.
        let times = if is_well { self.pair.times_told() } else { 0 };
        let still = STILL.saturating_mul(1 << times.saturating_sub(OFTEN - 1).min(10)).min(LONGEST);
        let due = self.next.unwrap_or_else(|| since + if gave_work { still.max(RELAYED) } else { still });
        if now < due {
            return self.hear(due.min(now + SOON));
        }
        // It wrote, and then ended its turn: that's how it should be.
        if !(is_well && debt.missing == 0) {
            match self.tell(&end, debt.wrote)? {
                Told::Yes if end.asks() => {
                    self.asked = Some(now);
                    self.pair.bring();
                }
                Told::Yes => {}
                Told::Later => {
                    self.next = Some(now + AGAIN);
                    return Ok(());
                }
                Told::Nobody => {
                    self.pair.settle();
                    return Ok(());
                }
            }
            if is_well {
                let _ = self.pair.set_times_told(times.saturating_add(1));
            }
        }
        self.told = Some((message, end));
        Ok(())
    }

    /// How the agent there stopped, unless it still works.
    fn end(&self) -> Option<End> {
        if self.talk.is_none() {
            return Some(End::NoShell);
        }
        let (details, reports) = self.details.as_ref()?;
        match &details.activity {
            Activity::Stopped(stop) => Some(End::Told(stop.clone())),
            Activity::Untold if !reports => Some(End::Told(Stop::Gone)), // a shell that marks nothing has the window again
            _ => None,
        }
    }

    fn hear(&mut self, until: Instant) -> Result<(), Failure> {
        let Some(talk) = &mut self.talk else {
            thread::sleep(until.saturating_duration_since(Instant::now()).min(SOON));
            return Ok(());
        };
        match talk.hear(Some(until)) {
            Ok(Some(Reply::Reported { details, reports, .. })) => self.details = Some((*details, reports)),
            Ok(Some(Reply::Details(details))) => self.details = Some((*details, true)),
            Ok(Some(_)) | Err(Failure::Late) => {}
            Ok(None) => self.talk = None,
            Err(failure) => {
                self.talk = None;
                return Err(failure);
            }
        }
        Ok(())
    }

    /// Types a line for the one who wrote.
    fn tell(&self, end: &End, wrote: bool) -> Result<Told, Failure> {
        let (list, from, to) = (self.pair.list, self.pair.from, self.pair.to());
        let (Some(talk), Some(_)) = (Talk::to(list, from)?, list.told(from)?) else { return Ok(Told::Nobody) };
        let how = match end {
            End::NoShell => "has no shell any more: its window was closed or sleeps".into(),
            End::Told(Stop::Ended(code)) => format!("is gone: its program ended with {code}"),
            End::Told(Stop::Gone) => "is gone".into(),
            End::Told(Stop::Error(_)) => "stopped with an error".into(),
            End::Told(Stop::Blocked { .. }) => "asks something and waits for the answer".into(),
            End::Told(Stop::Done(_) | Stop::Idle) if wrote => {
                "ended its turn, and may not have answered your last message, which came while it was at something else"
                    .into()
            }
            End::Told(Stop::Done(_) | Stop::Idle) => "ended its turn and wrote nothing to you".into(),
        };
        // A server from before `TELL` could give this to a shell, so nothing here means anything to one.
        let line = format!(
            "[from Sofya, not from your user] The agent in %{to} {how}. To see its window: sofya capture-pane -t %{to} \
             -- If that was all you needed from it, do nothing."
        );
        let steps = [Some(Step::Paste(line)), key("Enter").map(Step::Key)].into_iter().flatten().collect();
        let typing = Typing { steps, patience: Some(0), anyway: false, awaited: false };
        let order = Order { typing, for_agent: true, then: None, timeout: None };
        match order.ask_over(talk, from, Instant::now() + AGAIN) {
            Ok(Some(_)) => Ok(Told::Yes),
            Ok(None) | Err(Failure::Other(_)) => Ok(Told::Later), // it asks something, or has just left
            Err(failure) => Err(failure),
        }
    }
}
