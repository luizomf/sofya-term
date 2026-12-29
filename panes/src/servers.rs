//! The servers of the panes that are awake: finding them, starting them and ending them.

use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, ErrorKind, Write},
    ops::RangeInclusive,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    fs::{FlockOperation, flock},
    process::{Pid, Signal, kill_process},
};
use sofya_wire::{COMMANDS, Details, Inbox, Reply, Request, Status, pack};

use crate::{List, Pane};

/// How long a server may take to start, or to leave.
const PATIENCE: Duration = Duration::from_secs(5);
const MOMENT: Duration = Duration::from_millis(5);
/// How long whoever starts one for us may take. The login of a Mac takes a third of a second, unless macOS holds it, and
/// systemd a few hundredths, unless its bus hangs.
const HELP: Duration = Duration::from_secs(2);

/// What a server starts with.
#[derive(Clone, Copy, Debug, Default)]
pub struct Start<'a> {
    /// Empty for the user's shell.
    pub command: &'a [OsString],
    /// All its variables, or None for those of this program.
    pub environment: Option<&'a [(OsString, OsString)]>,
    /// It starts at once, with so many columns and rows, and not with its first window.
    pub size: Option<[u16; 2]>,
    /// An ssh brought whoever starts it, and on a Mac it's not to stay in the login of that one. Only for one with
    /// variables of its own.
    pub from_afar: bool,
}

/// One that was just started.
enum Started {
    /// With when it was asked of systemd, if it was.
    Here(Child, Option<Instant>),
    /// By the login on the screen, which says nothing of how it goes.
    #[cfg(target_os = "macos")]
    There { job: crate::login::Job, since: Instant },
}

impl Started {
    /// How it left, if it did and that's known.
    fn left(&mut self) -> io::Result<Option<ExitStatus>> {
        match self {
            Self::Here(server, _) => server.try_wait(),
            #[cfg(target_os = "macos")]
            Self::There { .. } => Ok(None),
        }
    }

    /// When it was asked of somebody else, who may not do it.
    const fn asked(&self) -> Option<Instant> {
        match self {
            Self::Here(_, asked) => *asked,
            #[cfg(target_os = "macos")]
            Self::There { since, .. } => Some(*since),
        }
    }

    /// Leaves it to itself. Somebody has to hear that it ended, or the system keeps its number until this program ends.
    fn let_go(self) {
        match self {
            Self::Here(mut server, _) => {
                let _ = thread::Builder::new().name("server".into()).spawn(move || server.wait());
            }
            #[cfg(target_os = "macos")]
            Self::There { .. } => {}
        }
    }

    /// Ends one that is late, before it is anything.
    fn give_up(self) {
        match self {
            Self::Here(mut server, _) => {
                let _ = server.kill(); // it fails when it has just left
                let _ = server.wait();
            }
            #[cfg(target_os = "macos")]
            Self::There { job, .. } => job.give_up(),
        }
    }
}

