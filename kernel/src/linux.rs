//! The same questions as in `mac.rs`, for Linux, where `/proc` has all of it.

use std::{
    cell::RefCell,
    collections::HashMap,
    ffi::{CString, OsStr, OsString},
    fs::{self, File},
    io::{self, Read as _},
    mem,
    os::{
        fd::{AsRawFd as _, FromRawFd as _},
        unix::{
            ffi::{OsStrExt, OsStringExt},
            fs::OpenOptionsExt,
            net::UnixStream,
        },
    },
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The major number of the terminals in `/dev/pts`.
const PTS: u32 = 136;

/// The parts of `/proc/PID/stat` that are needed here.
struct Stat {
    /// A zombie: it only waits for its parent to ask how it ended.
    ended: bool,
    parent: u32,
    group: u32,
    terminal: Option<i32>,
    /// The foreground process group of its terminal.
    foreground: Option<u32>,
    /// In clock ticks since the machine started.
    began: u64,
}

fn stat(pid: u32) -> Option<Stat> {
    look(pid).ok().flatten()
}

/// The same, or an error if it can't be found out now, as when this program can open no more files. None if the process
/// is gone, or this user may not see it.
fn look(pid: u32) -> io::Result<Option<Stat>> {
    match fs::read(format!("/proc/{pid}/stat")) {
        Err(error) if [io::ErrorKind::NotFound, io::ErrorKind::PermissionDenied].contains(&error.kind()) => Ok(None),
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(None), // it ended while this read it
        // The kernel cuts long names at a number of bytes, which may be in the middle of a letter.
        stat => Ok(parse(&String::from_utf8_lossy(&stat?))),
    }
}

/// The second part is a name in parentheses, which may itself have parentheses and spaces.
fn parse(stat: &str) -> Option<Stat> {
    let mut rest = stat.rsplit_once(')')?.1.split_whitespace();
    let ended = matches!(rest.next()?, "Z" | "X");
    let parent = rest.next()?.parse().ok()?;
    let group = rest.next()?.parse().ok()?;
    let terminal = rest.nth(1)?.parse().ok().filter(|terminal| *terminal != 0); // after its session
    let foreground = rest.next()?.parse().ok().filter(|group| *group > 0);
    let began = rest.nth(13)?.parse().ok()?;
    Some(Stat { ended, parent, group, terminal, foreground, began })
}

/// When a process began, to about a second. None if it has ended, even if its number still exists: see `all_ended`.
#[must_use]
pub fn began(pid: u32) -> Option<SystemTime> {
    let ticks = stat(pid).filter(|stat| !stat.ended)?.began;
    // SAFETY: it only returns a number.
    let in_a_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let machine = fs::read_to_string("/proc/stat").ok()?;
    let machine: u64 = machine.lines().find_map(|line| line.strip_prefix("btime "))?.trim().parse().ok()?;
    UNIX_EPOCH.checked_add(Duration::from_secs(machine + ticks.checked_div(in_a_second)?))
}

/// All processes, the oldest first, unless the numbers have started over.
fn processes() -> io::Result<Vec<u32>> {
    let entries = fs::read_dir("/proc")?.collect::<io::Result<Vec<_>>>()?;
    let mut found: Vec<_> = entries.iter().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect();
    found.sort_unstable();
    Ok(found)
}

/// All processes for which this is so. An error if one can't be looked at, since it could be one of them.
fn those(is_so: impl Fn(Stat) -> bool) -> io::Result<Vec<u32>> {
    let mut found = processes()?;
    let mut trouble = Ok(());
    found.retain(|process| match look(*process) {
        Ok(stat) => stat.is_some_and(&is_so),
        Err(error) => {
            trouble = Err(error);
            false
        }
    });
    trouble.map(|()| found)
}

/// The PID of a running child of a process, or None if it has none.
///
/// # Errors
/// When this can't be found out now.
pub fn child(pid: u32) -> io::Result<Option<u32>> {
    Ok(those(|stat| stat.parent == pid)?.first().copied())
}

/// The process that started this one, or that got it once that one ended.
#[must_use]
pub fn parent(pid: u32) -> Option<u32> {
    Some(stat(pid)?.parent)
}

/// The foreground process group (`tcgetpgrp`) of the terminal of a process: what its user sees and types to.
#[must_use]
pub fn foreground(pid: u32) -> Option<u32> {
    stat(pid)?.foreground
}

/// The processes on the same terminal as this one, which is included.
///
/// They may be of any user, and started by anyone. Empty if it has no terminal, or if one of the processes can't be
/// looked at.
#[must_use]
pub fn beside(pid: u32) -> Vec<u32> {
    let Some(terminal) = stat(pid).and_then(|stat| stat.terminal) else { return vec![] };
    those(|stat| stat.terminal == Some(terminal)).unwrap_or_default()
}

/// The file of the terminal of a process, such as `/dev/pts/12`. None if that isn't a window's, as the console.
#[must_use]
pub fn terminal(pid: u32) -> Option<PathBuf> {
    let [major, minor] = split(stat(pid)?.terminal?);
    (major == PTS).then(|| format!("/dev/pts/{minor}").into())
}

/// The major and the minor number of a terminal, as `/proc` encodes them.
const fn split(terminal: i32) -> [u32; 2] {
    let terminal = terminal.cast_unsigned();
    [terminal >> 8 & 0xfff, terminal >> 12 & 0xf_ff00 | terminal & 0xff]
}

/// Whether the program that reads the terminal of a process of this user takes each key as it comes, and shows it by
/// itself.
///
/// A shell does so while a line is typed at its prompt, but not while it runs one.
#[must_use]
pub fn takes_keys(pid: u32) -> bool {
    // Otherwise it could become the terminal of this program, or this could block until a line comes.
    let options = libc::O_NOCTTY | libc::O_NONBLOCK;
    let terminal = File::options().read(true).custom_flags(options).open(format!("/proc/{pid}/fd/0"));
    terminal.is_ok_and(|terminal| crate::takes_keys_from(&terminal))
}

#[must_use]
pub fn members(group: u32) -> Vec<u32> {
    those(|stat| stat.group == group).unwrap_or_default()
}

/// Whether all processes of a process group have ended, even if their numbers still exist. In a container whose first
/// process never waits for orphans, they do for good.
///
/// This is asked for each key and each output. So it remembers one process that runs, and only looks at all processes
/// of the machine again once that is gone. False if it can't be found out.
#[must_use]
pub fn all_ended(group: u32) -> bool {
    thread_local!(static RUNNING: RefCell<HashMap<u32, u32>> = RefCell::default());
    let runs = |process: &u32| stat(*process).is_some_and(|stat| stat.group == group && !stat.ended);
    RUNNING.with_borrow_mut(|running| {
        let known = running.remove(&group).unwrap_or(group); // usually the first one still runs
        let all = || those(|stat| stat.group == group && !stat.ended).map(|all| all.first().copied());
        let found = Some(known).filter(runs).map_or_else(all, |known| Ok(Some(known)));
        running.extend(found.as_ref().ok().copied().flatten().map(|process| (group, process)));
        matches!(found, Ok(None))
    })
}

/// The process at the other end of a socket of this machine, as of when it connected.
#[must_use]
pub fn peer(stream: &UnixStream) -> Option<u32> {
    let mut peer = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = libc::socklen_t::try_from(size_of_val(&peer)).ok()?;
    let to = (&raw mut peer).cast();
    // SAFETY: the socket is open, and there's room for the three numbers, as the size says.
    let failed =
        unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, to, &raw mut size) };
    if failed == 0 { peer.pid.try_into().ok().filter(|peer| *peer != 0) } else { None }
}

