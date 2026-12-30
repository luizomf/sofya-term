#![doc = include_str!("usage.txt")]

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
compile_error!("only a Mac and Linux have what a window needs so far");

mod address;
mod app;
mod back;
mod block;
mod build;
mod calls;
mod chrome;
mod coming;
mod door;
mod drawing_threads;
mod far;
mod fit;
#[cfg(test)]
mod folder;
mod font;
mod glide;
mod glyphs;
mod icons;
mod keys;
mod label;
mod layout;
mod leftover;
mod limiter;
mod link;
mod listing;
mod memory;
mod missing;
mod naming;
mod notice;
mod open;
mod painter;
mod panel;
mod pictures;
mod prefix;
mod question;
mod quit;
mod reserve;
mod row;
mod saved;
mod search;
mod sending;
mod sessions;
mod settings;
mod shapes;
mod shells;
mod shot;
mod signs;
mod still;
mod strip;
#[cfg_attr(target_os = "linux", path = "linux/system.rs")]
mod system;
mod tab;
mod theme;
mod tmux;
mod typed;
#[cfg_attr(target_os = "linux", path = "linux/typeface.rs")]
mod typeface;
mod view;
mod visits;
mod window;
mod writer;

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, File, FileType},
    io::{self, IsTerminal as _, Write as _},
    os::{
        fd::AsFd,
        unix::fs::{FileTypeExt, PermissionsExt},
    },
    path::{self, Path, PathBuf},
    process::ExitCode,
};

use app::Options;
use door::{Ask, door};
use sessions::SpawnRequest;
use sofya_cli::Hop;
use sofya_panes::{List, files};
use sofya_wire::name_and_version;
use window::FONT_SIZES;

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let arguments: Vec<OsString> = env::args_os().skip(1).collect();
    let outcome = if arguments.is_empty() && sofya_cli::is_called_from_afar() {
        Some(sofya_cli::go_to_last())
    } else {
        arguments.first().filter(|first| sofya_cli::is_command(first)).map(|_| sofya_cli::run(&arguments))
    };
    let show = match outcome {
        Some(sofya_cli::Outcome::Over(code)) => return code,
        Some(sofya_cli::Outcome::Show { pane, from }) => {
            // Typed in a window that shows on another machine, or by `sofya attach` in another terminal: it's the one to go there.
            if from.is_some_and(is_elsewhere)
                && let Some(sofya_cli::Outcome::Over(code)) = sofya_cli::called(Some(pane))
            {
                return code;
            }
            Some(Wanted::Pane(pane, from))
        }
        Some(sofya_cli::Outcome::Keys) => {
            let _ = io::stdout().write_all(listing::keys().as_bytes()); // whoever reads it may have enough
            return ExitCode::SUCCESS;
        }
        Some(sofya_cli::Outcome::Visit(hop)) => {
            if sofya_cli::typed_in().is_some_and(is_elsewhere) {
                let host = hop.host();
                eprintln!(
                    "sofya: this window shows somewhere else, and not in the app here: go to {host} with ssh, and type sofya there"
                );
                return ExitCode::FAILURE;
            }
            Some(Wanted::Machine(hop))
        }
        None => None,
    };
    // A Mac opens it by launchd, and a menu elsewhere gives it no argument.
    let is_opened = if cfg!(target_os = "macos") { app::stays() } else { arguments.is_empty() };
    let Err(error) = run(arguments, show) else { return ExitCode::SUCCESS };
    if is_read(io::stderr(), env::var_os("SSH_CONNECTION").is_some(), is_opened) {
        eprintln!("sofya: {error}");
    } else {
        report(&*error);
    }
    ExitCode::FAILURE
}

/// Whether no app here shows this pane, though somebody typed something in it: on another machine, or in another terminal.
fn is_elsewhere(pane: u32) -> bool {
    List::open().is_ok_and(|list| door::ask(&door(&list), &Ask::Has(pane)) != Some(Ok(())))
}

/// Whether somebody may read what goes there, so that no box has to say it on the screen. One would stay there after a script or an
/// ssh, with nobody to answer it.
fn is_read(errors: impl AsFd, from_afar: bool, is_opened: bool) -> bool {
    // Such as `/dev/null`, or the journal of a desktop.
    let is_nowhere = |kind: FileType| kind.is_char_device() || kind.is_socket();
    let errors = errors.as_fd();
    let kind =
        errors.try_clone_to_owned().and_then(|errors| File::from(errors).metadata()).map(|file| file.file_type());
    from_afar || !is_opened || errors.is_terminal() || kind.is_ok_and(|kind| !is_nowhere(kind))
}

