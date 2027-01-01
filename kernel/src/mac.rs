use std::{
    ffi::{CStr, OsString, c_char, c_int, c_void},
    fs::{File, Metadata},
    io::{self, Read},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{
            ffi::OsStringExt,
            fs::{MetadataExt, OpenOptionsExt},
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
    ptr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The PID of a running child of a process, or None if it has none.
///
/// # Errors
/// When this can't be found out now.
pub fn child(pid: u32) -> io::Result<Option<u32>> {
    let mut found = [0; 16];
    children(pid, &mut found)?;
    Ok(found.into_iter().find(|child| *child > 0).and_then(|child| child.try_into().ok()))
}

/// Finds as many as there's room for. The rest of `found` doesn't change.
fn children(pid: u32, found: &mut [c_int]) -> io::Result<()> {
    let pid = pid.try_into().map_err(io::Error::other)?;
    // SAFETY: it writes no more than there's room for.
    list(found, |to, room| unsafe { libc::proc_listchildpids(pid, to, room) })
}

/// The same for the processes of a group.
fn find_members(group: u32, found: &mut [c_int]) -> io::Result<()> {
    let group = group.try_into().map_err(io::Error::other)?;
    // SAFETY: it writes no more than there's room for.
    list(found, |to, room| unsafe { libc::proc_listpgrppids(group, to, room) })
}

/// Calls a function of the system that writes a list of processes, with where to and how many bytes there's room for.
fn list(found: &mut [c_int], write: impl FnOnce(*mut c_void, c_int) -> c_int) -> io::Result<()> {
    let room = c_int::try_from(size_of_val(found)).map_err(io::Error::other)?;
    // It returns 0 both if there's none and if it failed, and only `errno` tells which. SAFETY: it's this thread's own,
    // and always exists.
    let errno = unsafe { libc::__error() };
    // SAFETY: as above.
    unsafe { *errno = 0 };
    let written = write(found.as_mut_ptr().cast(), room);
    let error = io::Error::last_os_error();
    if written > 0 || [Some(0), Some(libc::ESRCH)].contains(&error.raw_os_error()) { Ok(()) } else { Err(error) }
}

/// The process that started this one, or that got it once that one ended. Only for a process of this user.
#[must_use]
pub fn parent(pid: u32) -> Option<u32> {
    Some(about(pid)?.pbi_ppid)
}

/// The foreground process group (`tcgetpgrp`) of the terminal of a process: what its user sees and types to.
#[must_use]
pub fn foreground(pid: u32) -> Option<u32> {
    let group = about(pid)?.e_tpgid;
    (group != 0).then_some(group) // a group has the number of its first process, which is never 0
}

/// Only for a process of this user.
fn about(pid: u32) -> Option<libc::proc_bsdinfo> {
    let mut about = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = c_int::try_from(size_of_val(&about)).ok()?;
    // SAFETY: it writes no more than the size says.
    let written =
        unsafe { libc::proc_pidinfo(pid.try_into().ok()?, libc::PROC_PIDTBSDINFO, 0, about.as_mut_ptr().cast(), size) };
    if written != size {
        return None;
    }
    // SAFETY: all of it was written, and any bits are valid for its numbers.
    Some(unsafe { about.assume_init() })
}

/// Only for a process of this user.
#[must_use]
pub fn began(pid: u32) -> Option<SystemTime> {
    let about = about(pid)?;
    let since = Duration::from_secs(about.pbi_start_tvsec) + Duration::from_micros(about.pbi_start_tvusec);
    UNIX_EPOCH.checked_add(since)
}

/// The processes on the same terminal as this one, which is included.
///
/// They may be of any user, and started by anyone. At most 64. Empty if it has no terminal, or isn't of this user.
#[must_use]
pub fn beside(pid: u32) -> Vec<u32> {
    /// `PROC_TTY_ONLY`: all processes of a terminal.
    const OF_TERMINAL: u32 = 3;
    let mut found: [c_int; 64] = [0; 64];
    let (Some(about), Ok(room)) = (about(pid), c_int::try_from(size_of_val(&found))) else { return vec![] };
    // SAFETY: it writes no more than there's room for.
    unsafe { libc::proc_listpids(OF_TERMINAL, about.e_tdev, found.as_mut_ptr().cast(), room) };
    // As in `child`, unused places are 0.
    found.into_iter().filter_map(|process| process.try_into().ok()).filter(|process| *process > 0).collect()
}

/// The file of the terminal of a process of this user, such as `/dev/ttys012`. None if that isn't a window's, as the
/// console.
///
/// `devname` would say it too. But it reads all of `/dev` each time, and while other terminals come and go, it may not
/// find one that is there: 3 times in 80,000, and the next time it did.
#[must_use]
pub fn terminal(pid: u32) -> Option<PathBuf> {
    let device = libc::dev_t::from_ne_bytes(about(pid)?.e_tdev.to_ne_bytes());
    let file = PathBuf::from(format!("/dev/ttys{:03}", libc::minor(device)));
    let is_it = |found: Metadata| found.rdev() == u64::from(device.cast_unsigned());
    file.metadata().is_ok_and(is_it).then_some(file)
}

/// Whether the program that reads the terminal of a process of this user takes each key as it comes, and shows it by
/// itself.
///
/// A shell does so while a line is typed at its prompt, but not while it runs one.
#[must_use]
pub fn takes_keys(pid: u32) -> bool {
    // Otherwise it could become the terminal of this program, or this could block until a line comes.
    let options = libc::O_NOCTTY | libc::O_NONBLOCK;
    let open = |terminal| File::options().read(true).custom_flags(options).open(terminal).ok();
    terminal(pid).and_then(open).is_some_and(|terminal| crate::takes_keys_from(&terminal))
}

/// At most 64.
#[must_use]
pub fn members(group: u32) -> Vec<u32> {
    let mut found = [0; 64];
    let _ = find_members(group, &mut found); // then there are none
    numbers(&found).collect()
}

/// As in `child`, unused places are 0.
fn numbers(found: &[c_int]) -> impl Iterator<Item = u32> {
    found.iter().filter_map(|process| u32::try_from(*process).ok()).filter(|process| *process > 0)
}

/// Whether all processes of a process group have ended, even if the kernel still has the group.
///
/// Each keeps its number until whoever started it asks how it ended, or launchd for an orphan. And the group may stay
/// for a moment after the last one is gone. On a busy Mac both take some hundredths of a second. False if it can't be
/// found out.
#[must_use]
pub fn all_ended(group: u32) -> bool {
    let (mut found, mut later) = ([0; 64], [0; 64]);
    find_members(group, &mut found).is_ok()
        && found.contains(&0) // or there may be more
        && numbers(&found).all(has_ended)
        // One of them may have started another and ended since the list was written.
        && find_members(group, &mut later).is_ok()
        && later.iter().all(|process| found.contains(process))
}

/// For a process of any user. The kernel tells nothing any more of one that has ended.
fn has_ended(pid: u32) -> bool {
    let mut about = MaybeUninit::<libc::proc_bsdshortinfo>::uninit();
    let (Ok(pid), Ok(room)) = (c_int::try_from(pid), c_int::try_from(size_of_val(&about))) else { return false };
    // SAFETY: it's this thread's own, and always exists.
    let errno = unsafe { libc::__error() };
    // SAFETY: as above.
    unsafe { *errno = 0 }; // or it could be of the call before
    // SAFETY: it writes no more than there's room for.
    let written = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDT_SHORTBSDINFO, 0, about.as_mut_ptr().cast(), room) };
    written <= 0 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// The process at the other end of a socket of this machine, as of when it connected.
#[must_use]
pub fn peer(stream: &UnixStream) -> Option<u32> {
    let mut peer: libc::pid_t = 0;
    let mut size = libc::socklen_t::try_from(size_of_val(&peer)).ok()?;
    let to = (&raw mut peer).cast();
    // SAFETY: the socket is open, and there's room for the number, as the size says.
    let failed =
        unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, to, &raw mut size) };
    if failed == 0 { peer.try_into().ok().filter(|peer| *peer != 0) } else { None }
}

