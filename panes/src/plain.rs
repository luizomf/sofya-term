//! Plain sessions: those that nobody asked for. A new tab begins one, and shows it as a terminal with nothing around
//! it. A session is plain while it has one window, and neither of the two has a name that somebody gave. This file is
//! about those with a single shell, and `closing.rs` about what shows with others.
//!
//! If a plain session is closed while its shell only waits, it leaves the list, as a tab of any terminal does. Apart
//! from this and `List::end_after_ssh`, Sofya only ends a shell that a window has shown when somebody says so. So if
//! anything is uncertain, it stays: at worst its user finds a shell too many.
//!
//! Three facts decide whether it may go: no app has a tab with it (`may_end`), no window shows it, and its shell waits
//! with nothing to do (`waits`). A clock only limits how long to check again while one of them is about to change
//! (`close`). When the time is over, the window stays.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io, thread,
    time::{Duration, Instant},
};

use sofya_wire::{COMMANDS, Details, Status};

use crate::{List, Pane, Window, Windows, free_session, list::Turn, session};

/// Programs that wait for their user when they run nothing.
pub const SHELLS: [&str; 12] =
    ["bash", "csh", "dash", "elvish", "fish", "ksh", "login", "nu", "pwsh", "sh", "tcsh", "zsh"];

/// How long a server may take to notice that a window has left, or to end.
const PATIENCE: Duration = Duration::from_secs(1);
const MOMENT: Duration = Duration::from_millis(5);

/// Between two checks of a shell, since one that runs many programs in a row has none for an instant.
const PAUSE: Duration = Duration::from_millis(40);

/// For how long a shell may still be on the way to its first prompt, even if somebody typed in it.
const TO_START: Duration = Duration::from_secs(3);

/// Between two checks of a pane whose tab was closed, while it may end soon.
const AGAIN: Duration = Duration::from_millis(50);

/// How long to check at most, on a machine with all cores busy. A window may take this long to leave, and so may a
/// server that has never had a window to end by itself.
const SLOWEST: Duration = Duration::from_secs(10);

impl Pane {
    /// Whether nobody gave a name to its session or to itself. In a file of an older version, the session counts as
    /// named. If such a version renames it, that counts too, since it leaves `automatic` as it was.
    #[must_use]
    pub fn is_unnamed(&self) -> bool {
        self.damage.is_none() && self.name.is_empty() && self.automatic.as_ref() == Some(&self.session)
    }
}

/// Whether a session is plain and has a single shell. One that shows with others is never covered, and ends only as
/// `closing.rs` says. An older app that closes its tab would take it from beside them.
pub fn is_plain_and_alone(panes: &[Pane], name: &str) -> bool {
    let mut shells = session(panes, name);
    shells.next().is_some_and(Pane::is_unnamed) && shells.next().is_none()
}

/// Whether this session gives up its name to one that somebody wants to call so. One that a command uses doesn't, or
/// the next command would type in the wrong session.
#[must_use]
pub fn gives_way(windows: &Windows<'_>, name: &str) -> bool {
    windows.is_plain(name) && windows.session(name).flat_map(Window::panes).all(|pane| !pane.kept)
}

/// The name that Sofya found for a session, unless one of its windows says that somebody gave it one.
pub fn automatic(panes: &[Pane], name: &str) -> Option<String> {
    let mut windows = session(panes, name).map(|pane| &pane.automatic);
    windows.next()?.clone().filter(|first| first == name && windows.all(|other| other.as_ref() == Some(first)))
}

impl List {
    /// Takes back the name that somebody gave to a session. From now on it's called `automatic`, which no other may be,
    /// and counts as unnamed.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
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

    /// Has a plain session give up this name for one that somebody wants to call so. See `gives_way`.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
    pub fn free_name(&self, name: &str) -> io::Result<()> {
        let (panes, splits) = self.read_windows()?;
        if gives_way(&Windows::of(&panes, &splits), name) {
            // If somebody was faster, the name is just taken.
            let _ = self.unname_session(name, &free_session(name, &panes))?;
        }
        Ok(())
    }

    /// Ends the window of a plain session and takes it off the list, if its shell only waits, no app has a tab with it,
    /// and no window shows it. False if that isn't so, or can't be found out. Then the window is still in the list,
    /// awake or not.
    ///
    /// It may take a second if a window has just left it.
    ///
    ///  # Errors
    ///  When the list can't be read or changed. The window is still in the list then, too.
    pub fn end_plain(&self, number: u32) -> io::Result<bool> {
        self.end_if(number, Self::may_end, false)
    }

