//! What a program's own input box holds, by what it draws. Keys don't tell: a `\` and an Enter only break the line, a
//! draft may have been erased, and a menu may have taken the place of the box.
//!
//! Only Claude Code's is known here, which says its name in its reports. It's the rows between two rules, and the first
//! begins with a `❯` and a space that doesn't break:
//!
//! ```text
//! ──────────────────── a name, if it has one ─
//! ❯ a draft
//!   and its second line
//! ────────────────────────────────────────────
//! ```
//!
//! The cursor is in it while it takes what's typed. What it suggests while it's empty is faint.

use std::time::Instant;

use libghostty_vt::{
    Terminal,
    error::{Error, Result},
    grid_ref::GridRef,
    point::{Coordinate, Point},
};
use rustix::process::Pid;

/// Who draws it, as its reports call it.
pub const PROGRAM: &str = "claude-code";

const RULE: char = '─';
const PROMPT: char = '❯';
/// In the place of the other when what's typed is for a shell.
const SHELL_PROMPT: char = '!';
/// After any of them. Other lists of the same program have a `❯` too, with a plain space.
const GAP: char = '\u{a0}';
/// How the suggestion begins in the view of a subagent, whose box is the same: what's typed there goes to that one, and not
/// to who has the window.
const TO_ANOTHER: &str = "Message @";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Empty,
    Text,
    /// There's no box where the cursor is, or it's a subagent's: a menu, a list or a question has the keyboard, or the
    /// draft is taller than the screen.
    Nowhere,
}

/// What's known of who types there.
#[derive(Debug, Default)]
pub struct Draft {
    /// When somebody last typed by hand, if no command did after it. So a text in the box is theirs.
    pub by_hand: Option<Instant>,
    /// The last of it was a `\`, and an Enter after that breaks the line.
    pub breaks: bool,
    /// The process group in front when it said that it's the program whose box is known here. What another left on the
    /// screen, as a file that somebody printed, counts for nothing once it's gone.
    pub program: Option<Pid>,
    /// And it has shown it. One that never did may be of a version that draws another, and only the keys tell then.
    pub was_seen: bool,
}

pub fn look(terminal: &Terminal<'_>) -> Result<Shown> {
    let (rows, last) = (terminal.rows()?, terminal.cols()?.saturating_sub(1));
    let (x, y) = (terminal.cursor_x()?, terminal.cursor_y()?);
    let is_rule = |y: &u16| Ok(letter(cell(terminal, 0, *y)?)? == RULE && letter(cell(terminal, last, *y)?)? == RULE);
    let top = find((0..y).rev(), is_rule)?;
    let bottom = find(y..rows, is_rule)?.filter(|bottom| *bottom > y);
    let (Some(top), Some(bottom), true) = (top, bottom, terminal.is_cursor_visible()?) else {
        return Ok(Shown::Nowhere);
    };
    let first = top + 1;
    if first == bottom || letter(cell(terminal, 1.min(last), first)?)? != GAP {
        return Ok(Shown::Nowhere);
    }
    match letter(cell(terminal, 0, first)?)? {
        PROMPT => {}
        SHELL_PROMPT => return Ok(Shown::Text),
        _ => return Ok(Shown::Nowhere),
    }
    // Spaces show only by where the cursor is.
    let is_text = |x: &u16| {
        let cell = cell(terminal, *x, first)?;
        Ok(!['\0', ' '].contains(&letter(cell)?) && !cell.style()?.faint)
    };
    let is_empty = (x, y, bottom) == (2, first, first + 1) && find(2..=last, is_text)?.is_none();
    let row = (2..=last).map(|x| letter(cell(terminal, x, first)?)).collect::<Result<String>>()?;
    Ok(match is_empty {
        false => Shown::Text,
        true if row.replace('\0', " ").starts_with(TO_ANOTHER) => Shown::Nowhere,
        true => Shown::Empty,
    })
}

/// The first of them that is so.
fn find(places: impl IntoIterator<Item = u16>, is_so: impl Fn(&u16) -> Result<bool>) -> Result<Option<u16>> {
    for place in places {
        if is_so(&place)? {
            return Ok(Some(place));
        }
    }
    Ok(None)
}

