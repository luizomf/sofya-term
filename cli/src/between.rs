//! What a window knows of another that it works with, so that two agents can do without a person between them.
//!
//! An agent only learns that another died when it looks. Until then it writes to it as before, and the shell that is left
//! there would run each word. So a command notes to whom it wrote, and the next one finds out that it's gone.
//!
//! These are small files in the folder `between`, named after both windows: `agent-18-20` says that %18 wrote to an
//! agent in %20, `waits-18-20-4711` that process 4711 waits there until %20 is done, and `owed-18-20` that the agent in
//! %18 has to hear how the one in %20 stopped, which `watch-18-20` sees to (`owed.rs`). `asks-18-20` is from when the
//! one in %18 was told that the one in %20 asks something: the app calls its user if it ends its turn then. No server
//! knows of them.

use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{self, File, TryLockError},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use sofya_panes::{
    List, SHELLS,
    agents::{AGENTS, Agent},
    make_private, replace,
};
use sofya_wire::{Activity, Details, Stop};

use crate::Failure;

const FOLDER: &str = "between";
/// How the names of the files begin.
const AGENT: &str = "agent-";
const WAITS: &str = "waits-";
const OWED: &str = "owed-";
const WATCH: &str = "watch-";
const TOLD: &str = "told-";
const BEGUN: &str = "begun-";
const ASKS: &str = "asks-";
/// Longer than anybody works at one thing with another. A window's number never comes back, so an old file only takes
/// room.
const LONGEST_MEMORY: Duration = Duration::from_hours(24 * 30);
/// In place of a window, for whoever types outside of Sofya: all of them are one.
const OUTSIDE: u32 = 0;
/// Before the name of an agent that was only opened, and hasn't been seen there.
const OPENED: &str = "opened ";
/// How long to ask a window how it is, or to wait for another command that changes these files.
const GLANCE: Duration = Duration::from_millis(500);
/// How long a shell may take to begin what was typed.
const FORKING: Duration = Duration::from_secs(1);
const AGAIN: Duration = Duration::from_millis(50);

/// What an agent that wrote to another has to hear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Debt {
    /// Goes up with each message. None once nothing is owed.
    pub message: Option<u32>,
    /// How many answers may still come. Each word of the other one takes one away. An agent that gets a message while it
    /// works on another answers both, or only the first, and nobody can tell which.
    pub missing: u32,
    /// The other one has written since that message.
    pub wrote: bool,
}

/// What the agent in some window was told of: the one in `pane` asked something.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub pane: u32,
    /// When that was, in milliseconds since 1970. What that one asks since later is another question.
    pub told: u64,
}

/// The questions that the agent in this window was told of. None if they can't be read: at worst nobody is called.
#[must_use]
pub fn asked(list: &List, by: u32) -> Vec<Question> {
    let files = fs::read_dir(list.state().join(FOLDER)).into_iter().flatten().flatten();
    let mut all: Vec<_> = files
        .filter_map(|file| {
            let (_, pane) = numbers(&file.file_name(), ASKS).filter(|(from, _)| *from == by)?;
            let told = file.metadata().and_then(|file| file.modified()).ok()?.duration_since(UNIX_EPOCH).ok()?;
            Some(Question { pane, told: u64::try_from(told.as_millis()).ok()? })
        })
        .collect();
    all.sort_by_key(|question| question.pane); // or the same ones would look like news
    all
}

pub struct Pair<'a> {
    pub list: &'a List,
    pub from: u32,
    to: u32,
}

impl<'a> Pair<'a> {
    pub fn of(list: &'a List, from: Option<u32>, to: u32) -> Self {
        Self { list, from: from.unwrap_or(OUTSIDE), to }
    }

    pub const fn to(&self) -> u32 {
        self.to
    }

