//! Signals as something to wait for, beside a terminal and a socket.

use std::{
    io::{ErrorKind, Read as _, Result},
    os::{
        fd::{AsFd, BorrowedFd, IntoRawFd as _},
        unix::net::UnixStream,
    },
    sync::atomic::{AtomicI32, Ordering},
};

/// Where `note` writes. It stays open until the process ends, since a signal may come at any moment.
static TELL: AtomicI32 = AtomicI32::new(-1);

/// What came.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// The terminal has another size.
    Resized,
    /// The process goes on, after it was stopped.
    Continued,
    /// Somebody wants the process to end, by this one.
    End(i32),
}

/// Those that came since they were last taken.
pub struct Signals(UnixStream);

impl Signals {
    /// Hears them from now on, and they do nothing by themselves any more. It's for the whole process, once.
    ///
    /// # Errors
    /// When the system has no room for one more socket.
    pub fn hear() -> Result<Self> {
        let (tell, told) = crate::pair()?;
        tell.set_nonblocking(true)?;
        told.set_nonblocking(true)?;
        TELL.store(tell.into_raw_fd(), Ordering::SeqCst);
        for signal in [libc::SIGWINCH, libc::SIGCONT, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
            // SAFETY: `note` only does what's allowed at any moment, and lasts as long as the process.
            unsafe { libc::signal(signal, note as *const () as libc::sighandler_t) };
        }
        Ok(Self(told))
    }

    /// Never waits.
    ///
    /// # Errors
    /// When the socket can't be read.
    pub fn take(&mut self) -> Result<Vec<Signal>> {
        let mut bytes = [0; 64];
        match self.0.read(&mut bytes) {
            Ok(read) => Ok(bytes.iter().take(read).map(|byte| named(i32::from(*byte))).collect()),
            Err(error) if [ErrorKind::WouldBlock, ErrorKind::Interrupted].contains(&error.kind()) => Ok(vec![]),
            Err(error) => Err(error),
        }
    }
}

impl AsFd for Signals {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

const fn named(signal: i32) -> Signal {
    match signal {
        libc::SIGWINCH => Signal::Resized,
        libc::SIGCONT => Signal::Continued,
        other => Signal::End(other),
    }
}

/// Runs in the middle of anything else. A write that does well leaves `errno` as it was, and this one only fails
/// with thousands of signals that nobody took.
extern "C" fn note(signal: libc::c_int) {
    let byte = signal.to_le_bytes();
    // SAFETY: `write` may be called from a signal, the first byte is there, and the socket is never closed.
    unsafe { libc::write(TELL.load(Ordering::SeqCst), byte.as_ptr().cast(), 1) };
}

#[cfg(test)]
mod tests {
    use std::{process, thread, time::Duration};

    use super::*;

    #[test]
    fn a_signal_is_something_to_read_and_ends_nothing() {
        let mut signals = Signals::hear().unwrap();
        assert_eq!(signals.take().unwrap(), []);
        for (signal, wanted) in [(libc::SIGWINCH, Signal::Resized), (libc::SIGTERM, Signal::End(libc::SIGTERM))] {
            // SAFETY: it only sends this process one that it hears.
            unsafe { libc::kill(process::id().cast_signed(), signal) };
            let mut came = vec![];
            while came.is_empty() {
                thread::sleep(Duration::from_millis(1)); // it may come to another thread, a moment later
                came = signals.take().unwrap();
            }
            assert_eq!(came, [wanted]);
        }
    }
}
