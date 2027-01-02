//! The few colors of what the commands print, and the only place that writes one.
//!
//! A title and what matters less are dim, a command or a key is bold, and an agent's state has the color that the
//! panel gives it. All of them are the terminal's own, so they hold in a light theme and in anybody's palette. Only a
//! person gets them: into a pipe or a file, and with `NO_COLOR`, what's printed is the same bytes as without this.

use std::{
    env,
    ffi::OsStr,
    io::{self, IsTerminal, Write},
};

use sofya_panes::readable;

/// Where each state is in the terminal's palette. The panel takes the same ones.
pub const NEEDS: u8 = 3;
pub const DONE: u8 = 2;
pub const WORKS: u8 = 4;

/// What a piece of text is, which says how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Plain,
    /// A title, and what matters less than what is beside it.
    Less,
    /// A command or a key.
    Name,
    Works,
    Done,
    Needs,
}

impl Look {
    /// What a terminal is told before the text. None for what stays as it is.
    const fn code(self) -> Option<u8> {
        match self {
            Self::Plain => None,
            Self::Less => Some(2),
            Self::Name => Some(1),
            Self::Works => Some(30 + WORKS),
            Self::Done => Some(30 + DONE),
            Self::Needs => Some(30 + NEEDS),
        }
    }

    fn paint(self, text: &str) -> String {
        match self.code() {
            Some(code) if !text.is_empty() => format!("\x1b[{code}m{text}\x1b[m"),
            _ => text.to_owned(),
        }
    }
}

/// Whether what goes there is painted: somebody looks at it, and didn't ask for no color.
pub fn is_for(out: &impl IsTerminal) -> bool {
    is_wanted(out.is_terminal(), env::var_os("NO_COLOR").as_deref(), env::var_os("TERM").as_deref())
}

/// `NO_COLOR` counts with any value but an empty one, as <https://no-color.org> has it.
fn is_wanted(is_terminal: bool, no_color: Option<&OsStr>, term: Option<&OsStr>) -> bool {
    is_terminal && no_color.is_none_or(OsStr::is_empty) && term.is_none_or(|term| term != "dumb")
}

/// A line of a list, in pieces that say what they are. A name in it may have anything, so nothing that a terminal
/// obeys is left in a piece before it's painted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line(Vec<(Look, String)>);

impl Line {
    #[must_use]
    pub fn and(mut self, look: Look, text: impl Into<String>) -> Self {
        self.0.push((look, text.into()));
        self
    }

    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self::default().and(Look::Plain, text)
    }

    #[must_use]
    pub fn then(mut self, other: Self) -> Self {
        self.0.extend(other.0);
        self
    }

    #[must_use]
    pub fn written(&self, is_painted: bool) -> String {
        let piece = |(look, text): &(Look, String)| {
            let text = readable(text);
            if is_painted { look.paint(&text) } else { text }
        };
        self.0.iter().map(piece).collect()
    }
}

/// Writes lines where a command prints what it found.
pub fn say(lines: impl IntoIterator<Item = Line>) -> io::Result<()> {
    let out = io::stdout();
    let is_painted = is_for(&out);
    let mut out = out.lock();
    for line in lines {
        writeln!(out, "{}", line.written(is_painted))?;
    }
    Ok(())
}

/// Prints a help, or a list that has its shape.
pub fn print(mut out: impl Write + IsTerminal, text: &str) -> io::Result<()> {
    if is_for(&out) { out.write_all(listed(text).as_bytes()) } else { out.write_all(text.as_bytes()) }
}

/// Says why a command failed, and with `hint` the command that tells more and what it tells. Whoever would read it may
/// be gone by now, and then nobody is told.
pub fn complain(why: &str, hint: Option<(&str, &str)>) {
    let look = |look: Look, text: &str| if is_for(&io::stderr()) { look.paint(text) } else { text.to_owned() };
    let hint = hint.map_or_default(|(command, tells)| format!("; {} {tells}", look(Look::Name, command)));
    let _ = writeln!(io::stderr(), "{} {why}{hint}", look(Look::Less, "sofya:"));
}

/// A help as a person sees it, by its shape alone: a title is over lines that begin further in, each of those has a
/// name and then what it does, and an example begins with a `$`.
#[must_use]
pub fn listed(text: &str) -> String {
    let lines: Vec<_> = text.split('\n').collect();
    let mut painted = Vec::with_capacity(lines.len());
    let (mut is_first, mut is_example) = (true, false);
    for (at, line) in lines.iter().enumerate() {
        is_first &= !line.is_empty();
        let inside = line.trim_start_matches(' ');
        let is_in = inside.len() < line.len() && !inside.is_empty();
        is_example = is_in && (is_example || inside.starts_with("$ "));
        let next_is_in = lines.get(at + 1).is_some_and(|next| next.starts_with(' ') && !next.trim().is_empty());
        painted.push(if is_example {
            example(line, inside)
        } else if is_in {
            row(line, inside)
        } else if next_is_in || is_first && line.starts_with("also ") {
            Look::Less.paint(line)
        } else if is_first && line.starts_with("sofya ") {
            Look::Name.paint(line)
        } else {
            (*line).to_owned()
        });
    }
    painted.join("\n")
}

