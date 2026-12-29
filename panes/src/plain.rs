//! Plain sessions: the ones that nobody asked for. A new tab begins one, and shows it as a terminal with nothing
//! around it. A session is plain while it has one window, and neither of them has a name that somebody gave.
//!
//! One that is closed while its shell only waits leaves the list, as a tab of any terminal does. That's the one
//! case in which something leaves it with nobody asking for that by its name, so whatever can't be told for sure
//! keeps it there: at worst its user finds a shell too many.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io, thread,
    time::{Duration, Instant},
};

use sofya_wire::COMMANDS;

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
        if !self.may_end(number)? || !self.is_out_of_sight(number) || !self.is_idle(number) {
            return Ok(false);
        }
        thread::sleep(PAUSE);
        let Some(process) = self.process(number) else { return Ok(false) };
        self.keep_folder(number, process)?; // if this program ends half way it's asleep, and still in the list
        // Whoever gives it a name now waits, and then finds that it went, or that it's as it was.
        let turn = self.lock()?;
        if !self.may_end(number)? || self.process(number) != Some(process) || !self.is_idle(number) {
            return Ok(false);
        }
        self.end(number, process)?;
        self.drop_in_turn(number, &turn)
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
        self.drop_in_turn(number, &turn)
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
            let shell = self.process(number).and_then(sofya_kernel::child);
            if shell.is_none_or(|shell| is_shell(shell) && sofya_kernel::foreground(shell) == Some(shell)) {
                return self.end_plain(number).map(drop);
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

    /// Whether this one could go, and is in no tab of any app. One that is covered is only what a tab goes back to.
    ///
    /// # Errors
    /// When the list can't be read, or what has a tab.
    pub fn may_end(&self, number: u32) -> io::Result<bool> {
        Ok(self.may_go(number)? && (self.is_covered(number)? || !self.has_tab(number)?))
    }

    /// Whether this is all that a plain session has, and a shell that no command uses. One that can't be read may be another window
    /// of it. Nor may one go that `ended` as its Mac was turned off, and is asleep since: its user didn't end it.
    fn may_go(&self, number: u32) -> io::Result<bool> {
        let panes = self.read_all()?;
        let pane = panes.iter().find(|pane| pane.number == number);
        Ok(panes.iter().all(|pane| pane.damage.is_none())
            && pane.is_some_and(|pane| {
                let is_shell = pane.command.is_empty() && !pane.kept;
                (is_shell || pane.covered) && pane.ended.is_none() && is_plain(&panes, &pane.session)
            }))
    }

    /// Takes one that sleeps off the list, if it still may go. Somebody may have given it a name meanwhile, or
    /// another window, or be waking it.
    fn drop_in_turn(&self, number: u32, turn: &Turn) -> io::Result<bool> {
        if !self.may_end(number)? {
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
                Some(status) if !status.shown => return true,
                Some(_) if Instant::now() < end => thread::sleep(MOMENT),
                _ => return false, // it's another app's, or nobody can tell
            }
        }
    }

    /// Whether the shell of a pane is at its prompt, as far as the system and the shell itself can tell. It has its terminal for itself: a
    /// helper of its prompt has none, and what it runs does, whoever its user is and even if its own parent is gone. And
    /// it takes each key as it comes, which it doesn't while it's busy with itself, in a loop or a `read`.
    /// What else reads keys that way, only its marks tell.
    fn waits(&self, number: u32) -> bool {
        let shell = self.process(number).and_then(sofya_kernel::child);
        shell.is_some_and(|shell| {
            is_shell(shell)
                && sofya_kernel::foreground(shell) == Some(shell)
                && sofya_kernel::beside(shell) == [shell]
                && sofya_kernel::takes_keys(shell)
        }) && !self.is_busy_by_its_marks(number)
    }

    /// Whether a shell that marks its commands is in the middle of one. The marks say nothing of what it left in the
    /// background, nor of what it does before each prompt, so they're never enough to say that it waits. It's asked last:
    /// its server knows of an Enter before the shell does.
    fn is_busy_by_its_marks(&self, number: u32) -> bool {
        let knows = self.version(number).is_some_and(|version| version >= COMMANDS);
        knows && self.details_within(number, PATIENCE).is_none_or(|details| details.at_prompt == Some(false))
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
