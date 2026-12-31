//! Passes the output of a program to the terminal, except for images that are named by a file: this looks at the file
//! first.
//!
//! The terminal would open the file before it knows what it is, and opening a named pipe waits until somebody writes to
//! it, which may be never. The shell would freeze with everything in it. So the terminal may not read files, except for
//! the one byte that ends a command that names a regular file. For the others it gives its own error.

use std::{env, ffi::OsStr, fs, os::unix::ffi::OsStrExt, path::Path};

use libghostty_vt::{Terminal, mode::Mode, screen::Screen, terminal::Boundary};

/// The longest beginning of a command that is kept: enough to name any file in base64, with what comes before it.
const LONGEST: usize = 4096;

/// Follows the commands of the Kitty graphics protocol, which are strings of the kind called APC.
#[derive(Debug, Default)]
pub struct ImageFiles {
    /// The beginning of the command that is coming, up to a byte past `LONGEST`.
    command: Option<Vec<u8>>,
    /// A command came on the alternate screen, from a program that went there by the mode that clears it.
    on_alternate: bool,
}

impl ImageFiles {
    /// Stops after a string of the kind called OSC, and returns what is left: programs report with those, and the
    /// caller has to take a report before what comes after it.
    pub fn write<'b>(
        &mut self,
        terminal: &mut Terminal<'_>,
        mut bytes: &'b [u8],
    ) -> libghostty_vt::error::Result<&'b [u8]> {
        while !bytes.is_empty() {
            let mut opens = false;
            let mut until = bytes.len();
            if let Some(command) = &mut self.command {
                let content = bytes.iter().position(|byte| ends(*byte)).unwrap_or(bytes.len());
                let (more, rest) = bytes.split_at(content);
                terminal.vt_write(more);
                command.extend(more.iter().take((LONGEST + 1).saturating_sub(command.len())));
                if rest.is_empty() {
                    return Ok(rest);
                }
                opens = names_a_file(command);
                self.command = None;
                (bytes, until) = (rest, 1);
            }
            // The program may leave that screen here, by a sequence that ends in this letter.
            if self.on_alternate
                && let Some(end) = bytes.iter().take(until).position(|byte| *byte == b'l')
            {
                until = end + 1;
            }
            if opens {
                allow_files(terminal, true)?;
            }
            // The byte that ends a command may begin another.
            let stop = terminal
                .vt_write_until(bytes.get(..until).unwrap_or_default(), Boundary::APC_START | Boundary::OSC_END);
            if opens {
                allow_files(terminal, false)?;
            }
            let stop = stop?;
            self.command = stop.filter(|stop| stop.reached.contains(Boundary::APC_START)).map(|_| vec![]);
            if self.command.is_some() {
                self.on_alternate |= terminal.mode(Mode::ALT_SCREEN_SAVE)?;
            }
            self.drop_images(terminal)?;
            bytes = bytes.get(stop.map_or(until, |stop| stop.consumed)..).unwrap_or_default();
            if stop.is_some_and(|stop| stop.reached.contains(Boundary::OSC_END)) {
                return Ok(bytes);
            }
        }
        Ok(bytes)
    }

    /// Drops the images of the alternate screen once a program leaves it. The next one finds that screen empty, so
    /// nobody would see them again, and the terminal keeps them until then, as Ghostty does.
    pub fn drop_images(&mut self, terminal: &mut Terminal<'_>) -> libghostty_vt::error::Result<()> {
        if self.on_alternate && terminal.active_screen()? == Screen::Primary && terminal.is_vt_ground()? {
            self.on_alternate = false;
            // Goes there and back by the one mode that erases nothing and leaves the saved cursor alone. It ends a link
            // that is open, so this can't wait until one begins.
            terminal.vt_write(b"\x1b[?47h\x1b_Ga=d,d=A,q=2\x1b\\\x1b[?47l");
        }
        Ok(())
    }
}

/// Whether the terminal may open files that a command names. It also deletes those in the folder for temporary files.
fn allow_files(terminal: &mut Terminal<'_>, allow: bool) -> libghostty_vt::error::Result<()> {
    let temporary = env::temp_dir();
    terminal
        .allow_kitty_image_from_file(allow)?
        .set_kitty_image_temp_file_dir(allow.then_some(temporary.as_path()))
        .map(drop)
}

/// Whether this byte ends a string: Escape, the ones that cancel it, and the 8-bit controls.
const fn ends(byte: u8) -> bool {
    matches!(byte, 0x18 | 0x1a | 0x1b | 0x80..=0x9f)
}

/// Whether the command names a regular file. In doubt it's a no.
fn names_a_file(command: &[u8]) -> bool {
    if command.len() > LONGEST {
        return false;
    }
    let Some((control, payload)) = command.strip_prefix(b"G").and_then(|command| {
        let middle = command.iter().position(|byte| *byte == b';')?;
        Some((command.get(..middle)?, command.get(middle + 1..)?))
    }) else {
        return false;
    };
    control.split(|byte| *byte == b',').any(|pair| matches!(pair, b"t=f" | b"t=t"))
        && decode(payload)
            .is_some_and(|path| fs::metadata(Path::new(OsStr::from_bytes(&path))).is_ok_and(|found| found.is_file()))
}

/// Reads base64, and leaves its padding out.
pub fn decode(text: &[u8]) -> Option<Vec<u8>> {
    let end = text.iter().rposition(|byte| *byte != b'=').map_or(0, |last| last + 1);
    let mut bytes = vec![];
    let (mut bits, mut held) = (0_u32, 0_u32);
    for character in text.get(..end)? {
        let value = match character {
            b'A'..=b'Z' => character - b'A',
            b'a'..=b'z' => character - b'a' + 26,
            b'0'..=b'9' => character - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(value);
        held += 6;
        if held >= 8 {
            held -= 8;
            bytes.push(u8::try_from(bits >> held & 0xff).ok()?);
        }
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_read_as_the_terminal_reads_it() {
        for (text, name) in [("L3RtcC9h", "/tmp/a"), ("L3RtcC9hYg==", "/tmp/ab"), ("L3RtcC9hYg", "/tmp/ab"), ("", "")] {
            assert_eq!(decode(text.as_bytes()).as_deref(), Some(name.as_bytes()));
        }
        assert_eq!(decode(b"L3Rt cC9h"), None);
    }

    #[test]
    fn only_a_regular_file_is_worth_opening() {
        assert!(names_a_file(b"Ga=T,t=f,f=100;L2V0Yy9ob3N0cw=="), "/etc/hosts");
        assert!(names_a_file(b"Gt=t;L2V0Yy9ob3N0cw=="));
        assert!(!names_a_file(b"Ga=T,t=d,f=100;L2V0Yy9ob3N0cw=="), "that's the image itself");
        assert!(!names_a_file(b"Gt=f;L2V0Yw=="), "a folder");
        assert!(!names_a_file(b"Gt=f;L2Rldi90dHk="), "/dev/tty");
        assert!(!names_a_file(b"Gt=f;L25vd2hlcmU="), "/nowhere");
        let long = [b"Gt=f;".as_slice(), &[b'/'; LONGEST]].concat();
        assert!(!names_a_file(&long));
    }
}