/// The arguments (`argv`) of a process of this user, with its name first. `ps` can't be used, since it doesn't show
/// where one ends.
#[must_use]
pub fn arguments(pid: u32) -> Option<Vec<OsString>> {
    let mut question = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid.try_into().ok()?];
    // SAFETY: it only returns a number: the most bytes that the arguments of a program may take.
    let most = unsafe { libc::sysconf(libc::_SC_ARG_MAX) };
    let mut answer = vec![0_u8; usize::try_from(most).ok()?];
    let mut size = answer.len();
    // SAFETY: the question has three parts, `size` is how much there's room for, and nothing is changed in the system.
    let failed = unsafe {
        libc::sysctl(question.as_mut_ptr(), 3, answer.as_mut_ptr().cast(), &raw mut size, ptr::null_mut(), 0)
    };
    answer.truncate(size);
    if failed == 0 { split_arguments(&answer) } else { None }
}

/// The answer has the number of arguments, the path of the program, zeros up to an aligned address, and then the
/// arguments. After those comes the environment, which nobody asked for.
fn split_arguments(answer: &[u8]) -> Option<Vec<OsString>> {
    let (count, rest) = answer.split_first_chunk()?;
    let count = usize::try_from(c_int::from_ne_bytes(*count)).ok()?;
    let rest = &rest[rest.iter().position(|byte| *byte == 0)?..];
    let rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
    let arguments: Vec<_> =
        rest.split(|byte| *byte == 0).take(count).map(|one| OsString::from_vec(one.into())).collect();
    (arguments.len() == count).then_some(arguments)
}

