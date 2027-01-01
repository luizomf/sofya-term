//! Starts programs without giving them the files that are open here.
//!
//! What Rust opens is marked to close by itself in a program that starts. But a Mac makes a socket or a pipe first, and
//! can only mark it after that. If another thread starts a program between the two, that has a copy for as long as it
//! runs. Then a closed port still answers, and whoever waits for the end of a pipe also waits for that program.
//!
//! And on any system, a program that is only starting has a copy of everything for some milliseconds.

use std::{
    fs::File,
    io,
    os::{
        fd::AsRawFd as _,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// While somebody holds this, `start` starts no program, and none is half started with a copy of what is open.
///
/// Hold it only for as long as it takes to make a socket or a pipe, or to close one that nobody may find open after
/// that. Also to write a program that runs next, since Linux doesn't run a file that somebody has open for writing.
pub fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Starts a program, and makes the pipes that it asks for, with no other start in between.
///
/// # Errors
/// As `Command::spawn`.
pub fn start(program: &mut Command) -> io::Result<Child> {
    let _turn = alone();
    program.spawn()
}

/// Runs a program to its end, with no input, and returns what it printed.
///
/// # Errors
/// As `Command::output`.
pub fn output(program: &mut Command) -> io::Result<Output> {
    start(program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()))?.wait_with_output()
}

/// As `UnixStream::pair`, but no program gets a copy by accident.
///
/// # Errors
/// As `UnixStream::pair`.
pub fn pair() -> io::Result<(UnixStream, UnixStream)> {
    let _turn = alone();
    UnixStream::pair()
}

/// As `UnixStream::connect`, but no program gets a copy by accident.
///
/// # Errors
/// As `UnixStream::connect`.
pub fn connect(to: &Path) -> io::Result<UnixStream> {
    // Linux marks a socket as it makes it, and waits here for as long as the listener hangs. A Mac never waits.
    let _turn = cfg!(target_os = "macos").then(alone);
    UnixStream::connect(to)
}

/// Fails if this program, or the whole system, has no file left.
///
/// Ask before you accept a connection: to do that with no file left ends it on a Mac, while on Linux it goes on waiting.
///
/// # Errors
/// What `accept` would have said.
pub fn room() -> io::Result<()> {
    // Where that file is out of reach, as in some sandboxes, `accept` can still say it.
    let is_full = |error: &io::Error| [Some(libc::EMFILE), Some(libc::ENFILE)].contains(&error.raw_os_error());
    File::open("/dev/null").map(drop).or_else(|error| if is_full(&error) { Err(error) } else { Ok(()) })
}

/// As `UnixListener::accept`, but no program gets a copy by accident. After this the listener itself never blocks.
///
/// # Errors
/// As `UnixListener::accept`.
pub fn accept(listener: &UnixListener) -> io::Result<UnixStream> {
    // Whoever connected may be gone before they're accepted. A listener that blocks would then keep all programs from
    // starting until somebody else came.
    listener.set_nonblocking(true)?;
    loop {
        let mut waiting = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: this is one struct, as the count says, and it lives until this returns. If it fails, the listener
        // says why.
        unsafe { libc::poll(&raw mut waiting, 1, -1) };
        room()?;
        let turn = alone();
        let came = listener.accept();
        drop(turn);
        match came {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            came => {
                let (stream, _) = came?;
                stream.set_nonblocking(false)?; // on a Mac it's like the listener
                return Ok(stream);
            }
        }
    }
}