/// A new file, or an error that says which one it was: the system's own only says what went wrong.
fn create(path: &Path) -> Outcome<File> {
    File::create(path).map_err(|error| format!("{}: {error}", path.display()).into())
}

/// Says what went wrong, and doesn't wait for anyone to read it.
fn report(error: &dyn std::error::Error) {
    eprintln!("sofya: {error}");
    system::show_error(&error.to_string());
}

/// To an app that a browser brought. What somebody opened in there would be gone from sight once the app is where it belongs, since a
/// copy for trying things out has sessions of its own.
const MOVE_IT: &str = "Nothing was opened, since macOS runs this copy from a temporary place. In the Finder, drag Sofya to Applications, \
and open it there. If that's where it is, drag it out and in again.";

/// What a command wants to see.
enum Wanted {
    /// This pane, asked for in that one.
    Pane(u32, Option<u32>),
    Machine(Hop),
}

/// Shows this, or what the arguments say.
fn run(arguments: Vec<OsString>, show: Option<Wanted>) -> Outcome<()> {
    // A Mac has one of each app, and brings it to the front. Elsewhere a menu starts another, for one more terminal.
    let is_for_a_tab = is_for_a_tab(&arguments) || arguments.is_empty() && cfg!(target_os = "linux");
    let options = match &show {
        Some(Wanted::Pane(pane, _)) => Options { show: Some(*pane), ..Options::default() },
        Some(Wanted::Machine(hop)) => Options { visit: Some(hop.clone()), ..Options::default() },
        None => parse(arguments.into_iter())?,
    };
    if let Some(text) = &options.print {
        return Ok(io::stdout().write_all(text.as_bytes())?);
    }
    if let Some(path) = &options.shot {
        settings::load();
        return shot::take(&options, path);
    }
    if sofya_panes::is_a_passing_copy() {
        return Err(MOVE_IT.into());
    }
    let list = List::open()?;
    let request = || {
        let (command, folder) = (options.command.clone(), env::current_dir().ok());
        SpawnRequest { command, folder, environment: env::vars_os().collect() }
    };
    let door = door(&list);
    let answer = match show {
        Some(Wanted::Pane(pane, from)) => door::ask_to_show(&door, pane, from),
        Some(Wanted::Machine(hop)) => door::ask_to_visit(&door, hop),
        None => is_for_a_tab.then(request).and_then(|request| door::ask(&door, &Ask::Open(request))),
    };
    if let Some(answer) = answer {
        return answer.map_err(Into::into);
    }
    settings::load();
    if let Some(home) = env::current_dir().ok().and_then(|folder| home_instead(&folder)) {
        env::set_current_dir(home)?;
    }
    files::ask_for_more();
    app::run(options, list)
}

/// Where shells begin when nobody said where: the Dock and the Finder open an app in `/`.
fn home_instead(folder: &Path) -> Option<PathBuf> {
    env::home_dir().filter(|home| folder == Path::new("/") && home.is_dir())
}

/// Only a command, with no other option before it: those are for a window of its own.
fn is_for_a_tab(arguments: &[OsString]) -> bool {
    arguments.first().is_some_and(|first| first == "-e")
}

fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options::default();
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{} needs a value", argument.display()));
        match argument.to_str() {
            Some("--help" | "-h" | "help") => {
                options.print = Some(format!("{}\n{}", sofya_cli::USAGE, include_str!("usage.txt")));
            }
            Some("--version" | "-V" | "-v") => {
                options.print = Some(name_and_version("sofya", option_env!("SOFYA_COMMIT")));
            }
            Some("--font-size") => {
                let size = value()?;
                let size = size.to_str().and_then(|size| size.parse().ok()).filter(|size| FONT_SIZES.contains(size));
                options.font_size = Some(size.ok_or("--font-size goes from 4 to 100")?);
            }
            Some("--shot") => options.shot = Some(value()?.into()),
            Some("--pace") => options.pace = Some(value()?.into()),
            Some("-e") => {
                options.command = arguments.by_ref().collect();
                let program = options.command.first_mut().ok_or("-e needs a command")?;
                *program = find(program, &env::var_os("PATH").unwrap_or_default()).into();
            }
            _ => return Err(format!("unknown argument {}; sofya --help lists them all", argument.display())),
        }
    }
    Ok(options)
}