    /// How the agent is that will read what's typed, if there's one, which is noted. Fails if there was one and it's gone:
    /// then nothing may be typed, nor a window that sleeps wake up for it. One that was just opened gets this long to say
    /// its first word.
    pub fn agent(&self, patience: Duration) -> Result<Option<Activity>, Failure> {
        let known = self.known()?;
        let began = Instant::now();
        loop {
            let (Ok(details), Ok(told)) = (self.list.details(self.to()), self.list.told(self.to())) else {
                return Ok(known.map(|_| Activity::Untold)); // it hangs, and whoever types there hears of that
            };
            if told.is_some() {
                let _ = self.note(&self.name()); // it's there, and this only matters once it isn't
                return Ok(told);
            }
            let Some(known) = &known else { return Ok(None) };
            let opened = known.strip_prefix(OPENED);
            let runs = details.as_ref().and_then(|details| details.at_prompt).map(|at_prompt| !at_prompt);
            // A shell that marks nothing doesn't say when it began what was typed.
            let is_beginning = details.is_some()
                && opened.is_some()
                && runs.unwrap_or_else(|| began.elapsed() < FORKING || !self.has_shell_in_front());
            if !is_beginning {
                return Err(self.gone(opened.unwrap_or(known), details.as_ref().map(|details| &details.activity)));
            }
            if began.elapsed() >= patience {
                return Err(Failure::Other(format!(
                    "nothing was typed: {} was opened in %{1}, and hasn't said yet that it's ready\n\
                     wait-window -t %{1} waits until it does, and capture-pane -t %{1} shows what it's at. If something else runs \
                     there, type --shell types it all the same",
                    opened.unwrap_or(known),
                    self.to()
                )));
            }
            thread::sleep(AGAIN);
        }
    }

    fn gone(&self, name: &str, activity: Option<&Activity>) -> Failure {
        let now = match activity {
            None => "It sleeps, and a new shell would run this".into(),
            Some(Activity::Stopped(Stop::Ended(code))) => {
                format!("The last command there ended with {code}, and a shell would run this")
            }
            Some(_) => "A shell would run this, or whatever is there now".to_owned(),
        };
        Failure::Other(format!(
            "nothing was typed: {name} isn't in %{0} any more. {now}\n\
             If it's a command and not a message, type --shell types it there. capture-pane -t %{0} shows what's left",
            self.to()
        ))
    }

    /// The text, after who wrote it if that's an agent. Whoever gets it would take it for the word of its user, which
    /// can allow things that no other agent can. A command such as `/clear` only works at the beginning.
    pub fn sign(&self, text: &str) -> String {
        format!("[from the agent in %{}, not from your user] {text}", self.from)
    }

    /// Whether an agent typed this. If its window doesn't say, it's safer to think so.
    pub fn is_from_an_agent(&self) -> bool {
        self.from != OUTSIDE && !matches!(self.list.told_within(self.from, GLANCE), Ok(None))
    }

    /// Notes that a message was typed there, and that only an Enter sends it.
    pub fn begin(&self) {
        let _ = self.turn().and_then(|_turn| File::create(self.file(BEGUN))); // or nobody hears how that one stopped
    }

    /// Whether an Enter now sends such a message.
    pub fn send(&self) -> bool {
        fs::remove_file(self.file(BEGUN)).is_ok()
    }

    /// Notes that whoever typed this has to hear how the other one stopped. Returns whether somebody has to begin to
    /// watch for that. `works` tells whether the other one was at something when this came.
    pub fn owe(&self, works: bool) -> io::Result<bool> {
        let _turn = self.turn()?;
        let last = self.debt()?.unwrap_or_default();
        let message = last.message.map_or(1, |last| last.wrapping_add(1).max(1));
        let missing = if works { last.missing.saturating_add(1) } else { 1 };
        self.set_debt(Debt { message: Some(message), missing, wrote: false })?;
        Ok(self.watch()?.is_some())
    }

    /// Notes that whoever typed this has written to the other one, which may have been waiting to hear from it.
    pub fn answer(&self) -> io::Result<()> {
        if self.from == OUTSIDE || !self.back().file(OWED).exists() {
            return Ok(());
        }
        let _turn = self.turn()?;
        let back = self.back();
        let less = |debt: Debt| Debt { missing: debt.missing.saturating_sub(1), wrote: true, ..debt };
        back.debt()?.map_or(Ok(()), |debt| back.set_debt(less(debt)))
    }

    /// Whether the other one wrote to this window, and has had no answer yet.
    pub fn is_answer(&self) -> bool {
        let owes = |debt: Debt| debt.message.is_some() && debt.missing > 0;
        self.from != OUTSIDE && self.back().debt().ok().flatten().is_some_and(owes)
    }

    const fn back(&self) -> Self {
        Self { list: self.list, from: self.to, to: self.from }
    }

    /// Whoever typed this knows how the other one stopped.
    pub fn settle(&self) {
        let _ = fs::remove_file(self.file(OWED)); // at worst, it hears it twice
    }

    /// Notes that whoever typed this was just told that the other one asks something.
    pub fn bring(&self) {
        if self.from != OUTSIDE {
            let _ = self.turn().and_then(|_turn| replace(&self.file(ASKS), b"")); // or its user isn't called for it
        }
    }

