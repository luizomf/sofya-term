//! `wait-window` with several windows: for whoever gave work to several agents and deals with each as it ends or asks.
//!
//! It ends with the first one, and nothing remembers that. So one that is done ends the next wait at once too, unless it
//! got something else to do, and whoever waits leaves it out. Then nobody can miss one that ended in between.

use std::time::Instant;

use sofya_panes::List;
use sofya_wire::Until;

use crate::{
    Done, Failure,
    drive::{Begun, Sought, tell},
    options::Given,
    talk,
};

/// Prints which one it was before how it ended, and fails if that one alone would.
pub fn wait(list: &List, several: &[Given], until: Option<&Until>, late: Option<Instant>) -> Done {
    let mut sought = several.iter().map(|given| Sought::of(list, given)).collect::<Result<Vec<_>, Failure>>()?;
    // Two names may be of the same window.
    let mut seen = vec![];
    sought.retain(|one| {
        let is_new = !seen.contains(&one.number());
        seen.push(one.number());
        is_new
    });
    let mut waits = vec![];
    let mut over = None;
    for one in sought {
        let number = one.number();
        match one.begin(list, until)? {
            Begun::Over(stop) => over = over.or(Some((number, stop))),
            Begun::Waits(wait) => waits.push((number, wait)),
        }
    }
    if let Some((number, stop)) = over {
        return tell(&format!("%{number} "), &stop);
    }
    let first = talk::first(waits.iter().map(|(_, wait)| &wait.talk), late)?;
    let Some((number, wait)) = waits.get_mut(first) else { return Ok(None) };
    wait.finish(list, &format!("%{number} "), until, late)
}
