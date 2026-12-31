//! Claude Code. For each of its processes, it keeps a file that says which conversation is open there now, since
//! `/clear` begins another. It needs no setup, but it isn't documented either: if a later version does this in another
//! way, the shell just opens as usual.

use std::{
    env, f32,
    fs::{self, File},
    io::{BufRead as _, BufReader},
    path::PathBuf,
    time::{Duration, UNIX_EPOCH},
};

use serde::Deserialize;

use super::{Agent, Files, Input};
use crate::Running;

pub const CLAUDE: Agent = Agent {
    app: "claude-code",
    name: "Claude Code",
    program: "claude",
    is: |name| name == "claude" || is_version(name),
    resume: "--resume",
    alone: &[
        "--allow-dangerously-skip-permissions",
        "--brief",
        "--chrome",
        "--ide",
        "--no-chrome",
        "--remote-control",
        SKIP,
    ],
    valued: &["--effort", "--model", MODE],
    usual: None,
    marks: "-._:/[]", // as in `opus[1m]`
    files: Some(Files {
        running,
        has_some: |id| file(id).and_then(first_model).is_some(),
        goes_on: |id| file(id).is_some_and(|file| first_model(file).is_none_or(|model| model.starts_with("claude"))),
        is_open,
        spent: &["--continue", "--fork-session", "--from-pr", "--name", "--resume", "--session-id", "-c", "-n", "-r"],
        frees: |name, value| name == SKIP || name == MODE && value != Some("plan"),
    }),
    // ──────────────────── a name, if it has one ─
    // ❯ a draft
    //   and its second line
    // ────────────────────────────────────────────
    input: Some(Input {
        rule: '─',
        prompt: '❯',
        shell_prompt: '!',
        gap: '\u{a0}', // other lists of it have a `❯` with a plain space
        to_another: "Message @",
    }),
    aside: Some("C-s"),
    pictures: Some(&[
        "bash",
        "bun",
        "caffeinate",
        "dash",
        "deno",
        "docker",
        "fish",
        "gh",
        "git",
        "node",
        "rg",
        "sh",
        "sofya",
        "uv",
        "uvx",
        "zsh",
    ]),
    only_left_commands,
    sign,
};

const SKIP: &str = "--dangerously-skip-permissions";
const MODE: &str = "--permission-mode";

/// The file is written after the process has started. And Linux only tells the start to a hundredth of a second, by a
/// clock that may have been set since.
const SLACK: Duration = Duration::from_secs(2);

/// What it writes of a process.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Process {
    session_id: String,
    kind: String,
    /// In milliseconds since 1970.
    started_at: u64,
    /// When its user last sent something, if they did since it began, or since it was resumed.
    prompted_at: Option<u64>,
}

impl Process {
    /// An agent that was killed leaves its file, and another program may have its number by now.
    fn is_of(&self, process: u32) -> bool {
        let said = UNIX_EPOCH.checked_add(Duration::from_millis(self.started_at) + SLACK);
        sofya_kernel::began(process).zip(said).is_some_and(|(began, said)| began <= said)
    }
}

/// One that a script runs (`claude -p`) keeps no file.
fn running(process: u32) -> Option<Running> {
    let file = home()?.join("sessions").join(format!("{process}.json"));
    let said: Process = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    let is_it = said.kind == "interactive" && said.is_of(process);
    is_it.then_some(Running { agent: &CLAUDE, id: said.session_id, prompted_at: said.prompted_at })
}

fn is_open(id: &str) -> bool {
    let files = home().and_then(|home| fs::read_dir(home.join("sessions")).ok());
    files.into_iter().flatten().flatten().any(|file| {
        let process = file.path().file_stem().and_then(|name| name.to_str()?.parse().ok());
        process.and_then(running).is_some_and(|running| running.id == id)
    })
}

/// The file with all that was said. Claude Code deletes it after some weeks.
fn file(id: &str) -> Option<File> {
    let folders = fs::read_dir(home()?.join("projects")).ok()?;
    let name = format!("{id}.jsonl");
    // It's in the folder of the project where it began, which may not be this one.
    folders.flatten().find_map(|folder| File::open(folder.path().join(&name)).ok())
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

/// The folder of Claude Code's own files.
fn home() -> Option<PathBuf> {
    let own = env::var_os("CLAUDE_CONFIG_DIR").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    own.or_else(|| Some(env::home_dir()?.join(".claude")))
}

/// On Linux its file has a version for a name.
fn is_version(name: &str) -> bool {
    name.contains('.') && name.split('.').all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// These words are from its report after its turn (`1 shell, 2 monitors still running`). While a subagent works it
/// doesn't say this. The reports of its parts don't help, since a subagent looks like a shell there. If the words ever
/// change, it only counts as working again.
fn only_left_commands(words: &str) -> bool {
    let is_command = |one: &str| {
        one.split_once(' ').is_some_and(|(count, what)| {
            count.parse::<u32>().is_ok() && ["shell", "shells", "monitor", "monitors"].contains(&what)
        })
    };
    words.strip_suffix(" still running").is_some_and(|all| all.split(", ").all(is_command))
}

/// The one that it puts in its title.
fn sign() -> Vec<[[f32; 2]; 2]> {
    let ray = |ray: u8| {
        let (sin, cos) = (f32::from(ray) * f32::consts::PI / 5.0).sin_cos();
        [1.6, 6.0].map(|far| [cos.mul_add(far, 7.0), sin.mul_add(far, 7.0)])
    };
    (0..10).map(ray).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commands_are_no_work() {
        for (words, wanted) in [
            ("1 shell still running", true),
            ("2 shells still running", true),
            ("1 shell, 12 monitors still running", true),
            ("1 background agent still running", false),
            ("1 shell, 1 background agent still running", false),
            ("the shell still running", false),
            (" still running", false),
            ("Run the tests", false),
            ("", false),
        ] {
            assert_eq!(only_left_commands(words), wanted, "{words:?}");
        }
    }
}
