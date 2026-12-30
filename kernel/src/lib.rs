//! What only the kernel knows about what runs on this machine, and what only it can change.

mod apart;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;
mod pty;
mod signals;

pub use apart::{accept, alone, connect, output, pair, start};
#[cfg(target_os = "linux")]
pub use linux::{
    Changes, Notices, all_ended, arguments, began, beside, child, cwd, foreground, members, peer, program, takes_keys,
    terminal, write_before,
};
#[cfg(target_os = "macos")]
pub use mac::{
    Changes, Notices, all_ended, arguments, began, beside, child, cwd, foreground, members, peer, program, takes_keys,
    terminal, write_before,
};
pub use pty::open_pty;
pub use signals::{Signal, Signals};

use std::{
    ffi::{CStr, OsStr, OsString},
    fs::{self, File},
    mem::MaybeUninit,
    os::{
        fd::{AsRawFd, RawFd},
        unix::ffi::OsStrExt,
    },
    ptr,
};

/// Resets the signals that whoever started this process told it to ignore, which its children would ignore
/// too. A script does that to what it leaves running with `&`, and then Control C does nothing.
pub fn hear_signals() {
    for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGCHLD] {
        // SAFETY: it's the default, and no code of ours runs then. It fails only for a signal that isn't one.
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
}

/// Closes what whoever started this process left open for it, past the standard three.
///
/// Such a pipe would stay open for as long as this process and its children live, and so would whoever waits for its end.
/// It's for the start, before anything else: then all that's open was somebody else's.
pub fn close_inherited() {
    let Ok(open) = fs::read_dir("/dev/fd") else { return };
    let open: Vec<RawFd> = open.filter_map(|file| file.ok()?.file_name().to_str()?.parse().ok()).collect();
    for file in open.into_iter().filter(|file| *file > libc::STDERR_FILENO) {
        // SAFETY: it only answers with a number, also for one that isn't open, as the folder above by now.
        let flags = unsafe { libc::fcntl(file, libc::F_GETFD) };
        // One that closes by itself when a program starts can't have come from outside: a library of the system has it.
        if flags != -1 && flags & libc::FD_CLOEXEC == 0 {
            // SAFETY: it came from outside, so nothing here knows of it.
            unsafe { libc::close(file) };
        }
    }
}

/// Has glibc give the system what was large as soon as nobody uses it.
///
/// It takes the first such piece for a sign that more will come, and keeps the next ones in one with all that's small: a single
/// letter after 300 MB of images holds them for good. From 64 KB on, which is what a piece of one has on its way to a window.
#[cfg(target_env = "gnu")]
pub fn give_back_memory() {
    // SAFETY: it only takes a number, and by itself changes it no more.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 64 * 1024) };
}

/// The shell of the account that this runs as. None if the system knows no such account, as in a container that was given a number.
#[must_use]
pub fn account_shell() -> Option<OsString> {
    let mut room = vec![0; 16 * 1024];
    let mut account = MaybeUninit::<libc::passwd>::uninit();
    let mut found = ptr::null_mut();
    // SAFETY: it only answers with a number.
    let user = unsafe { libc::getuid() };
    // SAFETY: there's room for the account, and as much for its texts as it's told.
    let failed = unsafe { libc::getpwuid_r(user, account.as_mut_ptr(), room.as_mut_ptr(), room.len(), &raw mut found) };
    if failed != 0 || found.is_null() {
        return None;
    }
    // SAFETY: it was found, so all of it was written.
    let shell = unsafe { account.assume_init() }.pw_shell;
    if shell.is_null() {
        return None;
    }
    // SAFETY: it's a text with an end, in `room`, which is still there.
    let shell = unsafe { CStr::from_ptr(shell) };
    Some(OsStr::from_bytes(shell.to_bytes()).to_owned())
}

