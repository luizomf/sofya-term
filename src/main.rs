//! toyterm: one window, one shell, text on the GPU.
//!
//!     toyterm                        your shell
//!     toyterm -e COMMAND ARGS...     something else
//!     toyterm --font-size PIXELS
//!     toyterm --pace FILE            log each frame: when, and milliseconds spent parsing and painting
//!     toyterm --shot FILE            after two seconds, save the window as a PPM image and leave

mod frame;
mod glyphs;
mod keys;
mod painter;
mod session;
mod window;

use std::{env, ffi::OsString};

use session::Outcome;
use window::Options;

fn main() -> Outcome<()> {
    window::run(parse(env::args_os().skip(1))?)
}

fn parse(mut arguments: impl Iterator<Item = OsString>) -> Result<Options, String> {
    let mut options = Options { font_size: 13.0, shot: None, pace: None, command: vec![] };
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next().ok_or_else(|| format!("{} needs a value", argument.display()));
        match argument.to_str() {
            Some("--font-size") => {
                let size = value()?;
                let size = size.to_str().and_then(|size| size.parse().ok()).filter(|size| (4.0..=100.0).contains(size));
                options.font_size = size.ok_or("--font-size goes from 4 to 100")?;
            }
            Some("--shot") => options.shot = Some(value()?.into()),
            Some("--pace") => options.pace = Some(value()?.into()),
            Some("-e") => {
                options.command = arguments.by_ref().collect();
                if options.command.is_empty() {
                    return Err("-e needs a command".into());
                }
            }
            _ => {
                return Err(format!(
                    "unknown argument {}; there are -e, --font-size, --pace and --shot",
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
        for line in ["-e", "--font-size", "--font-size huge", "--font-size 1000", "--tabs"] {
            assert!(parsed(line).is_err(), "{line}");
        }
    }
}