/// What somebody types, after a dim `$`, and dim what comes of it.
fn example(line: &str, inside: &str) -> String {
    let before = &line[..line.len() - inside.len()];
    let typed = inside.strip_prefix("$ ").map(|typed| format!("{} {}", Look::Less.paint("$"), Look::Name.paint(typed)));
    format!("{before}{}", typed.unwrap_or_else(|| Look::Less.paint(inside)))
}

/// The name is what comes before two spaces. A line with none goes on with what the one above does.
fn row(line: &str, inside: &str) -> String {
    let before = &line[..line.len() - inside.len()];
    let named = inside.split_once("  ").map(|(name, does)| format!("{before}{}  {does}", Look::Name.paint(name)));
    named.unwrap_or_else(|| line.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a painted text is without what was added to it.
    pub fn bare(painted: &str) -> String {
        let mut left = painted;
        let mut bare = String::new();
        while let Some((before, after)) = left.split_once("\x1b[") {
            bare.push_str(before);
            left = after.split_once('m').expect(painted).1;
        }
        bare + left
    }

    #[test]
    fn only_a_terminal_whose_user_didnt_refuse_gets_a_color() {
        let (some, empty, dumb, other): (&OsStr, &OsStr, &OsStr, &OsStr) =
            ("1".as_ref(), "".as_ref(), "dumb".as_ref(), "xterm-256color".as_ref());
        assert!(is_wanted(true, None, Some(other)) && is_wanted(true, None, None));
        assert!(is_wanted(true, Some(empty), Some(other)), "an empty one is as none");
        for no_color in [some, "0".as_ref(), "false".as_ref()] {
            assert!(!is_wanted(true, Some(no_color), Some(other)), "{}", no_color.display());
        }
        assert!(!is_wanted(false, None, Some(other)), "a pipe or a file");
        assert!(!is_wanted(true, None, Some(dumb)));
    }

    #[test]
    fn a_help_is_painted_by_its_shape_and_loses_no_letter() {
        let text = "\
sofya send-keys -t WINDOW KEY...
also send

Press keys in a window. These go
sofya to the window.

  -t WINDOW             where to press them; one that
                        sleeps wakes for it

To see it:

  $ sofya send-keys -t %17 Enter
  ended 0

Exit codes
  0                     it went well
    Shift Command D  a new split, below this one
";
        let painted = listed(text);
        assert_eq!(bare(&painted), text);
        let lines: Vec<_> = painted.lines().collect();
        assert_eq!(lines[0], "\x1b[1msofya send-keys -t WINDOW KEY...\x1b[m");
        assert_eq!(lines[1], "\x1b[2malso send\x1b[m");
        assert_eq!(lines[3..5], ["Press keys in a window. These go", "sofya to the window."], "only the first lines");
        assert_eq!(lines[6], "  \x1b[1m-t WINDOW\x1b[m             where to press them; one that");
        assert_eq!(lines[7], "                        sleeps wakes for it");
        assert_eq!(lines[9], "To see it:");
        assert_eq!(lines[11], "  \x1b[2m$\x1b[m \x1b[1msofya send-keys -t %17 Enter\x1b[m");
        assert_eq!(lines[12], "  \x1b[2mended 0\x1b[m");
        assert_eq!(lines[14], "\x1b[2mExit codes\x1b[m");
        assert_eq!(lines[15], "  \x1b[1m0\x1b[m                     it went well");
        assert_eq!(lines[16], "    \x1b[1mShift Command D\x1b[m  a new split, below this one");
    }

    /// A folder may be called anything, and so may a session.
    #[test]
    fn a_line_paints_its_pieces_after_taking_from_each_what_a_terminal_obeys() {
        let line = Line::plain("no\x1b[31mtes:2 ")
            .and(Look::Less, "%17 awake")
            .and(Look::Plain, ": ")
            .and(Look::Works, "working");
        assert_eq!(line.written(false), "no?[31mtes:2 %17 awake: working");
        assert_eq!(line.written(true), "no?[31mtes:2 \x1b[2m%17 awake\x1b[m: \x1b[34mworking\x1b[m");
        assert_eq!(bare(&line.written(true)), line.written(false));
        assert_eq!(Line::plain("a").and(Look::Done, "").and(Look::Needs, "b").written(true), "a\x1b[33mb\x1b[m");
        assert_eq!(Look::Done.paint("done"), "\x1b[32mdone\x1b[m");
    }
}
