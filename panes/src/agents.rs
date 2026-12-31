//! What Sofya knows of some agents besides what they report themselves (OSC 7501). Each has a file, and what is of one
//! agent alone is in there: `just check` fails when it's named elsewhere.

mod claude;
mod pi;

use std::fmt::{self, Debug, Formatter};

use crate::Running;

/// All of them. The first is of whatever was written down before there was more than one.
pub const AGENTS: [&Agent; 2] = [&claude::CLAUDE, &pi::PI];

pub struct Agent {
    /// Its name in its reports, and in what is written down of its conversations.
    pub app: &'static str,
    /// Its name for people.
    pub name: &'static str,
    /// The command that starts it.
    pub program: &'static str,
    /// Whether a process is this agent, by the name of its file.
    pub is: fn(&str) -> bool,
    /// The option before the ID of the conversation that it should go on with.
    pub resume: &'static str,
    /// The only options that are kept, since a command line may have a password in it. In a command that the agent
    /// reported, another one means that it isn't offered. Each says the same when it's there twice.
    pub alone: &'static [&'static str],
    /// Kept too, with their value, if that looks like one.
    pub valued: &'static [&'static str],
    /// Kept too, but only with one value: this folder of the user's home, which the agent reads without the option too.
    pub usual: Option<(&'static str, &'static str)>,
    /// What the value of such an option may have besides letters and digits. A shell must take each as it is, except `[`
    /// and `*`, which are quoted.
    pub marks: &'static str,
    /// None for one that reports the way back to each conversation itself (OSC 7577).
    pub files: Option<Files>,
    /// Its input box, if what is in it can be told from the screen.
    pub input: Option<Input>,
    /// The key that sets a draft aside until the next message is sent, as `send-keys` takes it.
    pub aside: Option<&'static str>,
    /// If it takes a picture from the clipboard with Control V: the processes that may be in the same group and never
    /// have the keyboard, which are what started it and what it starts. Any other may be the editor that it opens,
    /// where Control V does something else.
    pub pictures: Option<&'static [&'static str]>,
    /// Whether these words of it, while it works, say that its turn is over and only commands go on.
    pub only_left_commands: fn(&str) -> bool,
    /// The lines of its sign, in a square of 14.
    pub sign: fn() -> Vec<[[f32; 2]; 2]>,
}

/// How to find its conversations in the files that it keeps, by their IDs.
pub struct Files {
    /// The agent that is this process, if somebody talks with it there.
    pub running: fn(u32) -> Option<Running>,
    /// Whether anything was said in it.
    pub has_some: fn(&str) -> bool,
    /// Whether its command alone would go on with it.
    pub goes_on: fn(&str) -> bool,
    /// Whether an agent has it open now.
    pub is_open: fn(&str) -> bool,
    /// Options that aren't needed any more: they say which conversation it was, which is known by now, or give it a
    /// name, which it remembers.
    pub spent: &'static [&'static str],
    /// Whether it may do more without asking, with this option and its value.
    pub frees: fn(&str, Option<&str>) -> bool,
}

/// An input box: the rows between two rules, where the first row begins with a prompt.
#[derive(Clone, Copy, Debug)]
pub struct Input {
    pub rule: char,
    pub prompt: char,
    /// In place of `prompt` when the text is for a shell.
    pub shell_prompt: char,
    /// Follows either of them.
    pub gap: char,
    /// How the suggestion begins where what is typed goes to another agent, though the box looks the same.
    pub to_another: &'static str,
}

impl Agent {
    /// The one with this name in its reports.
    #[must_use]
    pub fn called(app: &str) -> Option<&'static Self> {
        AGENTS.into_iter().find(|agent| agent.app == app)
    }

    /// The one that this process is, by the name of its file.
    #[must_use]
    pub fn in_file(name: &str) -> Option<&'static Self> {
        AGENTS.into_iter().find(|agent| (agent.is)(name))
    }
}

impl PartialEq for Agent {
    fn eq(&self, other: &Self) -> bool {
        self.app == other.app
    }
}

impl Eq for Agent {}

impl Debug for Agent {
    fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
        to.write_str(self.app)
    }
}