/// The arguments (`argv`) of a process of this user, with its name first.
#[must_use]
pub fn arguments(pid: u32) -> Option<Vec<OsString>> {
    let said = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let said = said.strip_suffix(&[0])?; // a process that is gone, or one of the kernel, has none
    Some(said.split(|byte| *byte == 0).map(|one| OsString::from_vec(one.into())).collect())
}

/// Whether this process is in a sandbox of macOS. There's nothing like it here: a container has processes of its own.
#[must_use]
pub const fn is_confined(_pid: u32) -> bool {
    false
}

#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?.into_os_string();
    let path = path.as_bytes();
    // The file was replaced since the process began.
    Some(OsStr::from_bytes(path.strip_suffix(b" (deleted)").unwrap_or(path)).into())
}

/// The current working directory of a process of this user.
#[must_use]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// Makes sure that this file is on the disk before anything that is written later, to any file.
///
/// # Errors
/// When the disk refuses.
pub fn write_before(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// Tells when files come to a folder or go, but not when their contents change.
#[derive(Debug)]
pub struct Changes(File);

impl Changes {
    /// Begins to watch.
    ///
    /// # Errors
    /// When there's no such folder, or this user watches too many.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let folder = CString::new(folder.as_os_str().as_bytes())?;
        // SAFETY: it only returns a number.
        let watch = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if watch == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was opened above, and nothing else owns it.
        let watch = unsafe { File::from_raw_fd(watch) };
        let wanted = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVE;
        // SAFETY: the path ends in a zero, and lives until this returns.
        let failed = unsafe { libc::inotify_add_watch(watch.as_raw_fd(), folder.as_ptr(), wanted) } == -1;
        if failed { Err(io::Error::last_os_error()) } else { Ok(Self(watch)) }
    }

    /// Waits for the next change. Many at once count as one.
    ///
    /// # Errors
    /// When the system can't tell any more.
    pub fn wait(&self) -> io::Result<()> {
        loop {
            // Which files changed doesn't matter here.
            match (&self.0).read(&mut [0; 4096]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => return read.map(drop),
            }
        }
    }
}

