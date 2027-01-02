//! The menu of a pane in the panel, on a click with the right button. It says which keys do the same, and stays inside
//! of the panel. `look.rs` paints it.

use super::rows::{Entry, Item, Rows};
use crate::keys::{ENDS, HINTS, MARKS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Go,
    GoInNewTab,
    Mark,
    Sleep,
    End,
    EndSession,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub choice: Choice,
    pub text: String,
    pub key: &'static str,
    /// There's a line across above it.
    pub is_apart: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Menu {
    /// What it was opened for. The cursor may go elsewhere while it's open, if that leaves the list.
    pub of: Item,
    /// The panes of its session at that time, as many as the line says.
    pub session: Vec<u32>,
    /// The same for its window, or that one shell.
    pub shells: Vec<u32>,
    pub lines: Vec<Line>,
    /// Where the mouse was, in pixels from the corner of the window.
    pub at: [i32; 2],
    pub lit: Option<usize>,
}

impl Menu {
    /// For what the cursor is on: a shell, a window or a whole session. `is_here` says whether it's on this machine: the
    /// panel ends nothing on another, see `Panel::end`.
    pub fn new(rows: &Rows, entry: &Entry, of: Item, is_here: bool, at: [i32; 2]) -> Self {
        let is_session = matches!(of, Item::Session(_));
        let shells = if let Item::Window(pane) = of { rows.shells(pane) } else { vec![entry.pane] };
        let line = |choice, text: &str, key, is_apart| Line { choice, text: text.into(), key, is_apart };
        let mut lines = vec![
            line(Choice::Go, "Go There", "⏎", false),
            line(Choice::GoInNewTab, "Go There in a New Tab", HINTS[0], false),
        ];
        if let Some(unseen) = entry.unseen.filter(|_| !is_session) {
            lines.push(line(Choice::Mark, if unseen { "Mark as Seen" } else { "Mark as Not Seen" }, MARKS, false));
        }
        if is_here && !is_session {
            let all = match rows.shells(entry.pane).len() {
                all @ 2.. if entry.is_split() => format!(" All {all} Shells"),
                _ => String::new(),
            };
            if entry.awake {
                lines.push(line(Choice::Sleep, &format!("Sleep{all}"), "", true));
            }
            lines.push(line(Choice::End, &format!("End{all}"), ENDS, !entry.awake));
        }
        let whole = rows.whole(entry.pane);
        let session = whole.as_ref().map_or_default(|(_, panes)| panes.clone());
        let count = rows.count_windows(entry.pane);
        let whole = whole.filter(|_| is_here && (is_session || count > 1));
        if let Some((name, _)) = whole {
            let text = format!("End Session {name}, {count} Window{}", if count == 1 { "" } else { "s" });
            lines.push(line(Choice::EndSession, &text, if is_session { ENDS } else { "" }, true));
        }
        Self { of, session, shells, lines, at, lit: None }
    }

    /// Moves to the next line, or to the one before. Goes round at the ends.
    pub const fn go(&mut self, down: bool) {
        let count = self.lines.len();
        self.lit = Some(match self.lit {
            Some(at) if down => (at + 1) % count,
            Some(at) => (at + count - 1) % count,
            None if down => 0,
            None => count - 1,
        });
    }

    pub fn chosen(&self) -> Option<Choice> {
        self.lines.get(self.lit?).map(|line| line.choice)
    }
}
