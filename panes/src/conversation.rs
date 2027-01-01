//! The conversation that an agent has in a pane, and the command that continues it, for a shell that opens there after
//! the agent is gone. What differs from one agent to the next is in `agents`.

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use serde::{Deserialize, Serialize};

use crate::{
    agents::{AGENTS, Agent, Files},
    text::quote,
};

const LONGEST: usize = 100;

/// Two answers of when a process began may differ by this much, in milliseconds: Linux counts from when the machine
/// started, by a clock that may be set meanwhile.
const SLACK: u64 = 2000;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Conversation {
    /// The agent that it's with, by its name in its reports. A later version may know others, and then this one offers
    /// nothing.
    agent: String,
    id: String,
    /// The options that it was started with, as far as they're known to be harmless.
    options: Vec<String>,
    /// The agent that reported it. One with files of its own tells by those whether it has it open.
    #[serde(skip_serializing_if = "Option::is_none")]
    owner: Option<Owner>,
}

/// A process, and when it began, in milliseconds since 1970: another one may have its number by now.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Owner {
    process: u32,
    began: u64,
}

/// An agent that runs, by the files that it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    pub(crate) agent: &'static Agent,
    /// Its conversation.
    pub(crate) id: String,
    /// When its user last sent something, if they did since it began, or since it was resumed.
    pub(crate) prompted_at: Option<u64>,
    /// The only folder where its command finds the conversation, for one that looks in the folder of its shell.
    pub(crate) folder: Option<PathBuf>,
}

impl Running {
    /// The agent that is this process, if somebody talks with it there.
    #[must_use]
    pub fn of(process: u32) -> Option<Self> {
        AGENTS.into_iter().find_map(|agent| (agent.files.as_ref()?.running)(process))
    }

    /// Its conversation, if there's anything in it and its command would find it from the folder where this shell is. If
    /// nobody has sent anything yet, as after it was resumed, this reads a part of the file.
    #[must_use]
    pub fn conversation(&self, process: u32, shell: Option<u32>) -> Option<Conversation> {
        if self.folder.is_some() && self.folder != shell.and_then(sofya_kernel::cwd) {
            return None;
        }
        let (files, arguments) = (self.agent.files.as_ref()?, sofya_kernel::arguments(process)?);
        // Whoever asked for it by its ID knew that there was something in it.
        let has_some =
            self.prompted_at.is_some() || arguments.iter().any(|word| *word == *self.id) || (files.has_some)(&self.id);
        let options = options(self.agent, files, &arguments).filter(|_| has_some)?;
        Some(Conversation { agent: self.agent.app.into(), id: self.id.clone(), options, owner: None })
    }
}

impl Default for Conversation {
    /// What an older version wrote down doesn't say which agent it's with, since there was only one.
    fn default() -> Self {
        Self { agent: AGENTS[0].app.into(), id: String::new(), options: vec![], owner: None }
    }
}

impl Owner {
    fn of(process: u32) -> Option<Self> {
        let began = sofya_kernel::began(process)?.duration_since(UNIX_EPOCH).ok()?;
        Some(Self { process, began: began.as_millis().try_into().ok()? })
    }

    fn lives(self) -> bool {
        Self::of(self.process).is_some_and(|now| now.began.abs_diff(self.began) <= SLACK)
    }
}

impl Conversation {
    /// What this process, an agent, reported as the command that goes on with its conversation. Only the ID and the
    /// options are taken from it, and `line` makes a command of those. None if anything else is in it: an option that
    /// is left out may be what kept the agent from doing more than its user wants.
    #[must_use]
    pub fn reported(command: &[String], process: u32) -> Option<Self> {
        let (program, words) = command.split_first()?;
        let agent = AGENTS.into_iter().find(|agent| agent.files.is_none() && is_program(agent, program))?;
        if !agent.unsaid.is_empty() && !says_all(agent, &sofya_kernel::arguments(process)?) {
            return None;
        }
        let (id, options) = split_id(agent, words)?;
        let options = known(agent, &options, env::home_dir().as_deref()).filter(|_| is_id(id))?;
        Some(Self { agent: agent.app.into(), id: id.into(), options, owner: Owner::of(process) })
    }

