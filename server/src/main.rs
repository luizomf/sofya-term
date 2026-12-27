#![doc = include_str!("usage.txt")]
// A panic here takes the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod client;
mod image_files;
mod keys;
mod linger;
mod mouse;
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
    io::{self, Write},
    process::ExitCode,
};

use libghostty_vt::sys::PNG_DECODER;
use rustix::fs::{FlockOperation, flock};
use sofya_wire::{Place, VERSIONS, listen};

static PNG: png::Decoder = png::Decoder::new();

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let Err(error) = run() else { return ExitCode::SUCCESS };
    eprintln!("sofya-server: {error}");
    ExitCode::FAILURE
}

fn run() -> Outcome<()> {
    let mut arguments = env::args_os().skip(1).collect::<Vec<_>>().into_iter().peekable();
    // Only the first: further on they may be the command's.
    match arguments.peek().and_then(|first| first.to_str()) {
        Some("--help") => return print(include_str!("usage.txt")),
        Some("--version") => return print(concat!("sofya-server ", env!("CARGO_PKG_VERSION"), "\n")),
        Some("--responsible" | "--session") => {}
        Some(first) if first.starts_with('-') => {
            return Err(format!("unknown argument {first}; sofya-server --help lists them all").into());
        }
        _ => {}
    }
    #[cfg(target_os = "macos")]
    sofya_kernel::hear_signals();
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
    let lock = File::options().create(true).truncate(false).write(true).open(&place.lock);
    let mut lock = lock.map_err(|error| format!("{}: {error}", place.lock.display()))?;
    if flock(&lock, FlockOperation::NonBlockingLockExclusive).is_err() {
        return Ok(()); // another one got here first, and will do
    }
    // For the windows: whom to end, and which versions to speak. One that knows only the oldest
    // reads no further than that, and gets it.
    lock.set_len(0)?;
    write!(lock, "{} {} {}", std::process::id(), VERSIONS.start(), VERSIONS.end())?;
    // One that's there is from a server that died: we hold the lock.
    let listener = listen(&place.socket).map_err(|error| format!("{}: {error}", place.socket.display()))?;
    listener.set_nonblocking(true)?;
    let ended = session::run(&listener, &command, &place.tab);
    fs::remove_file(&place.socket)?;
    ended
}

fn print(text: &str) -> Outcome<()> {
    Ok(io::stdout().write_all(text.as_bytes())?)
}
