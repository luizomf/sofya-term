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
use sofya_wire::{Activity, COMMANDS, Details, Inbox, REPORTED, Reply, Request, Status, TOUCHED, pack};

use crate::{List, Pane, Running, files, own_program};

const PATIENCE: Duration = Duration::from_secs(5);
const MOMENT: Duration = Duration::from_millis(5);
/// How long `launchd` or systemd may take to start a server. The first takes a third of a second, unless macOS holds
/// the server back, and the second some hundredths, unless its bus hangs.
const HELP: Duration = Duration::from_secs(2);
/// The errors when a server has just ended. A Mac gives the last one to a call that only sets a timeout.
const HAS_LEFT: [ErrorKind; 3] = [ErrorKind::BrokenPipe, ErrorKind::ConnectionReset, ErrorKind::InvalidInput];
/// The errors for having no more of something now. They say nothing about what was asked for.
const SPENT: [Errno; 5] = [Errno::MFILE, Errno::NFILE, Errno::NOMEM, Errno::NOBUFS, Errno::AGAIN];

/// Whether this program or the machine has no more files, memory or processes to give. That may be over in a moment,
/// and doesn't mean that anything has ended or is damaged.
#[must_use]
pub fn is_spent(error: &io::Error) -> bool {
    Errno::from_io_error(error).is_some_and(|error| SPENT.contains(&error))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Start<'a> {
    /// Empty for the user's shell.
    pub command: &'a [OsString],
    /// All its variables, or None for those of this program.
    pub environment: Option<&'a [(OsString, OsString)]>,
    /// The columns and rows. With them the shell starts at once, and otherwise with the first window.
    pub size: Option<[u16; 2]>,
    /// It's started through an ssh, and on a Mac it shouldn't stay in the session of that. Only for a server with its
    /// own `environment`.
    pub from_afar: bool,
}

enum Started {
    /// With the time when systemd was asked for it, if it was.
    Here(Child, Option<Instant>),
    /// Started by the login on the screen, which doesn't tell how it goes.
    #[cfg(target_os = "macos")]
    There { job: crate::login::Job, since: Instant },
}

impl Started {
    /// Its exit status, if it has ended and that is known.
    fn left(&mut self) -> io::Result<Option<ExitStatus>> {
        match self {
            Self::Here(server, _) => server.try_wait(),
            #[cfg(target_os = "macos")]
            Self::There { .. } => Ok(None),
        }
    }

    /// When systemd or `launchd` was asked for it. Either may not do it.
    const fn asked(&self) -> Option<Instant> {
        match self {
            Self::Here(_, asked) => *asked,
            #[cfg(target_os = "macos")]
            Self::There { since, .. } => Some(*since),
        }
    }

    /// Lets it go on by itself. Something has to wait for its end, or the system keeps its number until this program
    /// ends.
    fn let_go(self) {
        match self {
            Self::Here(mut server, _) => {
                let _ = thread::Builder::new().name("server".into()).spawn(move || server.wait());
            }
            #[cfg(target_os = "macos")]
            Self::There { .. } => {}
        }
    }

    /// Ends a server that is late, and has no shell yet.
    fn give_up(self) {
        match self {
            Self::Here(mut server, _) => {
                let _ = server.kill(); // it may have just ended
                let _ = server.wait();
            }
            #[cfg(target_os = "macos")]
            Self::There { job, .. } => job.give_up(),
        }
    }
}

impl List {
    /// A connection to the server of a pane. None if the pane is asleep. This never waits.
    ///
    ///  # Errors
    ///  When it can't be found out, and `WouldBlock` when the server is there but accepts nobody: it hangs, and the system's queue for it is full.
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

    /// A Mac never waits. If the queue is full it refuses, as if nobody was there. Without `sofya_kernel::connect`, a
    /// program that starts meanwhile would have a copy of this, and look like a window that never leaves.
    #[cfg(target_os = "macos")]
    fn reach(&self, pane: u32) -> io::Result<UnixStream> {
        match sofya_kernel::connect(&self.place(pane).socket) {
            Err(error) if error.kind() == ErrorKind::ConnectionRefused && self.is_held(pane)? => {
                Err(ErrorKind::WouldBlock.into())
            }
            reached => reached,
        }
    }

