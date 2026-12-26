//! Sofya Term: a window on a terminal that goes on without it.
//!
//!     sofya                        the shells whose windows were closed, or a new one
//!     sofya --session NAME         that one, even if another window has it
//!     sofya -e COMMAND ARGS...     something else than your shell, in a new session
//!     sofya --font-size PIXELS     without it, the one chosen last with Command + and -
//!     sofya --pace FILE            log each frame: when, and milliseconds spent parsing and painting
//!     sofya --shot FILE            open no window: save what it shows after two seconds as a PPM image

#[cfg(not(target_os = "macos"))]
compile_error!("only Core Text, which is a Mac's, draws the letters so far");

mod app;
mod chrome;
mod crowd;
mod fit;
mod font;
mod glyphs;
mod icons;
mod keys;
mod label;
mod link;
mod memory;
mod note;
mod open;
mod painter;
mod quit;
mod row;
mod sessions;
mod shapes;
mod shot;
mod tab;
mod theme;
mod window;

use std::{
    env,
    ffi::OsString,
    process::{Command, ExitCode},
};

use app::Options;
use window::{FONT_SIZE, FONT_SIZES};

type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let Err(error) = run() else { return ExitCode::SUCCESS };
    report(&*error);
    ExitCode::FAILURE
}

/// Says what went wrong, and doesn't wait for anyone to read it.
fn report(error: &dyn std::error::Error) {
    eprintln!("sofya: {error}");
    // Opened from the Dock or the Finder, nobody reads what is printed.
    if env::current_exe().is_ok_and(|path| path.components().any(|part| part.as_os_str() == "Contents")) {
        let script = "on run argv\ndisplay alert \"Sofya\" message (item 1 of argv)\nend run";
        let _ = Command::new("/usr/bin/osascript").args(["-e", script, &error.to_string()]).spawn();
    }
}

fn run() -> Outcome<()> {
    let options = parse(env::args_os().skip(1))?;
    match &options.shot {
        Some(path) => shot::take(&options, path),
        None => app::run(options),
    }
}

fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options {
        font_size: memory::font_size().filter(|size| FONT_SIZES.contains(size)).unwrap_or(FONT_SIZE),
        shot: None,
        pace: None,
        session: None,
        command: vec![],
    };
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{} needs a value", argument.display()));
        match argument.to_str() {
            Some("--font-size") => {
                let size = value()?;
                let size = size.to_str().and_then(|size| size.parse().ok()).filter(|size| FONT_SIZES.contains(size));
                options.font_size = size.ok_or("--font-size goes from 4 to 100")?;
            }
            Some("--shot") => options.shot = Some(value()?.into()),
            Some("--pace") => options.pace = Some(value()?.into()),
            Some("--session") => {
                options.session = Some(value()?.into_string().map_err(|_| "a session's name is text")?);
            }
            Some("-e") => {
                options.command = arguments.by_ref().collect();
                if options.command.is_empty() {
                    return Err("-e needs a command".into());
                }
            }
            _ => {
                return Err(format!(
                    "unknown argument {}; there are -e, --session, --font-size, --pace and --shot",
                    argument.display()
                ));
            }
        }
    }
    Ok(options)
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
        assert!((options.font_size - 11.0).abs() < f32::EPSILON);
        assert_eq!(options.command, ["vim", "--shot", "x"]);
        assert_eq!(options.shot, None);
    }

    #[test]
    fn mistakes_are_named() {
        for line in ["-e", "--font-size", "--font-size huge", "--font-size 1000", "--session", "--tabs"] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }
}
