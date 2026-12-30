//! The questions as macOS takes them.

use std::{
    ffi::{CStr, OsString, c_char, c_int},
    fs::File,
    io::{self, Read},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::{ffi::OsStringExt, fs::OpenOptionsExt, net::UnixStream},
    },
    path::{Path, PathBuf},
    ptr,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The PID of a child of a process that still runs, or None if it has none.
///
/// # Errors
/// When nobody can tell now.
pub fn child(pid: u32) -> io::Result<Option<u32>> {
    let mut found = [0; 16];
    children(pid, &mut found)?;
    Ok(found.into_iter().find(|child| *child > 0).and_then(|child| child.try_into().ok()))
}

/// As many as there's room for. The rest of it stays as it was.
fn children(pid: u32, found: &mut [c_int]) -> io::Result<()> {
    let pid = pid.try_into().map_err(io::Error::other)?;
    let room = c_int::try_from(size_of_val(found)).map_err(io::Error::other)?;
    // It returns 0 both when there's none and when it failed, and only `errno` tells which.
    // SAFETY: it's this thread's own, and always there.
    let errno = unsafe { libc::__error() };
    // SAFETY: as above.
    unsafe { *errno = 0 };
    // SAFETY: it writes no more than the room there is.
    let written = unsafe { libc::proc_listchildpids(pid, found.as_mut_ptr().cast(), room) };
    let error = io::Error::last_os_error();
    if written > 0 || [Some(0), Some(libc::ESRCH)].contains(&error.raw_os_error()) { Ok(()) } else { Err(error) }
}

/// The foreground process group (`tcgetpgrp`) of the terminal of a process: what its user sees, and types to.
#[must_use]
pub fn foreground(pid: u32) -> Option<u32> {
    let group = about(pid)?.e_tpgid;
    (group != 0).then_some(group) // the first of a group gives it its number
}

/// Of a process of this user.
fn about(pid: u32) -> Option<libc::proc_bsdinfo> {
    let mut about = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = c_int::try_from(size_of_val(&about)).ok()?;
    // SAFETY: it writes no more than the size of what it's asked for.
    let written =
        unsafe { libc::proc_pidinfo(pid.try_into().ok()?, libc::PROC_PIDTBSDINFO, 0, about.as_mut_ptr().cast(), size) };
    if written != size {
        return None;
    }
    // SAFETY: all of it was written, and it's numbers, for which any bits will do.
    Some(unsafe { about.assume_init() })
}

/// When a process of this user began.
#[must_use]
pub fn began(pid: u32) -> Option<SystemTime> {
    let about = about(pid)?;
    let since = Duration::from_secs(about.pbi_start_tvsec) + Duration::from_micros(about.pbi_start_tvusec);
    UNIX_EPOCH.checked_add(since)
}

/// The processes that have the same terminal as this one, which is one of them.
///
/// They're of any user, and whoever started them. Not all if there are more than 64, and none if it has no terminal or isn't of this user.
#[must_use]
pub fn beside(pid: u32) -> Vec<u32> {
    /// By their terminal (`PROC_TTY_ONLY`).
    const OF_TERMINAL: u32 = 3;
    let mut found: [c_int; 64] = [0; 64];
    let (Some(about), Ok(room)) = (about(pid), c_int::try_from(size_of_val(&found))) else { return vec![] };
    // SAFETY: it writes no more than the room there is.
    unsafe { libc::proc_listpids(OF_TERMINAL, about.e_tdev, found.as_mut_ptr().cast(), room) };
    // As in `child`, those it didn't fill are 0.
    found.into_iter().filter_map(|process| process.try_into().ok()).filter(|process| *process > 0).collect()
}

/// The file of the terminal of a process of this user, such as `/dev/ttys012`.
#[must_use]
pub fn terminal(pid: u32) -> Option<PathBuf> {
    unsafe extern "C" {
        fn devname_r(device: libc::dev_t, kind: libc::mode_t, name: *mut c_char, room: c_int) -> *mut c_char;
    }
    let device = libc::dev_t::from_ne_bytes(about(pid)?.e_tdev.to_ne_bytes());
    let mut name = [0_u8; 64];
    let room = c_int::try_from(name.len()).ok()?;
    // SAFETY: it writes no more than the room there is.
    let found = unsafe { devname_r(device, libc::S_IFCHR, name.as_mut_ptr().cast(), room) };
    if found.is_null() {
        return None;
    }
    let name = CStr::from_bytes_until_nul(&name).ok()?.to_str().ok()?;
    Some(Path::new("/dev").join(name))
}

