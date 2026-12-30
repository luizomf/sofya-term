//! Programs that start with nothing of what's open here.
//!
//! Whatever Rust opens closes by itself in a program that starts. But a Mac makes a socket or a pipe first, and only then can be told
//! that of it. A program that another thread starts between the two gets it, and keeps it for as long as it runs: a port
//! that was let go of still answers, and whoever waits for the end of a pipe waits for that program too.
//!
//! On any system one that is only starting has a copy of all that's open, for some milliseconds.

use std::{
    io,
    os::unix::net::UnixStream,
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
