//! For who uses a shell without showing it, as an agent that has another work for it: what to type, what to wait for,
//! and how what was asked of it goes.
//!
//! A **turn** begins with an Enter and is over when what got it stops. Each has a number, which grows for as long as the
//! server lives, so who asked for one knows it from the next.

use serde::{Deserialize, Serialize};

use crate::Key;

/// What to type, in one go: nobody else's keys come in the middle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typing {
    pub steps: Vec<Step>,
    /// The pane where this was asked for, if it was in one.
    pub from: Option<u32>,
    /// How long to wait, in milliseconds, while somebody has a line begun there. None is to type after it, or in it.
    pub patience: Option<u64>,
    /// Even for a program that has a question, which this may answer, or after the end of the command, which this may
    /// run again.
    pub anyway: bool,
    /// Types nothing if nobody there would say when it's done.
    pub awaited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// Text that goes in whole. A program that can't tell a paste from typing gets each line break as an Enter.
    Paste(String),
    /// The same characters as if each was typed.
    Text(String),
    /// One that follows text goes when the program has read all of it.
    Key(Key),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Until {
    /// What got the last Enter is done with it, or needs somebody.
    Stop,
    /// This text is in what was printed since the last Enter, or on the screen if there was none. The answer is how
    /// it stopped, if it does without that.
    Text(String),
    /// Nothing was printed for so many milliseconds, nor was there an Enter.
    Quiet(u64),
}

/// How a wait ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    Stopped(Stop),
    Appeared,
    Quiet,
}

/// Why nothing goes on in a shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stop {
    /// It's ready, and says nothing of what came before.
    Idle,
    /// The command ended with this code: 128 and the number of the signal, if one ended it.
    Ended(i32),
    /// The program did what it was asked, and says this of it, or nothing.
    Done(String),
    /// It gave up, and says why, or nothing.
    Error(String),
    /// It needs somebody.
    Blocked {
        /// `permission`, `question` or `auth`. Empty when it didn't say.
        kind: String,
        why: String,
    },
    /// The shell ended, and its window goes with it.
    Gone,
}

/// Which part of the screen, or of what scrolled away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub part: Part,
    /// A line that went on in the next row for lack of room is one line.
    pub joined: bool,
    /// With the codes for its colors.
    pub colored: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    /// From this row to that one, both included. The first of the screen is 0, and those that scrolled away are before
    /// it. None is the very first, and the last.
    Rows([Option<i32>; 2]),
    /// What the last command printed. It takes a shell that marks where it began.
    Output,
}

/// How a shell is, for who wants to know more than its `Status`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    /// The columns and the rows.
    pub size: [u16; 2],
    /// The file of its terminal.
    pub tty: String,
    /// Whether a program has the alternate screen.
    pub alternate: bool,
    /// Somebody has a line begun.
    pub begun: bool,
    /// Whether the shell waits for a line, by the marks that it gives. None when they don't tell.
    pub at_prompt: Option<bool>,
    pub activity: Activity,
    /// When it came to be so, in milliseconds since 1970. With the turn, it tells one stop from another.
    pub since: u64,
    /// The number of the last Enter, or 0.
    pub turn: u64,
    /// Who gave it. Whoever it was is the one to be told how it went.
    pub giver: Giver,
    /// The program that reports how it is (OSC 7501), or that did in this turn. Empty when none does.
    pub app: String,
    /// All its reports that count now, the oldest first.
    pub reports: Vec<Report>,
    /// When something was last printed, in milliseconds since 1970, as of this message: it isn't sent for this alone.
    pub printed: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    /// Something goes on, and its end will be known.
    Working,
    Stopped(Stop),
    /// Nobody there says when it's done.
    Untold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Giver {
    /// Nothing was asked of it since it began.
    Nobody,
    /// Who has it in a window.
    Window,
    /// A command, typed in this pane if it was in one.
    Command(Option<u32>),
}

/// What a program says of one of the things that it does (OSC 7501).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Empty for the program itself. `build/test` is a part of `build`.
    pub id: String,
    pub record: Record,
    pub title: String,
    pub message: String,
    /// Of a hundred.
    pub percent: Option<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Record {
    Idle,
    Working,
    Done,
    /// It says what it needs, as in `Stop::Blocked`.
    Blocked(String),
    Error,
}
