//! What only the kernel knows about what runs on this machine, and what only it can change.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod mac;

#[cfg(target_os = "linux")]
pub use linux::{
    Changes, Notices, arguments, beside, child, cwd, foreground, members, program, takes_keys, write_before,
};
#[cfg(target_os = "macos")]
pub use mac::{
    Changes, Notices, arguments, began, beside, child, cwd, foreground, members, program, takes_keys, write_before,
};

use std::{
    fs::{self, File},
    mem::MaybeUninit,
    os::fd::{AsRawFd, RawFd},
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

/// Whether a terminal gives each key as it comes, and leaves it to the program to show it.
fn takes_keys_from(terminal: &File) -> bool {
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
    use std::{env, process::Command, sync::mpsc, thread, time::Duration};

    use super::*;

    #[test]
    fn a_child_is_found_where_it_is() {
        let place = env::temp_dir().join(format!("sofya-kernel-ç-{}", std::process::id()));
        fs::create_dir(&place).unwrap();
        let mut sleep = Command::new("/bin/sleep").arg("100").current_dir(&place).spawn().unwrap();
        assert_eq!(child(std::process::id()), Some(sleep.id()));
        assert_eq!(cwd(sleep.id()), Some(place.canonicalize().unwrap()));
        assert_eq!(child(sleep.id()), None);
        let file = fs::canonicalize("/bin/sleep").unwrap(); // which may be a link
        assert_eq!(program(sleep.id()), Some(file));
        sleep.kill().unwrap();
        sleep.wait().unwrap();
        assert_eq!((cwd(sleep.id()), program(sleep.id()), foreground(sleep.id())), (None, None, None), "it's gone");
        fs::remove_dir(&place).unwrap();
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
