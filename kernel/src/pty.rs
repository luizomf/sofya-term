//! Opens a terminal for a shell. On a Mac that takes more than its manual says.

use std::io;

pub use pty_process::blocking::{Pts, Pty};

/// Opens a terminal: the end for a server, and the end for the shell.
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

    /// A call takes microseconds. If one is cut short without need, that costs another try.
    const PATIENCE: Duration = Duration::from_millis(100);

    /// Opens a terminal: the end for a server, and the end for the shell.
    ///
    /// This sometimes fails while another process opens or closes one, with a code that the kernel should keep to
    /// itself: -6 means "again".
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
        // When a terminal closes, the kernel gives its number to the next one before it removes `/dev/ttys012`. Whoever
        // comes in between never gets a file. Then this call never returns, but starts over inside the kernel
        // (`ERESTART`, see `_devfs_setattr` in xnu), and the server would use a whole core for nothing. SAFETY: the
        // file is open for as long as this runs.
        within(PATIENCE, &pty, |file| said(unsafe { libc::ioctl(file, libc::TIOCPTYGRANT.into()) }))?;
        // SAFETY: it's open, and nothing is written.
        said(unsafe { libc::ioctl(pty.as_raw_fd(), libc::TIOCPTYUNLK.into()) })?;
        let mut name = [0_u8; 128];
        // SAFETY: it's open, and it writes at most 128 bytes.
        said(unsafe { libc::ioctl(pty.as_raw_fd(), libc::TIOCPTYGNAME.into(), name.as_mut_ptr()) })?;
        let name = CStr::from_bytes_until_nul(&name).map_err(io::Error::other)?;
        let pts = OwnedFd::from(options.open(name.to_str().map_err(io::Error::other)?)?);
        // SAFETY: it was opened as one.
        let pty = unsafe { Pty::from_fd(pty) };
        // SAFETY: it was opened by the name of the other end.
        Ok((pty, unsafe { Pts::from_fd(pts) }))
    }

    fn said(result: libc::c_int) -> io::Result<()> {
        if result == -1 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    /// The result of this call on a file. If it takes too long the file is replaced by `/dev/null`, which ends a call
    /// that starts over again and again.
    fn within(patience: Duration, file: &OwnedFd, call: impl FnOnce(RawFd) -> io::Result<()> + Send) -> io::Result<()> {
        let (file, null) = (file.as_raw_fd(), File::open("/dev/null")?);
        let (tell, told) = mpsc::channel();
        thread::scope(|scope| {
            // It only fails if nobody waits for it any more.
            thread::Builder::new().spawn_scoped(scope, move || drop(tell.send(call(file))))?;
            told.recv_timeout(patience).unwrap_or_else(|_| {
                // SAFETY: both are open. The number still belongs to an open file, which the caller owns.
                said(unsafe { libc::dup2(null.as_raw_fd(), file) })?;
                Err(io::ErrorKind::TimedOut.into())
            })
        })
    }

    #[cfg(test)]
    mod tests {
        use std::{io::ErrorKind, time::Instant};

        use super::*;

        /// The kernel only does this once in some ten thousand times, while others close theirs.
        #[test]
        fn a_call_that_never_returns_is_cut_short() {
            let file = OwnedFd::from(File::open("/dev/ptmx").unwrap());
            let began = Instant::now();
            let again = |file| {
                // SAFETY: a number that isn't open gives an error, and nothing is written.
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

    /// As when an app opens again with all its tabs.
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
                        drop(pty); // on a Mac this would wait a moment for somebody to read the output
                    }
                });
            }
        });
    }
}