    /// The command that continues it once it's closed. None if that alone wouldn't go on with it.
    #[must_use]
    pub fn line(&self) -> Option<String> {
        let agent = Agent::called(&self.agent)?;
        // This comes from a file, and will be typed for a shell.
        let options = match &agent.files {
            _ if !is_id(&self.id) => return None,
            Some(files) if (files.goes_on)(&self.id) => {
                options(agent, files, &self.options.iter().map(OsString::from).collect::<Vec<_>>())?
            }
            Some(_) => return None,
            None => known(agent, &self.options, env::home_dir().as_deref())?,
        };
        let mut line = vec![agent.program.to_owned()];
        line.extend(options.iter().map(|word| as_word(word)));
        line.push(format!("{}{}", agent.resume, self.id));
        Some(line.join(" "))
    }

    /// Whether an agent has it open now: elsewhere, or in a shell that has just ended, until the agent leaves.
    #[must_use]
    pub fn is_open(&self) -> bool {
        let files = Agent::called(&self.agent).and_then(|agent| agent.files.as_ref());
        files.map_or_else(|| self.owner.is_some_and(Owner::lives), |files| (files.is_open)(&self.id))
    }

    /// Whether this is the same one, whoever has it.
    pub(crate) fn is_with(&self, other: &Self) -> bool {
        (&self.agent, &self.id) == (&other.agent, &other.id)
    }
}

/// Whether this is how the agent names its program in what it reports.
fn is_program(agent: &Agent, program: &str) -> bool {
    let path = Path::new(program);
    program == agent.program || agent.by_path && path.is_absolute() && path.ends_with(agent.program)
}

/// The ID in the words of a command, after what comes before it, and the other words.
fn split_id<'a>(agent: &Agent, words: &'a [String]) -> Option<(&'a str, Vec<String>)> {
    // Either in a word after the option, or joined to it, as in `--resume=ID`.
    let (option, start) = match agent.resume.split_once(' ') {
        Some((option, start)) => (Some(option), start),
        None => (None, agent.resume),
    };
    let is_it = |word: &String| option.map_or_else(|| word.starts_with(start), |option| word == option);
    let (before, rest) = words.split_at(words.iter().position(is_it)?);
    let (id, after) = rest.get(usize::from(option.is_some())..)?.split_first()?;
    Some((id.strip_prefix(start)?, [before, after].concat()))
}

/// Whether one with these arguments repeats all that held it back in what it reports.
fn says_all(agent: &Agent, arguments: &[OsString]) -> bool {
    let is_unsaid = |word: &str| agent.unsaid.contains(&word.split_once('=').map_or(word, |(name, _)| name));
    !arguments.iter().any(|word| word.to_str().is_some_and(is_unsaid))
}

/// The options that may be kept, from the whole command line. None if it must not be offered without the others.
fn options(agent: &Agent, files: &Files, arguments: &[OsString]) -> Option<Vec<String>> {
    let mut words = arguments.iter().map(|word| word.to_str().unwrap_or("-")).take_while(|word| *word != "--");
    // Some take a plain `false` as the value of the option before it, and `--` as that of `-i`, with more options after it.
    let may_mislead = |word: &OsString| ["--", "false", "true"].iter().any(|one| word == one);
    let (mut kept, mut knows_all) = (vec![], files.frees.is_some() || !arguments.iter().any(may_mislead));
    while let Some(word) = words.next() {
        let (name, value) = word.split_once('=').map_or((word, None), |(name, value)| (name, Some(value)));
        if agent.alone.contains(&word) {
            kept.push((word, None));
        } else if agent.valued.contains(&name) {
            match value.or_else(|| words.next()).filter(|value| is_value(agent, value)) {
                Some(value) => kept.push((name, Some(value))),
                None => knows_all = false,
            }
        } else if name.starts_with('-') && !files.spent.contains(&name) {
            knows_all = false;
        }
    }
    if !knows_all {
        // An unknown option may be what made it safe to skip questions, as `--tools` does. Then it has to ask again.
        let frees = files.frees?;
        kept.retain(|(name, value)| !frees(name, *value));
    }
    Some(kept.into_iter().flat_map(|(name, value)| [Some(name), value]).flatten().map(str::to_owned).collect())
}