    /// Ends a pane if the list says that it `may` go, nobody sees it and its shell has nothing to do. With `untouched`,
    /// only if nobody ever gave that shell anything either.
    pub(crate) fn end_if(
        &self,
        number: u32,
        may: impl Fn(&Self, u32) -> io::Result<bool>,
        untouched: bool,
    ) -> io::Result<bool> {
        if !may(self, number)? || !self.is_out_of_sight(number) || !self.is_idle(number) {
            return Ok(false);
        }
        thread::sleep(PAUSE);
        let Some(process) = self.process(number)? else { return Ok(false) };
        self.keep_folder(number, process)?; // if this program is stopped now, it's asleep and still in the list
        // Whoever wants to give it a name now has to wait, and then finds it either gone or unchanged.
        let turn = self.lock()?;
        if !may(self, number)? || self.process(number)? != Some(process) || !self.is_idle(number) {
            return Ok(false);
        }
        // Asked last, since somebody may have typed while the others were found out.
        if untouched && !matches!(self.touched_within(number, PATIENCE), Ok(Some(false))) {
            return Ok(false);
        }
        self.end(number, process)?;
        self.drop_in_turn(number, &turn, may)
    }

    /// Takes a pane that is asleep off the list, if the list says that it `may` go.
    pub(crate) fn drop_if(&self, number: u32, may: impl Fn(&Self, u32) -> io::Result<bool>) -> io::Result<bool> {
        let turn = self.lock()?;
        self.drop_in_turn(number, &turn, may)
    }

    /// The same for a pane whose tab was just closed, but one that is asleep goes too, as it has nothing to lose. Those
    /// are the panes of a tab that nobody has been to since the app opened.
    ///
    ///  # Errors
    ///  As above.
    pub fn close_plain(&self, number: u32) -> io::Result<bool> {
        if self.knock(number)?.is_some() {
            return self.end_plain(number);
        }
        self.drop_if(number, Self::may_end)
    }

    /// Puts a pane to sleep if nothing would be lost with its shell, and otherwise does nothing. Whether something runs
    /// there is found out here and now: whoever asks may have looked a while ago. False if something does, or if that
    /// can't be told. That includes a server with no shell yet, since somebody is just waking the pane.
    ///
    ///  # Errors
    ///  When the list can't be read or changed, or its server doesn't end.
    pub fn sleep_at_rest(&self, number: u32) -> io::Result<bool> {
        let Some(server) = self.process(number)? else { return Ok(true) };
        let rests = || Ok::<_, io::Error>(self.shell(number)?.is_some() && self.is_at_rest(number, None));
        if !rests()? {
            return Ok(false);
        }
        thread::sleep(PAUSE);
        if self.process(number)? != Some(server) || !rests()? {
            return Ok(false);
        }
        self.sleep_from(number, server)?;
        Ok(true)
    }

    /// Takes a pane off the list that its user wants gone, if it's asleep since its `last_server` was this one. If
    /// somebody woke it since, or is waking it, it stays, and this is false. It never ends a shell, as `kill` does.
    ///
    ///  # Errors
    ///  When the list can't be read or changed.
    pub fn remove_asleep(&self, number: u32, last: Option<u32>) -> io::Result<bool> {
        let turn = self.lock()?;
        if !self.has(number)? {
            return Ok(true);
        }
        let Some(_server) = self.hold_asleep(number)? else { return Ok(false) };
        if self.last_server(number)? != last {
            return Ok(false);
        }
        self.remove_in_turn(number, &turn)?;
        Ok(true)
    }