/// Whether whoever reads the terminal of a process of this user takes each key as it comes, and shows it by itself.
///
/// That's how a shell has it while a line is typed at its prompt, and not while it runs one.
#[must_use]
pub fn takes_keys(pid: u32) -> bool {
    // Or it could become the terminal of this program, or wait for a line that isn't there.
    let options = libc::O_NOCTTY | libc::O_NONBLOCK;
    let open = |terminal| File::options().read(true).custom_flags(options).open(terminal).ok();
    terminal(pid).and_then(open).is_some_and(|terminal| crate::takes_keys_from(&terminal))
}

/// The processes of a process group.
#[must_use]
pub fn members(group: u32) -> Vec<u32> {
    let mut found: [c_int; 64] = [0; 64];
    let (Ok(group), Ok(room)) = (c_int::try_from(group), c_int::try_from(size_of_val(&found))) else { return vec![] };
    // SAFETY: it writes no more than the room there is.
    unsafe { libc::proc_listpgrppids(group, found.as_mut_ptr().cast(), room) };
    // As in `child`, those it didn't fill are 0.
    found.into_iter().filter_map(|process| process.try_into().ok()).filter(|process| *process > 0).collect()
}

/// Whether all processes of a process group ended, though their numbers may still be there. launchd leaves none of those
/// that lost their parent, so whoever asks the kernel for the group knows already.
#[must_use]
pub const fn all_ended(_group: u32) -> bool {
    false
}

/// The process at the other end of a socket of this machine, as it was when it connected.
#[must_use]
pub fn peer(stream: &UnixStream) -> Option<u32> {
    let mut peer: libc::pid_t = 0;
    let mut size = libc::socklen_t::try_from(size_of_val(&peer)).ok()?;
    let to = (&raw mut peer).cast();
    // SAFETY: the socket is open, and there's room for the number, of the size that it's told.
    let failed =
        unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_LOCAL, libc::LOCAL_PEERPID, to, &raw mut size) };
    if failed == 0 { peer.try_into().ok().filter(|peer| *peer != 0) } else { None }
}

/// The arguments (`argv`) that a process of this user was started with, its own name first, each part as it
/// was given: what `ps` prints doesn't say where one ends.
#[must_use]
pub fn arguments(pid: u32) -> Option<Vec<OsString>> {
    let mut question = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid.try_into().ok()?];
    // SAFETY: it only answers with a number: how long all the arguments of a program may be.
    let most = unsafe { libc::sysconf(libc::_SC_ARG_MAX) };
    let mut answer = vec![0_u8; usize::try_from(most).ok()?];
    let mut size = answer.len();
    // SAFETY: the question has three parts, `size` is how much there's room for, and nothing is set.
    let failed = unsafe {
        libc::sysctl(question.as_mut_ptr(), 3, answer.as_mut_ptr().cast(), &raw mut size, ptr::null_mut(), 0)
    };
    answer.truncate(size);
    if failed == 0 { split_arguments(&answer) } else { None }
}

/// How many there are, the file that runs, as many nulls as it takes to align what follows, and then the
/// arguments. After them comes the environment, which is nobody's business.
fn split_arguments(answer: &[u8]) -> Option<Vec<OsString>> {
    let (count, rest) = answer.split_first_chunk()?;
    let count = usize::try_from(c_int::from_ne_bytes(*count)).ok()?;
    let rest = &rest[rest.iter().position(|byte| *byte == 0)?..];
    let rest = &rest[rest.iter().position(|byte| *byte != 0)?..];
    let arguments: Vec<_> =
        rest.split(|byte| *byte == 0).take(count).map(|one| OsString::from_vec(one.into())).collect();
    (arguments.len() == count).then_some(arguments)
}

