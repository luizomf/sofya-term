//! The questions as Linux takes them: all of it is in `/proc`.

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

/// What the number of any terminal in `/dev/pts` begins with.
const PTS: u32 = 136;

/// What's in the `stat` of a process, as far as anyone asks.
struct Stat {
    /// Only its number is left, for its parent to hear how it ended.
    ended: bool,
    parent: u32,
    group: u32,
    /// Its number.
    terminal: Option<i32>,
    /// Of its terminal.
    foreground: Option<u32>,
    /// In ticks of the clock since the machine did.
    began: u64,
}

fn stat(pid: u32) -> Option<Stat> {
    look(pid).ok().flatten()
}

/// The same, or why nobody can tell now, as when this program has no files left to open. None of one that's gone, or is not for
/// this user to see.
fn look(pid: u32) -> io::Result<Option<Stat>> {
    match fs::read(format!("/proc/{pid}/stat")) {
        Err(error) if [io::ErrorKind::NotFound, io::ErrorKind::PermissionDenied].contains(&error.kind()) => Ok(None),
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(None), // it left while this read it
        // The kernel cuts a long name after so many bytes, which may leave half a letter.
        stat => Ok(parse(&String::from_utf8_lossy(&stat?))),
    }
}

/// The second part is a name in parentheses, which may have some of its own, and spaces.
fn parse(stat: &str) -> Option<Stat> {
    let mut rest = stat.rsplit_once(')')?.1.split_whitespace();
    let ended = matches!(rest.next()?, "Z" | "X");
    let parent = rest.next()?.parse().ok()?;
    let group = rest.next()?.parse().ok()?;
    let terminal = rest.nth(1)?.parse().ok().filter(|terminal| *terminal != 0); // past its session
    let foreground = rest.next()?.parse().ok().filter(|group| *group > 0);
    let began = rest.nth(13)?.parse().ok()?;
    Some(Stat { ended, parent, group, terminal, foreground, began })
}

/// When a process began, to a second or so. None once it ended, though its number may still be there: see `all_ended`.
#[must_use]
pub fn began(pid: u32) -> Option<SystemTime> {
    let ticks = stat(pid).filter(|stat| !stat.ended)?.began;
    // SAFETY: it only answers with a number.
    let in_a_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).ok()?;
    let machine = fs::read_to_string("/proc/stat").ok()?;
    let machine: u64 = machine.lines().find_map(|line| line.strip_prefix("btime "))?.trim().parse().ok()?;
    UNIX_EPOCH.checked_add(Duration::from_secs(machine + ticks.checked_div(in_a_second)?))
}

/// All that run, the oldest first unless the numbers began again.
fn processes() -> io::Result<Vec<u32>> {
    let entries = fs::read_dir("/proc")?.collect::<io::Result<Vec<_>>>()?;
    let mut found: Vec<_> = entries.iter().filter_map(|entry| entry.file_name().to_str()?.parse().ok()).collect();
    found.sort_unstable();
    Ok(found)
}

/// Those of them of which this is so. An error if that can't be told of one, since it could be so.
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

/// The PID of a child of a process that still runs, or None if it has none.
///
/// # Errors
/// When nobody can tell now.
pub fn child(pid: u32) -> io::Result<Option<u32>> {
    Ok(those(|stat| stat.parent == pid)?.first().copied())
}

/// The foreground process group (`tcgetpgrp`) of the terminal of a process: what its user sees, and types to.
#[must_use]
pub fn foreground(pid: u32) -> Option<u32> {
    stat(pid)?.foreground
}

/// The processes that have the same terminal as this one, which is one of them.
///
/// They're of any user, and whoever started them. None if it has no terminal, or if there may be one that this can't tell of.
#[must_use]
pub fn beside(pid: u32) -> Vec<u32> {
    let Some(terminal) = stat(pid).and_then(|stat| stat.terminal) else { return vec![] };
    those(|stat| stat.terminal == Some(terminal)).unwrap_or_default()
}

/// The file of the terminal of a process, such as `/dev/pts/12`. None for one that isn't a window's, as the console.
#[must_use]
pub fn terminal(pid: u32) -> Option<PathBuf> {
    let [major, minor] = split(stat(pid)?.terminal?);
    (major == PTS).then(|| format!("/dev/pts/{minor}").into())
}

/// The two parts of the number of a terminal, as `/proc` has it.
const fn split(terminal: i32) -> [u32; 2] {
    let terminal = terminal.cast_unsigned();
    [terminal >> 8 & 0xfff, terminal >> 12 & 0xf_ff00 | terminal & 0xff]
}

/// Whether whoever reads the terminal of a process of this user takes each key as it comes, and shows it by itself.
///
/// That's how a shell has it while a line is typed at its prompt, and not while it runs one.
#[must_use]
pub fn takes_keys(pid: u32) -> bool {
    // Or it could become the terminal of this program, or wait for a line that isn't there.
    let options = libc::O_NOCTTY | libc::O_NONBLOCK;
    let terminal = File::options().read(true).custom_flags(options).open(format!("/proc/{pid}/fd/0"));
    terminal.is_ok_and(|terminal| crate::takes_keys_from(&terminal))
}

/// The processes of a process group.
#[must_use]
pub fn members(group: u32) -> Vec<u32> {
    those(|stat| stat.group == group).unwrap_or_default()
}

