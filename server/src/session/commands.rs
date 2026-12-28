//! What the commands ask for: to type, to wait, to see, and to follow how it goes.

use std::{
    fs::File,
    mem,
    os::unix::fs::OpenOptionsExt,
    time::{Duration, Instant, SystemTime},
};

use libghostty_vt::{mode::Mode, screen::Screen};
use rustix::{
    fs::OFlags,
    io::ioctl_fionread,
    termios::{LocalModes, tcgetattr},
};
use sofya_wire::{Capture, Details, Giver, How, Key, Notice, Part, Reply, Step, Stop, Typing, Until};

use super::{Effects, Line, Session, Told};
use crate::{
    Outcome,
    client::Errand,
    outgoing::Given,
    turn::{Mark, Runs, Verdict},
    words::{self, Printed},
};

/// How long a program may take to read what was typed, before the Enter goes anyway: it may not read at all.
const READING: Duration = Duration::from_secs(1);
/// It has read the last of it, and shows it, when it printed nothing for so long. One that never stops printing gets
/// `SHOWING`.
const SHOWN: Duration = Duration::from_millis(20);
const SHOWING: Duration = Duration::from_millis(150);
/// Between looks at whether it did.
const LOOK: Duration = Duration::from_millis(4);
/// Between searches of what was printed, for who waits for a text, and between two `Details`.
const PACE: Duration = Duration::from_millis(100);
/// A shell that shows its prompt reads what's typed once it can tell pastes apart. Some never can.
const PROMPT: Duration = Duration::from_millis(500);
/// All that its user has it do before each prompt.
const LONGEST_PROMPT: Duration = Duration::from_secs(10);

// Each says the way out, for one that reads only this.
const SILENT: &str = "the program there doesn't say when it's done: --text waits for something that it prints, --quiet \
                      for it to print nothing for so long, and type --no-wait only types";
const UNHEARD: &str = "the program there got it, and said nothing of it: it may have been a command of its own, and \
                       capture-pane shows what it did";
const OVER: &str = "its command ended, and an Enter there runs it again: send-keys Enter does that, and new-window \
                    opens another";
const ASKS: &str = "the program there asks something, and an Enter would answer: look with capture-pane, and answer \
                    with send-keys, or with type --anyway";

const BUSY: &str = "a command still runs there, and would get this: wait-window first. If it's one that reads what you \
                    type, as Python does, --text waits for what it prints";
const OPEN: &str = "the shell there waits for the rest of a line, as after a quote that nothing closes: send-keys C-c \
                    lets go of it, and type --anyway goes on with it";
const NOTHING_RAN: &str = "the shell doesn't say that it ran anything for that: capture-pane shows what became of it, \
                           and if the line is still there send-keys C-c lets go of it";
const TOO_LATE: &str = "the program there ended before all of it was typed";

/// At the beginning of a line it has zsh take each `!` of it as it is, and goes away by itself (`zshexpn`, History
/// Expansion).
const UNCHANGED: &str = "!\"";

/// How far what a client asked for is.
enum Progress {
    Done(Reply),
    /// To look at again after this long at most, or only when something happens.
    Going(Errand, Option<Duration>),
}

