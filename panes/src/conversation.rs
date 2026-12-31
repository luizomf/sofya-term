//! The conversation that an agent has in a pane, and the command that continues it, for a shell that opens there after
//! the agent is gone. What differs from one agent to the next is in `agents`.

use std::ffi::OsString;

use serde::{Deserialize, Serialize};

use crate::{
    agents::{AGENTS, Agent},
    text::quote,
};

/// What a value may have besides letters and digits, as in `opus[1m]`.
const MARKS: &str = "-._:/[]";
const LONGEST: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    /// The agent that it's with, by its name in its reports. A later version may know others, and then this one offers
    /// nothing.
    agent: String,
    id: String,
    /// The options that it was started with, as far as they're known to be harmless.
    options: Vec<String>,
}

/// An agent that runs, by the files that it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub(crate) agent: &'static Agent,
    /// Its conversation.
    pub(crate) id: String,
    /// When its user last sent something, if they did since it began, or since it was resumed.
    pub(crate) prompted_at: Option<u64>,
}

impl Running {
    /// The agent that is this process, if somebody talks with it there.
    #[must_use]
    pub fn of(process: u32) -> Option<Self> {
        AGENTS.into_iter().find_map(|agent| (agent.files.running)(process))
    }

    /// Its conversation, if there's anything in it. If nobody has sent anything yet, as after it was resumed, this
    /// reads a part of the file.
    #[must_use]
    pub fn conversation(&self, process: u32) -> Option<Conversation> {
        let arguments = sofya_kernel::arguments(process)?;
        // Whoever asked for it by its ID knew that there was something in it.
        let has_some = self.prompted_at.is_some()
            || arguments.iter().any(|word| *word == *self.id)
            || (self.agent.files.has_some)(&self.id);
        has_some.then(|| Conversation {
            agent: self.agent.app.into(),
            id: self.id.clone(),
            options: options(self.agent, &arguments),
        })
    }
}

impl Default for Conversation {
    /// What an older version wrote down doesn't say which agent it's with, since there was only one.
    fn default() -> Self {
        Self { agent: AGENTS[0].app.into(), id: String::new(), options: vec![] }
    }
}

impl Conversation {
    /// The command that continues it once it's closed. None if that alone wouldn't go on with it.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        let agent = Agent::called(&self.agent)?;
        let is_id = self.id.len() == 36 && self.id.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit());
        if !is_id || !(agent.files.goes_on)(&self.id) {
            return None;
        }
        // This comes from a file, and will be typed for a shell.
        let words: Vec<_> = self.options.iter().map(OsString::from).collect();
        let mut line = vec![agent.program.to_owned()];
        line.extend(options(agent, &words).iter().map(|word| as_word(word)));
        line.extend([agent.resume.into(), self.id.clone()]);
        Some(line.join(" "))
    }

    /// Whether an agent has it open now: elsewhere, or in a shell that has just ended, until the agent leaves.
    #[must_use]
    pub fn is_open(&self) -> bool {
        Agent::called(&self.agent).is_some_and(|agent| (agent.files.is_open)(&self.id))
    }
}

/// The options that may be kept, from the whole command line.
fn options(agent: &Agent, arguments: &[OsString]) -> Vec<String> {
    let mut words = arguments.iter().map(|word| word.to_str().unwrap_or("-")).take_while(|word| *word != "--");
    let (mut kept, mut knows_all) = (vec![], true);
    while let Some(word) = words.next() {
        let (name, value) = word.split_once('=').map_or((word, None), |(name, value)| (name, Some(value)));
        if agent.alone.contains(&word) {
            kept.push((word, None));
        } else if agent.valued.contains(&name) {
            match value.or_else(|| words.next()).filter(|value| is_value(value)) {
                Some(value) => kept.push((name, Some(value))),
                None => knows_all = false,
            }
        } else if name.starts_with('-') && !agent.spent.contains(&name) {
            knows_all = false;
        }
    }
    // An unknown option may be what made it safe to skip questions, as `--tools` does. Then it has to ask again.
    kept.retain(|(name, value)| knows_all || !(agent.frees)(name, *value));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(line: &str) -> String {
        options(AGENTS[0], &line.split(' ').map(OsString::from).collect::<Vec<_>>()).join(" ")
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
            assert_eq!(Conversation { id: id.into(), ..Conversation::default() }.line(), None, "{id:?}");
        }
    }

    #[test]
    fn what_an_older_version_or_a_later_one_wrote_down_is_read() {
        // From a list of December 2026, when there was only one agent.
        let old = r#"{"id": "00000000-0000-4000-8000-000000207420", "options": ["--model", "any[1m]"]}"#;
        let conversation: Conversation = serde_json::from_str(old).unwrap();
        assert_eq!((&*conversation.agent, conversation.options.len()), (AGENTS[0].app, 2));
        let later = old.replace(r#""options""#, r#""agent": "of-later", "more": {}, "options""#);
        let conversation: Conversation = serde_json::from_str(&later).unwrap();
        assert_eq!((conversation.line(), conversation.is_open()), (None, false));
    }
}
