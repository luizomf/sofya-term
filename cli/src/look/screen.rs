//! Draws a picture or some words on the other screen of the terminal, until a key closes it.

use std::{
    fmt::Write as _,
    fs::File,
    io::{self, ErrorKind, Read as _, Write as _},
    os::fd::AsFd as _,
    path::Path,
};

use image::RgbaImage;
use rustix::{
    event::{PollFd, PollFlags, poll},
    fs::OFlags,
    io::Errno,
    termios::{OptionalActions, Winsize, tcgetattr, tcgetwinsize, tcsetattr},
};
use sofya_kernel::{Signal, Signals};
use sofya_panes::readable;

use super::{names, picture};
use crate::attach::{in_base64, terminal::own_file};

const ENTER: &str = "\x1b[?1049h\x1b[?25l\x1b[?7l";
const LEAVE: &str = "\x1b_Ga=d,d=A,q=2\x1b\\\x1b[?7h\x1b[?25h\x1b[?1049l";
/// Takes the last picture away too.
const CLEAR: &str = "\x1b_Ga=d,d=A,q=2\x1b\\\x1b[H\x1b[2J";
/// The most of a picture in one command of the Kitty protocol, before it goes into base64.
const PIECE: usize = 3072;
/// Of a cell, in pixels, in a terminal that doesn't say.
const CELL: [u16; 2] = [8, 16];
const CLOSES: &str = "q closes it";

pub enum Shown {
    Picture(RgbaImage),
    /// Why it isn't shown, as it goes on after the name.
    Words(String),
}

pub fn show(path: &Path, shown: &Shown) -> io::Result<()> {
    // Not as `/dev/tty`: a Mac can't wait for a key there and for a new size at once.
    let mut terminal = own_file(io::stdin().as_fd(), OFlags::empty())?;
    let mut signals = Signals::hear()?;
    let before = tcgetattr(&terminal)?;
    let mut raw = before.clone();
    raw.make_raw();
    tcsetattr(&terminal, OptionalActions::Now, &raw)?;
    let done = terminal.write_all(ENTER.as_bytes()).and_then(|()| stay(&mut terminal, &mut signals, path, shown));
    let left = terminal.write_all(LEAVE.as_bytes());
    tcsetattr(&terminal, OptionalActions::Now, &before)?;
    done.and(left)
}

fn stay(terminal: &mut File, signals: &mut Signals, path: &Path, shown: &Shown) -> io::Result<()> {
    let mut is_stale = true;
    loop {
        if is_stale {
            terminal.write_all(draw(tcgetwinsize(&*terminal)?, path, shown).as_bytes())?;
        }
        let typed = {
            let mut both =
                [PollFd::new(&*terminal, PollFlags::IN), PollFd::from_borrowed_fd(signals.as_fd(), PollFlags::IN)];
            match poll(&mut both, None) {
                Ok(_) | Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
            !both[0].revents().is_empty()
        };
        let came = signals.take()?;
        is_stale = came.iter().any(|signal| matches!(signal, Signal::Resized | Signal::Continued));
        if came.iter().any(|signal| matches!(signal, Signal::End(_))) {
            return Ok(());
        }
        let mut keys = [0; 64];
        if typed {
            match terminal.read(&mut keys) {
                Ok(0) => return Ok(()),
                Ok(read) if closes(keys.get(..read).unwrap_or_default()) => return Ok(()),
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
    }
}

/// `q`, Enter, Escape, or Control with C or D. An arrow or a click begins with an Escape too, and comes with more.
fn closes(keys: &[u8]) -> bool {
    keys == b"\x1b" || keys.first() != Some(&b'\x1b') && keys.iter().any(|key| b"qQ\r\n\x03\x04".contains(key))
}

fn draw(size: Winsize, path: &Path, shown: &Shown) -> String {
    let [cols, rows] = [size.ws_col.max(1), size.ws_row.max(1)];
    let [name, folder] = names(path);
    let mut drawn = String::from(CLEAR);
    let below = match shown {
        Shown::Words(why) => {
            let _ = write!(drawn, "\x1b[?7h{name} {}.\r\n\r\nIt's in {folder}\x1b[?7l", readable(why)); // a string takes all
            CLOSES.into()
        }
        Shown::Picture(picture) => {
            let cell = [size.ws_xpixel / cols, size.ws_ypixel / rows];
            let cell = if cell.contains(&0) { CELL } else { cell };
            // The last row is for its name, and one above stays empty.
            let room =
                [u32::from(cols) * u32::from(cell[0]), u32::from(rows.saturating_sub(2).max(1)) * u32::from(cell[1])];
            let (width, height) = picture.dimensions();
            let scaled = picture::scale(picture, picture::fit([width, height], room));
            let taken = scaled.width().div_ceil(u32::from(cell[0]));
            let _ = write!(drawn, "\x1b[1;{}H", 1 + u32::from(cols).saturating_sub(taken) / 2);
            send(&scaled, &mut drawn);
            format!("{name}  {width} × {height}  {CLOSES}")
        }
    };
    let _ = write!(drawn, "\x1b[{rows};1H\x1b[2m{below}\x1b[0m");
    drawn
}

/// As pixels, so that no other program has to decode what was in the file.
fn send(picture: &RgbaImage, to: &mut String) {
    let mut pieces = picture.as_raw().chunks(PIECE).peekable();
    let mut about = format!("a=T,f=32,s={},v={},C=1,q=2,", picture.width(), picture.height());
    while let Some(piece) = pieces.next() {
        let _ = write!(to, "\x1b_G{about}m={};{}\x1b\\", u8::from(pieces.peek().is_some()), in_base64(piece));
        about.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_key_that_closes_closes_it() {
        for keys in [&b"q"[..], b"\r", b"\x1b", b"\x03", b"xq"] {
            assert!(closes(keys), "{keys:?}");
        }
        for keys in [&b"x"[..], b"\x1b[A", b"\x1bq", b"\x1b[<0;1;1M", b""] {
            assert!(!closes(keys), "{keys:?}");
        }
    }

    #[test]
    fn a_name_moves_nothing_on_the_screen() {
        let size = Winsize { ws_col: 80, ws_row: 24, ws_xpixel: 0, ws_ypixel: 0 };
        let hostile = Path::new("/tmp/\x1b]52;c;aGk=\x07/a\x1b[2Jb\n.bin");
        let drawn = draw(size, hostile, &Shown::Words("is\r\na \x1b[2Jfolder".into()));
        assert!(
            drawn.contains("a?[2Jb?.bin is??a ?[2Jfolder.") && drawn.contains("It's in /tmp/?]52;c;aGk=?"),
            "{drawn:?}"
        );
    }
}
