//! Grok Build. It keeps one list of the conversations that are open, each with its process. A process may have several, as
//! after `/new`, and the list doesn't tell which one is on the screen. So this takes the last one where its user said
//! something, or that was opened since. None of that is documented: if a later version does it in another way, the shell
//! just opens as usual.

use std::{env, f32, fs, path::PathBuf};

use serde::Deserialize;

use super::{Agent, Files, started_by, was_there};
use crate::Running;

pub const GROK: Agent = Agent {
    app: "grok",
    name: "Grok Build",
    program: "grok",
    is: |name| name == "grok" || name == "grok-native",
    resume: "--resume ",
    by_path: false,
    alone: &[
        "--always-approve",
        "--disable-web-search",
        "--fullscreen",
        "--minimal",
        "--no-alt-screen",
        "--no-memory",
        "--no-plan",
        "--no-subagents",
    ],
    valued: &[
        "--disallowed-tools",
        "--effort",
        "--model",
        "--permission-mode",
        "--reasoning-effort",
        "--sandbox",
        "--tools",
        "-m",
    ],
    unsaid: &[],
    usual: None,
    marks: "-._:/[],",
    files: Some(Files {
        running,
        has_some: |id| spoken_at(id).is_some(),
        goes_on: |id| spoken_at(id).is_some(),
        is_open: |id| list().iter().any(|open| open.session_id == id && open.is_there()),
        spent: &["--continue", "--fork", "--fork-session", "--resume", "--session-id", "-c", "-r", "-s"],
        frees: None, // by itself another model decides what it asks, and a setting may have it ask nothing
    }),
    input: None,
    aside: None,
    pictures: None,
    only_left_commands: |_| false,
    sign,
};

/// What it writes of an open conversation.
#[derive(Deserialize)]
struct Open {
    session_id: String,
    pid: u32,
    opened_at: String,
}

impl Open {
    fn is_there(&self) -> bool {
        since_1970(&self.opened_at).is_some_and(|at| was_there(self.pid, at))
    }
}

/// What it writes of what was said in one.
#[derive(Deserialize)]
struct Summary {
    num_messages: u64,
    last_active_at: Option<String>,
}

fn list() -> Vec<Open> {
    let text = home().and_then(|home| fs::read(home.join("active_sessions.json")).ok());
    text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
}

fn running(process: u32) -> Option<Running> {
    // From npm it may be the child of a `node`.
    let list = Some(list()).filter(|list| !list.is_empty())?;
    let is_listed = |process: &u32| list.iter().any(|open| open.pid == *process);
    let process = Some(process).filter(is_listed).or_else(|| started_by(process, "grok"))?;
    let its = list.into_iter().filter(|open| open.pid == process && open.is_there());
    let its = its.map(|open| (spoken_at(&open.session_id), open));
    let (prompted_at, open) = its.max_by_key(|(spoken, open)| (*spoken).max(since_1970(&open.opened_at)))?;
    Some(Running { agent: &GROK, id: open.session_id, prompted_at, folder: None })
}

/// When somebody last said something in it, in milliseconds since 1970.
fn spoken_at(id: &str) -> Option<u64> {
    let folders = fs::read_dir(home()?.join("sessions")).ok()?;
    let file = format!("{id}/summary.json");
    let text = folders.flatten().find_map(|folder| fs::read(folder.path().join(&file)).ok())?;
    let summary: Summary = serde_json::from_slice(&text).ok()?;
    summary.last_active_at.filter(|_| summary.num_messages > 0).and_then(|at| since_1970(&at))
}

/// A time as `2027-01-01T03:39:50.389088502Z`, in milliseconds.
fn since_1970(time: &str) -> Option<u64> {
    let (day, time) = time.strip_suffix('Z')?.split_once('T')?;
    let numbers = |text: &str, between: char| -> Option<[u64; 3]> {
        let all: Result<Vec<_>, _> = text.split(between).map(str::parse::<u16>).collect();
        Some(<[u16; 3]>::try_from(all.ok()?).ok()?.map(u64::from))
    };
    let (time, part) = time.split_once('.').unwrap_or((time, ""));
    let ([year, month, day], [hour, minute, second]) = (numbers(day, '-')?, numbers(time, ':')?);
    // Years that begin in March, so that the day that only some have is the last.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year.checked_sub(1)?, month + 9) };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day;
    let seconds = (days.checked_sub(719_469)? * 24 + hour) * 3600 + minute * 60 + second;
    let part: u64 = format!("{part:0<3}").get(..3)?.parse().ok()?;
    Some(seconds * 1000 + part)
}

/// The folder of Grok's own files.
fn home() -> Option<PathBuf> {
    let own = env::var_os("GROK_HOME").filter(|folder| !folder.is_empty()).map(PathBuf::from);
    own.or_else(|| Some(env::home_dir()?.join(".grok")))
}

/// A ring and a line across it.
fn sign() -> Vec<[[f32; 2]; 2]> {
    let on_ring = |at: u8| {
        let (sin, cos) = (f32::from(at) * f32::consts::PI / 6.0).sin_cos();
        [cos.mul_add(4.3, 7.0), sin.mul_add(4.3, 7.0)]
    };
    (0..12).map(|at| [on_ring(at), on_ring(at + 1)]).chain([[[2.0, 12.0], [12.0, 2.0]]]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_times_are_read() {
        for (time, wanted) in [
            ("1970-01-01T00:00:00Z", Some(0)),
            ("2000-02-29T12:00:00.5Z", Some(951_825_600_500)),
            ("2000-03-01T00:00:00Z", Some(951_868_800_000)),
            ("2026-12-31T23:59:59.999999999Z", Some(1_798_761_599_999)),
            ("2027-01-01T03:39:50.389088502Z", Some(1_798_774_790_389)),
            ("2027-01-01T03:39:50+01:00", None),
            ("2027-01-01", None),
            ("2027-01T03:39:50Z", None),
            ("0000-01-01T00:00:00Z", None),
            ("1969-12-31T00:00:00Z", None),
            ("99999999-01-01T00:00:00Z", None),
            ("2027-01-01T03:39:50.é9Z", None),
            ("", None),
        ] {
            assert_eq!(since_1970(time), wanted, "{time}");
        }
    }
}