/// Where a program is, as a shell finds it. The app that starts it may know less than the shell where
/// it was typed: it's another one, or the same after the Mac was turned off and on.
fn find(program: &OsStr, folders: &OsStr) -> PathBuf {
    let runs = |path: &PathBuf| fs::metadata(path).is_ok_and(|it| it.is_file() && it.permissions().mode() & 0o111 != 0);
    let found = if program.as_encoded_bytes().contains(&b'/') {
        Some(program.into())
    } else {
        env::split_paths(folders).map(|folder| folder.join(program)).find(runs)
    };
    // Whoever starts it says that it isn't there.
    found.and_then(|found| path::absolute(found).ok()).unwrap_or_else(|| program.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Options, String> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn everything_after_e_belongs_to_the_command() {
        let options = parsed("--font-size 11 -e vim --shot x").unwrap();
        assert_eq!(options.font_size, Some(11.0));
        assert!(options.command[0].as_encoded_bytes().ends_with(b"vim"));
        assert_eq!(options.command[1..], ["--shot", "x"]);
        assert_eq!(options.shot, None);
    }

    #[test]
    fn help_and_version_are_answered_unless_the_command_gets_them() {
        let printed = |line: &str| parsed(line).unwrap().print;
        let help = printed("--help").unwrap();
        assert!(help.contains("  -e COMMAND ARGS...    ") && help.contains("  new-window            "));
        for line in include_str!("usage.txt").lines().skip(1) {
            let (name, does) = line.split_at(24); // the columns of the commands
            assert!(line.len() <= 80 && name.ends_with("  ") && !does.starts_with(' '), "{line}");
        }
        assert_eq!(printed("--font-size 11 --version"), Some(name_and_version("sofya", option_env!("SOFYA_COMMIT"))));
        for (short, long) in [("-h", "--help"), ("help", "--help"), ("-V", "--version"), ("-v", "--version")] {
            assert_eq!(printed(short), printed(long), "{short}");
        }
        assert_eq!(printed("-e git --help"), None);
        assert_eq!(printed("--font-size 11 -e git --version"), None);
    }

    /// Four of these stayed on a screen after somebody asked for help by ssh.
    #[test]
    fn a_box_says_what_went_wrong_only_when_nobody_can_read_it() {
        let nowhere = || File::options().write(true).open("/dev/null").unwrap();
        assert!(!is_read(nowhere(), false, true), "opened from the Dock");
        assert!(is_read(nowhere(), true, true), "by ssh");
        assert!(is_read(nowhere(), false, false), "by a script that doesn't care");
        let (_reader, pipe) = io::pipe().unwrap();
        assert!(is_read(pipe, false, true), "by one that has left, for another program");
        assert!(is_read(File::open(env::current_exe().unwrap()).unwrap(), false, true), "for a file");
    }

    #[test]
    fn only_a_bare_command_goes_to_the_app_that_runs() {
        let goes = |line: &str| is_for_a_tab(&line.split_whitespace().map(OsString::from).collect::<Vec<_>>());
        assert!(goes("-e ssh somewhere"));
        assert!(goes("-e vim --font-size 11"), "that's for vim");
        for line in ["", "--font-size 11", "--font-size 11 -e vim"] {
            assert!(!goes(line), "{line}");
        }
    }

    #[test]
    fn a_program_is_where_the_shell_finds_it() {
        let found = |program: &str| find(program.as_ref(), "/no/such/folder:/etc:/bin:/usr/bin".as_ref());
        assert_eq!(found("sh"), PathBuf::from("/bin/sh"));
        assert_eq!(found("hosts"), PathBuf::from("hosts"), "it's in /etc, and no program");
        assert_eq!(found("/etc/../bin/sh"), PathBuf::from("/etc/../bin/sh"));
        assert_eq!(found("./it"), env::current_dir().unwrap().join("it"));
    }

    #[test]
    fn an_app_that_begins_nowhere_begins_at_home() {
        assert_eq!(home_instead(Path::new("/")), env::home_dir());
        assert_eq!(home_instead(Path::new("/usr")), None);
    }

    #[test]
    fn a_file_that_cannot_be_made_is_named() {
        assert!(create(Path::new("/no/such/shot.ppm")).unwrap_err().to_string().starts_with("/no/such/shot.ppm: "));
    }

    #[test]
    fn mistakes_are_named() {
        for line in ["-e", "--font-size", "--font-size huge", "--font-size 1000", "--session", "--tabs", "lss"] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }
}