impl List {
    /// A connection to the server of a pane. None when it's asleep.
    pub fn knock(&self, pane: u32) -> io::Result<Option<UnixStream>> {
        match UnixStream::connect(self.place(pane).socket) {
            Ok(stream) => Ok(Some(stream)),
            Err(error) if [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind()) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// The process of a server that answers: one that left leaves its number, which may be another program's
    /// by now. To try its lock would tell too, and make one that is just starting give up.
    #[must_use]
    pub fn process(&self, pane: u32) -> Option<u32> {
        self.knock(pane).ok().flatten().and_then(|_| self.said(pane).0)
    }

    /// Of a process that is there: which one, and the versions of the messages that it speaks, as it wrote them
    /// down.
    fn said(&self, pane: u32) -> (Option<u32>, Option<RangeInclusive<u32>>) {
        let said = fs::read_to_string(self.place(pane).lock).unwrap_or_default();
        let mut numbers = said.split_whitespace().map_while(|word| word.parse().ok());
        (numbers.next(), numbers.next().zip(numbers.next()).map(|(oldest, newest)| oldest..=newest))
    }

    /// Which versions of the messages the server of a pane speaks, known here or not. None if it never said.
    #[must_use]
    pub fn versions(&self, pane: u32) -> Option<RangeInclusive<u32>> {
        self.said(pane).1
    }

    /// In which version to talk to the server of a pane. None if it knows none of ours.
    #[must_use]
    pub fn version(&self, pane: u32) -> Option<u32> {
        sofya_wire::shared(&self.versions(pane)?)
    }

    /// For a server of another version, which can't be asked to.
    #[must_use]
    pub fn how_to_end(&self, pane: u32) -> String {
        self.said(pane).0.map_or_else(|| "pkill sofya-server".into(), |process| format!("kill {process}"))
    }

    /// How a pane is now. None when it's asleep, or when its server is of another version.
    #[must_use]
    pub fn status(&self, pane: u32) -> Option<Status> {
        self.status_within(pane, PATIENCE)
    }

    /// The same, for who has something better to do than to wait for a server that hangs.
    #[must_use]
    pub fn status_within(&self, pane: u32, patience: Duration) -> Option<Status> {
        self.ask(pane, &Request::Watch, patience, |reply| match reply {
            Reply::Status(status) => Some(*status),
            _ => None,
        })
    }

    /// How its shell is, for who wants to know more. None when it's asleep, or its server doesn't know how to say.
    #[must_use]
    pub fn details(&self, pane: u32) -> Option<Details> {
        self.details_within(pane, PATIENCE)
    }

    pub(crate) fn details_within(&self, pane: u32, patience: Duration) -> Option<Details> {
        self.version(pane).filter(|version| *version >= COMMANDS)?;
        self.ask(pane, &Request::Follow, patience, |reply| match reply {
            Reply::Details(details) => Some(*details),
            _ => None,
        })
    }

    /// The first answer that is one to this.
    fn ask<T>(
        &self,
        pane: u32,
        request: &Request,
        patience: Duration,
        answer: impl Fn(Reply) -> Option<T>,
    ) -> Option<T> {
        let mut stream = self.knock(pane).ok()??;
        stream.set_read_timeout(Some(patience)).ok()?;
        let mut question = vec![];
        pack(&Request::Hello(self.version(pane)?), &mut question).ok()?;
        pack(request, &mut question).ok()?;
        stream.write_all(&question).ok()?;
        let mut inbox = Inbox::default();
        loop {
            match inbox.take().ok()? {
                Some(reply) => {
                    if let Some(answer) = answer(reply) {
                        return Some(answer);
                    }
                }
                None if !inbox.fill(&mut stream).ok()? => return None,
                None => {}
            }
        }
    }

    /// Where the shell of a pane is, or whatever it runs instead. Where it was, if it's asleep.
    #[must_use]
    pub fn folder_of(&self, pane: &Pane) -> Option<PathBuf> {
        let now = self.process(pane.number).and_then(sofya_kernel::child).and_then(sofya_kernel::cwd);
        now.or_else(|| pane.folder.clone())
    }

    /// Starts a server for a pane, unless it has one, and waits for it to answer. The program is beside this one.
    pub fn start(&self, pane: &Pane, how: Start<'_>) -> io::Result<UnixStream> {
        let program = env::current_exe()?.canonicalize()?.with_file_name("sofya-server");
        self.start_with(&program, pane, how)
    }

    /// The same, with a server from elsewhere.
    pub fn start_with(&self, program: &Path, pane: &Pane, how: Start<'_>) -> io::Result<UnixStream> {
        let mut end = Instant::now() + PATIENCE;
        let mut helped = true;
        let mut server = self.spawn(program, pane, how, helped)?;
        loop {
            if let Some(stream) = self.knock(pane.number)? {
                server.let_go();
                return Ok(stream);
            }
            let left = server.left()?;
            let failed = left.is_some_and(|status| !status.success());
            // A late one that has the lock is only slow. While it's ended nobody else gets it, so there are never two.
            if let Some(asked) = server.asked()
                && (failed || asked.elapsed() > HELP)
                && let Some(lock) = self.idle(pane.number)?
            {
                server.give_up();
                drop(lock);
                // A window with no keychain, or that ends with a service, is better than none.
                helped = false;
                server = self.spawn(program, pane, how, helped)?;
                end = Instant::now() + PATIENCE;
                continue;
            }
            if failed || Instant::now() > end {
                let said = fs::read_to_string(self.place(pane.number).log).unwrap_or_default();
                return Err(io::Error::other(format!("sofya-server didn't answer: {}", said.trim())));
            }
            thread::sleep(MOMENT);
            if left.is_some() && self.knock(pane.number)?.is_none() {
                // It gave way to another, which has yet to answer or was on its way out.
                server = self.spawn(program, pane, how, helped)?;
            }
        }
    }

    /// The lock of a pane, when no server has it.
    fn idle(&self, pane: u32) -> io::Result<Option<fs::File>> {
        let lock = fs::File::options().create(true).truncate(false).write(true).open(self.place(pane).lock)?;
        Ok(flock(&lock, FlockOperation::NonBlockingLockExclusive).is_ok().then_some(lock))
    }

    /// `helped` tells whether to ask somebody else for it, where that's better.
    fn spawn(&self, program: &Path, pane: &Pane, how: Start<'_>, helped: bool) -> io::Result<Started> {
        let path = self.place(pane.number).log;
        let log = fs::File::create(&path)
            .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
        // Out of the app it has no name or reasons to show in a request for permission.
        let responsible = program.parent().is_some_and(|parent| parent.ends_with("Contents/MacOS"));
        #[cfg(target_os = "linux")]
        let apart = helped && crate::scope::is_needed();
        #[cfg(not(target_os = "linux"))]
        let apart = false;
        let command = |folder: Option<&Path>| {
            #[cfg(target_os = "linux")]
            let mut server = if apart { crate::scope::command(program) } else { Command::new(program) };
            #[cfg(not(target_os = "linux"))]
            let mut server = Command::new(program);
            server.args(responsible.then_some("--responsible")).arg("--pane").arg(pane.number.to_string());
            if let Some([cols, rows]) = how.size {
                server.arg("--size").arg(format!("{cols}x{rows}"));
            }
            server.args(how.command);
            server.stdin(Stdio::null()).stdout(Stdio::null());
            if let Some(folder) = folder {
                server.current_dir(folder);
            }
            if let Some(environment) = how.environment {
                server.env_clear().envs(environment.iter().map(|(name, value)| (name, value)));
            }
            // Or macOS keeps hundreds of megabytes ready for it, for good, after an image that took them.
            server.env("MallocLargeCache", "0");
            server
        };
        #[cfg(target_os = "macos")]
        if helped
            && how.from_afar
            && how.environment.is_some()
            && let Ok(job) = crate::login::Job::start(self.state(), &command(pane.folder.as_deref()), &path)
        {
            return Ok(Started::There { job, since: Instant::now() });
        }
        let spawn = |folder: Option<&Path>| command(folder).stderr(log.try_clone()?).spawn();
        // A folder may be gone, or not ours to enter any more, and a shell elsewhere is better than none.
        let server = spawn(pane.folder.as_deref()).or_else(|_| spawn(env::home_dir().as_deref()));
        if apart && server.is_err() {
            return self.spawn(program, pane, how, false); // there's no systemd-run, or it can't run
        }
        let server = server.map(|server| Started::Here(server, apart.then(Instant::now)));
        server.map_err(|error| io::Error::new(error.kind(), format!("sofya-server didn't start: {error}")))
    }

    /// Puts a pane to sleep: its shell ends, and it stays in the list. False if it slept already.
    pub fn sleep(&self, number: u32) -> io::Result<bool> {
        let Some(process) = self.process(number) else { return Ok(false) };
        self.keep_folder(number, process)?;
        self.end(number, process)?;
        Ok(true)
    }

    /// For the next shell of a pane, before the one that it has ends.
    pub(crate) fn keep_folder(&self, number: u32, process: u32) -> io::Result<()> {
        if let Some(folder) = sofya_kernel::child(process).and_then(sofya_kernel::cwd) {
            self.edit(number, |pane| {
                // One that isn't there now may be on a disk that comes back, and its shell began elsewhere.
                if pane.folder.as_ref().is_none_or(|before| before.is_dir()) {
                    pane.folder = Some(folder);
                }
            })?;
        }
        Ok(())
    }

    /// Ends the shell of a pane, if it's awake, and takes it off the list.
    pub fn kill(&self, number: u32) -> io::Result<()> {
        // In this order: a pane that sleeps can still be found, and a shell that's on no list can't.
        if let Some(process) = self.process(number) {
            self.end(number, process)?;
        }
        self.remove(number)
    }

    /// The shell hears that its terminal is gone. Returns when the server is, too, so that another can start.
    pub(crate) fn end(&self, number: u32, process: u32) -> io::Result<()> {
        let process = process.try_into().ok().and_then(Pid::from_raw);
        let process = process.ok_or_else(|| io::Error::other("a server has a strange number"))?;
        let _ = kill_process(process, Signal::TERM); // it fails when that one has just left
        let end = Instant::now() + PATIENCE;
        while self.knock(number)?.is_some() {
            if Instant::now() > end {
                return Err(io::Error::other(format!("%{number} doesn't want to end")));
            }
            thread::sleep(MOMENT / 5);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, socket};

    use super::*;

    /// Leaves a socket that nobody listens to, as a program that crashed does. Nobody ever listened to
    /// this one: a program that another test starts may get hold of a listener, and answer for it.
    fn abandon(path: &Path) {
        let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        bind(socket, &SocketAddrUnix::new(path).unwrap()).unwrap();
    }

    fn list(name: &str) -> List {
        List::at(&env::temp_dir().join(format!("sofya-{name}-{}", std::process::id()))).unwrap()
    }

    #[test]
    fn a_server_says_who_it_is_and_what_it_speaks() {
        let list = list("said");
        for (said, understood) in
            [("", (None, None)), ("123", (Some(123), None)), ("123 800 900", (Some(123), Some(800..=900)))]
        {
            fs::write(list.place(1).lock, said).unwrap();
            assert_eq!(list.said(1), understood, "{said:?}");
        }
        assert_eq!((list.version(1), list.how_to_end(1)), (None, "kill 123".into()), "from a day that has yet to come");
        fs::remove_dir_all(list.state()).unwrap();
    }

    #[test]
    fn a_number_counts_only_while_its_server_answers() {
        let list = list("answers");
        let place = list.place(1);
        fs::write(&place.lock, "123 1 1").unwrap();
        assert_eq!(list.process(1), None);
        abandon(&place.socket);
        assert_eq!(list.process(1), None, "it crashed, and left its socket");
        fs::remove_file(&place.socket).unwrap();
        let _listener = UnixListener::bind(&place.socket).unwrap();
        assert_eq!(list.process(1), Some(123));
        fs::remove_dir_all(list.state()).unwrap();
    }
}
