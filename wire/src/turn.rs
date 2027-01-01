//! For clients that use a shell without showing it, such as an agent with work for another: what to type, what to wait
//! for, and how it went.
//!
//! A **turn** begins with an Enter, and is over when the program that got it stops. Each has a number, which only grows
//! while the server lives, so a client can tell its own turn from the next.

use serde::{Deserialize, Serialize};

use crate::Key;

/// What to type in one go, with nobody else's keys in between.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Typing {
    pub steps: Vec<Step>,
    /// How long to wait, in milliseconds, while somebody has a line begun there. With None it's typed anyway, right
    /// after that line.
    pub patience: Option<u64>,
    /// Even if the program has a question, which this may answer, or if the command of the window has ended, which this
    /// may run again.
    pub anyway: bool,
    /// Types nothing if nobody there would say when it's done.
    pub awaited: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Step {
    /// Text as a paste. A program that can't tell pastes gets each line break as an Enter.
    Paste(String),
    /// Text as if each character was typed.
    Text(String),
    /// A key. After text it's held until the program has read all of that.
    Key(Key),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Until {
    /// The program that got the last Enter is done, or needs somebody.
    Stop,
    /// This text was printed since the last Enter, or is on the screen if there was none. If the program stops without
    /// it, that's the answer.
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    Stopped(Stop),
    Appeared,
    /// A program that doesn't say how it is got the last Enter, drew something, and has printed nothing for a while,
    /// though it reads what's typed. Nobody knows whether it's done.
    Quiet,
}

/// Why nothing goes on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stop {
    /// Ready, with nothing known of what came before.
    Idle,
    /// The command ended with this code: 128 and the number of the signal, if a signal ended it.
    Ended(i32),
    /// The program did what it was asked. It may say more, or the text is empty.
    Done(String),
    /// It gave up, with the reason if it gave one.
    Error(String),
    /// It needs somebody.
    Blocked {
        /// `permission`, `question` or `auth`. Empty when it doesn't say.
        kind: String,
        why: String,
    },
    /// The shell ended, and its pane is gone too.
    Gone,
}

/// Which text to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capture {
    pub part: Part,
    /// Joins a line that wrapped to the next row.
    pub joined: bool,
    /// With the escape codes of its colors.
    pub colored: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    /// From this row to that one, both included. 0 is the first of the screen, and those that scrolled away are
    /// negative. None stands for the first or the last of all.
    Rows([Option<i32>; 2]),
    /// The output of the last command, if the shell marks where that begins.
    Output,
}

/// What a `Status` doesn't tell of a shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    /// Whether the shell waits for a line. None when its marks don't tell.
    pub at_prompt: Option<bool>,
    pub activity: Activity,
}

/// More for a list of shells, beside the `Details`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    /// While something works, what it says that it does, or which parts of it work. Empty if it says neither.
    pub words: String,
    /// Since when it works, has its question or is done: in milliseconds since 1970, by the clock of its machine. Keys
    /// typed meanwhile don't change this.
    pub since: u64,
}

/// What a client that wasn't there can't know of what goes on, or went on last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    /// A person began it, by an Enter in a window. To answer a question of an agent doesn't count.
    pub by_hand: bool,
    /// A window showed the shell since it's as it is.
    pub seen: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Activity {
    /// Something goes on, and its end will be known.
    Working,
    Stopped(Stop),
    /// Nobody there says when it's done.
    Untold,
}
