//! Programs that start with nothing of what's open here.
//!
//! Whatever Rust opens closes by itself in a program that starts. But a Mac makes a socket or a pipe first, and only then can be told
//! that of it. A program that another thread starts between the two gets it, and keeps it for as long as it runs: a port
//! that was let go of still answers, and whoever waits for the end of a pipe waits for that program too.
//!
//! On any system one that is only starting has a copy of all that's open, for some milliseconds.

use std::{
    io,
    os::{
        fd::AsRawFd as _,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// No program starts by `start` until this goes, and none is half way there with a copy of what's open.
///
/// It's for as long as it takes to make a socket or a pipe, or to close one that nobody may find open after that, and no longer.
/// To write a program that runs next, too: Linux runs none that somebody has open for writing.
pub fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts it, and makes the pipes that it asks for, with no other between them.
///
/// # Errors
/// As `Command::spawn`.
pub fn start(program: &mut Command) -> io::Result<Child> {
    let _turn = alone();
    program.spawn()
}

/// Runs it to its end, with nothing to read, and returns what it said.
///
/// # Errors
/// As `Command::output`.
pub fn output(program: &mut Command) -> io::Result<Output> {
    start(program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))?.wait_with_output()
}

/// Two ends that no program gets by accident.
///
/// # Errors
/// As `UnixStream::pair`.
pub fn pair() -> io::Result<(UnixStream, UnixStream)> {
    let _turn = alone();
    UnixStream::pair()
}

/// To whoever listens there, by a stream that no program gets by accident.
///
/// # Errors
/// As `UnixStream::connect`.
pub fn connect(to: &Path) -> io::Result<UnixStream> {
    // Linux makes it so from the first, and waits here for as long as whoever listens hangs. A Mac never waits.
    let _turn = cfg!(target_os = "macos").then(alone);
    UnixStream::connect(to)
}

/// Waits for whoever comes next, and lets them in by a stream that no program gets by accident. From then on the listener
/// itself never waits.
///
/// # Errors
/// As `UnixListener::accept`.
pub fn accept(listener: &UnixListener) -> io::Result<UnixStream> {
    // Whoever knocked may have left by the time that they are let in, and until another came no program could start.
    listener.set_nonblocking(true)?;
    loop {
        let mut waiting = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: it's one, as it's told, and lives until this returns. If it fails the listener says why.
        unsafe { libc::poll(&raw mut waiting, 1, -1) };
        let turn = alone();
        let came = listener.accept();
        drop(turn);
        match came {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            came => {
                let (stream, _) = came?;
                stream.set_nonblocking(false)?; // on a Mac it's as the listener is
                return Ok(stream);
            }
        }
    }
}
