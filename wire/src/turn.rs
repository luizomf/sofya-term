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
}

/// How a wait ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum How {
    Stopped(Stop),
    Appeared,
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
    /// Whether the shell waits for a line, by the marks that it gives. None when they don't tell.
    pub at_prompt: Option<bool>,
    pub activity: Activity,
}

/// What a list of shells says of one that nobody looks at, beside its `Details`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doing {
    /// While something works, what it says that it does, or what those parts of it do that it has at work. Empty if they say
    /// nothing of it. How it stopped is in the details.
    pub words: String,
    /// Since when it works, or has a question, or is done: in milliseconds since 1970, by the clock of its machine. The keys
    /// that somebody gives it meanwhile begin nothing new.
    pub since: u64,
}

/// Of what goes on in a shell, or went on last, what only somebody who was there would know.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    /// It came of an Enter that somebody pressed in a window, and not of a command. An answer to a question makes nothing theirs.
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
