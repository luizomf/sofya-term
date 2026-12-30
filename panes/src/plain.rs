//! Plain sessions: the ones that nobody asked for. A new tab begins one, and shows it as a terminal with nothing
//! around it. A session is plain while it has one window, and neither of them has a name that somebody gave.
//!
//! One that is closed while its shell only waits leaves the list, as a tab of any terminal does. That's the one
//! case in which something leaves it with nobody asking for that by its name, so whatever can't be told for sure
//! keeps it there: at worst its user finds a shell too many.
//!
//! Three things say whether it may, and each is a fact: no app has a tab with it (`may_end`), no window shows it, and
//! its shell waits with nothing of its user's to do (`waits`). A clock only says for how long to look again when one of them
//! is about to change (`close`), and when it runs out the window stays.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io, thread,
    time::{Duration, Instant},
};

use sofya_wire::{COMMANDS, Details, Status};

use crate::{List, Pane, free_session, list::Turn, session};

/// The programs that wait for their user when they run nothing.
pub const SHELLS: [&str; 12] =
    ["bash", "csh", "dash", "elvish", "fish", "ksh", "login", "nu", "pwsh", "sh", "tcsh", "zsh"];

/// How long a server may take to notice that a window left, or to leave.
const PATIENCE: Duration = Duration::from_secs(1);
const MOMENT: Duration = Duration::from_millis(5);

/// Between two looks at a shell: one that goes through many programs has none for an instant.
const PAUSE: Duration = Duration::from_millis(40);

/// Between two looks at an ssh that may be over.
const BETWEEN: Duration = Duration::from_secs(1);

/// How long a shell may take to its first prompt.
const TO_START: Duration = Duration::from_secs(3);

/// Between two looks at one whose tab was closed, while it may end in a moment.
const AGAIN: Duration = Duration::from_millis(50);

/// For how long to look at most: what whoever showed a window may take to leave it, and a server that no window came to
/// see to leave by itself, with every core taken.
const SLOWEST: Duration = Duration::from_secs(10);

impl Pane {
    /// Whether nobody gave a name to its session, nor to itself. In a file from before there was such a thing the
    /// session has one. So it does if a build of then gives it another: that one leaves `automatic` as it was.
    #[must_use]
    pub fn is_unnamed(&self) -> bool {
        self.damage.is_none() && self.name.is_empty() && self.automatic.as_ref() == Some(&self.session)
    }
}

/// Whether this session is plain.
#[must_use]
pub fn is_plain(panes: &[Pane], name: &str) -> bool {
    let mut windows = session(panes, name);
    windows.next().is_some_and(Pane::is_unnamed) && windows.next().is_none()
}

/// Whether this session gives its name to whoever wants one called so. One that a command uses doesn't: what it types
/// next would go to the other.
#[must_use]
pub fn gives_way(panes: &[Pane], name: &str) -> bool {
    is_plain(panes, name) && session(panes, name).all(|pane| !pane.kept)
}

/// What Sofya called a session, if none of its windows says that somebody gave it a name.
pub fn automatic(panes: &[Pane], name: &str) -> Option<String> {
    let mut windows = session(panes, name).map(|pane| &pane.automatic);
    windows.next()?.clone().filter(|first| first == name && windows.all(|other| other.as_ref() == Some(first)))
}