/// Whether all processes of a process group ended, though their numbers may still be there. They are for good in a
/// container whose first process takes no notice of those that lost their parent.
///
/// It's asked for each key and each thing that's printed, so it remembers one that runs: only when that one is gone does it
/// look at all the processes of the machine again. They didn't as long as nobody can tell.
#[must_use]
pub fn all_ended(group: u32) -> bool {
    thread_local!(static RUNNING: RefCell<HashMap<u32, u32>> = RefCell::default());
    let runs = |process: &u32| stat(*process).is_some_and(|stat| stat.group == group && !stat.ended);
    RUNNING.with_borrow_mut(|running| {
        let known = running.remove(&group).unwrap_or(group); // the first of them is mostly there
        let all = || those(|stat| stat.group == group && !stat.ended).map(|all| all.first().copied());
        let found = Some(known).filter(runs).map_or_else(all, |known| Ok(Some(known)));
        running.extend(found.as_ref().ok().copied().flatten().map(|process| (group, process)));
        matches!(found, Ok(None))
    })
}

/// The process at the other end of a socket of this machine, as it was when it connected.
#[must_use]
pub fn peer(stream: &UnixStream) -> Option<u32> {
    let mut peer = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut size = libc::socklen_t::try_from(size_of_val(&peer)).ok()?;
    let to = (&raw mut peer).cast();
    // SAFETY: the socket is open, and there's room for the three numbers, of the size that it's told.
    let failed =
        unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, to, &raw mut size) };
    if failed == 0 { peer.pid.try_into().ok().filter(|peer| *peer != 0) } else { None }
}

/// The arguments (`argv`) that a process of this user was started with, its own name first.
#[must_use]
pub fn arguments(pid: u32) -> Option<Vec<OsString>> {
    let said = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let said = said.strip_suffix(&[0])?; // one that's gone, or of the kernel, says nothing
    Some(said.split(|byte| *byte == 0).map(|one| OsString::from_vec(one.into())).collect())
}

/// The path of the executable that a process runs.
#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?.into_os_string();
    let path = path.as_bytes();
    // Another took its place on the disk.
    Some(OsStr::from_bytes(path.strip_suffix(b" (deleted)").unwrap_or(path)).into())
}

/// The current working directory of a process of this user.
#[must_use]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// Has what was written to this file reach the disk before anything that's written later, to any file.
///
/// # Errors
/// When the disk refuses.
pub fn write_before(file: &File) -> io::Result<()> {
    file.sync_all()
}

/// What happens to the files of a folder: that some come or go, and not what's written in them.
#[derive(Debug)]
pub struct Changes(File);

impl Changes {
    /// From now on.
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
        // SAFETY: it was opened above, and nobody else has it.
        let watch = unsafe { File::from_raw_fd(watch) };
        let wanted = libc::IN_CREATE | libc::IN_DELETE | libc::IN_MOVE;
        // SAFETY: the path ends in null, and lives until this returns.
        let failed = unsafe { libc::inotify_add_watch(watch.as_raw_fd(), folder.as_ptr(), wanted) } == -1;
        if failed { Err(io::Error::last_os_error()) } else { Ok(Self(watch)) }
    }

    /// Waits for the next one. Many that come together count as one.
    ///
    /// # Errors
    /// When the system has a reason not to tell.
    pub fn wait(&self) -> io::Result<()> {
        loop {
            // Which files they are is for whoever looks.
            match (&self.0).read(&mut [0; 4096]) {
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                read => return read.map(drop),
            }
        }
    }
}

/// What the kernel tells whoever asked for it.
#[derive(Debug)]
pub struct Notices(File);

impl Notices {
    /// The network is another, or came back: an address of this machine, or the way out of it.
    pub const NETWORK: u32 =
        (libc::RTMGRP_IPV4_IFADDR | libc::RTMGRP_IPV4_ROUTE | libc::RTMGRP_IPV6_IFADDR | libc::RTMGRP_IPV6_ROUTE)
            as u32;

    /// From now on.
    ///
    /// # Errors
    /// When the kernel won't tell, as in some containers.
    pub fn of(groups: u32) -> io::Result<Self> {
        // SAFETY: it only returns a number.
        let socket =
            unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE) };
        if socket == -1 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: it was opened above, and nobody else has it.
        let socket = unsafe { File::from_raw_fd(socket) };
        // SAFETY: zero is a value for each of its numbers, and stands for any address.
        let mut address: libc::sockaddr_nl = unsafe { mem::zeroed() };
        address.nl_family = u16::try_from(libc::AF_NETLINK).unwrap_or_default();
        address.nl_groups = groups;
        let length = u32::try_from(size_of_val(&address)).unwrap_or_default();
        // SAFETY: the address lives until this returns, and is as long as it says.
        let failed = unsafe { libc::bind(socket.as_raw_fd(), (&raw const address).cast(), length) } == -1;
        if failed { Err(io::Error::last_os_error()) } else { Ok(Self(socket)) }
    }

    /// Waits for the next one.
    ///
    /// # Errors
    /// When there won't be any more.
    pub fn wait(&mut self) -> io::Result<()> {
        loop {
            match self.0.read(&mut [0; 8192]) {
                // More came than there was room for, which is news all the same.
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

    /// As an orphan in a container where nobody asks how it ended.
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

    /// Any user of the machine may have one, and to look for a child is to read of them all.
    #[test]
    fn one_with_half_a_letter_in_its_name_hides_no_other() {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", r"printf 'a long name \303' > /proc/$$/comm; echo; read -r line"]);
        let mut shell = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        shell.stdout.take().unwrap().read_exact(&mut [0]).unwrap();
        assert!(fs::read_to_string(format!("/proc/{}/stat", shell.id())).is_err(), "it's a name like any other");
        assert_eq!(stat(shell.id()).unwrap().parent, std::process::id());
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