    /// Whether the last process that said it's the server of this pane still runs. If its number belongs to another by
    /// now, that one began later.
    #[cfg(target_os = "macos")]
    fn is_held(&self, pane: u32) -> io::Result<bool> {
        let said = match fs::metadata(self.place(pane).lock) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(false),
            lock => lock?.modified()?,
        };
        Ok(self.said(pane)?.0.and_then(sofya_kernel::began).is_some_and(|began| began <= said))
    }

    /// Whether it has a server, even if that accepts nobody.
    fn has_server(&self, pane: u32) -> io::Result<bool> {
        match self.knock(pane) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => Ok(true),
            knocked => knocked.map(|stream| stream.is_some()),
        }
    }

    /// The process of the server. None if the pane is asleep.
    ///
    /// A server that has ended leaves its number behind, which another program may have by now. Trying the lock would
    /// tell too, but a server that is just starting would then give up.
    ///
    ///  # Errors
    ///  When it can't be found out. Then the pane may be awake, and the caller has to expect that.
    pub fn process(&self, pane: u32) -> io::Result<Option<u32>> {
        if !self.has_server(pane)? {
            return Ok(None);
        }
        let process = self.said(pane)?.0;
        // If the pane has just left the list, the file with that number is gone too.
        if process.is_none() && self.place(pane).lock.try_exists()? {
            return Err(io::Error::other(format!("the server of %{pane} doesn't say which one it is")));
        }
        Ok(process)
    }

    /// The process of its shell, or of what runs instead, if it's awake.
    pub(crate) fn shell(&self, pane: u32) -> io::Result<Option<u32>> {
        self.process(pane)?.map_or(Ok(None), sofya_kernel::child)
    }

    /// Whether a pane is awake, to show it or to choose among several. If it can't be found out, it counts as awake.
    #[must_use]
    pub fn is_awake(&self, pane: u32) -> bool {
        !matches!(self.process(pane), Ok(None))
    }

    /// What a server wrote down when it started: its process, and the versions of the protocol that it speaks.
    fn said(&self, pane: u32) -> io::Result<(Option<u32>, Option<RangeInclusive<u32>>)> {
        let said = match fs::read_to_string(self.place(pane).lock) {
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            said => said?,
        };
        let mut numbers = said.split_whitespace().map_while(|word| word.parse().ok());
        Ok((numbers.next(), numbers.next().zip(numbers.next()).map(|(oldest, newest)| oldest..=newest)))
    }

    /// The versions of the protocol that the server of a pane speaks, known here or not. None if it never wrote them
    /// down.
    ///
    ///  # Errors
    ///  When the file can't be read.
    pub fn versions(&self, pane: u32) -> io::Result<Option<RangeInclusive<u32>>> {
        Ok(self.said(pane)?.1)
    }

    /// The version of the protocol to speak with the server of a pane. None if it knows none of ours.
    ///
    ///  # Errors
    ///  As above.
    pub fn version(&self, pane: u32) -> io::Result<Option<u32>> {
        Ok(self.versions(pane)?.and_then(|versions| sofya_wire::shared(&versions)))
    }

    /// The command that ends a server of another version, which can't be asked to end. None if its process isn't known,
    /// since any other command would end the servers of other panes too.
    ///
    ///  # Errors
    ///  As above.
    pub fn how_to_end(&self, pane: u32) -> io::Result<Option<String>> {
        Ok(self.said(pane)?.0.map(|process| format!("kill {process}")))
    }

    /// The state of a pane. None if it's asleep, or if its server speaks another version.
    ///
    ///  # Errors
    ///  When it can't be found out, or the server doesn't answer in time.
    pub fn status(&self, pane: u32) -> io::Result<Option<Status>> {
        self.status_within(pane, PATIENCE)
    }

    /// The same, for a caller that can't wait long for a server that hangs.
    ///
    ///  # Errors
    ///  As above.
    pub fn status_within(&self, pane: u32, patience: Duration) -> io::Result<Option<Status>> {
        self.ask(pane, &Request::Watch, patience, |reply| match reply {
            Reply::Status(status) => Some(*status),
            _ => None,
        })
    }

    /// More about its shell. None if it's asleep, or if its server is too old for this.
    ///
    ///  # Errors
    ///  As above.
    pub fn details(&self, pane: u32) -> io::Result<Option<Details>> {
        self.details_within(pane, PATIENCE)
    }

    /// The same, for a caller that can't wait long for a server that hangs.
    ///
    ///  # Errors
    ///  As above.
    pub fn details_within(&self, pane: u32, patience: Duration) -> io::Result<Option<Details>> {
        if self.version(pane)?.is_none_or(|version| version < COMMANDS) {
            return Ok(None);
        }
        self.ask(pane, &Request::Follow, patience, |reply| match reply {
            Reply::Details(details) | Reply::Reported { details, .. } => Some(*details),
            _ => None,
        })
    }

    /// The same, and whether it's a program there that says so about itself, as agents do.
    ///
    ///  # Errors
    ///  As above.
    pub fn reported(&self, pane: u32) -> io::Result<Option<(Details, bool)>> {
        if self.version(pane)?.is_none_or(|version| version < COMMANDS) {
            return Ok(None);
        }
        self.ask(pane, &Request::Follow, PATIENCE, |reply| match reply {
            Reply::Details(details) => Some((*details, false)),
            Reply::Reported { details, reports, .. } => Some((*details, reports)),
            _ => None,
        })
    }

    /// What a program there says about itself, as agents do. None if none does, and as in `details`.
    ///
    ///  # Errors
    ///  As above.
    pub fn told(&self, pane: u32) -> io::Result<Option<Activity>> {
        self.told_within(pane, PATIENCE)
    }

    /// The same, for a caller that can't wait long for a server that hangs.
    ///
    ///  # Errors
    ///  As above.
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
    ///  # Errors
    ///  As above.
    pub fn printed(&self, pane: u32) -> io::Result<Option<u64>> {
        if self.version(pane)?.is_none_or(|version| version < REPORTED) {
            return Ok(None);
        }
        self.ask(pane, &Request::Follow, PATIENCE, |reply| match reply {
            Reply::Reported { printed, .. } => Some(printed),
            _ => None,
        })
    }

    /// Whether a window or a command ever gave its shell anything. None as in `details`.
    ///
    ///  # Errors
    ///  As above.
    pub fn touched_within(&self, pane: u32, patience: Duration) -> io::Result<Option<bool>> {
        if self.version(pane)?.is_none_or(|version| version < TOUCHED) {
            return Ok(None);
        }
        self.ask(pane, &Request::Follow, patience, |reply| match reply {
            Reply::Touched(touched) => Some(touched),
            _ => None,
        })
    }

    /// The first reply that answers this request. None if there's no server, if it doesn't understand, or if it ends.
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

    /// The folder of the shell of a pane, or of whatever runs instead. If it's asleep, the last one.
    #[must_use]
    pub fn folder_of(&self, pane: &Pane) -> Option<PathBuf> {
        let now = self.shell(pane.number).ok().flatten().and_then(sofya_kernel::cwd);
        now.or_else(|| pane.folder.clone())
    }

    /// Starts a server for a pane, unless it has one, and waits until it answers. The program is in the same folder as
    /// this one.
    pub fn start(&self, pane: &Pane, how: Start<'_>) -> io::Result<UnixStream> {
        let program = own_program()?.with_file_name("sofya-server");
        self.start_with(&program, pane, how)
    }

    /// The same, with this program as the server.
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
                Err(error) if error.kind() == ErrorKind::WouldBlock => {} // it may be about to listen
                Err(error) => trouble = Some(error),                      // it may be there all the same
            }
            let left = server.left()?;
            let failed = left.is_some_and(|status| !status.success());
            // If a late one has the lock, it's only slow. While this has the lock no other server can start, so there
            // are never two.
            if let Some(asked) = server.asked()
                && (failed || asked.elapsed() > HELP)
                && let Ok(Some(lock)) = self.idle(pane.number)
            {
                server.give_up();
                drop(lock);
                // A window without a keychain, or that ends with a service, is better than none.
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
                return Err(io::Error::other(format!("sofya-server didn't answer: {}", self.complaint(pane.number))));
            }
            thread::sleep(MOMENT);
            if left.is_some() && matches!(self.has_server(pane.number), Ok(false)) {
                // It gave way to another one, which doesn't answer yet, or was about to end.
                server = self.spawn(program, pane, how, helped)?;
            }
        }
    }

    /// What the last server of a pane said went wrong. Empty if nothing did.
    #[must_use]
    pub fn complaint(&self, pane: u32) -> String {
        fs::read_to_string(self.place(pane).log).unwrap_or_default().trim().into()
    }

    /// The lock of a pane, if no server has it.
    fn idle(&self, pane: u32) -> io::Result<Option<fs::File>> {
        let lock = fs::File::options().create(true).truncate(false).write(true).open(self.place(pane).lock)?;
        Ok(flock(&lock, FlockOperation::NonBlockingLockExclusive).is_ok().then_some(lock))
    }

    /// `helped` says whether to have `launchd` or systemd start it, where that is better.
    fn spawn(&self, program: &Path, pane: &Pane, how: Start<'_>, helped: bool) -> io::Result<Started> {
        let path = self.place(pane.number).log;
        let tell = |error: io::Error| io::Error::new(error.kind(), format!("{}: {error}", path.display()));
        let log = fs::File::create(&path).map_err(|error| if is_spent(&error) { error } else { tell(error) })?;
        // Outside the app it has no name and no reasons to show when macOS asks the user for a permission.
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
            // Running the command again would begin another conversation, but somebody may come back for the one it
            // had. A command from elsewhere that types there needs it to run, and that one gives a size.
            let goes_on = how.size.is_none() && pane.conversation.is_some();
            server.args(if goes_on { &[] } else { how.command });
            server.stdin(Stdio::null()).stdout(Stdio::null());
            if let Some(folder) = folder {
                server.current_dir(folder);
            }
            if let Some(environment) = how.environment {
                server.env_clear().envs(environment.iter().map(|(name, value)| (name, value)));
            }
            // Otherwise, once an image took hundreds of megabytes, macOS keeps them for this process for good.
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
                // Another way would fail too, or give a shell that never has a keychain.
                Err(error) if is_spent(&error) => return Err(error),
                Err(_) => {} // nobody is logged in on the screen
            }
        }
        let spawn = |folder: Option<&Path>| sofya_kernel::start(command(folder).stderr(log.try_clone()?));
        // The folder may be gone, or closed to us by now, and a shell elsewhere is better than none. But if the machine
        // is only out of files or memory, the folder is fine, and a second try opens the shell there.
        let server = spawn(pane.folder.as_deref())
            .or_else(|error| if is_spent(&error) { Err(error) } else { spawn(env::home_dir().as_deref()) });
        if apart && server.as_ref().is_err_and(|error| !is_spent(error)) {
            return self.spawn(program, pane, how, false); // there's no systemd-run, or it can't run
        }
        let server = server.map(|server| Started::Here(server, apart.then(Instant::now)));
        let tell = |error: io::Error| io::Error::new(error.kind(), format!("sofya-server didn't start: {error}"));
        server.map_err(|error| if is_spent(&error) { error } else { tell(error) })
    }

    /// Puts a pane to sleep: its shell ends, and the pane stays in the list. False if it was asleep already.
    pub fn sleep(&self, number: u32) -> io::Result<bool> {
        let Some(process) = self.process(number)? else { return Ok(false) };
        self.sleep_from(number, process)?;
        Ok(true)
    }

    /// The same for a pane that has this server. If another one has it by now, that one goes on.
    pub fn sleep_from(&self, number: u32, server: u32) -> io::Result<()> {
        self.keep_folder(number, server)?;
        self.keep_conversation(number)?;
        self.end(number, server)
    }

    /// The process of the last server of a pane, which may have ended long ago. None if it never had one. It tells one
    /// sleep from the next.
    pub fn last_server(&self, number: u32) -> io::Result<Option<u32>> {
        Ok(self.said(number)?.0)
    }

    /// Writes down the conversation that somebody has there now. Its server also does this all the time, unless
    /// it's of an older version.
    pub fn keep_conversation(&self, number: u32) -> io::Result<()> {
        let shell = self.shell(number)?;
        let front = shell.and_then(sofya_kernel::foreground);
        let agent = front.and_then(|front| Some((Running::of(front)?, front)));
        if let Some(conversation) = agent.and_then(|(agent, process)| agent.conversation(process, shell)) {
            self.edit(number, |pane| pane.conversation = Some(conversation))?;
        }
        Ok(())
    }

    /// Writes down the folder of its shell, for the next one.
    pub(crate) fn keep_folder(&self, number: u32, process: u32) -> io::Result<()> {
        if let Some(folder) = sofya_kernel::child(process)?.and_then(sofya_kernel::cwd) {
            self.edit(number, |pane| {
                // A folder that isn't there now may be on a disk that comes back, and then this shell began elsewhere.
                if pane.folder.as_ref().is_none_or(|before| before.is_dir()) {
                    pane.folder = Some(folder);
                }
            })?;
        }
        Ok(())
    }

    /// Ends the shell of a pane, if it's awake, and takes the pane off the list.
    pub fn kill(&self, number: u32) -> io::Result<()> {
        // In this order, since a pane that is asleep can still be found, but a shell without a pane can't.
        let end = Instant::now() + PATIENCE;
        // Somebody may wake it meanwhile. A server that has just started doesn't answer yet, but has the lock. While
        // this has the lock, none can start.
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

    /// Ends a server, and with it the terminal of its shell. It returns when the server is gone, so that another can
    /// start.
    pub(crate) fn end(&self, number: u32, server: u32) -> io::Result<()> {
        let process = server.try_into().ok().and_then(Pid::from_raw);
        let process = process.ok_or_else(|| io::Error::other("a server has a strange number"))?;
        let _ = kill_process(process, Signal::TERM); // it may have just ended
        let end = Instant::now() + PATIENCE;
        // Somebody may wake the pane at that moment, and then another server answers.
        let is_there = || Ok(self.has_server(number)? && self.said(number)?.0.is_none_or(|said| said == server));
        loop {
            let late = Instant::now() > end;
            match is_there() {
                Ok(false) => return Ok(()),
                Ok(true) if late => return Err(io::Error::other(format!("%{number} doesn't want to end"))),
                Err(error) if late => return Err(error),
                _ => thread::sleep(MOMENT / 5), // it was told to end, and an error may be gone in a moment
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

    /// Leaves a socket without a listener, as a program that crashed does. Nothing has ever listened on it: a program
    /// that another test starts could have a copy of a listener, and answer for it.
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
            // As many have to wait as the system's queue holds.
            match list.knock(1) {
                Err(error) => break error,
                Ok(stream) => assert!(stream.is_some() && Instant::now() < end, "it's there, and hangs"),
            }
        };
        assert_eq!((refused.kind(), list.process(1).unwrap()), (ErrorKind::WouldBlock, Some(server.id())));
        let ended = thread::scope(|scope| {
            let ended = scope.spawn(move || {
                let ended = server.wait();
                drop(listener); // as when it ends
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

    /// A kill would end that program.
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
                let lock = list.idle(1).unwrap().unwrap(); // the next server is there, but not ready yet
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
        thread::spawn(move || while sofya_kernel::accept(&another).is_ok() {}); // otherwise its queue is full in a moment, and it refuses
        list.end(1, server.id()).unwrap();
        assert!(!server.wait().unwrap().success(), "it was told to");
        fs::remove_dir_all(list.state()).unwrap();
    }
}
