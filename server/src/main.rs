//! sofya-server: keeps a shell and the state of its terminal while windows come and go.
//!
//!     sofya-server [--responsible] [--session NAME] [COMMAND ARGS...]
//!
//! It starts the command, or the user's shell, when the first window says how big it is,
//! and leaves when the command ends. Windows start it by themselves. With `--responsible`, macOS
//! asks about it, and not about the window, when a program inside wants the microphone.

// A panic here takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod gate;
mod guest;
mod hand;
mod keys;
mod linger;
mod png;
mod screen;
mod search;
mod session;
mod stretch;
mod words;

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::Write,
};

use libghostty_vt::sys::PNG_DECODER;
use rustix::fs::{FlockOperation, flock};
use sofya_wire::{Place, VERSIONS, listen};

static PNG: png::Decoder = png::Decoder::new();

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> Outcome<()> {
    #[cfg(target_os = "macos")]
    sofya_kernel::hear_signals();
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

    // It fails only when there's one already.
    let _ = PNG_DECODER.install_with(|| &PNG);

    // Out of the terminal it may have been started from, so that closing that one spares it.
    // It fails when it's already so.
    let _ = rustix::process::setsid();
    let mut lock = File::options().create(true).truncate(false).write(true).open(&place.lock)?;
    if flock(&lock, FlockOperation::NonBlockingLockExclusive).is_err() {
        return Ok(()); // another one got here first, and will do
    }
    // For the windows: whom to end, and which versions to speak. One that knows only the oldest
    // reads no further than that, and gets it.
    lock.set_len(0)?;
    write!(lock, "{} {} {}", std::process::id(), VERSIONS.start(), VERSIONS.end())?;
    let listener = listen(&place.socket)?; // one that's there is from a server that died: we hold the lock
    listener.set_nonblocking(true)?;
    let ended = session::run(&listener, &command, &place.tab);
    fs::remove_file(&place.socket)?;
    ended
}