unsafe extern "C" {
    /// No header has it. Browsers have asked it about their own processes for many years.
    fn sandbox_check(pid: c_int, operation: *const c_char, kind: c_int, ...) -> c_int;
}

/// Whether this process is in a sandbox, as what `sandbox-exec` starts. So is one that can't be looked at.
#[must_use]
pub fn is_confined(pid: u32) -> bool {
    // SAFETY: without an operation there's nothing more to read, and it only returns a number.
    pid.try_into().map_or(true, |pid| unsafe { sandbox_check(pid, ptr::null(), 0) } != 0)
}

#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0_u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?];
    let room = u32::try_from(path.len()).ok()?;
    // SAFETY: it writes no more than there's room for.
    let length = unsafe { libc::proc_pidpath(pid.try_into().ok()?, path.as_mut_ptr().cast(), room) };
    path.truncate(usize::try_from(length).ok()?);
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

/// Only for a process of this user.
#[must_use]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    let mut places = MaybeUninit::<libc::proc_vnodepathinfo>::uninit();
    let size = c_int::try_from(size_of_val(&places)).ok()?;
    // SAFETY: it writes no more than the size says.
    let written = unsafe {
        libc::proc_pidinfo(pid.try_into().ok()?, libc::PROC_PIDVNODEPATHINFO, 0, places.as_mut_ptr().cast(), size)
    };
    if written != size {
        return None;
    }
    // SAFETY: all of it was written, and any bits are valid for its numbers.
    let places = unsafe { places.assume_init() };
    let path = places.pvi_cdir.vip_path.as_flattened().iter().map(|byte| byte.to_ne_bytes()[0]);
    let path: Vec<u8> = path.take_while(|byte| *byte != 0).collect();
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

/// Makes sure that this file is on the disk before anything that is written later, to any file. This doesn't wait for
/// the disk, as `File::sync_all` does.
///
/// # Errors
/// When the disk refuses.
pub fn write_before(file: &File) -> io::Result<()> {
    // SAFETY: the file is open, and this takes no argument.
    let failed = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } == -1;
    if failed { file.sync_all() } else { Ok(()) } // not all disks can do this
}

/// Tells when files come to a folder or go, but not when their contents change.
#[derive(Debug)]
pub struct Changes {
    queue: OwnedFd,
    /// It has to stay open.
    _folder: File,
}