    /// Notes that nothing is owed for this message any more. It's another matter if one came since. This only deletes,
    /// so that it also works on a full disk.
    pub fn close(&self, message: u32) -> io::Result<()> {
        let _turn = self.turn()?;
        if self.debt()?.is_some_and(|debt| debt.message == Some(message)) {
            fs::remove_file(self.file(OWED))?;
        }
        Ok(())
    }

    pub fn debt(&self) -> io::Result<Option<Debt>> {
        let Some(said) = read(&self.file(OWED))? else { return Ok(None) };
        let numbers: Vec<u32> = said.split(' ').filter_map(|number| number.parse().ok()).collect();
        let &[message, missing, wrote] = numbers.as_slice() else { return Ok(None) };
        Ok(Some(Debt { message: Some(message).filter(|message| *message > 0), missing, wrote: wrote > 0 }))
    }

    fn set_debt(&self, debt: Debt) -> io::Result<()> {
        let said = format!("{} {} {}", debt.message.unwrap_or(0), debt.missing, u32::from(debt.wrote));
        replace(&self.file(OWED), said.as_bytes())
    }

    /// How often one of the two was told of the other since there was real work. Two that only answer that would go on
    /// all night, each of them in turn.
    pub fn times_told(&self) -> u32 {
        read(&self.told_file()).ok().flatten().and_then(|times| times.parse().ok()).unwrap_or(0)
    }

    pub fn set_times_told(&self, times: u32) -> io::Result<()> {
        let _turn = self.turn()?;
        replace(&self.told_file(), times.to_string().as_bytes())
    }

    /// One for both ways.
    fn told_file(&self) -> PathBuf {
        if self.from < self.to { self.file(TOLD) } else { self.back().file(TOLD) }
    }