    /// Does what `close_plain` does, for as long as it may still succeed. Only this ends the shell of a closed tab. It runs on
    /// the machine that has the shell, wherever the tab was closed. True if the pane is gone.
    ///
    /// A shell that has just begun is busy until its first prompt. One that no window came to see never starts: its
    /// server ends by itself, and then nothing is lost, unless panes that sleep have to stay (`asleep_too`). And after
    /// a tab was closed, its window and the server may need a moment. This stops when the pane has a tab again, in any
    /// app, or when the caller `gives_up`.
    ///
    /// A shell that nobody ever gave anything only runs its startup files, so this waits for its prompt, however old it
    /// is by then, and ends it only if that's still so. Of any other, and of one whose server is too old to say, only
    /// its age tells whether it's new. A command of its user that ends within that time goes with the tab.
    ///
    ///  # Errors
    ///  As above.
    pub fn close(&self, number: u32, asleep_too: bool, gives_up: impl Fn() -> bool) -> io::Result<bool> {
        let late = Instant::now() + SLOWEST;
        let (mut had_shell, mut waits, mut untouched) = (!asleep_too, true, false);
        while self.may_end(number)? {
            // If it had a shell and is asleep now, somebody put it to sleep.
            if if had_shell { self.end_if(number, Self::may_end, untouched)? } else { self.close_plain(number)? } {
                return Ok(true);
            }
            let waited = waits;
            let server = self.process(number)?;
            had_shell |= server.map_or(Ok(None), sofya_kernel::child)?.is_some();
            // If its server is gone, nothing will start.
            let starts = !had_shell || server.is_some() && self.is_new(number);
            // Only if its shell has nothing to do. One that was busy when its tab was closed stays, whatever it does
            // later.
            let leaves =
                || (self.is_way(number).unwrap_or_default() || self.rests(number)) && self.may_be_shown(number);
            waits = Instant::now() < late && !gives_up() && (starts || leaves());
            // What it waited for may have happened since the last try.
            if !(waits || waited) {
                // One that doesn't answer in time may still say so before the shell ends.
                let may_be = || !matches!(self.touched_within(number, PATIENCE), Ok(Some(true) | None));
                untouched = Instant::now() < late && !gives_up() && may_be();
                if !untouched {
                    break;
                }
            }
            thread::sleep(AGAIN);
        }
        // It stays, and no tab will go back to it.
        if !gives_up() && self.is_way(number)? && !self.has_tab(number)? {
            self.cover(number, false)?;
        }
        Ok(false)
    }

    /// Whether a window may still show it: its server says so, or doesn't answer in time.
    #[must_use]
    pub fn may_be_shown(&self, number: u32) -> bool {
        let is_out_of_sight = |status: Option<Status>| status.is_some_and(|status| !status.shown);
        !matches!(self.process(number), Ok(None)) && !self.status_within(number, AGAIN).is_ok_and(is_out_of_sight)
    }

    /// Whether its server has just started. Until its first prompt a shell runs its user's startup files, which look
    /// the same as what they type.
    #[must_use]
    pub fn is_new(&self, number: u32) -> bool {
        let began = fs::metadata(self.place(number).socket).and_then(|socket| socket.modified());
        began.is_ok_and(|began| began.elapsed().is_ok_and(|age| age < TO_START))
    }

    /// Whether `end_plain` would end it now if it had no tab, as far as can be told without waiting.
    #[must_use]
    pub fn is_idle_plain(&self, number: u32) -> bool {
        self.may_go(number).unwrap_or_default() && self.is_idle(number)
    }

    /// Whether nothing would be lost with its shell. The ssh of a covered pane is no loss either, since its user left
    /// by another way.
    pub(crate) fn is_idle(&self, number: u32) -> bool {
        self.is_way(number).unwrap_or_default() && self.has_only_its_ssh(number) || self.waits(number)
    }

    /// Whether its shell is in front again, or has ended.
    pub(crate) fn is_back_at_its_prompt(&self, number: u32) -> io::Result<bool> {
        let shell = self.shell(number)?;
        Ok(shell.is_none_or(|shell| is_shell(shell) && sofya_kernel::foreground(shell) == Some(shell)))
    }

    /// Whether this pane may go, and no app has a tab with it. That includes covered panes, since the tab that goes
    /// back to one may be in the app of another machine. Only `end_after_ssh` ends one that has a tab.
    ///
    ///  # Errors
    ///  When the list, or which panes have a tab, can't be read.
    pub fn may_end(&self, number: u32) -> io::Result<bool> {
        Ok(self.may_go(number)? && !self.has_tab(number)?)
    }

    /// Whether this pane is a plain session, and has a shell that no command uses. If any pane can't be read, that may
    /// be another window of this session, so it stays. So does one that `ended` when its Mac was turned off, since its
    /// user didn't end it, and one with a conversation to continue.
    pub(crate) fn may_go(&self, number: u32) -> io::Result<bool> {
        let panes = self.read_all()?;
        let pane = panes.iter().find(|pane| pane.number == number);
        let is_way = self.is_way(number)?;
        Ok(panes.iter().all(|pane| pane.damage.is_none())
            && pane.is_some_and(|pane| {
                let is_shell = pane.command.is_empty() && !pane.kept;
                (is_shell || is_way)
                    && pane.ended.is_none()
                    && pane.conversation.is_none()
                    && is_plain_and_alone(&panes, &pane.session)
            }))
    }

