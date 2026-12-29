//! A terminal for a shell. What a Mac needs for one is more than its manual says.

use std::io;

pub use pty_process::blocking::{Pts, Pty};

/// A new one: the end that a server has, and the one for the shell.
///
/// # Errors
/// When the system has no more of them.
#[cfg(not(target_os = "macos"))]
pub fn open_pty() -> io::Result<(Pty, Pts)> {
    pty_process::blocking::open().map_err(io::Error::other)
}

#[cfg(target_os = "macos")]
pub use mac::open_pty;

#[cfg(target_os = "macos")]
mod mac {
    use std::{
        ffi::CStr,
        fs::File,
        os::{
            fd::{AsRawFd as _, OwnedFd, RawFd},
            unix::fs::OpenOptionsExt as _,
        },
        sync::mpsc,
        thread,
        time::Duration,
    };

    use super::{Pts, Pty, io};

    /// It takes microseconds. One that's cut short for no reason costs another try.
    const PATIENCE: Duration = Duration::from_millis(100);

    /// A new one: the end that a server has, and the one for the shell.
    ///
    /// It fails now and then while another opens or closes one, whoever that is, with codes that the kernel keeps for itself: -6 means
    /// "again".
    ///
    /// # Errors
    /// When the system has no more of them.
    pub fn open_pty() -> io::Result<(Pty, Pts)> {
        let mut opened = try_to_open();
        for _ in 0..20 {
            if opened.is_ok() {
                break;
            }
            thread::sleep(Duration::from_millis(5));
            opened = try_to_open();
        }
        opened
    }

    fn try_to_open() -> io::Result<(Pty, Pts)> {
        let mut options = File::options();
        options.read(true).write(true).custom_flags(libc::O_NOCTTY);
        let pty = OwnedFd::from(options.open("/dev/ptmx")?);
        // The kernel gives the number of one that closes to the next before it takes `/dev/ttys012` away, and whoever comes in between
        // gets none, for good. To ask for it then never returns: the call begins again each time, by itself (`ERESTART`, see
        // `_devfs_setattr` in xnu), and a server would do nothing else, at the whole speed of a core.
        // SAFETY: it's open for as long as this runs.
        within(PATIENCE, &pty, |file| said(unsafe { libc::ioctl(file, libc::TIOCPTYGRANT.into()) }))?;
        // SAFETY: it's open, and nothing is written.
        said(unsafe { libc::ioctl(pty.as_raw_fd(), libc::TIOCPTYUNLK.into()) })?;
        let mut name = [0_u8; 128];
        // SAFETY: it's open, and it writes 128 bytes at most.
        said(unsafe { libc::ioctl(pty.as_raw_fd(), libc::TIOCPTYGNAME.into(), name.as_mut_ptr()) })?;
        let name = CStr::from_bytes_until_nul(&name).map_err(io::Error::other)?;
        let pts = OwnedFd::from(options.open(name.to_str().map_err(io::Error::other)?)?);
        // SAFETY: it's one, by how it was opened.
        let pty = unsafe { Pty::from_fd(pty) };
        // SAFETY: it's the other end of that one, whose name it had.
        Ok((pty, unsafe { Pts::from_fd(pts) }))
    }

    fn said(result: libc::c_int) -> io::Result<()> {
        if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    /// What this call says of a file. When it says nothing for so long the file becomes `/dev/null`, where a call that begins again
    /// and again comes to an end.
    fn within(patience: Duration, file: &OwnedFd, call: impl FnOnce(RawFd) -> io::Result<()> + Send) -> io::Result<()> {
        let (file, null) = (file.as_raw_fd(), File::open("/dev/null")?);
        let (tell, told) = mpsc::channel();
        thread::scope(|scope| {
            // It fails only when nobody waits for it any more.
            thread::Builder::new().spawn_scoped(scope, move || drop(tell.send(call(file))))?;
            told.recv_timeout(patience).unwrap_or_else(|_| {
                // SAFETY: both are open, and the number goes on being that of an open file, which is the caller's.
                said(unsafe { libc::dup2(null.as_raw_fd(), file) })?;
                Err(io::ErrorKind::TimedOut.into())
            })
        })
    }

    #[cfg(test)]
    mod tests {
        use std::{io::ErrorKind, time::Instant};

        use super::*;

        /// The kernel does so once in some tens of thousands, and only while others close theirs.
        #[test]
        fn a_call_that_never_returns_is_cut_short() {
            let file = OwnedFd::from(File::open("/dev/ptmx").unwrap());
            let began = Instant::now();
            let again = |file| {
                // SAFETY: a number that isn't open is an error, and nothing is written.
                while said(unsafe { libc::ioctl(file, libc::TIOCPTYUNLK.into()) }).is_ok() {}
                Ok(())
            };
            let cut = within(Duration::from_millis(50), &file, again);
            assert_eq!(cut.unwrap_err().kind(), ErrorKind::TimedOut);
            assert!(began.elapsed() >= Duration::from_millis(50));
            within(Duration::from_secs(60), &file, |_| Ok(())).unwrap();
            let none = within(Duration::from_secs(60), &file, |_| Err(ErrorKind::NotFound.into()));
            assert_eq!(none.unwrap_err().kind(), ErrorKind::NotFound, "what it says is what comes of it");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        io::{Read as _, Write as _},
        os::fd::AsFd as _,
        thread,
    };

    use super::*;

    /// As when an app opens again with all the tabs that it had.
    #[test]
    fn many_open_at_once_and_each_is_whole() {
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        let (mut pty, pts) = open_pty().unwrap();
                        pty.write_all(b"typed\n").unwrap();
                        let mut heard = [0; 6];
                        File::from(pts.as_fd().try_clone_to_owned().unwrap()).read_exact(&mut heard).unwrap();
                        assert_eq!(&heard, b"typed\n");
                        drop(pty); // or a Mac waits for a moment that somebody reads what the terminal showed of it
                    }
                });
            }
        });
    }
}
