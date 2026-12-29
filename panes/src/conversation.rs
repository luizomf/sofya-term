//! The conversation that an agent has in a pane, and the line that goes on with it once the agent is gone, for a shell that
//! opens there later.
//!
//! Only Claude Code's are known here. It keeps a file for each one that runs, by its process, which says what conversation it
//! has by now: another begins with `/clear`. Nothing has to be set up for that, and nobody promised it: if a later version
//! does it in another way, the shell opens as it always did.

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

/// What it was started with goes on the line only if it's one of these: a command line may have a password in it.
const ALONE: [&str; 7] =
    ["--allow-dangerously-skip-permissions", "--brief", "--chrome", "--ide", "--no-chrome", "--remote-control", SKIP];
const SKIP: &str = "--dangerously-skip-permissions";
/// These have a value, which has to look like one.
const VALUED: [&str; 3] = ["--effort", "--model", "--permission-mode"];
/// These say which conversation it was, which is known by now, or what it's called, which it remembers.
const SPENT: [&str; 9] =
    ["--continue", "--fork-session", "--from-pr", "--name", "--resume", "--session-id", "-c", "-n", "-r"];
/// What a value may have, past letters and digits, as in `opus[1m]`.
const MARKS: &str = "-._:/[]";
const LONGEST: usize = 100;

/// A process begins, and says so in its file later. The kernel of a Linux tells when only to a hundredth, from a clock
/// that may have been set since.
const SLACK: Duration = Duration::from_secs(2);

/// One that can be gone on with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    id: String,
    /// How it was started, as far as that is known to be harmless.
    options: Vec<String>,
}

/// What an agent that runs says of itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Agent {
    session_id: String,
    kind: String,
    /// In milliseconds since 1970.
    started_at: u64,
    /// When somebody last gave it something in this conversation, if they did since it began, or since it was resumed.
    prompted_at: Option<u64>,
}

impl Agent {
    /// The one that is this process, if somebody talks with it there. One that a script runs (`claude -p`) keeps no file.
    #[must_use]
    pub fn of(process: u32) -> Option<Self> {
        let file = home()?.join("sessions").join(format!("{process}.json"));
        let agent: Self = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
        (agent.kind == "interactive" && agent.is(process)).then_some(agent)
    }

    /// One that was killed leaves its file, and another program may have its number by now.
    fn is(&self, process: u32) -> bool {
        let said = UNIX_EPOCH.checked_add(Duration::from_millis(self.started_at) + SLACK);
        sofya_kernel::began(process).zip(said).is_some_and(|(began, said)| began <= said)
    }

    /// The conversation that it has, if there's anything in it. This reads a part of it when nobody said anything there yet,
    /// as after `--resume`.
    #[must_use]
    pub fn conversation(&self, process: u32) -> Option<Conversation> {
        let arguments = sofya_kernel::arguments(process)?;
        let conversation = Conversation { id: self.session_id.clone(), options: options(&arguments) };
        // Whoever asked for it by its name knew that there was something in it, if only a question.
        let has_some = self.prompted_at.is_some()
            || arguments.iter().any(|word| *word == *self.session_id)
            || conversation.file().and_then(first_model).is_some();
        has_some.then_some(conversation)
    }
}

impl Conversation {
    /// What to type to go on with it, once it isn't open. None if there's nothing left of it, or if it was with a model
    /// of somebody else, which takes more than this line: with it alone all that was said would go to another place.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        let is_id = self.id.len() == 36 && self.id.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit());
        if !is_id || first_model(self.file()?).is_some_and(|model| !model.starts_with("claude")) {
            return None;
        }
        // It was in a file since then, and is typed for a shell.
        let words: Vec<_> = self.options.iter().map(OsString::from).collect();
        let mut line = vec!["claude".to_owned()];
        line.extend(options(&words).iter().map(|word| as_word(word)));
        line.extend(["--resume".into(), self.id.clone()]);
        Some(line.join(" "))
    }

    /// Whether some agent has it now: elsewhere, or in a shell that ended, for as long as it takes to leave.
    #[must_use]
    pub fn is_open(&self) -> bool {
        let files = home().and_then(|home| fs::read_dir(home.join("sessions")).ok());
        files.into_iter().flatten().flatten().any(|file| {
            let process = file.path().file_stem().and_then(|name| name.to_str()?.parse().ok());
            process.and_then(Agent::of).is_some_and(|agent| agent.session_id == self.id)
        })
    }

    /// Where all that was said is. Claude Code deletes it after some weeks.
    fn file(&self) -> Option<File> {
        let folders = fs::read_dir(home()?.join("projects")).ok()?;
        let name = format!("{}.jsonl", self.id);
        // It's in the folder of the project where it began, which may be another by now.
        folders.flatten().find_map(|folder| File::open(folder.path().join(&name)).ok())
    }
}

/// The one that gave the first answer, if anybody did. It's near the beginning, however long the rest is. What somebody
/// wrote has its quotes escaped, and never looks like this.
fn first_model(conversation: File) -> Option<String> {
    let (mut lines, mut line) = (BufReader::new(conversation), vec![]);
    while lines.read_until(b'\n', &mut line).ok()? > 0 {
        let text = String::from_utf8_lossy(&line);
        let model = text.split_once(r#""model":""#).and_then(|(_, rest)| rest.split_once('"'));
        // `<synthetic>` is what it says by itself, as when the network is gone.
        if let Some((model, _)) =
            model.filter(|(model, _)| !model.starts_with('<') && text.contains(r#""type":"assistant""#))
        {
            return Some(model.into());
        }
        line.clear();
    }
    None
}

/// Those that may stay, out of all that it was started with, its own name first.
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
    // What isn't known may be what kept it from doing harm, as `--tools` does, and then it's to ask first again.
    kept.retain(|(name, value)| knows_all || *name != SKIP && (*name != "--permission-mode" || *value == Some("plan")));
    kept.into_iter().flat_map(|(name, value)| [Some(name), value]).flatten().map(str::to_owned).collect()
}

fn is_value(word: &str) -> bool {
    let is_mark = |letter| MARKS.contains(letter);
    (1..=LONGEST).contains(&word.len())
        && !word.starts_with('-')
        && word.chars().all(|letter| letter.is_ascii_alphanumeric() || is_mark(letter))
}

/// `[` stands for other names in a shell.
fn as_word(word: &str) -> String {
    if word.contains('[') { quote(word.as_ref()).to_string_lossy().into_owned() } else { word.into() }
}

/// Where Claude Code keeps what it knows.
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
