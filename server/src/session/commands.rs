//! Requests of the commands: to type, to wait, to read the screen, and to follow what goes on.

use std::{
    fs::File,
    io, mem,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use libghostty_vt::{mode::Mode, screen::Screen};
use rustix::{
    fs::OFlags,
    io::{Errno, ioctl_fionread},
    process::{Pid, getpgid},
    termios::{LocalModes, QueueSelector, tcflush, tcgetattr, tcgetpgrp},
};
use sofya_panes::{
    agents::{Agent, Input, Says, Titled},
    shells::{self, Front},
};
use sofya_wire::{
    COMING, Capture, Details, Doing, How, Key, Link, Part, Past, QUIET, Reply, Step, Stop, Typing, Until,
};

use super::{Effects, Giver, Line, Session, Told};
use crate::{
    Outcome,
    client::{Client, Errand, Reader},
    direct::Direct,
    draft::{self, Draft, Shown},
    erases::Erase,
    hands::Hands,
    history::bash_changes,
    keys::{encode, gives},
    outgoing::Given,
    turn::{Mark, Record, Report, Runs, Verdict},
    words::{self, Printed},
};

/// How long a program may take to read what was typed. After this the Enter goes anyway, since it may never read.
const READING: Duration = Duration::from_secs(1);
/// How often to look after that.
const SELDOM: Duration = Duration::from_millis(100);
/// An agent that reads nothing for this long hangs. What waits for it would go to the shell once somebody ends it.
const LONGEST_READING: Duration = Duration::from_secs(10);
/// Control U, which empties the line in a shell.
const ERASE: &[u8] = b"\x15";
/// After this long without output, a program has shown all that it read. One that never stops printing gets `SHOWING`.
/// Gemini CLI takes an Enter for one more line of a paste until 40 ms after it, and then until it has drawn again, which
/// takes longer right after its start or on a busy machine. With 60 ms, two in three first texts stayed in its box there.
const SHOWN: Duration = Duration::from_millis(100);
const SHOWING: Duration = Duration::from_millis(150);
const LOOK: Duration = Duration::from_millis(4);
/// Between two searches for a text in what was printed, and between two `Details`.
const PACE: Duration = Duration::from_millis(100);
/// After this long without output, a program that says nothing of how it is counts as quiet. While they work, agents draw
/// something at least once a second, also if the model or a tool is silent.
const STILL: Duration = Duration::from_secs(5);
/// How long after the last key a program may take to show it. Somebody who stops to think with nothing written has the
/// same time.
const SETTLED: Duration = Duration::from_secs(1);
/// A shell at its prompt reads what is typed once it can tell pastes apart. Some never can, and get this long.
const PROMPT: Duration = Duration::from_millis(500);
/// The longest that hooks may take before a prompt.
const LONGEST_PROMPT: Duration = Duration::from_secs(10);

// Each message says what to do instead, since its reader may know nothing else.
const SILENT: &str = "the program there doesn't say when it's done: --text waits for something that it prints, and \
                      type --no-wait only types";
const UNHEARD: &str = "the program there got it, and said nothing of it: it may have been a command of its own, and \
                       capture-pane shows what it did";
const BASH: &str = "that bash doesn't say when a command is done, until its ~/.bashrc has the two lines that \
                    sofya type --help shows. Until then --text waits for something that it prints, type --no-wait only types, and capture-pane -S - has all \
                    that was printed";
const UNMARKED: &str =
    "nothing there marks where a command's output begins: capture-pane -S - has all that the window printed";
const ONLY: &str = "this window runs one command, and all there is comes from it: capture-pane -S - has it";
const OVER: &str = "its command ended, and an Enter there runs it again: send-keys Enter does that, and new-window \
                    opens another";
const ASKS: &str = "the program there asks something, and an Enter would answer: look with capture-pane, and answer \
                    with send-keys, or with type --anyway";

const ASKED: &str = "the text is there with no Enter: the program began to ask something before the Enter went, and \
                     it would have answered. Look with capture-pane, and answer with send-keys";

const BUSY: &str = "a command still runs there, and would get this: wait-window waits for it, and --text is for one that reads \
                    what you type, as Python does";
const READS: &str = "the program there reads what you type and doesn't say when it's done. If this is for it, type it with \
                     --enter --no-wait: wait-window then ends with quiet once it prints nothing for a while. Or use --text \
                     with something that it will print";
const OPEN: &str = "the shell there waits for the rest of a line, as after a quote that nothing closes: send-keys C-c \
                    lets go of it, and type --anyway goes on with it";
const NOTHING_RAN: &str = "the shell doesn't say that it ran anything for that: capture-pane shows what became of it, \
                           and if the line is still there send-keys C-c lets go of it";
const HISTORY: &str = "bash there would take a ! or a ^ of that for something of its history, and run another line or \
                       none: put it between single quotes, or type set +H there first. type --anyway types it as it is";
const TOO_LATE: &str = "the program there ended before all of it was typed";
const DEAF: &str = "the agent there doesn't read what's typed, not in 10 seconds or not before somebody else typed there. It \
                    never got all of the message";
const LEFT: &str = "the agent that was there has left, and a shell would run this. If it's a command and not a message, \
                    type --shell types it there";
/// The agent may well be there. What began the group in front is all that is looked at.
const UNSURE: &str = "what said that it's an agent there is still in front, and it is a shell that reads its commands \
                      there, or can't be told from one: it would run this. So it is when the agent is behind a pipe, \
                      between parentheses, or under a shell that gives its commands no group of their own. If it's a \
                      command and not a message, type --shell types it there";
/// A line that waits in the terminal is for whoever reads next, and the shell of an agent that ended would run it.
const AT_WORK: &str = "the agent there reads whole lines and is at work, so this would wait in the terminal, where its \
                       shell would run it if the agent ended first: wait-window waits until it rests";
const LINES: &str = "the agent there reads whole lines, and this has more than one. The second would wait in the \
                     terminal, where its shell would run it if the agent ended first: write it one line at a time";
const NO_ENTER: &str = "the agent there reads whole lines, and this has no Enter. It would wait in the terminal and \
                        begin the next line that anybody types there, also for its shell: send it with --enter";

/// At the beginning of a line, this has zsh take each `!` of it as it is, and disappears by itself (`zshexpn`, History
/// Expansion).
const UNCHANGED: &str = "!\"";

/// What a program that draws what's typed by itself showed when it got its last Enter.
#[derive(Debug)]
pub(super) struct Drawn {
    before: words::Before,
    /// The first turn that such a program got. Whoever waits for one before that waits for a command of the shell.
    since: u64,
}

enum Progress {
    Done(Reply),
    /// Look again after this time, or when something happens.
    Going(Errand, Option<Duration>),
}

pub(super) fn since_1970(time: SystemTime) -> u64 {
    let time = time.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    u64::try_from(time).unwrap_or(u64::MAX)
}

impl Session<'_> {
    pub(super) fn hear(&mut self, now: Instant) -> Outcome<()> {
        for told in mem::take(&mut self.terminal.effect_handler_mut::<Effects>()?.told) {
            match told {
                Told::Mark(mark) => {
                    match mark {
                        Mark::Output => self.fit.run(now),
                        Mark::End(_) => self.fit.end(now),
                        Mark::Prompt | Mark::Rest => self.fit.go_on(now),
                    }
                    self.direct = Direct::default();
                    self.follow_mark(mark, now)?;
                    self.turn.mark(mark, now);
                }
                Told::Report(report, app) => self.take_report(report, &app, now),
                Told::Title(said) => self.hear_title(said, now),
                Told::Clear(id) => self.drop_report(&id, now),
                Told::Expands => self.expands = true,
                Told::Silent => self.turn.expect_nothing(now),
                Told::Begins => self.direct = Direct::default(),
                Told::Asks(token) => self.pass_on(token),
                Told::WayBack(body) => self.hear_way_back(&body),
            }
        }
        Ok(())
    }

    fn take_report(&mut self, report: Report, app: &str, now: Instant) {
        // A report without a name is of the same program.
        if !app.is_empty() {
            let input = Agent::called(app).and_then(|agent| agent.input);
            self.draft.program = self.who_reports().zip(input);
        }
        self.reporter = tcgetpgrp(&self.pty).ok().map(|front| (front, first_program(front)));
        self.direct.report(app);
        self.turn.report(report, now);
        self.hands.follow(&self.turn, now);
    }

    /// Takes what the title of an agent says as its report, for one that says how it is only there.
    ///
    /// Anything that prints can set a title, so it counts only while a process of that agent is the one in front. Once
    /// its title says nothing, as with that turned off in its settings or with a sign that a later version brings, what
    /// it said before is taken back: it's a program that doesn't say how it is, and never one with an old sign.
    fn hear_title(&mut self, said: Option<(&'static Titled, Says)>, now: Instant) {
        let Some((titled, says)) = said else {
            if self.titled.take().is_some_and(|titled| self.is_in_front_as(titled)) {
                self.drop_report("", now);
            }
            return;
        };
        if self.is_in_front_as(titled) {
            let record = match says {
                Says::Rests => Record::Idle,
                Says::Works => Record::Working,
                Says::Asks => Record::Blocked(String::new()),
            };
            self.titled = Some(titled);
            let report = Report { id: String::new(), record, title: String::new(), message: String::new() };
            self.take_report(report, titled.app, now);
        }
    }

    fn is_in_front_as(&self, titled: &Titled) -> bool {
        self.in_front().and_then(sofya_kernel::arguments).is_some_and(|arguments| (titled.is)(&arguments))
    }

    fn drop_report(&mut self, id: &str, now: Instant) {
        self.fit.go_on(now);
        self.turn.clear(id, now);
        self.direct.stands &= !self.turn.reports().is_empty();
    }

    /// Passes on the word of a `sofya` at the end of an ssh. The way there isn't in it: the window reads that from the
    /// ssh in front, since any file may hold such a word.
    ///
    /// Only from an ssh that somebody logged in by, which has the keys and is all that runs in front. An ssh that a
    /// script or an `rsync` started is a part of a job of this machine, and so is one with a command: whatever the
    /// machine at its end prints, their window stays what it is.
    fn pass_on(&mut self, token: String) {
        let has_keys =
            tcgetattr(&self.pty).is_ok_and(|tty| !tty.local_modes.intersects(LocalModes::ICANON | LocalModes::ECHO));
        let ssh = self.in_front().filter(|_| has_keys).and_then(sofya_panes::ssh::login_alone);
        let Some(window) = self.clients.iter_mut().find(|client| client.attached.is_some() && client.speaks(COMING))
        else {
            return;
        };
        window.mention(&Reply::Asks { token, ssh });
    }

    fn follow_mark(&mut self, mark: Mark, now: Instant) -> Outcome<()> {
        match mark {
            Mark::Output => {
                self.before = mem::take(&mut self.output);
                self.place_mark(mark)?;
            }
            Mark::End(code) => {
                self.hands = Hands::default();
                self.talk.end(code);
                self.kept.note_conversation(self.talk.conversation.as_ref());
                self.expands = false;
                self.draft.was_seen = false;
                self.place_mark(mark)?;
                if self.line == Line::Taken {
                    self.line = Line::None;
                }
            }
            Mark::Prompt => self.prompt = now,
            Mark::Rest => {}
        }
        Ok(())
    }

    /// Marks where the output of a command begins and ends. The alternate screen has no such place, unless its text
    /// goes to the shell's screen later.
    pub(super) fn place_mark(&mut self, mark: Mark) -> Outcome<()> {
        match mark {
            Mark::Output => {
                self.given = words::mark(&self.terminal)?;
                self.output = Printed { from: words::mark(&self.terminal)?, to: None };
                self.note_command()?;
            }
            Mark::End(_) => {
                if self.output.from.is_some() && self.output.to.is_none() {
                    self.output.to = words::mark(&self.terminal)?;
                }
            }
            Mark::Prompt | Mark::Rest => {}
        }
        Ok(())
    }

    /// The output of a command begins again where it cleared the screen. A shell that draws its prompt erases too, and
    /// then none runs.
    pub(super) fn follow_erase(&mut self, erase: Erase) -> Outcome<()> {
        let is_output = self.output.from.is_some() && self.output.to.is_none();
        if !is_output || self.terminal.active_screen()? == Screen::Alternate {
            return Ok(());
        }
        if erase == Erase::All || [self.terminal.cursor_x()?, self.terminal.cursor_y()?] == [0, 0] {
            words::begin_again(&self.terminal, &mut self.output.from)?;
            words::begin_again(&self.terminal, &mut self.given)?;
        }
        Ok(())
    }

    /// Writes what the program has room for, up to a piece that waits until the rest was read.
    pub(super) fn write(&mut self) -> Outcome<()> {
        loop {
            self.keep_from_the_shell();
            let given = match self.outgoing.write(&mut self.pty) {
                // A Mac gives this error once the program is gone. How it ended comes next, and is told to whoever was
                // typing.
                Err(error) if error.raw_os_error() == Some(Errno::IO.raw_os_error()) => {
                    self.outgoing.clear();
                    vec![]
                }
                written => written?,
            };
            for given in given {
                self.follow_given(given)?;
            }
            if self.is_deaf() {
                self.hush();
                continue;
            }
            if !self.outgoing.waits() {
                self.waits_since = None;
                return Ok(());
            }
            // The question wasn't there when the text went, and an Enter now would be its answer.
            if self.turn.is_blocked()
                && let Some(whose) = self.outgoing.take_back()
            {
                self.waits_since = None;
                if let Some(client) = self.clients.iter_mut().find(|client| client.id == whose) {
                    client.answer(&Reply::Failed(ASKED.into()));
                }
                continue;
            }
            let now = Instant::now();
            let is_unread = self.is_unread();
            let (since, read) = self.waits_since.get_or_insert((now, now));
            if is_unread {
                *read = now;
            }
            let (since, read) = (*since, *read);
            let waited = now.saturating_duration_since(since);
            let still = now.saturating_duration_since(self.printed.max(read));
            let shown = still >= SHOWN || now.saturating_duration_since(read) >= SHOWING;
            // Lines wait in the terminal for a program that reads those, and one before this may still be there.
            let has_to_wait = is_unread && self.outgoing.waits_for_an_agent().is_some() && !self.gives_lines();
            if waited < READING && !shown || has_to_wait {
                return Ok(());
            }
            self.waits_since = None;
            self.outgoing.go_on();
        }
    }

    fn follow_given(&mut self, given: Given) -> Outcome<()> {
        let now = Instant::now();
        match given {
            Given::Enter { has_text, by_hand } => {
                self.hands.enter(by_hand, &self.turn, now);
                // With what was typed already there, which the program showed before the Enter was sent
                self.drawn = if self.turn.edits() || self.gives_lines() {
                    None
                } else {
                    let since = self.drawn.as_ref().map_or(self.turn.number + 1, |drawn| drawn.since);
                    Some(Drawn { before: words::Before::new(&self.terminal)?, since })
                };
                self.given = words::mark(&self.terminal)?;
                self.turn.enter(has_text, now);
            }
            Given::Choice { stops } => {
                if stops {
                    self.turn.call_off();
                }
                self.turn.choose(now);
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

    /// Whether something was typed that no program has read. A terminal that gives whole lines only counts those.
    pub(super) fn is_unread(&self) -> bool {
        self.unread() > 0
    }

    fn unread(&self) -> u64 {
        self.open_tty().ok().and_then(|tty| ioctl_fionread(&tty).ok()).unwrap_or(0)
    }

    /// Whether an agent that is being told something hasn't read any of it for long.
    fn is_deaf(&mut self) -> bool {
        let unread = if self.outgoing.tells(None) { self.unread() } else { 0 };
        if unread == 0 {
            self.stuck = None;
            return false;
        }
        let now = Instant::now();
        let left = self.outgoing.left_to_tell(); // a full queue may look the same each time, though it reads
        let before = self.stuck.filter(|(unread_then, left_then, _)| (*unread_then, *left_then) == (unread, left));
        let (.., since) = *self.stuck.insert(before.unwrap_or((unread, left, now)));
        now.saturating_duration_since(since) >= LONGEST_READING
    }

    /// The side of the program. Opened each time: the terminal would seem in use after its last program is gone.
    fn open_tty(&self) -> io::Result<File> {
        let flags = i32::try_from((OFlags::NOCTTY | OFlags::NONBLOCK).bits()).unwrap_or(0);
        File::options().read(true).custom_flags(flags).open(&self.tty)
    }

    /// Whether the program gets whole lines, as one with no prompt of its own does.
    fn gives_lines(&self) -> bool {
        tcgetattr(&self.pty).is_ok_and(|tty| tty.local_modes.contains(LocalModes::ICANON))
    }

    pub(super) fn begin_line(&mut self) {
        // Asking the terminal for each letter only pays while something other than the shell reads.
        self.line = if self.turn.edits() || self.gives_lines() { Line::Begun } else { Line::Taken };
    }

    /// Notes something typed by hand, and whether it ends with a `\`.
    pub(super) fn note_hand(&mut self, breaks: bool) -> Outcome<()> {
        if !self.draft.was_seen
            && let Some(input) = self.known_box()
        {
            self.draft.was_seen = draft::look(&self.terminal, &input)? != Shown::Nowhere; // now, since a menu may take its place
        }
        (self.draft.by_hand, self.draft.breaks) = (Some(Instant::now()), breaks);
        Ok(())
    }

    /// Whether this key, pressed by hand, only breaks a line in a program that reads letter by letter: an Enter after a
    /// `\`, or Control J in an agent. In others, such as Python, Control J is an Enter.
    pub(super) fn breaks_line(&mut self, key: &Key, bytes: &[u8]) -> Outcome<bool> {
        let after_backslash = self.draft.breaks;
        self.note_hand(key.text.as_deref() == Some("\\"))?;
        Ok(self.line == Line::Taken
            && gives(key, bytes)
            && (after_backslash || bytes == b"\n" && !self.turn.reports().is_empty()))
    }

    /// The process group in front, unless it's a shell whose command may have ended by now.
    fn who_reports(&self) -> Option<Pid> {
        let front = tcgetpgrp(&self.pty).ok();
        front.filter(|_| self.turn.runs == Runs::Command || front != self.leader)
    }

    /// The input box of the program in front, if it's known.
    fn known_box(&self) -> Option<Input> {
        let (program, input) = self.draft.program?;
        (!self.turn.reports().is_empty() && self.who_reports() == Some(program)).then_some(input)
    }

    /// Whether somebody is in the middle of something there, and how long until the next look, even if nothing happens.
    /// It goes by the keys, but in a program whose input box is known it goes by what that shows.
    fn is_held(&mut self, anyway: bool, now: Instant) -> Outcome<Option<Duration>> {
        let by_keys = (self.line != Line::None).then_some(Duration::MAX);
        let Some(input) = self.known_box() else { return Ok(by_keys) };
        if let Some(typed) = self.draft.by_hand {
            let left = SETTLED.saturating_sub(now.saturating_duration_since(typed));
            if !left.is_zero() {
                return Ok(Some(left));
            }
            if self.is_unread() {
                return Ok(Some(PACE));
            }
        }
        let shown = draft::look(&self.terminal, &input)?;
        self.draft.was_seen |= shown != Shown::Nowhere;
        Ok(match shown {
            Shown::Empty => {
                (self.line, self.has_text) = (Line::None, false);
                None
            }
            // Another command may go on with what a command left there. And a draft can come back without a key: one
            // that was set aside does when another message is sent.
            Shown::Text => {
                (by_keys.is_some() || self.draft.by_hand.is_some() || !self.has_text).then_some(Duration::MAX)
            }
            // `send-keys` is how a menu is answered.
            Shown::Nowhere if self.draft.was_seen && !anyway => Some(Duration::MAX),
            Shown::Nowhere => by_keys,
        })
    }

    /// Whether these are only keys, with an Enter among them.
    fn is_only_an_enter(&mut self, steps: &[Step]) -> Outcome<bool> {
        let mut has_enter = false;
        for step in steps {
            let Step::Key(key) = step else { return Ok(false) };
            let mut bytes = vec![];
            encode(&mut self.encoder, &self.terminal, key.clone(), false, &mut bytes)?;
            has_enter |= gives(key, &bytes);
        }
        Ok(has_enter)
    }

    /// Why these can't be for a program that reads whole lines, if they can't. It takes one line and then works, so a
    /// second one would wait in the terminal, and so would a text with no Enter after it.
    fn is_no_line(&mut self, steps: &[Step]) -> Outcome<Option<&'static str>> {
        let mut has_ended = false;
        for step in steps {
            if has_ended {
                return Ok(Some(LINES));
            }
            match step {
                Step::Paste(text) | Step::Text(text) if text.contains(['\n', '\r']) => return Ok(Some(LINES)),
                Step::Paste(_) | Step::Text(_) => {}
                Step::Key(key) => {
                    let mut bytes = vec![];
                    encode(&mut self.encoder, &self.terminal, key.clone(), false, &mut bytes)?;
                    has_ended = gives(key, &bytes);
                }
            }
        }
        Ok((!has_ended).then_some(NO_ENTER))
    }

    /// Whether an Enter would send what somebody else has begun: a line, or a draft in an input box that is known. In
    /// any other program it may be for a menu, or answer a question.
    fn has_a_line_to_send(&self, now: Instant) -> Outcome<bool> {
        if self.turn.is_blocked() {
            return Ok(false);
        }
        let Some(input) = self.known_box() else { return Ok(self.line == Line::Begun) };
        let is_by_hand = self.line != Line::None;
        // It may not show yet.
        let is_new = |typed: Instant| now.saturating_duration_since(typed) < SETTLED;
        if is_by_hand && self.draft.by_hand.is_some_and(is_new) {
            return Ok(true);
        }
        // Another command may send what a command left there.
        Ok((is_by_hand || !self.has_text) && draft::look(&self.terminal, &input)? == Shown::Text)
    }

    /// Whether this key begins no line: an Escape only has a program stop.
    pub(super) fn begins_nothing(&self, key: &Key) -> bool {
        let is_plain = !(key.shift || key.ctrl || key.alt);
        self.line == Line::None && self.turn.has_program() && is_plain && key.code == "Escape"
    }

    /// Goes on with what the clients asked for, as far as it can now.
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
        if self.clients.iter().any(|client| matches!(client.errand, Some(Errand::Wait(..)))) {
            self.note_ending(now);
        }
        let mut next = self.turn.next_look(now);
        for index in 0..self.clients.len() {
            let Some(client) = self.clients.get_mut(index) else { break };
            let (id, quiets) = (client.id, client.speaks(QUIET));
            let Some(errand) = client.errand.take() else { continue };
            let progress = match errand {
                Errand::Type(typing, reader, since) => self.try_to_type(typing, reader, since, id, now)?,
                Errand::Typing(Reader::Agent) if !self.outgoing.tells(Some(id)) => {
                    Progress::Done(Reply::Failed(if self.has_agent() { DEAF } else { TOO_LATE }.into()))
                }
                Errand::Typing(_) => Progress::Going(errand, None),
                Errand::Wait(until, next) => {
                    let asked = *client.asked.get_or_insert(self.turn.number);
                    let progress = self.look_for(until, next, asked, quiets, now)?;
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

    pub(super) fn wait_for_commands(&self) -> Option<Duration> {
        let back = self.clients.iter().any(|client| client.is_back).then_some(Duration::ZERO);
        let look = self.next_look.map(|next| next.saturating_duration_since(Instant::now()));
        // An agent that hangs may never read it.
        let is_long = self.waits_since.is_some_and(|(since, _)| since.elapsed() >= READING);
        let read = self.outgoing.waits().then_some(if is_long { SELDOM } else { LOOK });
        let read = read.or_else(|| self.outgoing.tells(None).then_some(SELDOM));
        back.into_iter().chain(look).chain(read).min()
    }

    fn try_to_type(
        &mut self,
        typing: Box<Typing>,
        reader: Reader,
        since: Instant,
        id: u64,
        now: Instant,
    ) -> Outcome<Progress> {
        // Another message for an agent has to wait, unless nobody waits for the one before it any more.
        let teller = self.outgoing.waits_for_an_agent();
        if teller.is_some_and(|teller| reader == Reader::Any || !self.clients.iter().any(|client| client.id == teller))
        {
            self.give_up_on_a_deaf_agent();
        }
        if !self.outgoing.is_empty() {
            return Ok(Progress::Going(Errand::Type(typing, reader, since), None));
        }
        self.miss_the_agent(now);
        if let Some(wait) = self.wait_to_read(now)? {
            return Ok(Progress::Going(Errand::Type(typing, reader, since), Some(wait)));
        }
        if let Some(wait) = self.turn.may_tell(now).filter(|_| typing.awaited && reader == Reader::Any) {
            return Ok(Progress::Going(Errand::Type(typing, reader, since), Some(wait)));
        }
        // By what it says of itself. Whether a stop answers the last Enter is another matter, and may never be said.
        let for_lines = reader == Reader::Agent && self.gives_lines();
        let no_line = if for_lines { self.is_no_line(&typing.steps)? } else { None };
        let trouble = match () {
            () if reader == Reader::Agent && !self.has_agent() => Some(self.why_no_agent().to_owned()),
            () if !typing.anyway && self.turn.is_open() => Some(OPEN.to_owned()),
            () if !typing.anyway && self.turn.is_over() => Some(OVER.into()),
            () if !typing.anyway && self.turn.is_blocked() => Some(ASKS.into()),
            // As far as the agent says how it is, nothing for it waits in the terminal for a shell to read after it.
            () if let Some(why) = no_line => Some(why.into()),
            () if for_lines && self.turn.reports().iter().any(|part| part.record == Record::Working) => {
                Some(AT_WORK.into())
            }
            () if typing.awaited && self.reads_untold()? => Some(READS.into()),
            () if typing.awaited && self.turn.is_running() => Some(BUSY.into()),
            () if typing.awaited && !self.turn.will_tell() => Some(self.why_silent(SILENT).to_owned()),
            () => None,
        };
        if let Some(trouble) = trouble {
            return Ok(Progress::Done(Reply::Failed(format!("nothing was typed: {trouble}"))));
        }
        // Unlike zsh, bash has no way to be told in the line itself to leave a `!` alone. If it finds nothing for one, it
        // marks nothing, and a wait would never end.
        let is_bash = self.turn.runs == Runs::MarkedBash;
        let changes = |step: &Step| matches!(step, Step::Paste(text) | Step::Text(text) if bash_changes(text));
        if is_bash && self.expands && !typing.anyway && self.is_first(now) && typing.steps.iter().any(changes) {
            return Ok(Progress::Done(Reply::Failed(format!("nothing was typed: {HISTORY}"))));
        }
        if typing.patience.is_none() && self.is_only_an_enter(&typing.steps)? && self.has_a_line_to_send(now)? {
            return Ok(Progress::Done(Reply::Held));
        }
        let wait = if typing.patience.is_some() { self.is_held(typing.anyway, now)? } else { None };
        if let (Some(patience), Some(wait)) = (typing.patience, wait) {
            let left = Duration::from_millis(patience).saturating_sub(now.saturating_duration_since(since));
            return Ok(if left.is_zero() {
                Progress::Done(Reply::Held)
            } else {
                Progress::Going(Errand::Type(typing, reader, since), Some(left.min(wait)))
            });
        }
        if typing.patience.is_some() {
            self.draft.by_hand = None; // nobody had a line there, and what comes now is a command's
        }
        let who = Giver::Command;
        self.withdraw_offer();
        // Only where the shell reads it: text typed ahead may be for the program that runs. A `!` typed by hand is left
        // alone, since its user sees the line and may want zsh to expand it.
        let expands = self.expands && !is_bash && self.is_first(now);
        self.outgoing.told_by = (reader == Reader::Agent).then_some(id);
        self.outgoing.heeds_questions = !typing.anyway;
        let typed = self.type_all(typing.steps, expands, who);
        self.outgoing.then(Given::All(id));
        (self.outgoing.told_by, self.outgoing.heeds_questions) = (None, false);
        typed?;
        Ok(Progress::Going(Errand::Typing(reader), None))
    }

    /// Whether a program in front waits for what's typed, and won't say when it's done with it. Shells, Python and others
    /// ask for pastes to be marked only while they wait for a line, and so does a shell at the other end of an ssh. An
    /// agent asks for that all the time, and so do tmux and editors.
    fn reads_untold(&self) -> Outcome<bool> {
        let is_program = self.who_reports().is_some() && !self.turn.is_over();
        Ok(is_program && !self.turn.will_tell() && !self.gives_lines() && self.terminal.mode(Mode::BRACKETED_PASTE)?)
    }

    /// How long until it's fair to say that the program which got the last Enter is quiet, if nothing new comes. None if
    /// there's no such program, or what the wait is for went to a shell.
    fn until_quiet(&self, asked: u64, now: Instant) -> Outcome<Option<Duration>> {
        if self.drawn.as_ref().is_none_or(|drawn| asked < drawn.since) || !self.reads_untold()? {
            return Ok(None);
        }
        let has_moved = self.printed > self.turn.entered;
        let still = if has_moved { now.saturating_duration_since(self.printed) } else { Duration::ZERO };
        Ok(Some(STILL.saturating_sub(still)))
    }

    fn type_all(&mut self, steps: Vec<Step>, mut expands: bool, who: Giver) -> Outcome<()> {
        let mut wrote = false;
        for step in steps {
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
        if wrote && self.outgoing.told_by.is_some() {
            self.outgoing.wait(); // it isn't told before the agent has read it, and until then a shell may get it
        }
        Ok(())
    }

    /// Whether an agent reads what is typed now. One that was killed took nothing back, and only some shells say that
    /// a command ended. So this also looks who has the keyboard: the first shell, or one inside it, which only its name
    /// tells from a tool that the agent runs. An agent may be a script of a shell too, or have taken the place of the
    /// first one with `exec`, and then it's still what it was when it reported. A shell that is known by its name
    /// and reads its commands there is never one, whatever was printed while it was in front: a file, a job in its
    /// background or the other end of an `ssh` can say what an agent says.
    fn has_agent(&self) -> bool {
        !self.turn.reports().is_empty() && !tcgetpgrp(&self.pty).is_ok_and(|front| self.is_shell_again(front))
    }

    /// Why nothing is typed for an agent there: it's gone, or nobody can be sure that a shell doesn't read in its place.
    fn why_no_agent(&self) -> &'static str {
        let front = tcgetpgrp(&self.pty).ok().filter(|front| !sofya_kernel::all_ended(number(*front)));
        let has_reported = |front| self.reporter.as_ref().is_some_and(|(group, _)| *group == front);
        if !self.turn.reports().is_empty() && front.is_some_and(has_reported) { UNSURE } else { LEFT }
    }

    /// Whether the agent that reported has just ended, and whoever started it is about to say how. What it said of itself
    /// before that is no answer any more. By then somebody else may be in front: a shell with more to do before its next
    /// prompt, or what it runs for that.
    fn is_ending(&self) -> bool {
        let has_ended = |group| sofya_kernel::all_ended(number(group));
        let is_to_be_said = self.turn.marks() || self.turn.runs == Runs::Command;
        is_to_be_said
            && !self.turn.reports().is_empty()
            && (tcgetpgrp(&self.pty).is_ok_and(has_ended)
                || self.reporter.as_ref().is_some_and(|(group, _)| has_ended(*group)))
    }

    /// A shell that hangs, or one that took the place of the first and marks nothing, never says how the agent ended. So
    /// that is waited for only once for each agent, however many ask.
    fn note_ending(&mut self, now: Instant) {
        let agent = self.reporter.as_ref().map(|(group, _)| *group);
        let noted = self.turn.ending.filter(|(whose, _)| *whose == agent && !self.turn.reports().is_empty());
        let is_given_up = noted.is_some_and(|(_, since)| now >= since + LONGEST_PROMPT);
        self.turn.ending = (is_given_up || self.is_ending()).then(|| noted.unwrap_or((agent, now)));
    }

    fn is_shell_again(&self, front: Pid) -> bool {
        let is_first = self.turn.runs != Runs::Command && Some(front) == self.leader;
        let reporter = self.reporter.as_ref().filter(|(group, _)| *group == front);
        if is_first && reporter.is_none() || sofya_kernel::all_ended(number(front)) {
            return true;
        }
        let (kind, program) = kind(front);
        match kind {
            Front::Program => false,
            // It's still what it was when it reported.
            Front::Script => is_first || reporter.is_none_or(|(_, before)| *before != program),
            Front::Shell | Front::Unknown => true,
        }
    }

    /// Notes that no agent is there any more, if so. A shell that marks its commands says it itself, and how it ended.
    /// An agent may start a shell in front too, as for an editor. And whatever a script starts is a copy of its shell
    /// at first.
    pub(super) fn miss_the_agent(&mut self, now: Instant) {
        if self.turn.reports().is_empty() {
            return;
        }
        let front = tcgetpgrp(&self.pty).ok().filter(|front| !sofya_kernel::all_ended(number(*front)));
        let has_reported = |front| self.reporter.as_ref().is_some_and(|(group, _)| *group == front);
        let parent = |front| Pid::from_raw(sofya_kernel::parent(number(front))?.try_into().ok()?);
        let is_of_agent = |front| parent(front).and_then(|parent| getpgid(Some(parent)).ok()).is_some_and(has_reported);
        if front.is_some_and(|front| !has_reported(front) && !is_of_agent(front) && self.is_shell_again(front)) {
            self.turn.leave(now);
        }
    }

    /// Drops what an agent was being told if it has ended: the part that it hasn't read, and the rest, the Enter above
    /// all. The shell is next to read.
    fn keep_from_the_shell(&mut self) {
        if self.outgoing.tells(None) && !self.has_agent() {
            self.hush();
        }
    }

    /// Whoever types next would wait for as long as an agent that hangs doesn't read what it was told. Its Enter never
    /// goes before that, or the shell would have both once somebody ends the agent.
    pub(super) fn give_up_on_a_deaf_agent(&mut self) {
        let is_late = self.waits_since.is_some_and(|(since, _)| since.elapsed() >= READING);
        if is_late && self.outgoing.waits_for_an_agent().is_some() {
            self.hush();
        }
    }

    fn hush(&mut self) {
        self.outgoing.hush();
        self.waits_since = None;
        if self.is_unread()
            && let Ok(tty) = self.open_tty()
        {
            let _ = tcflush(&tty, QueueSelector::IFlush);
        }
        // A shell reads all that waits as soon as it's in front, faster than anybody can take it away. In a list, as in
        // `agent; other`, the next program may get this key instead.
        let front = tcgetpgrp(&self.pty).ok().filter(|front| !sofya_kernel::all_ended(number(*front)));
        if front.is_some() && !self.has_agent() {
            self.outgoing.push(ERASE);
        }
        self.next_look = Some(Instant::now()); // whoever told it has to hear of this
    }

    /// Whether what is typed now begins a line that the shell reads.
    fn is_first(&self, now: Instant) -> bool {
        self.line == Line::None && !self.has_text && self.turn.waits_by_marks(now) == Some(true)
    }

    /// How long until the program in front will read what is typed, if it doesn't now. A shell that starts, or is between
    /// a command and its prompt, would misread it.
    fn wait_to_read(&mut self, now: Instant) -> Outcome<Option<Duration>> {
        // A frame is half drawn.
        if self.known_box().is_some()
            && self.held_since.is_some_and(|since| now.saturating_duration_since(since) < SHOWING)
        {
            return Ok(Some(LOOK));
        }
        if self.turn.is_starting() {
            return Ok(Some(self.turn.next_look(now).unwrap_or(PROMPT)));
        }
        if self.turn.is_between() {
            // It may also want the rest of a line.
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

    /// `next` is when to look for the text again: a long output isn't searched once for each of its lines.
    /// `quiets` tells whether the client knows `How::Quiet`.
    fn look_for(&self, until: Until, next: Instant, asked: u64, quiets: bool, now: Instant) -> Outcome<Progress> {
        let (turn, mixed) = (self.turn.number, self.turn.number != asked);
        let done = |how| Ok(Progress::Done(Reply::Waited { turn, how, mixed }));
        let mut verdict = self.turn.verdict(self.printed, now);
        let is_ending = self.turn.ending.is_some_and(|(_, since)| now < since + LONGEST_PROMPT);
        if matches!(verdict, Verdict::Stopped(_)) && is_ending {
            verdict = Verdict::Later(Some(PACE));
        }
        if verdict == Verdict::Open {
            return Ok(Progress::Done(Reply::Failed(OPEN.into())));
        }
        match until {
            Until::Text(ref text) => {
                let is_due = next <= now || matches!(verdict, Verdict::Stopped(_));
                let drawn = self.drawn.as_ref().filter(|_| is_due);
                let has = match drawn.map(|drawn| drawn.before.has_more(&self.terminal, text)).transpose()?.flatten() {
                    Some(has) => has,
                    None => is_due && words::has(&self.terminal, text, self.given.as_ref())?,
                };
                if has {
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
            Until::Stop => match (verdict, if quiets { self.until_quiet(asked, now)? } else { None }) {
                (Verdict::Later(_) | Verdict::Untold, Some(Duration::ZERO)) => done(How::Quiet),
                (Verdict::Stopped(_), _) if !mixed && self.turn.ran_nothing() => {
                    Ok(Progress::Done(Reply::Failed(NOTHING_RAN.into())))
                }
                (Verdict::Stopped(stop), _) => done(How::Stopped(stop)),
                (Verdict::Later(left), quiet) => {
                    Ok(Progress::Going(Errand::Wait(until, next), left.into_iter().chain(quiet).min()))
                }
                (Verdict::Open, _) => Ok(Progress::Going(Errand::Wait(until, next), None)),
                (Verdict::Untold, quiet @ Some(_)) => Ok(Progress::Going(Errand::Wait(until, next), quiet)),
                (Verdict::Untold, None) => {
                    let why = if self.turn.reports().is_empty() { self.why_silent(SILENT) } else { UNHEARD };
                    Ok(Progress::Done(Reply::Failed(why.into())))
                }
            },
        }
    }

    pub(super) fn give_text(&self, wanted: &Capture, client: &mut Client) -> Outcome<()> {
        if client.tell(&self.capture(wanted, client)?).is_err() {
            // Without an answer, whoever asked would wait forever.
            client.tell(&Reply::Failed("there's more of it than fits in a message, 64 MB".into()))?;
        }
        Ok(())
    }

    fn capture(&self, wanted: &Capture, client: &Client) -> Outcome<Reply> {
        let found = words::capture(&self.terminal, wanted, &self.output)?;
        let is_empty = found.as_ref().is_some_and(|(text, _)| text.is_empty());
        // The command that asks is itself the last one, and means the one before.
        if wanted.part == Part::Output && is_empty && self.output.to.is_none() && self.is_in_front(client) {
            return Ok(match words::capture(&self.terminal, wanted, &self.before)? {
                Some((text, is_cut)) => Reply::Captured { text, is_cut },
                None => Reply::Failed("no command printed anything here before this one".into()),
            });
        }
        // To this shell, everything that was done in an ssh or in a shell inside is the output of one command, which
        // nobody means.
        let is_going = found.is_some() && self.output.to.is_none();
        if wanted.part == Part::Output && client.attached.is_some() && is_going && !self.gives_lines() {
            return Ok(Reply::Failed("what runs there doesn't mark where an output begins".into()));
        }
        Ok(match found {
            Some((text, is_cut)) => Reply::Captured { text, is_cut },
            None if self.terminal.active_screen()? == Screen::Alternate && wanted.part == Part::Output => {
                Reply::Failed("a program has the whole screen, and not a command's output".into())
            }
            None if self.turn.runs == Runs::Command => Reply::Failed(ONLY.into()),
            None => Reply::Failed(self.why_silent(UNMARKED).into()),
        })
    }

    /// Adds what to do about it where the shell is a bash, which only its user can set up to mark its commands.
    fn why_silent(&self, why: &'static str) -> &'static str {
        let program = self.in_front().and_then(sofya_kernel::program);
        let is_bash = self.turn.runs != Runs::Command && program.is_some_and(|program| program.ends_with("bash"));
        if is_bash { BASH } else { why }
    }

    /// An address, or the path of something on this machine. At the end of an ssh there are no paths, since those are of
    /// the other machine.
    pub(super) fn link_at(&mut self, at: [u16; 2]) -> Outcome<Option<Link>> {
        let address = words::link(&self.terminal, at)?;
        let front = self.in_front();
        let (site, file) = match address {
            Some(link) if link.address.starts_with("file:") => (None, Some(link)),
            site => (site, None),
        };
        if site.is_some() || front.and_then(sofya_panes::ssh::login_of).is_some() {
            return Ok(site);
        }
        if let Some(link) = file {
            return Ok(self.looker.vetted(&link)); // `ls --hyperlink` writes these
        }
        // Whoever printed it comes first: a program may have gone to another folder by itself, as an agent does to
        // another worktree, and the same file may be in both.
        let shell = self.leader.and_then(|shell| u32::try_from(shell.as_raw_nonzero().get()).ok());
        let mut folders: Vec<_> = [front, shell].into_iter().flatten().filter_map(sofya_kernel::cwd).collect();
        folders.dedup();
        Ok(self.looker.link(&self.terminal, at, &folders)?)
    }

    fn in_front(&self) -> Option<u32> {
        tcgetpgrp(&self.pty).ok().and_then(|front| u32::try_from(front.as_raw_nonzero().get()).ok())
    }

    fn is_in_front(&self, client: &Client) -> bool {
        let front = self.in_front().map_or_default(sofya_kernel::members);
        sofya_kernel::peer(&client.stream).is_some_and(|peer| front.contains(&peer))
    }

    /// Tells those who follow what goes on, if it changed, at a slower pace than frames.
    pub(super) fn tell_followers(&mut self) {
        if !self.clients.iter().any(|client| client.follows) {
            return;
        }
        let now = Instant::now();
        if now < self.next_details {
            let next = self.next_look.map_or(self.next_details, |next| next.min(self.next_details));
            self.next_look = Some(next);
            return;
        }
        self.next_details = now + PACE;
        let details = Details { at_prompt: self.turn.waits_by_marks(now), activity: self.turn.activity(now) };
        let reports = self.turn.is_told(now);
        let printed = since_1970(self.printed_at);
        let (words, since) = self.turn.doing(now);
        if since != self.so.0 {
            self.so = (since, since_1970(SystemTime::now() - now.saturating_duration_since(since)));
        }
        let doing = Doing { words, since: self.so.1 };
        self.note_shown();
        let past = Past { by_hand: self.hands.theirs, seen: self.shown.is_some_and(|shown| shown >= since) };
        for client in &mut self.clients {
            client.inform_of_touched(self.outgoing.touched);
            client.inform_of_past(past);
            client.inform_of_doing(&doing);
            client.inform_of_details(&details, reports, printed, doing.since);
        }
    }

    /// Drops what is still on its way: the program that it was for has ended.
    pub(super) fn drop_typing(&mut self) {
        self.outgoing.clear();
        (self.line, self.has_text, self.draft) = (Line::None, false, Draft::default());
        for client in &mut self.clients {
            if matches!(client.errand, Some(Errand::Typing(_) | Errand::Type(..))) {
                client.answer(&Reply::Failed(TOO_LATE.into()));
            }
        }
    }

    /// Tells the clients that the shell ended by itself, or that the command went well or was closed. The pane goes
    /// with it.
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

/// The program that a process group began with, if it still runs.
fn first_program(group: Pid) -> Option<PathBuf> {
    sofya_kernel::program(number(group))
}

/// What the program is that a process group began with, and its file. Where nobody can tell, nobody is sure that it
/// isn't a shell: a Mac gives no arguments of a program that is just taking the place of another, as a script does with
/// `exec`, and no system gives those of another user, as after `sudo -s`.
fn kind(group: Pid) -> (Front, Option<PathBuf>) {
    let program = first_program(group);
    let kind = shells::front(program.as_deref(), || sofya_kernel::arguments(number(group)));
    // Or the arguments may be of the program that came after it.
    let is_same = kind == Front::Program || first_program(group) == program;
    (if is_same { kind } else { Front::Unknown }, program)
}

const fn number(group: Pid) -> u32 {
    group.as_raw_nonzero().get().unsigned_abs()
}