/// Whether a terminal gives each key as it comes, and leaves it to the program to show it, and that program has read
/// all that came. If nobody can tell how much it has yet to read, it isn't so.
fn takes_keys_from(terminal: &File) -> bool {
    let mut unread: libc::c_int = 0;
    // SAFETY: the file is open, and it writes one number where there's room for it.
    if unsafe { libc::ioctl(terminal.as_raw_fd(), libc::FIONREAD, &raw mut unread) } == -1 || unread > 0 {
        return false;
    }
    let mut modes = MaybeUninit::<libc::termios>::uninit();
    // SAFETY: the file is open, and there's room for what it writes.
    if unsafe { libc::tcgetattr(terminal.as_raw_fd(), modes.as_mut_ptr()) } == -1 {
        return false;
    }
    // SAFETY: it didn't fail, so all of it was written.
    let modes = unsafe { modes.assume_init() };
    modes.c_lflag & (libc::ICANON | libc::ECHO) == 0
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        io::{BufRead as _, BufReader},
        os::unix::net::UnixStream,
        process::{Command, Stdio},
        sync::mpsc,
        thread,
        time::Duration,
    };

    use super::*;

    /// As a shell at its prompt has it, with a line pasted that it has yet to read.
    #[test]
    fn the_shell_of_the_account_is_the_one_that_the_system_says() {
        let line = "if [ $(uname) = Darwin ]; then id -P; else getent passwd $(id -u); fi";
        let said = output(Command::new("/bin/sh").args(["-c", line])).unwrap().stdout;
        let said = String::from_utf8(said).unwrap();
        assert_eq!(account_shell().unwrap().to_str(), said.trim_end().rsplit(':').next());
    }

    #[test]
    fn a_terminal_takes_keys_once_they_come_one_by_one_and_all_that_came_is_read() {
        use std::{io::Read as _, io::Write as _, os::fd::FromRawFd as _};

        let (mut controller, mut terminal) = (0, 0);
        // SAFETY: it writes the two numbers, and takes nothing else.
        let opened = unsafe {
            libc::openpty(&raw mut controller, &raw mut terminal, ptr::null_mut(), ptr::null_mut(), ptr::null_mut())
        };
        assert_eq!(opened, 0);
        // SAFETY: it's open, and nothing else has it.
        let mut controller = unsafe { File::from_raw_fd(controller) };
        // SAFETY: the same.
        let mut terminal = unsafe { File::from_raw_fd(terminal) };
        assert!(!takes_keys_from(&terminal), "it gives whole lines");
        let mut modes = MaybeUninit::<libc::termios>::uninit();
        // SAFETY: the file is open, and there's room for what it writes.
        assert_eq!(unsafe { libc::tcgetattr(terminal.as_raw_fd(), modes.as_mut_ptr()) }, 0);
        // SAFETY: it didn't fail, so all of it was written.
        let mut modes = unsafe { modes.assume_init() };
        // SAFETY: it only changes what's here.
        unsafe { libc::cfmakeraw(&raw mut modes) };
        // SAFETY: the file is open, and it only reads what's here.
        assert_eq!(unsafe { libc::tcsetattr(terminal.as_raw_fd(), libc::TCSANOW, &raw const modes) }, 0);
        assert!(takes_keys_from(&terminal));
        controller.write_all(b"ls\r").unwrap();
        for _ in 0..500 {
            if !takes_keys_from(&terminal) {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        assert!(!takes_keys_from(&terminal), "nobody read it yet");
        let mut read = [0; 3];
        terminal.read_exact(&mut read).unwrap();
        assert!(takes_keys_from(&terminal));
    }

    #[test]
    fn a_child_is_found_where_it_is() {
        let place = env::temp_dir().join(format!("sofya-kernel-ç-{}", std::process::id()));
        fs::create_dir(&place).unwrap();
        let mut sleep = Command::new("/bin/sleep").arg("100").current_dir(&place).spawn().unwrap();
        // Its parent has those of other tests too.
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", "sleep 100 & echo $!; read -r line; kill $!"]);
        let mut shell = shell.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let mut said = String::new();
        BufReader::new(shell.stdout.take().unwrap()).read_line(&mut said).unwrap();
        assert_eq!(child(shell.id()).unwrap(), Some(said.trim().parse().unwrap()));
        drop(shell.stdin.take());
        shell.wait().unwrap();
        assert_eq!(cwd(sleep.id()), Some(place.canonicalize().unwrap()));
        assert_eq!(child(sleep.id()).unwrap(), None);
        let age = began(sleep.id()).unwrap().elapsed().unwrap_or_default(); // a Linux may say a moment that's to come
        assert!(age < Duration::from_secs(60), "{age:?}");
        let file = fs::canonicalize("/bin/sleep").unwrap(); // which may be a link
        assert_eq!(program(sleep.id()), Some(file));
        sleep.kill().unwrap();
        sleep.wait().unwrap();
        assert_eq!((cwd(sleep.id()), program(sleep.id()), foreground(sleep.id())), (None, None, None), "it's gone");
        assert_eq!(began(sleep.id()), None);
        fs::remove_dir(&place).unwrap();
    }

    #[test]
    fn a_socket_tells_which_process_is_at_the_other_end() {
        let (one, _other) = UnixStream::pair().unwrap();
        assert_eq!(peer(&one), Some(std::process::id()));
    }

    #[test]
    fn whoever_waits_hears_of_each_file_that_comes_or_goes() {
        const SOON: Duration = Duration::from_secs(5);
        let folder = env::temp_dir().join(format!("sofya-changes-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let changes = Changes::of(&folder).unwrap();
        fs::write(folder.join("before"), "").unwrap(); // and before anyone waits
        let (tell, told) = mpsc::channel();
        thread::spawn(move || while changes.wait().is_ok() && tell.send(()).is_ok() {});
        told.recv_timeout(SOON).unwrap();
        fs::rename(folder.join("before"), folder.join("after")).unwrap();
        told.recv_timeout(SOON).unwrap();
        while told.recv_timeout(SOON / 50).is_ok() {}
        fs::write(folder.join("after"), "more").unwrap();
        assert!(told.recv_timeout(SOON / 50).is_err(), "the same files are there");
        fs::remove_file(folder.join("after")).unwrap();
        told.recv_timeout(SOON).unwrap();
        fs::remove_dir(&folder).unwrap();
    }
}