    /// Takes a pane that is asleep off the list, if it still may go. Meanwhile somebody may have given it a name or
    /// another window, or be waking it.
    fn drop_in_turn(&self, number: u32, turn: &Turn, may: impl Fn(&Self, u32) -> io::Result<bool>) -> io::Result<bool> {
        if !may(self, number)? {
            return Ok(false);
        }
        let Some(_server) = self.hold_asleep(number)? else { return Ok(false) };
        self.remove_in_turn(number, turn)?;
        Ok(true)
    }

    /// The lock of a pane that is asleep. A server holds it while it runs. One that starts now gives up, and the next
    /// one finds no pane, if it's gone by then. None if the pane is awake, or somebody is waking it.
    fn hold_asleep(&self, number: u32) -> io::Result<Option<File>> {
        let server = File::options().create(true).truncate(false).write(true).open(self.place(number).lock)?;
        let end = Instant::now() + PATIENCE;
        while server.try_lock().is_err() {
            if self.knock(number)?.is_some() || Instant::now() > end {
                return Ok(None);
            }
            thread::sleep(MOMENT); // the last server is about to end
        }
        Ok(Some(server))
    }

    /// Whether no window shows it, now or in a moment. Its server may not have noticed yet that a window was closed.
    pub(crate) fn is_out_of_sight(&self, number: u32) -> bool {
        let end = Instant::now() + PATIENCE;
        loop {
            match self.status_within(number, PATIENCE) {
                Ok(Some(status)) if !status.shown => return true,
                Ok(Some(_)) if Instant::now() < end => thread::sleep(MOMENT),
                _ => return false, // another app shows it, or it can't be found out
            }
        }
    }

    /// Whether the shell of a pane is at its prompt, as far as the system and the shell can tell.
    ///
    /// Nothing else may use its terminal. The helpers of a prompt don't, but all that the shell runs does, even as
    /// another user or after its parent has ended. And the shell has to take each key as it comes, which it doesn't
    /// during a loop or a `read`. It also must have read all that was typed, since an unread line is a command that is
    /// about to run. For anything else that reads keys this way, only the shell's marks tell.
    fn waits(&self, number: u32) -> bool {
        self.rests(number) && !self.is_busy_by_its_marks(number)
    }

    /// The same, as far as the system alone can tell. This doesn't ask the server, which may be slow.
    fn rests(&self, number: u32) -> bool {
        let shell = self.shell(number).ok().flatten();
        shell.is_some_and(|shell| {
            is_shell(shell)
                && sofya_kernel::foreground(shell) == Some(shell)
                && sofya_kernel::beside(shell) == [shell]
                && sofya_kernel::takes_keys(shell)
        })
    }

    /// Whether nothing would be lost with the shell of a pane: it's asleep, or waits. If the command that asks runs in
    /// this pane itself, then this program and the shells of `own`, its process group, don't count. Anything else there
    /// does, such as an editor from which it was run.
    #[must_use]
    pub fn is_at_rest(&self, number: u32, own: Option<u32>) -> bool {
        let Ok(shell) = self.shell(number) else { return false };
        let Some(shell) = shell else { return true };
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

    /// Whether a shell that marks its commands is in the middle of one. The marks don't tell what it left in the
    /// background or does before each prompt, so they never prove that it waits. This is asked last, since the server
    /// knows of an Enter before the shell does.
    fn is_busy_by_its_marks(&self, number: u32) -> bool {
        let Ok(version) = self.version(number) else { return true };
        let may_be_busy = |details: Option<Details>| details.is_none_or(|details| details.at_prompt == Some(false));
        version.is_some_and(|version| version >= COMMANDS)
            && self.details_within(number, PATIENCE).map_or(true, may_be_busy)
    }
}

/// Whether this process is a shell that only runs what its user types. With `exec`, another program may have taken its
/// place.
pub fn is_shell(process: u32) -> bool {
    let program = sofya_kernel::program(process);
    let name = program.as_deref().and_then(|program| program.file_name()).and_then(OsStr::to_str);
    let arguments = sofya_kernel::arguments(process);
    let is_option = |argument: &OsString| argument.as_encoded_bytes().starts_with(b"-");
    name.is_some_and(|name| SHELLS.contains(&name))
        && arguments.is_some_and(|arguments| arguments.iter().skip(1).all(is_option))
}
