//! Qwen Code. For each of its processes, it keeps a file that says which conversation is open there now, since `/clear`
//! begins another and `/cd` takes it to another folder. With a `.env` in its folder, and for some settings, that process is
//! a child of the one that was started. None of that is documented: if a later version does it in another way, the shell
//! just opens as usual.

use std::{
    env, fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;

use super::{Agent, Files, started_by, through, was_there};
use crate::Running;

pub const QWEN: Agent = Agent {
    app: "qwen-code",
    name: "Qwen Code",
    program: "qwen",
    // As a program of its own. From npm it's one more `node`.
    is: |name| name == "qwen",
    resume: "--resume ",
    by_path: false,
    alone: &["--bare", "--debug", "--safe-mode", "--screen-reader", "--yolo", "-d", "-y"],
    valued: &["--approval-mode", "--model", "-m"],
    unsaid: &[],
    usual: None,
    marks: "-._:/[]",
    files: Some(Files {
        running: |process| running(process).or_else(|| running(inner(process)?)),
        has_some: |id| written_at(id).is_some(),
        goes_on: |id| written_at(id).is_some(),
        is_open,
        spent: &["--continue", "--fork-session", "--prompt-interactive", "--resume", "--session-id", "-c", "-i", "-r"],
        frees: None, // by itself it's in its auto mode, and a setting may have it ask even less
    }),
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign,
};

/// What it writes of a process. There's a secret beside these, which has no business here.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Process {
    session_id: String,
    /// It looks for the conversations of this folder alone.
    cwd: PathBuf,
    /// In milliseconds since 1970.
    started_at: u64,
    kind: Option<String>,
}

fn running(process: u32) -> Option<Running> {
    let file = home()?.join("sessions").join(format!("{process}.json"));
    let said: Process = serde_json::from_slice(&fs::read(file).ok()?).ok()?;
    // Older ones didn't say their kind, and only those that somebody talks with had a file.
    let is_it = said.kind.is_none_or(|kind| kind == "tui") && was_there(process, said.started_at);
    is_it.then(|| Running {
        agent: &QWEN,
        prompted_at: written_at(&said.session_id),
        id: said.session_id,
        folder: Some(said.cwd),
    })
}

/// The process that has the file, for one that started itself again.
fn inner(process: u32) -> Option<u32> {
    // Most people don't have this agent, and any program may be the one in front.
    home()?.join("sessions").is_dir().then(|| started_by(process, "qwen"))?
}

fn is_open(id: &str) -> bool {
    let files = home().and_then(|home| fs::read_dir(home.join("sessions")).ok());
    files.into_iter().flatten().flatten().any(|file| {
        let process = file.path().file_stem().and_then(|name| name.to_str()?.parse().ok());
        process.and_then(running).is_some_and(|running| running.id == id)
    })
}

/// When something was last written of this conversation, in milliseconds since 1970. Nothing is before its user has sent
/// something.
fn written_at(id: &str) -> Option<u64> {
    let folders = fs::read_dir(home()?.join("projects")).ok()?;
    let name = format!("chats/{id}.jsonl");
    let file = folders.flatten().find_map(|folder| fs::metadata(folder.path().join(&name)).ok())?;
    let at = file.modified().unwrap_or_else(|_| SystemTime::now()).duration_since(UNIX_EPOCH).ok()?;
    (file.len() > 0).then_some(at.as_millis().try_into().ok()?)
}

/// The folder of Qwen Code's own files.
fn home() -> Option<PathBuf> {
    let own = env::var_os("QWEN_HOME").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    own.or_else(|| Some(env::home_dir()?.join(".qwen")))
}

/// A Q.
fn sign() -> Vec<[[f32; 2]; 2]> {
    let ring = [[4.6, 2.0], [9.4, 2.0], [12.0, 4.6], [12.0, 9.4], [9.4, 12.0], [4.6, 12.0], [2.0, 9.4], [2.0, 4.6]];
    [through(ring), vec![[[2.0, 4.6], [4.6, 2.0]], [[8.4, 8.4], [12.2, 12.2]]]].concat()
}