/// The path of the executable that a process runs.
#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0_u8; usize::try_from(libc::PROC_PIDPATHINFO_MAXSIZE).ok()?];
    let room = u32::try_from(path.len()).ok()?;
    // SAFETY: it writes no more than the room there is.
    let length = unsafe { libc::proc_pidpath(pid.try_into().ok()?, path.as_mut_ptr().cast(), room) };
    path.truncate(usize::try_from(length).ok()?);
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

/// The current working directory of a process of this user.
#[must_use]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    let mut places = MaybeUninit::<libc::proc_vnodepathinfo>::uninit();
    let size = c_int::try_from(size_of_val(&places)).ok()?;
    // SAFETY: it writes no more than the size of what it's asked for.
    let written = unsafe {
        libc::proc_pidinfo(pid.try_into().ok()?, libc::PROC_PIDVNODEPATHINFO, 0, places.as_mut_ptr().cast(), size)
    };
    if written != size {
        return None;
    }
    // SAFETY: all of it was written, and it's numbers, for which any bits will do.
    let places = unsafe { places.assume_init() };
    let path = places.pvi_cdir.vip_path.as_flattened().iter().map(|byte| byte.to_ne_bytes()[0]);
    let path: Vec<u8> = path.take_while(|byte| *byte != 0).collect();
    (!path.is_empty()).then(|| OsString::from_vec(path).into())
}

/// Has what was written to this file reach the disk before anything that's written later, to any file. It
/// doesn't wait for the disk, as `File::sync_all` does.
///
/// # Errors
/// When the disk refuses.
pub fn write_before(file: &File) -> io::Result<()> {
    // SAFETY: the file is open, and nothing else is given.
    let failed = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_BARRIERFSYNC) } == -1;
    if failed { file.sync_all() } else { Ok(()) } // not every disk can
}

/// What happens to the files of a folder: that some come or go, and not what's written in them.
#[derive(Debug)]
pub struct Changes {
    queue: OwnedFd,
    /// It has to stay open.
    _folder: File,
}

impl Changes {
    /// From now on.
    ///
    /// # Errors
    /// When there's no such folder, or no more files may be open.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let folder = File::open(folder)?;
        // SAFETY: it only returns a number.
        let queue = unsafe { libc::kqueue() };
        if queue == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was opened above, and nobody else has it.
        let queue = unsafe { OwnedFd::from_raw_fd(queue) };
        let wanted = libc::kevent {
            ident: usize::try_from(folder.as_raw_fd()).map_err(io::Error::other)?,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags: libc::NOTE_WRITE,
            data: 0,
            udata: ptr::null_mut(),
        };
        // SAFETY: there's one event to add, no room for any to come out, and no time to wait.
        let failed = unsafe { libc::kevent(queue.as_raw_fd(), &raw const wanted, 1, ptr::null_mut(), 0, ptr::null()) };
        if failed == -1 { Err(io::Error::last_os_error()) } else { Ok(Self { queue, _folder: folder }) }
    }

    /// Waits for the next one. Many that come together count as one.
    ///
    /// # Errors
    /// When the system has a reason not to tell, which it never gave.
    pub fn wait(&self) -> io::Result<()> {
        let mut event = MaybeUninit::<libc::kevent>::uninit();
        loop {
            // SAFETY: there's room for the one event that it may write, which nobody reads.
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

/// What programs of the system tell to whoever wants to know, by a name.
#[derive(Debug)]
pub struct Notices(File);

impl Notices {
    /// The network is another, or came back.
    pub const NETWORK: &CStr = c"com.apple.system.config.network_change";

    /// From now on.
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
        // SAFETY: it was opened above, and nobody else has it.
        Ok(Self(unsafe { File::from_raw_fd(file) }))
    }

    /// Waits for the next one.
    ///
    /// # Errors
    /// When there won't be any more.
    pub fn wait(&mut self) -> io::Result<()> {
        self.0.read_exact(&mut [0; size_of::<c_int>()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// That there's no child is why a shell may be ended.
    #[test]
    fn a_failure_is_not_taken_for_no_child() {
        let own = std::process::id();
        assert!(children(own, &mut [0; 16]).is_ok());
        let error = children(own, &mut []).unwrap_err(); // as when the kernel has no memory
        assert_eq!(error.raw_os_error(), Some(libc::ENOMEM));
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