impl List {
    /// Takes back the name that somebody gave to a session: from now on it's called `automatic`, which no other is,
    /// and that's nobody's name.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn unname_session(&self, name: &str, automatic: &str) -> io::Result<Result<(), String>> {
        let named = self.rename_session(name, automatic)?;
        if named.is_ok() {
            self.change(|panes| {
                let its = panes.iter_mut().filter(|pane| pane.session == automatic);
                its.for_each(|pane| pane.automatic = Some(automatic.into()));
            })?;
        }
        Ok(named)
    }

    /// Has a plain session give up this name for one that somebody wants to call so. It keeps one for commands, and
    /// nobody sees the difference: it says neither. See `gives_way`.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn free_name(&self, name: &str) -> io::Result<()> {
        let panes = self.read()?;
        if gives_way(&panes, name) {
            // If somebody was faster it's no more than a name that's taken.
            let _ = self.unname_session(name, &free_session(name, &panes))?;
        }
        Ok(())
    }

    /// Ends the window of a plain session, and takes it off the list, if its shell waits for its user, no app has a tab
    /// with it, and none shows it. False if it's not so, or if nobody can tell: then it's there, awake or not.
    ///
    /// It may take a second, when whoever showed it has just left.
    ///
    /// # Errors
    /// When the list can't be read or changed. It's there then, too.
    pub fn end_plain(&self, number: u32) -> io::Result<bool> {
        self.end_if(number, Self::may_end)
    }

    /// Ends one that `may` go, by what the list says of it, if nobody sees it and its shell has nothing to do.
    fn end_if(&self, number: u32, may: fn(&Self, u32) -> io::Result<bool>) -> io::Result<bool> {
        if !may(self, number)? || !self.is_out_of_sight(number) || !self.is_idle(number) {
            return Ok(false);
        }
        thread::sleep(PAUSE);
        let Some(process) = self.process(number)? else { return Ok(false) };
        self.keep_folder(number, process)?; // if this program ends half way it's asleep, and still in the list
        // Whoever gives it a name now waits, and then finds that it went, or that it's as it was.
        let turn = self.lock()?;
        if !may(self, number)? || self.process(number)? != Some(process) || !self.is_idle(number) {
            return Ok(false);
        }
        self.end(number, process)?;
        self.drop_in_turn(number, &turn, may)
    }

    /// The same for one whose tab its user has just closed, where one that sleeps has nothing to lose either: so do
    /// all those of a tab that nobody has been to since the app opened.
    ///
    /// # Errors
    /// As above.
    pub fn close_plain(&self, number: u32) -> io::Result<bool> {
        if self.knock(number)?.is_some() {
            return self.end_plain(number);
        }
        let turn = self.lock()?;
        self.drop_in_turn(number, &turn, Self::may_end)
    }

    /// Does that for as long as it may come to something: the one way in which the shell of a closed tab ends, on the machine
    /// that has it, whoever closed the tab and wherever. True if it's gone.
    ///
    /// A shell that has only begun is busy until its first prompt, and one that no window came to see has no shell at all: its
    /// server leaves by itself, and then there's nothing to lose, unless one that sleeps isn't to go (`asleep_too`). And
    /// whoever showed one whose shell only waits may take a moment to leave, as may its server to say so. All of that is over as soon as it has a
    /// tab again, in any app, or when whoever asked `gives_up`.
    ///
    /// A shell is new by its age alone, since nobody here knows whether its user typed something: a command of theirs that
    /// ends by then goes with the tab, and on a machine so busy that the first prompt comes later the shell stays.
    ///
    /// # Errors
    /// As above.
    pub fn close(&self, number: u32, asleep_too: bool, gives_up: impl Fn() -> bool) -> io::Result<bool> {
        let late = Instant::now() + SLOWEST;
        let (mut had_shell, mut waits) = (!asleep_too, true);
        while self.may_end(number)? {
            // One that had a shell and sleeps by now was put to sleep by somebody.
            if if had_shell { self.end_plain(number)? } else { self.close_plain(number)? } {
                return Ok(true);
            }
            let waited = waits;
            let server = self.process(number)?;
            had_shell |= server.and_then(sofya_kernel::child).is_some();
            // One whose server is gone by now starts nothing.
            let starts = !had_shell || server.is_some() && self.is_new(number);
            // Only for one whose shell has nothing to do: one that was busy when its tab closed stays, whatever it does later.
            let leaves =
                || (self.is_covered(number).unwrap_or_default() || self.rests(number)) && self.may_be_shown(number);
            waits = Instant::now() < late && !gives_up() && (starts || leaves());
            // What it waited for may be over since the last try.
            if !(waits || waited) {
                break;
            }
            thread::sleep(AGAIN);
        }
        Ok(false)
    }

    /// Whether a window may still show it: its server says so, or doesn't say in time.
    fn may_be_shown(&self, number: u32) -> bool {
        let is_out_of_sight = |status: Option<Status>| status.is_some_and(|status| !status.shown);
        !matches!(self.process(number), Ok(None)) && !self.status_within(number, AGAIN).is_ok_and(is_out_of_sight)
    }

    /// Whether its server has just begun. Until its shell is at its first prompt it runs what its user has it run
    /// then, which nobody can tell from what they typed.
    #[must_use]
    pub fn is_new(&self, number: u32) -> bool {
        let began = fs::metadata(self.place(number).socket).and_then(|socket| socket.modified());
        began.is_ok_and(|began| began.elapsed().is_ok_and(|age| age < TO_START))
    }

    /// Whether `end_plain` would end this one now, with no tab, as far as anyone can tell without waiting.
    #[must_use]
    pub fn is_idle_plain(&self, number: u32) -> bool {
        self.may_go(number).unwrap_or_default() && self.is_idle(number)
    }

    /// Takes a plain one out of sight, as another machine has its tab now, or back. What it has is a prompt at the end of an ssh,
    /// so from then on it may end though that ssh runs. False if it's no plain one: that stays as it is.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn cover(&self, number: u32, is_covered: bool) -> io::Result<bool> {
        self.change(|panes| {
            let may = !is_covered || {
                let of = panes.iter().find(|pane| pane.number == number);
                of.is_some_and(|pane| !pane.kept && is_plain(panes, &pane.session))
            };
            let pane = panes.iter_mut().find(|pane| pane.number == number).filter(|_| may);
            pane.map(|pane| pane.covered = is_covered).is_some()
        })
    }

    /// Waits until the ssh of one that is covered is over, and ends it: its user went on by another way, and what's left is a
    /// prompt that they never see. It returns when that's not so any more, too.
    ///
    /// # Errors
    /// When the list can't be read or changed.
    pub fn end_after_ssh(&self, number: u32) -> io::Result<()> {
        while self.is_covered(number)? {
            let shell = self.process(number)?.and_then(sofya_kernel::child);
            if shell.is_none_or(|shell| is_shell(shell) && sofya_kernel::foreground(shell) == Some(shell)) {
                // The tab that came by it has it still, and finds it gone: its way back is one step shorter.
                let may: fn(&Self, u32) -> _ = |list, number| Ok(list.may_go(number)? && list.is_covered(number)?);
                return self.end_if(number, may).map(drop);
            }
            thread::sleep(BETWEEN);
        }
        Ok(())
    }

    fn is_covered(&self, number: u32) -> io::Result<bool> {
        Ok(self.read()?.iter().any(|pane| pane.number == number && pane.covered))
    }

    fn is_idle(&self, number: u32) -> bool {
        self.is_covered(number).unwrap_or_default() || self.waits(number)
    }

    /// Whether this one could go, and is in no tab of any app. One that is covered counts as any other: the tab that goes
    /// back to it may be of the app of another machine, and only `end_after_ssh` ends one that a tab has.
    ///
    /// # Errors
    /// When the list can't be read, or what has a tab.
    pub fn may_end(&self, number: u32) -> io::Result<bool> {
        Ok(self.may_go(number)? && !self.has_tab(number)?)
    }

    /// Whether this is all that a plain session has, and a shell that no command uses. One that can't be read may be another window
    /// of it. Nor may one go that `ended` as its Mac was turned off, and is asleep since: its user didn't end it. And a
    /// conversation that somebody didn't go on with yet is something to lose.
    fn may_go(&self, number: u32) -> io::Result<bool> {
        let panes = self.read_all()?;
        let pane = panes.iter().find(|pane| pane.number == number);
        Ok(panes.iter().all(|pane| pane.damage.is_none())
            && pane.is_some_and(|pane| {
                let is_shell = pane.command.is_empty() && !pane.kept;
                (is_shell || pane.covered)
                    && pane.ended.is_none()
                    && pane.conversation.is_none()
                    && is_plain(&panes, &pane.session)
            }))
    }

    /// Takes one that sleeps off the list, if it still may go. Somebody may have given it a name meanwhile, or
    /// another window, or be waking it.
    fn drop_in_turn(&self, number: u32, turn: &Turn, may: fn(&Self, u32) -> io::Result<bool>) -> io::Result<bool> {
        if !may(self, number)? {
            return Ok(false);
        }
        // A server has this for as long as it's there. One that starts now gives up, and the next finds no pane.
        let server = File::options().create(true).truncate(false).write(true).open(self.place(number).lock)?;
        let end = Instant::now() + PATIENCE;
        while server.try_lock().is_err() {
            if self.knock(number)?.is_some() || Instant::now() > end {
                return Ok(false);
            }
            thread::sleep(MOMENT); // the last one is on its way out
        }
        self.remove_in_turn(number, turn)?;
        Ok(true)
    }

    /// Whether no window shows it, now or in a moment. One that was just closed is still there for its server.
    fn is_out_of_sight(&self, number: u32) -> bool {
        let end = Instant::now() + PATIENCE;
        loop {
            match self.status_within(number, PATIENCE) {
                Ok(Some(status)) if !status.shown => return true,
                Ok(Some(_)) if Instant::now() < end => thread::sleep(MOMENT),
                _ => return false, // it's another app's, or nobody can tell
            }
        }
    }

    /// Whether the shell of a pane is at its prompt, as far as the system and the shell itself can tell. It has its terminal for itself: a
    /// helper of its prompt has none, and what it runs does, whoever its user is and even if its own parent is gone. And
    /// it takes each key as it comes, which it doesn't while it's busy with itself, in a loop or a `read`, and has read
    /// all that came: a line that it has yet to read is a command that is about to run.
    /// What else reads keys that way, only its marks tell.
    fn waits(&self, number: u32) -> bool {
        self.rests(number) && !self.is_busy_by_its_marks(number)
    }

    /// The same, as far as the system alone can tell: its server may be slow to answer, and this asks it nothing.
    fn rests(&self, number: u32) -> bool {
        let shell = self.process(number).ok().flatten().and_then(sofya_kernel::child);
        shell.is_some_and(|shell| {
            is_shell(shell)
                && sofya_kernel::foreground(shell) == Some(shell)
                && sofya_kernel::beside(shell) == [shell]
                && sofya_kernel::takes_keys(shell)
        })
    }

    /// Whether nothing would be lost with the shell of a pane, which sleeps, or waits for its user. Who asks may be what runs there: then
    /// this program and the shells of `own`, its process group, count for nothing. Anything else in it does, as the editor where
    /// somebody typed that.
    #[must_use]
    pub fn is_at_rest(&self, number: u32, own: Option<u32>) -> bool {
        let Ok(server) = self.process(number) else { return false };
        let Some(shell) = server.and_then(sofya_kernel::child) else { return true };
        let name = |process| sofya_kernel::program(process)?.file_name().map(OsStr::to_owned);
        let this = name(std::process::id());
        let is_nothing = |process: &u32| {
            name(*process).is_some_and(|name| Some(&name) == this.as_ref() || SHELLS.iter().any(|shell| name == *shell))
        };
        let mut own = own.map_or_default(sofya_kernel::members);
        own.retain(is_nothing);
        let beside = sofya_kernel::beside(shell);
        if !beside.iter().any(|process| *process != shell && own.contains(process)) {
            return self.waits(number);
        }
        is_shell(shell) && beside.iter().all(|process| *process == shell || own.contains(process))
    }

    /// Whether a shell that marks its commands is in the middle of one. The marks say nothing of what it left in the
    /// background, nor of what it does before each prompt, so they're never enough to say that it waits. It's asked last:
    /// its server knows of an Enter before the shell does.
    fn is_busy_by_its_marks(&self, number: u32) -> bool {
        let Ok(version) = self.version(number) else { return true };
        let may_be_busy = |details: Option<Details>| details.is_none_or(|details| details.at_prompt == Some(false));
        version.is_some_and(|version| version >= COMMANDS)
            && self.details_within(number, PATIENCE).map_or(true, may_be_busy)
    }
}

/// Whether this is a shell with nothing to do but what its user types. Another program may have taken the place of
/// the one that was started (`exec`).
fn is_shell(process: u32) -> bool {
    let program = sofya_kernel::program(process);
    let name = program.as_deref().and_then(|program| program.file_name()).and_then(OsStr::to_str);
    let arguments = sofya_kernel::arguments(process);
    let is_option = |argument: &OsString| argument.as_encoded_bytes().starts_with(b"-");
    name.is_some_and(|name| SHELLS.contains(&name))
        && arguments.is_some_and(|arguments| arguments.iter().skip(1).all(is_option))
}