impl Changes {
    /// Begins to watch.
    ///
    /// # Errors
    /// When there's no such folder, or no more files can be opened.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let folder = File::open(folder)?;
        // SAFETY: it only returns a number.
        let queue = unsafe { libc::kqueue() };
        if queue == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was opened above, and nothing else owns it.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let wanted = libc::kevent {
            ident: usize::try_from(folder.as_raw_fd()).map_err(io::Error::other)?,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE,
            data: 0,
            udata: ptr::null_mut(),
        };
        // SAFETY: this adds one event, gives no room for others, and doesn't wait.
        let failed = unsafe { libc::kevent(queue.as_raw_fd(), &raw const wanted, 1, ptr::null_mut(), 0, ptr::null()) };
        if failed == -1 { Err(io::Error::last_os_error()) } else { Ok(Self { queue, _folder: folder }) }
    }

    /// Waits for the next change. Many at once count as one.
    ///
    /// # Errors
    /// When the system can't tell any more, which hasn't happened yet.
    pub fn wait(&self) -> io::Result<()> {
        let mut event = MaybeUninit::<libc::kevent>::uninit();
        loop {
            // SAFETY: there's room for the one event that it may write.
            let found =
                unsafe { libc::kevent(self.queue.as_raw_fd(), ptr::null(), 0, event.as_mut_ptr(), 1, ptr::null()) };
            if found != -1 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
}

unsafe extern "C" {
    /// See notify(3).
    fn notify_register_file_descriptor(name: *const c_char, fd: *mut c_int, flags: c_int, token: *mut c_int) -> u32;
}

/// Messages of the system, by their name, for those that subscribe to them.
#[derive(Debug)]
pub struct Notices(File);

impl Notices {
    /// The network has changed or came back.
    pub const NETWORK: &CStr = c"com.apple.system.config.network_change";

    /// Begins to listen.
    ///
    /// # Errors
    /// When the system has no room for one more.
    pub fn of(name: &CStr) -> io::Result<Self> {
        let (mut file, mut token) = (-1, 0);
        // SAFETY: the name ends in a zero, and there's room for the two numbers.
        let status = unsafe { notify_register_file_descriptor(name.as_ptr(), &raw mut file, 0, &raw mut token) };
        if status != 0 || file == -1 {
            return Err(io::Error::other(format!("notify: status {status}")));
        }
        // SAFETY: it was opened above, and nothing else owns it.
        Ok(Self(unsafe { File::from_raw_fd(file) }))
    }

    /// Waits for the next message.
    ///
    /// # Errors
    /// When no more will come.
    pub fn wait(&mut self) -> io::Result<()> {
        self.0.read_exact(&mut [0; size_of::<c_int>()])
    }
}

#[cfg(test)]
mod tests {
    use std::{
        os::{fd::AsFd as _, unix::process::CommandExt as _},
        process::Command,
        thread,
        time::Duration,
    };

    use super::*;

    /// To see `devname` miss one takes many terminals that come and go. A test that did so made the system refuse them to
    /// other programs, and hang.
    #[test]
    fn the_terminal_of_a_process_is_the_one_it_runs_on() {
        let (_controller, its) = pty_process::blocking::open().unwrap();
        let device = File::from(its.as_fd().try_clone_to_owned().unwrap()).metadata().unwrap().rdev();
        let mut shell = pty_process::blocking::Command::new("/bin/sleep").arg("60").spawn(its).unwrap();
        let file = terminal(shell.id());
        shell.kill().unwrap();
        shell.wait().unwrap();
        assert_eq!(file.unwrap().metadata().unwrap().rdev(), device);
        assert_eq!(terminal(shell.id()), None, "it's gone");
    }

    /// Until this process asks, both keep their numbers, as an orphan does until launchd has noticed.
    #[test]
    fn a_group_ended_though_nobody_asked_how() {
        let mut first = Command::new("true").process_group(0).spawn().unwrap();
        let group = first.id();
        let mut second = Command::new("sleep").arg("60").process_group(group.cast_signed()).spawn().unwrap();
        while !has_ended(group) {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!all_ended(group), "the second runs");
        assert_eq!(parent(second.id()), Some(std::process::id()));
        second.kill().unwrap();
        while !all_ended(group) {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(members(group).len(), 2, "their numbers are there");
        first.wait().unwrap();
        second.wait().unwrap();
        assert!(all_ended(group), "nobody is left in it, though it may still be there itself");
        assert!(!has_ended(1), "of another user, and it runs");
    }

    /// A shell may be ended because it has no child.
    #[test]
    fn a_failure_is_not_taken_for_no_child() {
        let own = std::process::id();
        assert!(children(own, &mut [0; 16]).is_ok());
        let error = children(own, &mut []).unwrap_err(); // as when the kernel has no memory
        assert_eq!(error.raw_os_error(), Some(libc::ENOMEM));
    }

    #[test]
    fn what_a_sandbox_holds_is_told_from_what_runs_beside_it() {
        assert!(!is_confined(1), "nothing holds launchd");
        // The fence of the tests is one too, and no other can begin inside it.
        if is_confined(std::process::id()) {
            return;
        }
        let mut free = Command::new("sleep").arg("60").spawn().unwrap();
        let rules = "(version 1)(allow default)(deny network*)";
        let mut held = Command::new("sandbox-exec").args(["-p", rules, "sleep", "60"]).spawn().unwrap();
        let end = SystemTime::now() + Duration::from_secs(10);
        while !is_confined(held.id()) {
            assert!(SystemTime::now() < end, "it's never in it");
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!is_confined(free.id()));
        for child in [&mut free, &mut held] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    #[test]
    fn an_answer_cut_short_is_none() {
        let answer = [&1_i32.to_ne_bytes()[..], b"/bin/sh\0\0\0sh\0A=1\0"].concat();
        assert_eq!(split_arguments(&answer), Some(vec!["sh".into()]));
        for length in [0, 3, 4, 8, 11, 13] {
            assert_eq!(split_arguments(&answer[..length]), None, "{length}");
        }
        let more = [&9_i32.to_ne_bytes()[..], b"/bin/sh\0sh\0"].concat();
        assert_eq!(split_arguments(&more), None);
    }
}
