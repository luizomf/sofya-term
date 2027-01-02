//! What Sofya knows of some agents besides what they report themselves (OSC 7501). Each has a file, and what is of one
//! agent alone is in there: `just check` fails when it's named elsewhere.

mod claude;
mod codex;
mod copilot;
mod crush;
mod gemini;
mod grok;
mod kimi;
mod pi;
mod qwen;

use std::{
    ffi::OsString,
    fmt::{self, Debug, Formatter},
    path::Path,
    time::{Duration, UNIX_EPOCH},
};

use crate::Running;

/// All of them. The first is of whatever was written down before there was more than one.
pub const AGENTS: [&Agent; 8] =
    [&claude::CLAUDE, &pi::PI, &qwen::QWEN, &grok::GROK, &crush::CRUSH, &codex::CODEX, &copilot::COPILOT, &kimi::KIMI];

/// Those that report nothing, and say how they are in the title that they give their window.
pub const TITLED: [&Titled; 1] = [&gemini::GEMINI];

pub struct Agent {
    /// Its name in its reports, and in what is written down of its conversations.
    pub app: &'static str,
    /// Its name for people.
    pub name: &'static str,
    /// The command that starts it.
    pub program: &'static str,
    /// Whether a process is this agent, by the name of its file.
    pub is: fn(&str) -> bool,
    /// What comes right before the ID of the conversation that it should go on with, and what each ID begins with.
    pub resume: &'static str,
    /// Whether it may report its program by its whole path. The line has only the name.
    pub by_path: bool,
    /// The only options that are kept, since a command line may have a password in it. In a command that the agent
    /// reported, another one means that it isn't offered. Each says the same when it's there twice.
    pub alone: &'static [&'static str],
    /// Kept too, with their value, if that looks like one.
    pub valued: &'static [&'static str],
    /// Options that it doesn't repeat in the command that it reports, though they held it back. It isn't offered after one
    /// that was started with any of these.
    pub unsaid: &'static [&'static str],
    /// Kept too, but only with one value: this folder of the user's home, which the agent reads without the option too.
    pub usual: Option<(&'static str, &'static str)>,
    /// What the value of such an option may have besides letters and digits. A shell must take each as it is, except for
    /// those that `as_word` quotes.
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

/// An agent that says how it is only in the title of its window.
///
/// Any program can set a title, and so can whatever prints in the window of this one: its title counts only while a
/// process of it is the one in front.
pub struct Titled {
    /// Its name, as in a report.
    pub app: &'static str,
    /// Whether a process with these arguments is this agent.
    pub is: fn(&[OsString]) -> bool,
    /// What a title of it says. None for one that says nothing of how it is.
    pub says: fn(&str) -> Option<Says>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Says {
    Rests,
    Works,
    /// It needs its user, and doesn't say for what.
    Asks,
}

impl Titled {
    /// The one that sets such a title, and what that says.
    #[must_use]
    pub fn of(title: &str) -> Option<(&'static Self, Says)> {
        TITLED.into_iter().find_map(|titled| Some((titled, (titled.says)(title)?)))
    }
}

impl Debug for Titled {
    fn fmt(&self, to: &mut Formatter<'_>) -> fmt::Result {
        to.write_str(self.app)
    }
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
    /// Whether it may do more without asking, with this option and its value. These go when another option has to be left
    /// out, which may be what made them safe, and then it asks. None for one that asks less than that even without them:
    /// with an option left out it isn't offered at all.
    pub frees: Option<fn(&str, Option<&str>) -> bool>,
}

/// A file is written after the process has started. And Linux only tells the start to a hundredth of a second, by a clock
/// that may have been set since.
const SLACK: Duration = Duration::from_secs(2);

/// Whether this process was there already at this time, in milliseconds since 1970. An agent that was killed leaves what it
/// wrote of itself, and another program may have its number by now.
fn was_there(process: u32, at: u64) -> bool {
    let at = UNIX_EPOCH.checked_add(Duration::from_millis(at) + SLACK);
    sofya_kernel::began(process).zip(at).is_some_and(|(began, at)| began <= at)
}

/// The process of an agent on Node that this one only started, as some do to have other settings or more memory. None if
/// this isn't the `node` that its user's command started, or if it put the agent in a sandbox: a line that goes without
/// what limited it would be wrong.
fn started_by(process: u32, program: &str) -> Option<u32> {
    let arguments = sofya_kernel::arguments(process)?;
    let options = options_after(&arguments, program)?;
    let child = sofya_kernel::child(process).ok()??;
    (sofya_kernel::arguments(child)?.ends_with(options) && !sofya_kernel::is_confined(child)).then_some(child)
}

/// What follows the program in the arguments of a `node` that runs it.
fn options_after<'a>(arguments: &'a [OsString], program: &str) -> Option<&'a [OsString]> {
    let is = |word: &OsString, name: &str| Path::new(word).file_name() == Some(name.as_ref());
    match arguments {
        [node, script, options @ ..] if is(node, "node") && is(script, program) => Some(options),
        _ => None,
    }
}

/// The lines of a sign from each of these points to the next.
fn through<const POINTS: usize>(points: [[f32; 2]; POINTS]) -> Vec<[[f32; 2]; 2]> {
    points.array_windows().copied().collect()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_node_of_an_agent_speaks_for_its_child() {
        for (line, options) in [
            ("node /usr/local/bin/qwen --yolo -d", Some("--yolo -d")),
            ("/opt/homebrew/bin/node /opt/homebrew/bin/qwen", Some("")),
            ("node", None),
            ("node /usr/local/bin/other qwen", None),
            ("/bin/sh /home/a/bin/qwen", None),
            ("firejail --net=none qwen", None),
            ("npm exec qwen", None),
        ] {
            let words: Vec<_> = line.split(' ').map(OsString::from).collect();
            let found = options_after(&words, "qwen").map(|options| options.join(" ".as_ref()));
            assert_eq!(found, options.map(OsString::from), "{line}");
        }
    }
}