/// Messages of the kernel for those that subscribe to them.
#[derive(Debug)]
pub struct Notices(File);

impl Notices {
    /// The network has changed or came back: an address of this machine, or the way out of it.
    pub const NETWORK: u32 =
        (libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV4_ROUTE | libc::RTMGRP_IPV6_IFADDR | libc::RTMGRP_IPV6_ROUTE)
            as u32;

    /// Begins to listen.
    ///
    /// # Errors
    /// When the kernel refuses, as in some containers.
    pub fn of(groups: u32) -> io::Result<Self> {
        // SAFETY: it only returns a number.
        let socket =
            unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE) };
        if socket == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was opened above, and nothing else owns it.
        let socket = unsafe { File::from_raw_fd(socket) };
        // SAFETY: zero is valid for each of its numbers, and means any address.
        let mut address: libc::sockaddr_nl = unsafe { mem::zeroed() };
        address.nl_family = u16::try_from(libc::AF_NETLINK).unwrap_or_default();
        address.nl_groups = groups;
        let length = u32::try_from(size_of_val(&address)).unwrap_or_default();
        // SAFETY: the address lives until this returns, and its length is right.
        let failed = unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), length) } == -1;
        if failed { Err(io::Error::last_os_error()) } else { Ok(Self(socket)) }
    }

    /// Waits for the next message.
    ///
    /// # Errors
    /// When no more will come.
    pub fn wait(&mut self) -> io::Result<()> {
        loop {
            match self.0.read(&mut [0; 8192]) {
                // Messages were lost because there was no room, so something has changed.
                Err(error) if error.raw_os_error() == Some(libc::ENOBUFS) => return Ok(()),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => return read.map(drop),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        os::unix::process::CommandExt as _,
        process::{Command, Stdio},
        thread,
    };

    use super::*;

    /// As an orphan in a container where nobody waits for it.
    #[test]
    fn a_group_ended_though_nobody_asked_how() {
        let mut first = Command::new("true").process_group(0).spawn().unwrap();
        let group = first.id();
        let mut second = Command::new("sleep").arg("60").process_group(group.cast_signed()).spawn().unwrap();
        while !stat(group).unwrap().ended {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(!all_ended(group), "the second runs");
        second.kill().unwrap();
        while !all_ended(group) {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(members(group), [group, second.id()], "their numbers are there");
        first.wait().unwrap();
        second.wait().unwrap();
    }

    /// Any user may have such a process, and finding a child means reading all of them.
    #[test]
    fn one_with_half_a_letter_in_its_name_hides_no_other() {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", r"printf 'a long name \303' > /proc/$$/comm; echo; read -r line"]);
        let mut shell = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        shell.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
        assert!(fs::read_to_string(format!("/proc/{}/stat", shell.id())).is_err(), "it's a name like any other");
        assert_eq!(parent(shell.id()), Some(std::process::id()));
        assert_eq!(child(shell.id()).unwrap(), None);
        assert!(child(std::process::id()).unwrap().is_some());
        drop(shell.stdin.take());
        shell.wait().unwrap();
    }

    #[test]
    fn a_name_can_have_anything_in_it() {
        let rest = "4194560 1 0 0 0 2 3 0 0 20 0 1 0 98765 4096";
        let stat = parse(&format!("12 (a) b (c d) S 3 4 5 34816 6 {rest}")).unwrap();
        assert_eq!((stat.parent, stat.group, stat.terminal, stat.foreground), (3, 4, Some(34816), Some(6)));
        assert_eq!((stat.began, stat.ended), (98765, false));
        assert!(parse(&format!("12 (S) Z 3 4 5 34816 6 {rest}")).unwrap().ended);
        let Stat { terminal, foreground, .. } = parse(&format!("12 (sh) S 3 4 5 0 -1 {rest}")).unwrap();
        assert_eq!((terminal, foreground), (None, None), "it has no terminal");
        assert_eq!(
            [34816, 34839, 1_083_401, 1025].map(split),
            [[136, 0], [136, 23], [136, 265], [4, 1]],
            "past 255 too"
        );
        assert!(parse("").is_none() && parse("12 (sh) S 3").is_none());
    }
}
