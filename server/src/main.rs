#![doc = include_str!("usage.txt")]
// A panic here ends the shell with it.
#![deny(clippy::expect_used, clippy::indexing_slicing, clippy::string_slice)]

mod about;
mod ahead;
mod client;
mod conversation;
mod direct;
mod draft;
mod erases;
mod fit;
mod hands;
mod history;
mod image_files;
mod kept;
mod keys;
mod last_words;
mod linger;
mod marks;
mod mouse;
mod outgoing;
mod paths;
mod png;
mod resume;
mod screen;
mod search;
mod session;
mod stretch;
mod turn;
mod watched;
mod words;

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File},
    io::{self, Write},
    process::ExitCode,
};

use libghostty_vt::sys::PNG_DECODER;
use rustix::fs::{FlockOperation, flock};
use sofya_panes::{List, files, listen};
use sofya_wire::{VERSIONS, name_and_version};

use kept::Kept;

static PNG: png::Decoder = png::Decoder::new();

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let Err(error) = run() else { return ExitCode::SUCCESS };
    eprintln!("sofya-server: {error}");
    ExitCode::FAILURE
}

fn run() -> Outcome<()> {
    let mut arguments = env::args_os().skip(1).collect::<Vec<_>>().into_iter().peekable();
    // Only the first argument: the others may belong to the command.
    let is_verbose = env::args_os().skip(1).eq(["--version", "--verbose"]);
    match arguments.peek().and_then(|first| first.to_str()) {
        Some("--help") => return print(include_str!("usage.txt")),
        Some("--version") if is_verbose => return print(&about::verbose()),
        Some("--version") => return print(&name_and_version("sofya-server", option_env!("SOFYA_COMMIT"))),
        Some("--responsible" | "--pane") | None => {}
        Some(first) => return Err(format!("unknown argument {first}; sofya-server --help lists them all").into()),
    }
    sofya_kernel::close_inherited(); // before this opens anything of its own
    sofya_kernel::hear_signals();
    #[cfg(target_env = "gnu")]
    sofya_kernel::give_back_memory();
    if arguments.next_if_eq("--responsible").is_some() {
        let error = sofya_responsible::restart(arguments.clone());
        eprintln!("permissions given to the app will end with this window: {error}");
    }
    files::ask_for_more(); // a program started later takes the place of this process
    let pane = arguments.next_if_eq("--pane").and_then(|_| arguments.next()).as_deref().and_then(number);
    let pane = pane.ok_or("--pane needs the number of one")?;
    let size = match arguments.next_if_eq("--size") {
        Some(_) => Some(arguments.next().as_deref().and_then(size).ok_or("--size needs COLUMNSxROWS")?),
        None => None,
    };
    let command: Vec<OsString> = arguments.collect();
    let list = List::open()?;
    let place = list.place(pane);

    let _ = PNG_DECODER.install_with(|| &PNG);

    // Leaves the terminal that this may have been started from, so that closing that one spares it. It fails when
    // that's done already.
    let _ = rustix::process::setsid();
    let lock = File::options().create(true).truncate(false).write(true).open(&place.lock);
    let mut lock = lock.map_err(|error| format!("{}: {error}", place.lock.display()))?;
    if flock(&lock, FlockOperation::NonBlockingLockExclusive).is_err() {
        return Ok(()); // another server has this pane, and will do
    }
    if !list.has(pane)? {
        // Nobody else would remove these.
        let _ = (fs::remove_file(&place.lock), fs::remove_file(&place.log));
        return Err(format!("there's no pane %{pane}").into()); // nobody would find its shell
    }
    if let Err(error) = list.wake(pane) {
        eprintln!("%{pane} may be out of sight: {error}");
    }
    // Tells the windows whom to end, and which versions to speak. The oldest version comes first, for windows that read
    // nothing else. Which build this is goes in a second line, for bug reports.
    lock.set_len(0)?;
    let said = format!("{} {} {}\n{}", std::process::id(), VERSIONS.start(), VERSIONS.end(), about::build().line());
    lock.write_all(said.as_bytes())?;
    // This process holds the lock, so a socket that exists is from a server that died.
    let listener = listen(&place.socket).map_err(|error| format!("{}: {error}", place.socket.display()))?;
    listener.set_nonblocking(true)?;
    let mut kept = Kept::new(list, pane)?;
    let outcome = session::run(&listener, &command, size, &mut kept);
    kept.finish(); // for a shell that was ended from outside
    outcome
}

fn number(text: &OsStr) -> Option<u32> {
    text.to_str()?.parse().ok()
}

fn size(text: &OsStr) -> Option<[u16; 2]> {
    let (cols, rows) = text.to_str()?.split_once('x')?;
    let size = [cols.parse().ok()?, rows.parse().ok()?];
    (!size.contains(&0)).then_some(size)
}

fn print(text: &str) -> Outcome<()> {
    Ok(io::stdout().write_all(text.as_bytes())?)
}