fn cell<'t>(terminal: &'t Terminal<'_>, x: u16, y: u16) -> Result<GridRef<'t>> {
    terminal.grid_ref(Point::Active(Coordinate { x, y: y.into() }))
}

/// Of a cell with more than one, as a letter and its accent, any that's none of those looked for here.
fn letter(cell: GridRef<'_>) -> Result<char> {
    let mut letter = ['\0'];
    match cell.graphemes(&mut letter) {
        Err(Error::OutOfSpace { .. }) => Ok(char::REPLACEMENT_CHARACTER),
        length => length.map(|_| letter[0]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDTH: u16 = 40;

    /// What Claude Code 2.1 draws around `rows`, with the cursor so many rows above the last rule, at this column.
    fn shown(rows: &str, [up, column]: [u16; 2]) -> Shown {
        let rule = "─".repeat(WIDTH.into());
        screen(&format!("❯ older\r\n{rule}\r\n{rows}\r\n{rule}\r\n  auto mode on\x1b[{}A\x1b[{column}G", up + 1))
    }

    fn screen(drawn: &str) -> Shown {
        let mut terminal = Terminal::new(WIDTH, 20).unwrap();
        terminal.vt_write(drawn.as_bytes());
        look(&terminal).unwrap()
    }

    #[test]
    fn a_box_is_empty_only_with_nothing_of_somebodys_in_it() {
        assert_eq!(shown("❯\u{a0}", [1, 3]), Shown::Empty);
        assert_eq!(shown("❯\u{a0}\x1b[2mTry \"fix the tests\"\x1b[m", [1, 3]), Shown::Empty, "a suggestion");
        for (rows, cursor) in [
            ("❯\u{a0}draft", [1, 8]),
            ("❯\u{a0}draft", [1, 3]),
            ("❯\u{a0}draft\x1b[2m a suggestion\x1b[m", [1, 8]),
            ("❯\u{a0}draft\r\n", [1, 3]),
            ("❯\u{a0}\r\n", [1, 3]),
            ("❯\u{a0}\r\n  draft", [2, 3]),
            ("❯\u{a0}   ", [1, 6]),
            ("❯\u{a0}e\u{301}", [1, 4]),
            ("!\u{a0}", [1, 3]),
        ] {
            assert_eq!(shown(rows, cursor), Shown::Text, "{rows:?}");
        }
    }

    #[test]
    fn a_box_with_a_name_is_the_same_box() {
        let (named, rule) = ("─".repeat(32), "─".repeat(WIDTH.into()));
        let with = |text: &str| screen(&format!("{named} notes ─\r\n❯\u{a0}{text}\r\n{rule}\x1b[A\x1b[3G"));
        assert_eq!((with(""), with("draft")), (Shown::Empty, Shown::Text));
    }

    #[test]
    fn what_has_the_keyboard_in_its_place_is_no_box() {
        let rule = "─".repeat(WIDTH.into());
        let menu = format!("❯ /model\r\n{rule}\r\n  Select model\r\n  ❯ 1. One\r\n    2. Two\r\n");
        assert_eq!(screen(&menu), Shown::Nowhere);
        assert_eq!(screen(&format!("\x1b[?25l{menu}")), Shown::Nowhere);
        // The list of agents, whose own box begins one.
        assert_eq!(shown("❯ describe a task", [1, 3]), Shown::Nowhere);
        assert_eq!(shown("❯\u{a0}\x1b[2mMessage @explorer…\x1b[m", [1, 3]), Shown::Nowhere, "a subagent's");
        assert_eq!(shown("❯\u{a0}", [0, 3]), Shown::Nowhere, "the cursor is on the rule");
        assert_eq!(screen(&format!("{rule}\r\n❯\u{a0}\r\n{rule}\r\n  search prompts: ")), Shown::Nowhere);
        assert_eq!(screen(&format!("\x1b[?25l{rule}\r\n❯\u{a0}\r\n{rule}\x1b[A\x1b[3G")), Shown::Nowhere);
        assert_eq!(screen(&format!("{rule}\r\n{rule}\x1b[A")), Shown::Nowhere);
        assert_eq!(screen(""), Shown::Nowhere);
        let tall = "  line\r\n".repeat(30);
        assert_eq!(shown(&format!("❯\u{a0}draft\r\n{tall}"), [1, 3]), Shown::Nowhere, "taller than the screen");
    }
}