/// These options, if all of them are kept, each with its value, for a user with this home.
///
/// One that is there again and changes nothing by that is left out. Whoever has an alias or a script for the agent, with
/// options in it, gets those again each time that the line goes through it, and the line would grow with each restart.
/// Of `valued` all stay, since the last one may count.
fn known(agent: &Agent, options: &[String], home: Option<&Path>) -> Option<Vec<String>> {
    let mut words = options.iter().map(String::as_str);
    let mut kept: Vec<&str> = vec![];
    while let Some(word) = words.next() {
        if agent.alone.contains(&word) {
            if !kept.contains(&word) {
                kept.push(word);
            }
        } else if agent.valued.contains(&word) {
            kept.extend([word, words.next().filter(|value| is_value(agent, value))?]);
        } else if let Some((name, value)) = word.split_once('=').filter(|_| agent.resume.ends_with('=')) {
            // One that joins the ID to its option joins the other values too.
            if !agent.valued.contains(&name) || !is_value(agent, value) {
                return None;
            }
            kept.push(word);
        } else {
            let (_, folder) = agent.usual.filter(|(name, _)| *name == word)?;
            let is_usual = |value: &&str| is_value(agent, value) && is_at_home(value, folder, home);
            let value = words.next().filter(is_usual)?;
            if !kept.contains(&word) {
                kept.extend([word, value]);
            }
        }
    }
    Some(kept.into_iter().map(str::to_owned).collect())
}

/// Whether this is that folder of the home, letter by letter, so nothing has to be looked up on the disk. Another way to
/// write it, as with `..` or from the folder of the shell, may lead elsewhere by the time that the line is sent.
fn is_at_home(word: &str, folder: &str, home: Option<&Path>) -> bool {
    home.is_some_and(|home| home.is_absolute() && home.join(folder).as_os_str() == word)
}

/// Whether this is a UUID.
fn is_id(word: &str) -> bool {
    let is_dash = |at| [8, 13, 18, 23].contains(&at);
    word.len() == 36
        && word.bytes().enumerate().all(|(at, byte)| if is_dash(at) { byte == b'-' } else { byte.is_ascii_hexdigit() })
}

fn is_value(agent: &Agent, word: &str) -> bool {
    let is_mark = |letter| agent.marks.contains(letter);
    (1..=LONGEST).contains(&word.len())
        && !word.starts_with('-')
        && word.chars().all(|letter| letter.is_ascii_alphanumeric() || is_mark(letter))
}