    /// The right to watch for this pair. None if somebody does. Only in a `turn`.
    fn watch(&self) -> io::Result<Option<File>> {
        let watch = File::create(self.file(WATCH))?;
        match watch.try_lock() {
            Ok(()) => Ok(Some(watch)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub fn begin_to_watch(&self) -> io::Result<Option<File>> {
        let _turn = self.turn()?;
        self.watch()
    }

    /// Whether nothing is owed any more. Then that right is free again, and whoever watched has to leave. A message may
    /// come at any moment, and whoever sends it counts on the one who watches.
    pub fn is_over(&self) -> io::Result<bool> {
        if !self.folder().exists() {
            return Ok(true);
        }
        let _turn = self.turn()?;
        let is_over = self.debt()?.is_none_or(|debt| debt.message.is_none());
        if is_over {
            forgive(fs::remove_file(self.file(WATCH)))?;
        }
        Ok(is_over)
    }

    /// Whether the other one gave work to agents that it has to hear of, and whether one of those is busy, maybe with
    /// what others do for it in turn.
    pub fn is_expecting(&self) -> io::Result<(bool, bool)> {
        let mut debts = vec![];
        for file in fs::read_dir(self.folder())?.flatten() {
            let Some((from, to)) = numbers(&file.file_name(), OWED) else { continue };
            let debt = Pair { list: self.list, from, to }.debt()?;
            debts.extend(debt.filter(|debt| debt.message.is_some()).map(|_| (from, to)));
        }
        let mut seen = HashSet::from([self.from, self.to]);
        let mut next = vec![self.to];
        let mut is_busy = false;
        while let Some(pane) = next.pop() {
            for (_, to) in debts.iter().filter(|(from, _)| *from == pane) {
                if seen.insert(*to) {
                    is_busy |= self.is_working(*to);
                    next.push(*to);
                }
            }
        }
        Ok((seen.len() > 2, is_busy))
    }

    /// Notes that this line was given to a shell, if it opens an agent. That may fail, with nobody to tell whoever
    /// writes to it next.
    pub fn note_line(&self, line: &str) -> io::Result<()> {
        opens(line).map_or(Ok(()), |agent| self.note(&format!("{OPENED}{}", agent.name)))
    }

    /// Notes that an agent is there, if so. Whoever waited for it to open writes to it next.
    pub fn notice(&self) {
        if matches!(self.list.told_within(self.to(), GLANCE), Ok(Some(_))) {
            let _ = self.note(&self.name()); // the wait went well all the same
        }
    }

    /// From now on what's typed there may be for a shell.
    pub fn forget(&self) {
        let _ = fs::remove_file(self.file(AGENT)); // at worst, the next text is refused once more
    }

    /// The name of the agent, for people. Another one may be a script, and then its program is only a shell.
    fn name(&self) -> String {
        let programs = self.programs();
        let agent = programs.iter().find_map(|program| Agent::in_file(program));
        agent.map_or_else(|| "the agent".into(), |agent| agent.name.into())
    }

    fn has_shell_in_front(&self) -> bool {
        // Alpine has all of its small programs in one.
        let is_shell = |name: &str| name == "busybox" || SHELLS.contains(&name);
        self.programs().first().is_none_or(|program| is_shell(program.trim_start_matches('-')))
    }

    fn programs(&self) -> Vec<String> {
        self.list.status(self.to()).ok().flatten().map_or_default(|status| status.programs)
    }

    fn file(&self, kind: &str) -> PathBuf {
        self.folder().join(format!("{kind}{}-{}", self.from, self.to()))
    }

    fn known(&self) -> io::Result<Option<String>> {
        read(&self.file(AGENT))
    }

    /// Notes that whoever typed this waits from now on until the other window is done. None if that one is busy waiting
    /// for this one already, maybe by way of others: then both would wait for good.
    /// If that can't be found out, as on a full disk, this one just waits.
    pub fn wait(&self) -> Option<Waiting> {
        self.try_to_wait().unwrap_or(Some(Waiting(None)))
    }

    fn try_to_wait(&self) -> io::Result<Option<Waiting>> {
        if self.from == OUTSIDE {
            return Ok(Some(Waiting(None))); // nobody can wait for that
        }
        let turn = self.turn()?; // or two could begin at once, and neither would see the other
        let all = self.waits()?;
        let file = self.folder().join(format!("{WAITS}{}-{}-{}", self.from, self.to(), process::id()));
        let lock = File::create(&file)?;
        lock.lock()?;
        let waiting = Waiting(Some((file, lock)));
        drop(turn);
        let mut seen = HashSet::new();
        let mut next = vec![self.to()];
        while let Some(pane) = next.pop() {
            if pane == self.from {
                return Ok(None);
            }
            if seen.insert(pane) && all.iter().any(|(from, _)| *from == pane) && self.is_busy(pane) {
                next.extend(all.iter().filter(|(from, _)| *from == pane).map(|(_, to)| *to));
            }
        }
        Ok(Some(waiting))
    }

    /// Whether what waits there may be what keeps it from being done. An agent that has answered or asks something, or
    /// a shell at its prompt, left the wait in the background. One that hangs or can't tell isn't known to wait, and
    /// whoever waits for that hears of it.
    fn is_busy(&self, pane: u32) -> bool {
        let works = |details: Details| details.activity == Activity::Working;
        self.list.details_within(pane, GLANCE).is_ok_and(|details| details.is_some_and(works))
    }

    /// Whether an agent there works. One that asks something doesn't, since that may take until tomorrow.
    fn is_working(&self, pane: u32) -> bool {
        matches!(self.list.told_within(pane, GLANCE), Ok(Some(Activity::Working | Activity::Untold)) | Err(_))
    }

    /// Who waits for whom now. One that crashed let go of its file, which is removed.
    fn waits(&self) -> io::Result<Vec<(u32, u32)>> {
        let mut all = vec![];
        for file in fs::read_dir(self.folder())?.flatten() {
            let Some((from, to)) = numbers(&file.file_name(), WAITS) else { continue };
            match File::open(file.path()).map(|lock| lock.try_lock()) {
                Err(error) if error.kind() == ErrorKind::NotFound => {} // it's just over
                Ok(Ok(())) => forgive(fs::remove_file(file.path()))?,
                Ok(Err(TryLockError::WouldBlock)) => all.push((from, to)),
                Ok(Err(TryLockError::Error(error))) | Err(error) => return Err(error),
            }
        }
        Ok(all)
    }

    fn folder(&self) -> PathBuf {
        self.list.state().join(FOLDER)
    }

    /// Until this is dropped, nobody else changes these files. Fails if one that hangs has it.
    fn turn(&self) -> io::Result<File> {
        make_private(&self.folder())?;
        let turn = File::create(self.folder().join("lock"))?;
        let end = Instant::now() + GLANCE;
        loop {
            match turn.try_lock() {
                Ok(()) => return Ok(turn),
                Err(TryLockError::WouldBlock) if Instant::now() < end => thread::sleep(Duration::from_millis(1)),
                Err(error) => return Err(error.into()),
            }
        }
    }

    fn note(&self, what: &str) -> io::Result<()> {
        let _turn = self.turn()?;
        for old in fs::read_dir(self.folder())?.flatten() {
            let is_a = |kind| numbers(&old.file_name(), kind).is_some();
            if is_a(WATCH) && File::open(old.path()).is_ok_and(|watch| watch.try_lock().is_ok()) {
                let _ = fs::remove_file(old.path()); // whoever held it was killed
            }
            if ![AGENT, OWED, TOLD, BEGUN, ASKS].into_iter().any(is_a) {
                continue; // a lock, which goes with whoever holds it
            }
            let age = old.metadata().and_then(|file| file.modified()).ok().and_then(|then| then.elapsed().ok());
            if age.is_some_and(|age| age > LONGEST_MEMORY) {
                let _ = fs::remove_file(old.path()); // or the next one does
            }
        }
        replace(&self.file(AGENT), what.as_bytes())
    }
}

fn read(file: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        said => said.map(Some),
    }
}

/// It's gone already, which is as good.
fn forgive(removed: io::Result<()>) -> io::Result<()> {
    removed.or_else(|error| if error.kind() == ErrorKind::NotFound { Ok(()) } else { Err(error) })
}

/// The two windows in the name of a file of this kind.
fn numbers(name: &OsStr, kind: &str) -> Option<(u32, u32)> {
    let mut numbers = name.to_str()?.strip_prefix(kind)?.split('-').map(str::parse);
    Some((numbers.next()?.ok()?, numbers.next()?.ok()?))
}

/// While this lives, others can see that its window waits. The lock goes with the process, however that ends.
pub struct Waiting(Option<(PathBuf, File)>);

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some((file, _)) = &self.0 {
            let _ = fs::remove_file(file); // or whoever waits next does
        }
    }
}

