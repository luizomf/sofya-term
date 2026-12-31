//! The conversation that an agent has in a pane, and the command that continues it, for a shell that opens there after
//! the agent is gone.
//!
//! This only knows Claude Code. For each of its processes, it keeps a file that says which conversation is open there
//! now, since `/clear` begins another. It needs no setup, but it isn't documented either: if a later version does this
//! in another way, the shell just opens as usual.

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{BufRead as _, BufReader},
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::text::quote;

/// The only options that are kept, since a command line may have a password in it.
const ALONE: [&str; 7] =
    ["--allow-dangerously-skip-permissions", "--brief", "--chrome", "--ide", "--no-chrome", "--remote-control", SKIP];
const SKIP: &str = "--dangerously-skip-permissions";
/// Kept too, with their value, if that looks like one.
const VALUED: [&str; 3] = ["--effort", "--model", "--permission-mode"];
/// Not needed any more: they say which conversation it was, which is known by now, or give it a name, which it
/// remembers.
const SPENT: [&str; 9] =
    ["--continue", "--fork-session", "--from-pr", "--name", "--resume", "--session-id", "-c", "-n", "-r"];
/// What a value may have besides letters and digits, as in `opus[1m]`.
const MARKS: &str = "-._:/[]";
const LONGEST: usize = 100;

/// The file is written after the process has started. And Linux only tells the start to a hundredth of a second, by a
/// clock that may have been set since.
const SLACK: Duration = Duration::from_secs(2);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    id: String,
    /// The options that it was started with, as far as they're known to be harmless.
    options: Vec<String>,
}

/// What a running agent says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    session_id: String,
    kind: String,
    /// In milliseconds since 1970.
    started_at: u64,
    /// When its user last sent something, if they did since it began, or since it was resumed.
    prompted_at: Option<u64>,
}

impl Agent {
    /// The agent that is this process, if somebody talks with it there. One that a script runs (`claude -p`) keeps no
    /// file.
    #[must_use]
    pub fn of(process: u32) -> Option<Self> {
        let file = home()?.join("sessions").join(format!("{process}.json"));
        let agent: Self = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (agent.kind == "interactive" && agent.is(process)).then_some(agent)
    }

    /// An agent that was killed leaves its file, and another program may have its number by now.
    fn is(&self, process: u32) -> bool {
        let said = UNIX_EPOCH.checked_add(Duration::from_millis(self.started_at) + SLACK);
        sofya_kernel::began(process).zip(said).is_some_and(|(began, said)| began <= said)
    }

    /// Its conversation, if there's anything in it. If nobody has sent anything yet, as after `--resume`, this reads a
    /// part of the file.
    #[must_use]
    pub fn conversation(&self, process: u32) -> Option<Conversation> {
        let arguments = sofya_kernel::arguments(process)?;
        let conversation = Conversation { id: self.session_id.clone(), options: options(&arguments) };
        // Whoever asked for it by its ID knew that there was something in it.
        let has_some = self.prompted_at.is_some()
            || arguments.iter().any(|word| *word == *self.session_id)
            || conversation.file().and_then(first_model).is_some();
        has_some.then_some(conversation)
    }
}

impl Conversation {
    /// The command that continues it once it's closed. None if its file is gone, or if it was with a model of another
    /// provider: this command alone would then send all that was said to the wrong one.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        let is_id = self.id.len() == 36 && self.id.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit());
        if !is_id || first_model(self.file()?).is_some_and(|model| !model.starts_with("claude")) {
            return None;
        }
        // This comes from a file, and will be typed for a shell.
        let words: Vec<_> = self.options.iter().map(OsString::from).collect();
        let mut line = vec!["claude".to_owned()];
        line.extend(options(&words).iter().map(|word| as_word(word)));
        line.extend(["--resume".into(), self.id.clone()]);
        Some(line.join(" "))
    }

    /// Whether an agent has it open now: elsewhere, or in a shell that has just ended, until the agent leaves.
    #[must_use]
    pub fn is_open(&self) -> bool {
        let files = home().and_then(|home| fs::read_dir(home.join("sessions")).ok());
        files.into_iter().flatten().flatten().any(|file| {
            let process = file.path().file_stem().and_then(|name| name.to_str()?.parse().ok());
            process.and_then(Agent::of).is_some_and(|agent| agent.session_id == self.id)
        })
    }

    /// The file with all that was said. Claude Code deletes it after some weeks.
    fn file(&self) -> Option<File> {
        let folders = fs::read_dir(home()?.join("projects")).ok()?;
        let name = format!("{}.jsonl", self.id);
        // It's in the folder of the project where it began, which may not be this one.
        folders.flatten().find_map(|folder| File::open(folder.path().join(&name)).ok())
    }
}

