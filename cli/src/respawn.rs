//! `respawn-window`: another shell in the same window, which keeps its number, its name, its folder and its tab. That's how one
//! that is open gets the server of a new build.
//!
//! Whoever types it is often in that window, and ends with its shell. So another process finishes the job, out of that terminal.

use std::{
    ffi::OsString,
    io::{self, Write as _},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{getpgrp, setsid};
use sofya_panes::{List, own_program};

use crate::{Done, Failure, SIZE, check_alone, drive::start, parse_with, unreadable, window};

/// For the one that finishes the job.
const APART: &str = "apart";
/// How long a shell may be busy with what its user has it run before each prompt, as to give the window a title.
const HOOKS: Duration = Duration::from_secs(1);
/// Between two looks at it.
const AGAIN: Duration = Duration::from_millis(50);

pub fn respawn_window(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("respawn-window", arguments, "k", "t", &[APART])?;
    check_alone("respawn-window", &given)?;
    let panes = list.read_all()?;
    let pane = window(list, &panes, &given, 't')?;
    if pane.damage.is_some() {
        return Err(unreadable(pane.number));
    }
    if given.has_word(APART) {
        setsid().map_err(io::Error::from)?;
        return renew(list, pane.number).map(|()| None).map_err(|failure| {
            if let Failure::Other(why) = &failure {
                // The terminal may be gone by now, with whoever would read it there.
                let _ = writeln!(io::stderr(), "sofya: {why}");
            }
            Failure::Unheard
        });
    }
    let own = u32::try_from(getpgrp().as_raw_nonzero().get()).ok();
    let late = Instant::now() + HOOKS;
    while !given.has('k') && !list.is_at_rest(pane.number, own) {
        if Instant::now() > late {
            return Err(format!("something runs in %{}: -k ends it, and what else is there", pane.number).into());
        }
        thread::sleep(AGAIN);
    }
    let mut another = Command::new(own_program()?);
    another.args(["respawn-window", "--apart", "-t", &format!("%{}", pane.number)]);
    let done = another.stdin(Stdio::null()).stdout(Stdio::null()).status()?;
    if done.success() { Ok(None) } else { Err(Failure::Unheard) }
}

fn renew(list: &List, number: u32) -> Result<(), Failure> {
    list.sleep(number)?;
    // Again, since where its shell was is written down by now.
    let panes = list.read_all()?;
    let pane = panes.iter().find(|pane| pane.number == number);
    let pane = pane.ok_or_else(|| format!("%{number} has just ended"))?;
    start(list, pane, Some(pane.size.unwrap_or(SIZE)))?;
    Ok(())
}