/// The agent that a line for a shell opens, alone or after others, as in `cd shop && LANG=C claude`.
fn opens(line: &str) -> Option<&'static Agent> {
    let is_before = |word: &&str| word.contains('=') || ["command", "env", "exec", "nohup"].contains(word);
    let programs =
        line.split(['&', ';', '|', '\n']).filter_map(|one| one.split_whitespace().find(|word| !is_before(word)));
    programs.filter_map(|word| word.rsplit('/').next()).find_map(|program| {
        AGENTS.into_iter().find(|agent| agent.program == program) //
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_that_opens_an_agent_is_known_however_it_begins() {
        for line in ["claude", "cd shop && LANG=C claude --model x", "exec /opt/bin/pi", "make; claude"] {
            assert!(opens(line).is_some(), "{line}");
        }
        for line in ["", "echo claude", "ls pi", "A=1", "claudette"] {
            assert!(opens(line).is_none(), "{line}");
        }
    }

    #[test]
    fn what_is_owed_for_one_message_says_nothing_of_the_next() {
        let folder = std::env::temp_dir().join(format!("sofya-owed-{}", process::id()));
        make_private(&folder).unwrap();
        let list = List::at(&folder).unwrap();
        let (pair, back) = (Pair::of(&list, Some(1), 2), Pair::of(&list, Some(2), 1));
        let owed = || pair.debt().unwrap().map(|debt| (debt.message.unwrap(), debt.missing, debt.wrote));
        assert!(pair.owe(false).unwrap(), "nobody watches yet");
        let first = owed().unwrap().0;
        back.answer().unwrap();
        assert_eq!(owed(), Some((first, 0, true)));
        // Two while it works, and one word back.
        pair.owe(false).unwrap();
        pair.owe(true).unwrap();
        let newest = owed().unwrap().0;
        pair.close(first).unwrap();
        assert_eq!(owed(), Some((newest, 2, false)));
        back.answer().unwrap();
        assert_eq!(owed(), Some((newest, 1, true)));
        back.answer().unwrap();
        back.answer().unwrap();
        assert_eq!(owed(), Some((newest, 0, true)));
        // It had ended its turn, so nothing of before counts.
        pair.owe(true).unwrap();
        pair.owe(false).unwrap();
        assert_eq!(owed().unwrap().1, 1);
        assert!(!pair.is_over().unwrap());
        // Both have the same count.
        pair.set_times_told(3).unwrap();
        assert_eq!(back.times_told(), 3);
        // Somebody deletes all of it.
        fs::remove_dir_all(folder.join(FOLDER)).unwrap();
        assert!(pair.is_over().unwrap());
        back.owe(false).unwrap();
        assert!(pair.is_over().unwrap(), "the folder is back, without its files");
        fs::remove_dir_all(folder).unwrap();
    }
}