/// The model that gave the first answer, if there's one. That's near the beginning of the file, however long the rest
/// is. In what somebody wrote, quotes are escaped, so it never looks like this.
fn first_model(conversation: File) -> Option<String> {
    let (mut lines, mut line) = (BufReader::new(conversation), vec![]);
    while lines.read_until(b'\n', &mut line).ok()? > 0 {
        let text = String::from_utf8_lossy(&line);
        let model = text.split_once(r#""model":""#).and_then(|(_, rest)| rest.split_once('"'));
        // `<synthetic>` is for messages of Claude Code itself, as when there's no network.
        if let Some((model, _)) =
            model.filter(|(model, _)| !model.starts_with('<') && text.contains(r#""type":"assistant""#))
        {
            return Some(model.into());
        }
        line.clear();
    }
    None
}

/// The options that may be kept, from the whole command line.
fn options(arguments: &[OsString]) -> Vec<String> {
    let mut words = arguments.iter().map(|word| word.to_str().unwrap_or("-")).take_while(|word| *word != "--");
    let (mut kept, mut knows_all) = (vec![], true);
    while let Some(word) = words.next() {
        let (name, value) = word.split_once('=').map_or((word, None), |(name, value)| (name, Some(value)));
        if ALONE.contains(&word) {
            kept.push((word, None));
        } else if VALUED.contains(&name) {
            match value.or_else(|| words.next()).filter(|value| is_value(value)) {
                Some(value) => kept.push((name, Some(value))),
                None => knows_all = false,
            }
        } else if name.starts_with('-') && !SPENT.contains(&name) {
            knows_all = false;
        }
    }
    // An unknown option may be what made it safe to skip questions, as `--tools` does. Then it has to ask again.
    kept.retain(|(name, value)| knows_all || *name != SKIP && (*name != "--permission-mode" || *value == Some("plan")));
    kept.into_iter().flat_map(|(name, value)| [Some(name), value]).flatten().map(str::to_owned).collect()
}

fn is_value(word: &str) -> bool {
    let is_mark = |letter| MARKS.contains(letter);
    (1..=LONGEST).contains(&word.len())
        && !word.starts_with('-')
        && word.chars().all(|letter| letter.is_ascii_alphanumeric() || is_mark(letter))
}

/// In a shell, `[` stands for other names.
fn as_word(word: &str) -> String {
    if word.contains('[') { quote(word.as_ref()).to_string_lossy().into_owned() } else { word.into() }
}

/// The folder of Claude Code's own files.
fn home() -> Option<PathBuf> {
    let own = env::var_os("CLAUDE_CONFIG_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    own.or_else(|| Some(env::home_dir()?.join(".claude")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(line: &str) -> String {
        options(&line.split(' ').map(OsString::from).collect::<Vec<_>>()).join(" ")
    }

    #[test]
    fn only_what_is_known_to_be_harmless_is_kept() {
        for (line, wanted) in [
            ("claude", ""),
            (
                "claude --effort high --model=opus[1m] --remote-control",
                "--effort high --model opus[1m] --remote-control",
            ),
            ("claude --remote-control notes --chrome", "--remote-control --chrome"),
            ("claude --resume 123 --fork-session --name x -c", ""),
            ("claude --dangerously-skip-permissions -- --model of a car", "--dangerously-skip-permissions"),
            ("claude --dangerously-skip-permissions fix it", "--dangerously-skip-permissions"),
            ("claude --settings {\"key\":\"secret\"} --brief", "--brief"),
            ("claude --model $(reboot) --effort", ""),
            ("claude --model a;b --effort a\nb --permission-mode 'x'", ""),
            ("claude --permission-mode plan", "--permission-mode plan"),
        ] {
            assert_eq!(kept(line), wanted, "{line}");
        }
    }

    #[test]
    fn one_with_a_limit_that_is_lost_asks_first_again() {
        for limit in ["--tools Read", "--disallowedTools Bash", "--mcp-config=x"] {
            assert_eq!(kept(&format!("claude --dangerously-skip-permissions --effort low {limit}")), "--effort low");
            for mode in ["bypassPermissions", "acceptEdits", "auto"] {
                assert_eq!(kept(&format!("claude --permission-mode {mode} {limit}")), "");
            }
        }
        assert_eq!(kept("claude --tools Read --permission-mode plan"), "--permission-mode plan");
    }

    #[test]
    fn what_a_file_says_is_typed_only_if_it_looks_right() {
        for id in ["", "1; reboot", "00000000-0000-4000-8000-00000000000\n", "00000000 0000 4000 8000 000000000001"] {
            assert_eq!(Conversation { id: id.into(), options: vec![] }.line(), None, "{id:?}");
        }
    }
}
