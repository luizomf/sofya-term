//! What a program prints, on its way to the terminal, but for the images that it asks for by the name
//! of a file: those wait for a look at the file.
//!
//! The terminal opens the file before it sees what it is, and a named pipe holds whoever opens it until
//! somebody writes there, which may be never: the shell would freeze, with all that runs in it. So files
//! are off limits, but for as long as one byte takes: the one that ends a command that names a real
//! one. What's refused gets the terminal's own answer.

use std::{env, ffi::OsStr, fs, os::unix::ffi::OsStrExt, path::Path};

use libghostty_vt::{Terminal, mode::Mode, terminal::Boundary};

/// As much of a command as it takes to name any file, in base64, with what goes before it.
const LONGEST: usize = 4096;

/// The filter of image files: it follows the commands of the Kitty graphics protocol, which are strings of
/// the kind called APC.
#[derive(Debug, Default)]
pub struct ImageFiles {
    /// What came so far of the one that's coming, up to a byte past `LONGEST`.
    command: Option<Vec<u8>>,
    /// Whether one came on the alternate screen, from a program that went there by the mode that finds it empty.
    pub on_alternate: bool,
}

impl ImageFiles {
    /// Returns what's left, if a string of the kind called OSC ended: that's how a program tells of itself, which is
    /// for the caller to see before what comes next.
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
            bytes = bytes.get(stop.map_or(until, |stop| stop.consumed)..).unwrap_or_default();
            if stop.is_some_and(|stop| stop.reached.contains(Boundary::OSC_END)) {
                return Ok(bytes);
            }
        }
        Ok(bytes)
    }
}

/// Whether the terminal opens a file that a command names, there or in the folder for temporary ones,
/// from where it then deletes it.
fn allow_files(terminal: &mut Terminal<'_>, allow: bool) -> libghostty_vt::error::Result<()> {
    let temporary = env::temp_dir();
    terminal
        .allow_kitty_image_from_file(allow)?
        .set_kitty_image_temp_file_dir(allow.then_some(temporary.as_path()))
        .map(drop)
}

/// Whether a string with this byte in it ends there: Escape, those that cancel it, and the other
/// controls that have eight bits.
const fn ends(byte: u8) -> bool {
    matches!(byte, 0x18 | 0x1a | 0x1b | 0x80..=0x9f)
}

/// Whether it asks for what's in a regular file. Any doubt is a no.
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

/// From base64, with or without the padding.
fn decode(text: &[u8]) -> Option<Vec<u8>> {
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
