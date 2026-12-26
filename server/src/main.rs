//! sofya-server: keeps a shell and the state of its terminal while windows come and go.
//!
//!     sofya-server [--responsible] [--session NAME] [COMMAND ARGS...]
//!
//! It starts the command, or the user's shell, when the first window says how big it is,
//! and leaves when the command ends. Windows start it by themselves. With `--responsible`, macOS
//! asks about it, and not about the window, when a program inside wants the microphone.

// A panic here takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod guest;
mod hand;
mod keys;
mod screen;
mod session;
mod words;

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
};

use rustix::fs::{FlockOperation, Mode, flock};
use sofya_wire::{Place, VERSION};

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Outcome<()> {
    let mut arguments = env::args_os().skip(1).collect::<Vec<_>>().into_iter().peekable();
    if arguments.next_if_eq("--responsible").is_some() {
        let error = sofya_responsible::restart(arguments.clone());
        eprintln!("permissions given to the app will end with this window: {error}");
    }
    let name = match arguments.next_if_eq("--session") {
        Some(_) => arguments.next().ok_or("--session needs a name")?,
        None => "main".into(),
    };
    let command: Vec<OsString> = arguments.collect();
    let place = Place::new(name.to_str().ok_or("a session's name is text")?)?;

    // Out of the terminal it may have been started from, so that closing that one spares it.
    // It fails when it's already so.
    let _ = rustix::process::setsid();
    let mut lock = File::options().create(true).truncate(false).write(true).open(&place.lock)?;
    if flock(&lock, FlockOperation::NonBlockingLockExclusive).is_err() {
        return Ok(()); // another one got here first, and will do
    }
    // For a window of another version, which can't ask: who to end, and why not to try.
    lock.set_len(0)?;
    write!(lock, "{} {VERSION}", std::process::id())?;
    let listener = listen(&place)?;
    let ended = session::run(&listener, &command, &place.tab);
    fs::remove_file(&place.socket)?;
    ended
}

/// Only the user can connect: nobody else enters the directory, nor may use the socket.
fn listen(place: &Place) -> io::Result<UnixListener> {
    match fs::remove_file(&place.socket) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {} // one left by a server that died: we hold the lock, so it isn't in use
    }
    let own = rustix::process::umask(Mode::RWXG | Mode::RWXO);
    let listener = UnixListener::bind(&place.socket);
    rustix::process::umask(own); // the shell's is the user's business
    let listener = listener?;
    fs::set_permissions(&place.socket, fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}
