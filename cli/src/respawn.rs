//! `respawn-window`: a new shell in the same window, which keeps its number, its name, its folder and its tab. That's
//! also how an open window gets the server of a new build.
//!
//! Whoever types it is often in that window, and ends with its shell. So another process, outside of that terminal,
//! finishes the job.

use std::{
    ffi::OsString,
    io::{self, Write as _},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{getpgrp, setsid};
use sofya_panes::{List, Windows, own_program};

use crate::{Done, Failure, SIZE, check_alone, check_read, drive::start, pane, parse_with, settle};

/// An option for the process that finishes the job, with the process group of the one that asked.
const APART: &str = "apart=";
/// How long a shell may be busy before its prompt, as when it sets the title of the window.
const HOOKS: Duration = Duration::from_secs(1);
const AGAIN: Duration = Duration::from_millis(50);

pub fn respawn_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("respawn-window", arguments, "k", "t", &[APART])?;
    check_alone("respawn-window", &given)?;
    let (panes, splits) = list.read_windows()?;
    let windows = Windows::of(&panes, &splits);
    let pane = pane(list, &windows, &given, 't')?;
    check_read(pane)?;
    if let Some(own) = given.word("apart").map_err(Failure::Usage)? {
        setsid().map_err(io::Error::from)?;
        // Checked now, and not when it was asked: something may have begun since.
        let rests = if given.has('k') { Ok(()) } else { wait_for_rest(list, pane.number, own.parse().ok()) };
        return rests.and_then(|()| renew(list, pane.number)).map(|()| None).map_err(|failure| {
            if let Failure::Other(why) = &failure {
                // The terminal may be gone by now, so an error is ignored.
                let _ = writeln!(io::stderr(), "sofya: {why}");
            }
            Failure::Unheard
        });
    }
    settle(list, &windows, pane.number);
    let mut another = Command::new(own_program()?);
    let own = getpgrp().as_raw_nonzero();
    another.args(["respawn-window", &format!("--apart={own}"), "-t", &format!("%{}", pane.number)]);
    another.args(given.has('k').then_some("-k"));
    let done = another.stdin(Stdio::null()).stdout(Stdio::null()).status()?;
    if done.success() { Ok(None) } else { Err(Failure::Unheard) }
}

fn wait_for_rest(list: &List, number: u32, own: Option<u32>) -> Result<(), Failure> {
    let late = Instant::now() + HOOKS;
    while !list.is_at_rest(number, own) {
        if Instant::now() > late {
            return Err(format!("something runs in %{number}: -k ends it, and what else is there").into());
        }
        thread::sleep(AGAIN);
    }
    Ok(())
}

fn renew(list: &List, number: u32) -> Result<(), Failure> {
    list.sleep(number)?;
    // Read again: the folder where its shell was is written by now.
    let panes = list.read_all()?;
    let pane = panes.iter().find(|pane| pane.number == number);
    let pane = pane.ok_or_else(|| format!("%{number} has just ended"))?;
    start(list, pane, Some(pane.size.unwrap_or(SIZE)))?;
    Ok(())
}
