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
    io::Errno,
    process::{Pid, Signal, kill_process},
};
use sofya_wire::{Activity, COMMANDS, Details, Inbox, REPORTED, Reply, Request, Status, pack};

use crate::{Agent, List, Pane, files, own_program};

/// How long a server may take to start, or to leave.
const PATIENCE: Duration = Duration::from_secs(5);
const MOMENT: Duration = Duration::from_millis(5);
/// How long whoever starts one for us may take. The login of a Mac takes a third of a second, unless macOS holds it, and
/// systemd a few hundredths, unless its bus hangs.
const HELP: Duration = Duration::from_secs(2);
/// What the system says to who talks to a server that has just left. A Mac says the last to who only wants to change how to wait.
const HAS_LEFT: [ErrorKind; 3] = [ErrorKind::BrokenPipe, ErrorKind::ConnectionReset, ErrorKind::InvalidInput];
/// That there's no more of something now, which says nothing of what was asked for.
const SPENT: [Errno; 5] = [Errno::MFILE, Errno::NFILE, Errno::NOMEM, Errno::NOBUFS, Errno::AGAIN];

/// Whether this program or the machine has no more files, memory or processes to give now. It may in a moment, and nothing
/// ended or is damaged for that.
#[must_use]
pub fn is_spent(error: &io::Error) -> bool {
    Errno::from_io_error(error).is_some_and(|error| SPENT.contains(&error))
}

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
    /// A connection to the server of a pane. None when it's asleep, and `WouldBlock` when its server is there and lets nobody
    /// in: it hangs, and as many as the system keeps for it knocked before. This never waits.
    ///
    /// # Errors
    /// That one, and when nobody can tell.
    pub fn knock(&self, pane: u32) -> io::Result<Option<UnixStream>> {
        match self.reach(pane) {
            Ok(stream) => Ok(Some(stream)),
            Err(error) if [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind()) => Ok(None),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                Err(io::Error::new(ErrorKind::WouldBlock, format!("the server of %{pane} doesn't answer")))
            }
            Err(error) => Err(error),
        }
    }

    /// `UnixStream::connect` would wait for as long as the server hangs.
    #[cfg(target_os = "linux")]
    fn reach(&self, pane: u32) -> io::Result<UnixStream> {
        use rustix::net::{self, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        let stream = net::socket_with(AddressFamily::UNIX, SocketType::STREAM, flags, None)?;
        net::connect(&stream, &SocketAddrUnix::new(self.place(pane).socket)?)?;
        let stream = UnixStream::from(stream);
        stream.set_nonblocking(false)?;
        Ok(stream)
    }

    /// A Mac never waits, and refuses it as if nobody was there. A program that had this too would seem a window that never leaves.
    #[cfg(target_os = "macos")]
    fn reach(&self, pane: u32) -> io::Result<UnixStream> {
        match sofya_kernel::connect(&self.place(pane).socket) {
            Err(error) if error.kind() == ErrorKind::ConnectionRefused && self.is_held(pane)? => {
                Err(ErrorKind::WouldBlock.into())
            }
            reached => reached,
        }
    }

    /// Whether the process that said last that it's the server of this pane is still there. Another that got its number
    /// began after it said so.
    #[cfg(target_os = "macos")]
    fn is_held(&self, pane: u32) -> io::Result<bool> {
        let said = match fs::metadata(self.place(pane).lock) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            lock => lock?.modified()?,
        };
        Ok(self.said(pane)?.0.and_then(sofya_kernel::began).is_some_and(|began| began <= said))
    }

    /// Whether it has a server, even if that answers nobody.
    fn has_server(&self, pane: u32) -> io::Result<bool> {
        match self.knock(pane) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(true),
            knocked => knocked.map(|stream| stream.is_some()),
        }
    }

    /// The process of a server that is there: one that left leaves its number, which may be another program's
    /// by now. To try its lock would tell too, and make one that is just starting give up. None when the pane is asleep.
    ///
    /// # Errors
    /// When nobody can tell. It may be awake then, and whoever decides something about it has to count on that.
    pub fn process(&self, pane: u32) -> io::Result<Option<u32>> {
        if !self.has_server(pane)? {
            return Ok(None);
        }
        let process = self.said(pane)?.0;
        // One that has just left the list takes along what it said.
        if process.is_none() && self.place(pane).lock.try_exists()? {
            return Err(io::Error::other(format!("the server of %{pane} doesn't say which one it is")));
        }
        Ok(process)
    }

    /// The process of its shell, or of what runs instead, if it's awake.
    pub(crate) fn shell(&self, pane: u32) -> io::Result<Option<u32>> {
        self.process(pane)?.map_or(Ok(None), sofya_kernel::child)
    }

    /// Whether a pane is awake, for who shows it or chooses among them. One counts as awake while nobody can tell.
    #[must_use]
    pub fn is_awake(&self, pane: u32) -> bool {
        !matches!(self.process(pane), Ok(None))
    }

    /// Of a process that is there: which one, and the versions of the messages that it speaks, as it wrote them
    /// down.
    fn said(&self, pane: u32) -> io::Result<(Option<u32>, Option<RangeInclusive<u32>>)> {
        let said = match fs::read_to_string(self.place(pane).lock) {
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            said => said?,
        };
        let mut numbers = said.split_whitespace().map_while(|word| word.parse().ok());
        Ok((numbers.next(), numbers.next().zip(numbers.next()).map(|(oldest, newest)| oldest..=newest)))
    }

    /// Which versions of the messages the server of a pane speaks, known here or not. None if it never said.
    ///
    /// # Errors
    /// When what it said can't be read.
    pub fn versions(&self, pane: u32) -> io::Result<Option<RangeInclusive<u32>>> {
        Ok(self.said(pane)?.1)
    }

    /// In which version to talk to the server of a pane. None if it knows none of ours.
    ///
    /// # Errors
    /// As above.
    pub fn version(&self, pane: u32) -> io::Result<Option<u32>> {
        Ok(self.versions(pane)?.and_then(|versions| sofya_wire::shared(&versions)))
    }

    /// The command that ends a server of another version, which can't be asked to. None if it never said which process it is:
    /// any other command would end those of the other panes too.
    ///
    /// # Errors
    /// As above.
    pub fn how_to_end(&self, pane: u32) -> io::Result<Option<String>> {
        Ok(self.said(pane)?.0.map(|process| format!("kill {process}")))
    }

    /// How a pane is now. None when it's asleep, or when its server is of another version.
    ///
    /// # Errors
    /// When nobody can tell, or when its server doesn't answer in time.
    pub fn status(&self, pane: u32) -> io::Result<Option<Status>> {
        self.status_within(pane, PATIENCE)
    }

    /// The same, for who has something better to do than to wait for a server that hangs.
    ///
    /// # Errors
    /// As above.
    pub fn status_within(&self, pane: u32, patience: Duration) -> io::Result<Option<Status>> {
        self.ask(pane, &Request::Watch, patience, |reply| match reply {
            Reply::Status(status) => Some(*status),
            _ => None,
        })
    }

    /// How its shell is, for who wants to know more. None when it's asleep, or its server doesn't know how to say.
    ///
    /// # Errors
    /// As above.
    pub fn details(&self, pane: u32) -> io::Result<Option<Details>> {
        self.details_within(pane, PATIENCE)
    }

    pub(crate) fn details_within(&self, pane: u32, patience: Duration) -> io::Result<Option<Details>> {
        if self.version(pane)?.is_none_or(|version| version < COMMANDS) {
            return Ok(None);
        }
        self.ask(pane, &Request::Follow, patience, |reply| match reply {
            Reply::Details(details) | Reply::Reported { details, .. } => Some(*details),
            _ => None,
        })
    }

    /// What a program there says of itself, as agents do. None when none does, and as in `details`.
    ///
    /// # Errors
    /// As above.
    pub fn told_within(&self, pane: u32, patience: Duration) -> io::Result<Option<Activity>> {
        if self.version(pane)?.is_none_or(|version| version < REPORTED) {
            return Ok(None);
        }
        let told = self.ask(pane, &Request::Follow, patience, |reply| match reply {
            Reply::Reported { details, reports, .. } => Some(reports.then_some(details.activity)),
            _ => None,
        })?;
        Ok(told.flatten())
    }

    /// When something was last printed there, in milliseconds since 1970. None as in `details`.
    ///
    /// # Errors
    /// As above.
    pub fn printed(&self, pane: u32) -> io::Result<Option<u64>> {
        if self.version(pane)?.is_none_or(|version| version < REPORTED) {
            return Ok(None);
        }
        self.ask(pane, &Request::Follow, PATIENCE, |reply| match reply {
            Reply::Reported { printed, .. } => Some(printed),
            _ => None,
        })
    }

    /// The first answer that is one to this. None if there's nobody to ask, or nobody who understands, or if it leaves.
    fn ask<T>(
        &self,
        pane: u32,
        request: &Request,
        patience: Duration,
        answer: impl Fn(Reply) -> Option<T>,
    ) -> io::Result<Option<T>> {
        let Some(mut stream) = self.knock(pane)? else { return Ok(None) };
        let Some(version) = self.version(pane)? else { return Ok(None) };
        let mut question = vec![];
        pack(&Request::Hello(version), &mut question)?;
        pack(request, &mut question)?;
        match stream.set_read_timeout(Some(patience)).and_then(|()| stream.write_all(&question)) {
            Err(error) if HAS_LEFT.contains(&error.kind()) => return Ok(None),
            sent => sent?,
        }
        let mut inbox = Inbox::default();
        loop {
            match inbox.take()? {
                Some(reply) => {
                    if let Some(answer) = answer(reply) {
                        return Ok(Some(answer));
                    }
                }
                None if !inbox.fill(&mut stream)? => return Ok(None),
                None => {}
            }
        }
    }

    /// Where the shell of a pane is, or whatever it runs instead. Where it was, if it's asleep.
    #[must_use]
    pub fn folder_of(&self, pane: &Pane) -> Option<PathBuf> {
        let now = self.shell(pane.number).ok().flatten().and_then(sofya_kernel::cwd);
        now.or_else(|| pane.folder.clone())
    }

    /// Starts a server for a pane, unless it has one, and waits for it to answer. The program is beside this one.
    pub fn start(&self, pane: &Pane, how: Start<'_>) -> io::Result<UnixStream> {
        let program = own_program()?.with_file_name("sofya-server");
        self.start_with(&program, pane, how)
    }

    /// The same, with a server from elsewhere.
    pub fn start_with(&self, program: &Path, pane: &Pane, how: Start<'_>) -> io::Result<UnixStream> {
        let mut end = Instant::now() + PATIENCE;
        let mut helped = true;
        let mut server = self.spawn(program, pane, how, helped)?;
        let mut trouble = None;
        loop {
            match self.knock(pane.number) {
                Ok(Some(stream)) => {
                    server.let_go();
                    return Ok(stream);
                }
                Ok(None) => trouble = None,
                Err(error) if error.kind() == ErrorKind::WouldBlock => {} // it may only be about to listen
                Err(error) => trouble = Some(error),                      // it may be there, for who looks in a moment
            }
            let left = server.left()?;
            let failed = left.is_some_and(|status| !status.success());
            // A late one that has the lock is only slow. While it's ended nobody else gets it, so there are never two.
            if let Some(asked) = server.asked()
                && (failed || asked.elapsed() > HELP)
                && let Ok(Some(lock)) = self.idle(pane.number)
            {
                server.give_up();
                drop(lock);
                // A window with no keychain, or that ends with a service, is better than none.
                helped = false;
                server = self.spawn(program, pane, how, helped)?;
                end = Instant::now() + PATIENCE;
                continue;
            }
            if let Some(trouble) = trouble.take_if(|_| Instant::now() > end) {
                server.let_go();
                return Err(trouble);
            }
            if failed || Instant::now() > end {
                let said = fs::read_to_string(self.place(pane.number).log).unwrap_or_default();
                return Err(io::Error::other(format!("sofya-server didn't answer: {}", said.trim())));
            }
            thread::sleep(MOMENT);
            if left.is_some() && matches!(self.has_server(pane.number), Ok(false)) {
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
        let tell = |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", path.display()));
        let log = fs::File::create(&path).map_err(|error| if is_spent(&error) { error } else { tell(error) })?;
        // Out of the app it has no name or reasons to show in a request for permission.
        let responsible = program.parent().is_some_and(|parent| parent.ends_with("Contents/MacOS"));
        #[cfg(target_os = "linux")]
        let apart = helped && crate::scope::is_needed()?;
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
            // A command that runs again would begin another conversation, for somebody who comes back to the one it had. Whoever
            // types there from elsewhere counts on the command, and gives a size.
            let goes_on = how.size.is_none() && pane.conversation.is_some();
            server.args(if goes_on { &[] } else { how.command });
            server.stdin(Stdio::null()).stdout(Stdio::null());
            if let Some(folder) = folder {
                server.current_dir(folder);
            }
            if let Some(environment) = how.environment {
                server.env_clear().envs(environment.iter().map(|(name, value)| (name, value)));
            }
            // Or macOS keeps hundreds of megabytes ready for it, for good, after an image that took them.
            server.env("MallocLargeCache", "0");
            if let Some(files) = files::before() {
                server.env(files::NAME, files.to_string());
            }
            server
        };
        #[cfg(target_os = "macos")]
        if helped && how.from_afar && how.environment.is_some() {
            match crate::login::Job::start(self.state(), &command(pane.folder.as_deref()), &path) {
                Ok(job) => return Ok(Started::There { job, since: Instant::now() }),
                // Another way would come to the same, or to a shell that has no keychain for good.
                Err(error) if is_spent(&error) => return Err(error),
                Err(_) => {} // nobody is logged in there
            }
        }
        let spawn = |folder: Option<&Path>| sofya_kernel::start(command(folder).stderr(log.try_clone()?));
        // A folder may be gone, or not ours to enter any more, and a shell elsewhere is better than none. But not when the
        // folder is as good as ever, and whoever asks again gets a shell there.
        let server = spawn(pane.folder.as_deref())
            .or_else(|error| if is_spent(&error) { Err(error) } else { spawn(env::home_dir().as_deref()) });
        if apart && server.as_ref().is_err_and(|error| !is_spent(error)) {
            return self.spawn(program, pane, how, false); // there's no systemd-run, or it can't run
        }
        let server = server.map(|server| Started::Here(server, apart.then(Instant::now)));
        let tell = |error: io::Error| io::Error::new(error.kind(), format!("sofya-server didn't start: {error}"));
        server.map_err(|error| if is_spent(&error) { error } else { tell(error) })
    }

    /// Puts a pane to sleep: its shell ends, and it stays in the list. False if it slept already.
    pub fn sleep(&self, number: u32) -> io::Result<bool> {
        let Some(process) = self.process(number)? else { return Ok(false) };
        self.keep_folder(number, process)?;
        self.keep_conversation(number)?;
        self.end(number, process)?;
        Ok(true)
    }

    /// Writes down the conversation that somebody has there now. Its server does so too, as it goes, unless it's from
    /// before there was such a thing.
    pub fn keep_conversation(&self, number: u32) -> io::Result<()> {
        let shell = self.shell(number)?;
        let front = shell.and_then(sofya_kernel::foreground);
        let agent = front.and_then(|front| Some((Agent::of(front)?, front)));
        if let Some(conversation) = agent.and_then(|(agent, process)| agent.conversation(process)) {
            self.edit(number, |pane| pane.conversation = Some(conversation))?;
        }
        Ok(())
    }

    /// For the next shell of a pane, before the one that it has ends.
    pub(crate) fn keep_folder(&self, number: u32, process: u32) -> io::Result<()> {
        if let Some(folder) = sofya_kernel::child(process)?.and_then(sofya_kernel::cwd) {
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
        let end = Instant::now() + PATIENCE;
        // Somebody may wake it meanwhile. One that has only begun answers nobody yet, but it has the lock already, and
        // while that's held here none begins.
        let _lock = loop {
            if let Some(process) = self.process(number)? {
                self.end(number, process)?;
            } else if let Some(lock) = self.idle(number)? {
                break lock;
            }
            if Instant::now() > end {
                return Err(io::Error::other(format!("%{number} doesn't want to end")));
            }
            thread::sleep(MOMENT / 5);
        };
        self.remove(number)
    }

    /// The shell hears that its terminal is gone. Returns when the server is, too, so that another can start.
    pub(crate) fn end(&self, number: u32, server: u32) -> io::Result<()> {
        let process = server.try_into().ok().and_then(Pid::from_raw);
        let process = process.ok_or_else(|| io::Error::other("a server has a strange number"))?;
        let _ = kill_process(process, Signal::TERM); // it fails when that one has just left
        let end = Instant::now() + PATIENCE;
        // Somebody may wake it right then, and the one that answers is another.
        let is_there = || Ok(self.has_server(number)? && self.said(number)?.0.is_none_or(|said| said == server));
        loop {
            let late = Instant::now() > end;
            match is_there() {
                Ok(false) => return Ok(()),
                Ok(true) if late => return Err(io::Error::other(format!("%{number} doesn't want to end"))),
                Err(error) if late => return Err(error),
                _ => thread::sleep(MOMENT / 5), // it was told to, and whoever can't look now may in a moment
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, socket};

    use super::*;
    use crate::listen;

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
            assert_eq!(list.said(1).unwrap(), understood, "{said:?}");
            let end = understood.0.map(|process: u32| format!("kill {process}"));
            assert_eq!(list.how_to_end(1).unwrap(), end, "that one alone, or nothing");
        }
        assert_eq!(list.version(1).unwrap(), None, "from a day that has yet to come");
        fs::remove_dir_all(list.state()).unwrap();
    }

    #[test]
    fn a_number_counts_only_while_its_server_answers() {
        let list = list("answers");
        let place = list.place(1);
        fs::write(&place.lock, "123 1 1").unwrap();
        assert_eq!(list.process(1).unwrap(), None);
        abandon(&place.socket);
        assert_eq!(list.process(1).unwrap(), None, "it crashed, and left its socket");
        fs::remove_file(&place.socket).unwrap();
        let _listener = listen(&place.socket).unwrap();
        assert_eq!(list.process(1).unwrap(), Some(123));
        fs::remove_dir_all(list.state()).unwrap();
    }

    #[test]
    fn a_server_that_lets_nobody_in_is_there_until_its_process_is_gone() {
        let list = list("hangs");
        let place = list.place(1);
        let mut server = sofya_kernel::start(Command::new("cat").stdin(Stdio::piped()).stdout(Stdio::null())).unwrap();
        let waits = server.stdin.take();
        fs::write(&place.lock, format!("{} 1 1", server.id())).unwrap();
        let listener = listen(&place.socket).unwrap();
        let end = Instant::now() + PATIENCE;
        let refused = loop {
            // Those that wait already have to be as many as the system keeps.
            match list.knock(1) {
                Err(error) => break error,
                Ok(stream) => assert!(stream.is_some() && Instant::now() < end, "it's there, and hangs"),
            }
        };
        assert_eq!((refused.kind(), list.process(1).unwrap()), (ErrorKind::WouldBlock, Some(server.id())));
        let ended = thread::scope(|scope| {
            let ended = scope.spawn(move || {
                let ended = server.wait();
                drop(listener); // as it does when it leaves
                ended
            });
            list.kill(1).unwrap();
            drop(waits); // or it would go on, in no list
            ended.join().unwrap().unwrap()
        });
        assert_eq!(ended.signal(), Some(Signal::TERM.as_raw()));
        assert!(list.knock(1).unwrap().is_none() && list.process(1).unwrap().is_none());
        fs::remove_dir_all(list.state()).unwrap();
    }

    /// A kill would end it.
    #[test]
    fn a_program_that_got_the_number_of_a_server_is_none() {
        let list = list("number");
        let place = list.place(1);
        abandon(&place.socket);
        fs::write(&place.lock, format!("{} 1 1", std::process::id())).unwrap();
        let before = std::time::SystemTime::now() - Duration::from_hours(1);
        fs::File::options().write(true).open(&place.lock).unwrap().set_modified(before).unwrap();
        assert!(list.knock(1).unwrap().is_none() && list.process(1).unwrap().is_none());
        fs::remove_dir_all(list.state()).unwrap();
    }

    #[test]
    fn a_kill_ends_whoever_wakes_it_meanwhile_too() {
        let list = list("woken");
        let place = list.place(1);
        fs::write(&place.file, "{}").unwrap();
        let [mut first, mut second] =
            [(); 2].map(|()| sofya_kernel::start(Command::new("/bin/sleep").arg("20")).unwrap());
        let number = second.id();
        fs::write(&place.lock, format!("{} 1 1", first.id())).unwrap();
        let listener = listen(&place.socket).unwrap();
        let ended = thread::scope(|scope| {
            let servers = scope.spawn(|| {
                let first = first.wait().unwrap();
                let lock = list.idle(1).unwrap().unwrap(); // the next one is there, and not ready yet
                drop(listener);
                fs::remove_file(&place.socket).unwrap();
                thread::sleep(Duration::from_millis(200));
                fs::write(&place.lock, format!("{number} 1 1")).unwrap();
                let listener = listen(&place.socket).unwrap();
                let second = second.wait().unwrap();
                drop((listener, lock));
                [first, second].map(|ended| ended.signal())
            });
            list.kill(1).unwrap();
            assert!(!list.has(1).unwrap() && list.process(1).unwrap().is_none());
            servers.join().unwrap()
        });
        assert_eq!(ended, [Some(Signal::TERM.as_raw()); 2], "or its shell would go on, in no list");
        fs::remove_dir_all(list.state()).unwrap();
    }

    #[test]
    fn one_that_ended_is_gone_though_another_took_its_place() {
        let list = list("replaced");
        let place = list.place(1);
        let mut server = sofya_kernel::start(Command::new("/bin/sleep").arg("100")).unwrap();
        fs::write(&place.lock, "1 1 1").unwrap();
        let another = listen(&place.socket).unwrap();
        thread::spawn(move || while sofya_kernel::accept(&another).is_ok() {}); // or it's full in a moment, and refuses
        list.end(1, server.id()).unwrap();
        assert!(!server.wait().unwrap().success(), "it was told to");
        fs::remove_dir_all(list.state()).unwrap();
    }
}