/// In a shell, `[` and `*` stand for other names, and the others don't stay in a word.
fn as_word(word: &str) -> String {
    if word.contains(['[', '*', '(', ')', ' ']) {
        quote(word.as_ref()).to_string_lossy().into_owned()
    } else {
        word.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept_of(agent: &Agent, line: &str) -> Option<String> {
        let words: Vec<_> = line.split(' ').map(OsString::from).collect();
        Some(options(agent, agent.files.as_ref().unwrap(), &words)?.join(" "))
    }

    fn kept(line: &str) -> String {
        kept_of(AGENTS[0], line).unwrap()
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
            ("claude --model a,b --effort *", ""),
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

    /// By themselves they ask less than Claude Code does, so what is lost may be all that held them back.
    #[test]
    fn one_that_asks_little_is_not_offered_without_its_limits() {
        let kept = |line: &str| kept_of(Agent::called("qwen-code").unwrap(), line);
        for (line, wanted) in [
            ("node /usr/bin/qwen", ""),
            ("qwen --approval-mode plan -m any", "--approval-mode plan -m any"),
            ("qwen --approval-mode=plan -d", "--approval-mode plan -d"),
            ("qwen --safe-mode --resume 123 -c", "--safe-mode"),
            ("qwen -i hello --bare", "--bare"),
        ] {
            assert_eq!(kept(line).as_deref(), Some(wanted), "{line}");
        }
        for line in [
            "qwen --exclude-tools shell",
            "qwen --approval-mode plan --sandbox",
            "qwen --openai-api-key secret",
            "qwen --approvalMode plan",
            "qwen --approval-mode $(reboot)",
            "qwen --approval-mode",
            "qwen -dy",
            "qwen --yolo false",
            "qwen --safe-mode false",
            "qwen --yolo=false",
            "qwen -i -- --approval-mode plan",
            "qwen -r -- --exclude-tools shell",
            "node --max-old-space-size=4096 /usr/bin/qwen",
        ] {
            assert_eq!(kept(line), None, "{line}");
        }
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

    const ID: &str = "019b7424-2d5e-7c11-8a55-0123456789ab";

    fn reported(command: &str) -> Option<String> {
        let command: Vec<_> = command.split(' ').map(ToOwned::to_owned).collect();
        Conversation::reported(&command, 1)?.line()
    }

    #[test]
    fn a_reported_command_is_made_again_from_what_is_known_of_it() {
        for (command, line) in [
            (format!("pi --session {ID}"), format!("pi --session {ID}")),
            (
                format!("pi --session {ID} -t read,grep --no-extensions"),
                format!("pi -t read,grep --no-extensions --session {ID}"),
            ),
            (format!("pi -xt mcp__a_* --session {ID} -nc"), format!("pi -xt 'mcp__a_*' -nc --session {ID}")),
            (format!("pi --session {ID} --models any[1m]"), format!("pi --models 'any[1m]' --session {ID}")),
        ] {
            assert_eq!(reported(&command), Some(line), "{command}");
        }
    }

    #[test]
    fn one_with_anything_else_in_it_is_not_offered() {
        for command in [
            "pi",
            "pi --session",
            "pi --session 1",
            "pi --session ------------------------------------",
            "pi --session /tmp/a.jsonl",
            &format!("pi --session {ID}\n"),
            &format!("pi --session {ID};reboot"),
            &format!("pi --session={ID}"),
            &format!("pi {ID}"),
            &format!("pi --session {ID} --session {ID}"),
            &format!("pi --session {ID} do this"),
            &format!("pi --session {ID} "),
            &format!("pi --session {ID} -- -nt"),
            &format!("pi --session {ID} --extension ./x.ts"),
            &format!("pi --session {ID} --system-prompt x"),
            &format!("pi --session {ID} --approve"),
            &format!("pi --agent-dir /tmp/x --session {ID}"),
            &format!("pi --session {ID} --tools"),
            &format!("pi --session {ID} --tools --no-mcp"),
            &format!("pi --session {ID} --tools $(reboot)"),
            &format!("pi --session {ID} --tools a;b"),
            &format!("pi --session {ID} --tools {{a,b}}"),
            &format!("pi --session {ID} --tools a'b"),
            &format!("pi --session {ID} --tools ~/x"),
            &format!("pi --session {ID} --tools =x"),
            &format!("pi --session {ID} --tools {}", "a".repeat(101)),
            &format!("/tmp/pi --session {ID}"),
            &format!("Pi --session {ID}"),
            &format!("sh --session {ID}"),
            // This one tells by its files, and nobody else for it.
            &format!("claude --resume {ID}"),
        ] {
            assert_eq!(reported(command), None, "{command}");
        }
        assert_eq!(Conversation::reported(&[], 1), None);
    }

    #[test]
    fn options_may_be_joined_to_their_values() {
        for (options, kept) in [
            ("", Some("")),
            ("--sandbox --deny-tool=shell --deny-tool=write", Some("--sandbox --deny-tool=shell --deny-tool=write")),
            ("--deny-tool=shell(git:*)", Some("'--deny-tool=shell(git:*)'")),
            ("--deny-tool=", None),
            ("--deny-tool=-x", None),
            ("--deny-tool=$(reboot)", None),
            ("--deny-tool=a;b", None),
            ("--deny-tool=a'b", None),
            ("--sandbox=off", None),
            ("--add-dir=/tmp", None),
            ("do", None),
            (&format!("--resume={ID}"), None),
        ] {
            let space = if options.is_empty() { "" } else { " " };
            let line = kept.map(|kept| format!("copilot {kept}{space}--resume={ID}"));
            assert_eq!(reported(&format!("copilot --resume={ID}{space}{options}")), line, "{options}");
        }
        for command in ["copilot", "copilot --resume=", "copilot --resume=1", &format!("copilot --resume {ID}")] {
            assert_eq!(reported(command), None, "{command}");
        }
        let words = ["copilot".into(), format!("--resume={ID}"), "--allow-tool=shell(git push)".into()];
        let line = Conversation::reported(&words, 1).unwrap().line().unwrap();
        assert_eq!(line, format!("copilot '--allow-tool=shell(git push)' --resume={ID}"));
    }

    #[test]
    fn what_all_ids_begin_with_is_no_part_of_them() {
        assert_eq!(reported(&format!("kimi -r session_{ID}")), Some(format!("kimi -r session_{ID}")));
        for command in
            ["kimi -r".into(), "kimi -r session_".into(), format!("kimi -r {ID}"), format!("kimi session_{ID}")]
        {
            assert_eq!(reported(&command), None, "{command}");
        }
    }

    #[test]
    fn some_name_their_program_by_its_path() {
        let crush = Agent::called("crush").unwrap();
        for (program, is_it) in [
            ("crush", true),
            ("/usr/local/bin/crush", true),
            ("bin/crush", false),
            ("/usr/local/bin/crush/x", false),
            ("/usr/local/bin/recrush", false),
            ("/bin/sh", false),
            ("", false),
        ] {
            assert_eq!(is_program(crush, program), is_it, "{program}");
        }
    }

    #[test]
    fn what_one_leaves_out_of_its_report_is_seen_in_its_arguments() {
        let crush = Agent::called("crush").unwrap();
        for (line, all) in [
            ("/usr/bin/crush", true),
            ("crush --yolo --session 1", true),
            ("crush --normal", false),
            ("crush -d --normal=true", false),
            ("crush --clean", false),
        ] {
            let words: Vec<_> = line.split(' ').map(OsString::from).collect();
            assert_eq!(says_all(crush, &words), all, "{line}");
        }
    }

    fn skills() -> String {
        env::home_dir().unwrap().join(".pi/agent/skills").into_os_string().into_string().unwrap()
    }

    #[test]
    fn a_folder_that_is_read_anyway_may_be_named() {
        let skills = skills();
        for (options, kept) in [
            (format!("--skill {skills}"), format!("--skill {skills}")),
            (format!("--no-skills --skill {skills}"), format!("--no-skills --skill {skills}")),
            (format!("--skill {skills} -t read -ns"), format!("--skill {skills} -t read -ns")),
        ] {
            assert_eq!(reported(&format!("pi --session {ID} {options}")), Some(format!("pi {kept} --session {ID}")));
        }
        for options in [
            "--skill".into(),
            "--skill --no-skills".into(),
            format!("--skill --no-skills {skills}"),
            format!("--skill={skills}"),
            format!("--skill {skills}/"),
            format!("--skill {skills}/one"),
            format!("--skill {skills}/../skills"),
            format!("--skill {skills}/../../../work"),
            format!("--skill /{skills}"),
            format!("--skill {skills};reboot"),
            format!("--skill {skills} {skills}"),
            format!("--skill {skills} --skill /tmp/skills"),
            format!("--skill /tmp/skills --skill {skills}"),
            format!("--skill {skills} --extension ./x.ts"),
            format!("--extension {skills}"),
            format!("--tools --skill {skills}"),
            "--skill /somebody/.pi/agent/skills".into(),
            "--skill .pi/agent/skills".into(),
            "--skill ~/.pi/agent/skills".into(),
            "--skill $HOME/.pi/agent/skills".into(),
        ] {
            assert_eq!(reported(&format!("pi --session {ID} {options}")), None, "{options}");
            assert_eq!(reported(&format!("pi {options} --session {ID}")), None, "{options}");
        }
    }

    #[test]
    fn a_home_that_is_no_whole_path_has_no_folder() {
        let is_it = |word: &str, home: Option<&str>| is_at_home(word, ".pi/agent/skills", home.map(Path::new));
        assert!(is_it("/home/a/.pi/agent/skills", Some("/home/a")));
        assert!(!is_it("/home/a/.pi/agent/skills", Some("/home/b")));
        assert!(!is_it("/home/a/.pi/agent/skills", None));
        for home in ["", ".", "a"] {
            let word = Path::new(home).join(".pi/agent/skills");
            assert!(!is_it(word.to_str().unwrap(), Some(home)), "{home:?}");
        }
    }

    /// The folder is typed as it is, so a home that a shell would read as anything else gives no line.
    #[test]
    fn a_home_that_a_shell_may_read_otherwise_has_no_folder() {
        let is_kept = |home: &str| {
            let options = ["--skill".to_owned(), format!("{home}/.pi/agent/skills")];
            let kept = known(Agent::called("pi").unwrap(), &options, Some(Path::new(home)));
            assert!(kept.as_ref().is_none_or(|kept| *kept == options));
            kept.is_some()
        };
        assert!(is_kept("/home/a"));
        let long = format!("/home/{}", "a".repeat(90));
        for home in [
            "/home/a b",
            "/home/a;reboot",
            "/home/$(reboot)",
            "/home/a'b",
            "/home/a\nb",
            "/home/~a",
            "/home/é",
            "/home/a@b",
            &long,
        ] {
            assert!(!is_kept(home), "{home:?}");
        }
    }

    /// As when `pi` is an alias with options in it, which adds them to the line each time.
    #[test]
    fn a_line_does_not_grow_with_each_restart() {
        let own = format!("--no-skills --skill {} --no-extensions", skills());
        let line = reported(&format!("pi --session {ID} {own}")).unwrap();
        assert_eq!(reported(&line.replacen("pi", &format!("pi {own}"), 1)), Some(line));
        let command = format!("pi -t read -t bash -t read --session {ID}");
        assert_eq!(reported(&command), Some(command), "the last one counts");
    }

    #[test]
    fn what_was_written_down_of_a_report_is_looked_at_again() {
        let kept = |id: &str, options: &str| {
            let kept = format!(r#"{{"agent": "pi", "id": "{id}", "options": [{options}], "owner": null}}"#);
            serde_json::from_str::<Conversation>(&kept).unwrap().line()
        };
        assert_eq!(kept(ID, r#""-t", "read""#), Some(format!("pi -t read --session {ID}")));
        assert_eq!(kept(ID, r#""-t", "$(reboot)""#), None);
        assert_eq!(kept(ID, r#""--approve""#), None);
        let skills = skills();
        let line = format!("pi --skill {skills} --session {ID}");
        assert_eq!(kept(ID, &format!(r#""--skill", "{skills}""#)), Some(line));
        assert_eq!(kept(ID, r#""--skill", "/tmp/skills""#), None);
        assert_eq!(kept("1; reboot", ""), None);
    }

    #[test]
    fn an_agent_has_it_open_while_it_lives() {
        let command = ["pi", "--session", ID].map(ToOwned::to_owned);
        let mut conversation = Conversation::reported(&command, std::process::id()).unwrap();
        assert!(conversation.is_open());
        conversation.owner.as_mut().unwrap().began -= 60_000;
        assert!(!conversation.is_open(), "it's another one with its number");
        conversation.owner = None;
        assert!(!conversation.is_open());
    }
}