impl Session<'_> {
    /// What the shell and the program just said of what they do.
    pub(super) fn hear(&mut self, now: Instant) -> Outcome<()> {
        for told in mem::take(&mut self.terminal.effect_handler_mut::<Effects>()?.told) {
            match told {
                Told::Mark(mark) => {
                    self.follow_mark(mark, now)?;
                    self.turn.mark(mark, now);
                }
                Told::Report { app, report } => self.turn.report(&app, report, now),
                Told::Clear(id) => self.turn.clear(&id, now),
                Told::Expands => self.expands = true,
            }
        }
        Ok(())
    }

    fn follow_mark(&mut self, mark: Mark, now: Instant) -> Outcome<()> {
        match mark {
            Mark::Output => {
                self.given = words::mark(&self.terminal)?;
                self.output = Printed { from: words::mark(&self.terminal)?, to: None };
            }
            Mark::End(_) => {
                self.expands = false; // until it says so again
                if self.output.from.is_some() && self.output.to.is_none() {
                    self.output.to = words::mark(&self.terminal)?;
                }
                if self.line == Line::Taken {
                    self.line = Line::None;
                }
            }
            Mark::Prompt => self.prompt = now,
            Mark::Rest => {}
        }
        Ok(())
    }

    /// Writes what the program has room for, up to where something waits until it has read the rest.
    pub(super) fn write(&mut self) -> Outcome<()> {
        loop {
            for given in self.outgoing.write(&mut self.pty)? {
                self.follow_given(given)?;
            }
            if !self.outgoing.waits() {
                self.waits_since = None;
                return Ok(());
            }
            let now = Instant::now();
            let since = *self.waits_since.get_or_insert(now);
            let waited = now.saturating_duration_since(since);
            let still = now.saturating_duration_since(self.printed.max(since));
            let shown = still >= SHOWN || waited >= SHOWING;
            if waited < READING && (!shown || self.is_unread()) {
                return Ok(());
            }
            self.waits_since = None;
            self.outgoing.go_on();
        }
    }

    fn follow_given(&mut self, given: Given) -> Outcome<()> {
        let now = Instant::now();
        match given {
            Given::Enter { who, has_text } => {
                self.given = words::mark(&self.terminal)?;
                self.turn.enter(who, has_text, now);
            }
            Given::Choice(who) => {
                self.turn.choose(who, now);
            }
            Given::All(id) => {
                if let Some(client) = self.clients.iter_mut().find(|client| client.id == id) {
                    client.asked = Some(self.turn.number);
                    client.answer(&Reply::Typed(self.turn.number));
                }
            }
        }
        Ok(())
    }

    /// Whether there's something typed that no program has read. In a terminal that gives them whole lines, only those
    /// count.
    fn is_unread(&self) -> bool {
        let flags = i32::try_from((OFlags::NOCTTY | OFlags::NONBLOCK).bits()).unwrap_or(0);
        // Not kept open: it would seem in use after its last program is gone.
        let tty = File::options().read(true).custom_flags(flags).open(&self.tty);
        tty.is_ok_and(|tty| ioctl_fionread(&tty).is_ok_and(|unread| unread > 0))
    }

    /// Somebody types by hand.
    pub(super) fn begin_line(&mut self) {
        // To ask at each letter is only worth it while the shell isn't the one that reads.
        let cooked = || tcgetattr(&self.pty).is_ok_and(|tty| tty.local_modes.contains(LocalModes::ICANON));
        self.line = if self.turn.edits() || cooked() { Line::Begun } else { Line::Taken };
    }

    /// Whether this key leaves no line begun, if there was none: an Escape has a program stop.
    pub(super) fn begins_nothing(&self, key: &Key) -> bool {
        let is_plain = !(key.shift || key.ctrl || key.alt);
        self.line == Line::None && self.turn.has_program() && is_plain && key.code == "Escape"
    }

    /// Does what the clients asked for, as far as it goes now.
    pub(super) fn attend(&mut self) -> Outcome<()> {
        self.next_look = None;
        let now = Instant::now();
        let is_unknown = self.turn.wants_to_know(now);
        if !is_unknown && !self.clients.iter().any(|client| client.errand.is_some() || client.follows) {
            return Ok(());
        }
        if is_unknown && self.is_unread() {
            self.turn.see_unread(now);
        }
        self.turn.look_again(now);
        let mut next = self.turn.next_look(now);
        for index in 0..self.clients.len() {
            let Some(client) = self.clients.get_mut(index) else { break };
            let id = client.id;
            let Some(errand) = client.errand.take() else { continue };
            let progress = match errand {
                Errand::Type(typing, since) => self.try_to_type(typing, since, id, now)?,
                Errand::Typing => Progress::Going(errand, None),
                Errand::Wait(until, next) => {
                    let asked = *client.asked.get_or_insert(self.turn.number);
                    let progress = self.look_for(until, next, asked, now)?;
                    if let Some(client) = self.clients.get_mut(index).filter(|_| matches!(progress, Progress::Done(_)))
                    {
                        client.asked = None;
                    }
                    progress
                }
            };
            let Some(client) = self.clients.get_mut(index) else { break };
            match progress {
                Progress::Done(reply) => client.answer(&reply),
                Progress::Going(errand, wait) => {
                    client.errand = Some(errand);
                    next = next.into_iter().chain(wait).min();
                }
            }
        }
        self.next_look = next.map(|wait| now + wait);
        Ok(())
    }

    /// How long until one of them may have what it waits for, though nothing happens.
    pub(super) fn wait_for_commands(&self) -> Option<Duration> {
        let back = self.clients.iter().any(|client| client.is_back).then_some(Duration::ZERO);
        let look = self.next_look.map(|next| next.saturating_duration_since(Instant::now()));
        back.into_iter().chain(look).chain(self.outgoing.waits().then_some(LOOK)).min()
    }

    fn try_to_type(&mut self, typing: Box<Typing>, since: Instant, id: u64, now: Instant) -> Outcome<Progress> {
        if !self.outgoing.is_empty() {
            return Ok(Progress::Going(Errand::Type(typing, since), None));
        }
        if let Some(wait) = self.wait_to_read(now)? {
            return Ok(Progress::Going(Errand::Type(typing, since), Some(wait)));
        }
        if let Some(wait) = self.turn.may_tell(now).filter(|_| typing.awaited) {
            return Ok(Progress::Going(Errand::Type(typing, since), Some(wait)));
        }
        let trouble = match () {
            () if !typing.anyway && self.turn.is_open() => Some(OPEN.to_owned()),
            () if !typing.anyway && self.turn.is_over() => Some(OVER.into()),
            () if !typing.anyway && self.turn.is_blocked() => Some(ASKS.into()),
            () if typing.awaited && self.turn.is_running() => Some(BUSY.into()),
            () if typing.awaited && !self.turn.will_tell() => Some(SILENT.to_owned()),
            () => None,
        };
        if let Some(trouble) = trouble {
            return Ok(Progress::Done(Reply::Failed(trouble)));
        }
        if let Some(patience) = typing.patience.filter(|_| self.line != Line::None) {
            let left = Duration::from_millis(patience).saturating_sub(now.saturating_duration_since(since));
            return Ok(if left.is_zero() {
                Progress::Done(Reply::Held)
            } else {
                Progress::Going(Errand::Type(typing, since), Some(left))
            });
        }
        let who = Giver::Command(typing.from);
        // Only where the shell reads it: what's typed ahead may be for the program that runs. Whoever types a `!` by hand
        // may want what zsh makes of it, and has the line before them.
        let is_first = self.line == Line::None && !self.has_text && self.turn.waits_by_marks(now) == Some(true);
        let mut expands = self.expands && is_first;
        let mut wrote = false;
        for step in typing.steps {
            if let Step::Paste(text) | Step::Text(text) = &step {
                self.has_text |= !text.trim().is_empty();
            }
            match step {
                Step::Paste(text) => {
                    if mem::take(&mut expands) && (text.contains('!') || text.starts_with('^')) {
                        self.paste(&format!("{UNCHANGED}{text}"), true, who)?;
                    } else {
                        self.paste(&text, true, who)?;
                    }
                    wrote = true;
                }
                Step::Text(text) => {
                    self.write_text(&text, who)?;
                    wrote = true;
                }
                Step::Key(key) => {
                    if mem::take(&mut wrote) {
                        self.outgoing.wait();
                    }
                    self.press(&key, false, who)?;
                }
            }
        }
        self.outgoing.then(Given::All(id));
        Ok(Progress::Going(Errand::Typing, None))
    }

    /// How long until whoever is in front may read what's typed, if not now: a shell that is starting, or between a
    /// command and its prompt, would take it for something else.
    fn wait_to_read(&mut self, now: Instant) -> Outcome<Option<Duration>> {
        if self.turn.is_starting() {
            return Ok(Some(self.turn.next_look(now).unwrap_or(PROMPT)));
        }
        if self.turn.is_between() {
            // It may also be in the middle of a line that goes on.
            let left = PROMPT.saturating_sub(now.saturating_duration_since(self.turn.since));
            return Ok(Some(left).filter(|left| !left.is_zero()));
        }
        if !self.turn.is_at_prompt() {
            return Ok(None);
        }
        if self.terminal.mode(Mode::BRACKETED_PASTE)? {
            self.pastes = true;
            return Ok(None);
        }
        let longest = if self.pastes || self.turn.runs == Runs::MarkedShell { LONGEST_PROMPT } else { PROMPT };
        let left = longest.saturating_sub(now.saturating_duration_since(self.prompt));
        Ok(Some(left).filter(|left| !left.is_zero()))
    }

    /// `next` is when to look for a text again: a long output isn't read all over for each line of it.
    fn look_for(&self, until: Until, next: Instant, asked: u64, now: Instant) -> Outcome<Progress> {
        let (turn, mixed) = (self.turn.number, self.turn.number != asked);
        let done = |how| Ok(Progress::Done(Reply::Waited { turn, how, mixed }));
        let verdict = self.turn.verdict(self.printed, now);
        if verdict == Verdict::Open && !matches!(until, Until::Quiet(_)) {
            return Ok(Progress::Done(Reply::Failed(OPEN.into())));
        }
        match until {
            Until::Quiet(milliseconds) => {
                let quiet = now.saturating_duration_since(self.printed.max(self.turn.entered));
                let left = Duration::from_millis(milliseconds).saturating_sub(quiet);
                if left.is_zero() {
                    done(How::Quiet)
                } else {
                    Ok(Progress::Going(Errand::Wait(until, now), Some(left)))
                }
            }
            Until::Text(ref text) => {
                let is_due = next <= now || matches!(verdict, Verdict::Stopped(_));
                if is_due && words::has(&self.terminal, text, self.given.as_ref())? {
                    return done(How::Appeared);
                }
                let next = if is_due { now + PACE } else { next };
                let look = (self.printed + PACE > next).then(|| next.saturating_duration_since(now));
                let left = match verdict {
                    Verdict::Stopped(stop) => return done(How::Stopped(stop)),
                    Verdict::Later(left) => left,
                    Verdict::Untold | Verdict::Open => None,
                };
                Ok(Progress::Going(Errand::Wait(until, next), look.into_iter().chain(left).min()))
            }
            Until::Stop => match verdict {
                Verdict::Stopped(_) if !mixed && self.turn.ran_nothing() => {
                    Ok(Progress::Done(Reply::Failed(NOTHING_RAN.into())))
                }
                Verdict::Stopped(stop) => done(How::Stopped(stop)),
                Verdict::Later(left) => Ok(Progress::Going(Errand::Wait(until, next), left)),
                Verdict::Open => Ok(Progress::Going(Errand::Wait(until, next), None)),
                Verdict::Untold => {
                    let why = if self.turn.reports().is_empty() { SILENT } else { UNHEARD };
                    Ok(Progress::Done(Reply::Failed(why.into())))
                }
            },
        }
    }

    pub(super) fn capture(&self, wanted: &Capture) -> Outcome<Reply> {
        Ok(match words::capture(&self.terminal, wanted, &self.output)? {
            Some((text, is_cut)) => Reply::Captured { text, is_cut },
            None if self.terminal.active_screen()? == Screen::Alternate && wanted.part == Part::Output => {
                Reply::Failed("a program has the whole screen, and not a command's output".into())
            }
            None => Reply::Failed("the shell there didn't mark where a command's output begins".into()),
        })
    }

    /// Something to tell whoever looks at this, or could.
    pub(super) fn pass_on(&mut self, text: &str) {
        let notice = Reply::Notice(Notice { title: String::new(), body: text.into() });
        let said = Reply::Said(text.into());
        let shown = self.is_shown();
        for client in &mut self.clients {
            if client.attached.is_some() {
                client.mention(if client.speaks(sofya_wire::COMMANDS) { &said } else { &notice });
            } else if client.watches && !shown {
                client.mention(&notice);
            }
        }
    }

    /// Tells those who follow how it is, if that changed, and not faster than they need.
    pub(super) fn tell_followers(&mut self) -> Outcome<()> {
        if !self.clients.iter().any(|client| client.follows) {
            return Ok(());
        }
        let now = Instant::now();
        if now < self.next_details {
            let next = self.next_look.map_or(self.next_details, |next| next.min(self.next_details));
            self.next_look = Some(next);
            return Ok(());
        }
        self.next_details = now + PACE;
        let since = self.since.filter(|(since, _)| *since == self.turn.since);
        let since = since.unwrap_or_else(|| (self.turn.since, epoch(self.turn.since, now)));
        self.since = Some(since);
        let details = Details {
            size: [self.size.cols, self.size.rows],
            tty: self.tty.clone(),
            alternate: self.terminal.active_screen()? == Screen::Alternate,
            begun: self.line != Line::None,
            at_prompt: self.turn.waits_by_marks(now),
            activity: self.turn.activity(now),
            since: since.1,
            turn: self.turn.number,
            giver: self.turn.giver,
            app: self.turn.app().into(),
            reports: self.turn.reports().into(),
            printed: epoch(self.printed, now),
        };
        self.clients.iter_mut().for_each(|client| client.inform_of_details(&details));
        Ok(())
    }

    /// What was on its way goes nowhere: the program that it was for ended.
    pub(super) fn drop_typing(&mut self) {
        self.outgoing.clear();
        (self.line, self.has_text) = (Line::None, false);
        for client in &mut self.clients {
            if matches!(client.errand, Some(Errand::Typing | Errand::Type(..))) {
                client.answer(&Reply::Failed(TOO_LATE.into()));
            }
        }
    }

    /// The shell ended by itself, or the command did well or its user is done with it, and the window goes with it.
    pub(super) fn say_goodbye(&mut self, is_shell: bool) {
        let code = self.turn.code().unwrap_or(0);
        let stop = if is_shell { Stop::Gone } else { Stop::Ended(code) };
        if !is_shell && let Err(error) = self.kept.list.note_end(self.kept.pane, code) {
            eprintln!("nobody will know how the command ended: {error}");
        }
        let turn = self.turn.number;
        self.drop_typing();
        for client in self.clients.iter_mut().filter(|client| client.errand.is_some()) {
            client.answer(&Reply::Waited { turn, how: How::Stopped(stop.clone()), mixed: false });
        }
    }
}

/// In milliseconds since 1970.
fn epoch(then: Instant, now: Instant) -> u64 {
    let then = SystemTime::now() - now.saturating_duration_since(then);
    let then = then.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    u64::try_from(then.as_millis()).unwrap_or(u64::MAX)
}
