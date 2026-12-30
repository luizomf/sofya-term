//! Where to go when somebody leaves a window: to where they were last, of all those that are awake.

use crate::{Pane, last};

/// For who wants the last window, or the last session, and has none to go to.
pub const NO_WINDOW: &str = "no other window that you were in is awake in this session";
pub const NO_SESSION: &str = "no other session that you were in is awake";

/// The last window where somebody was that is `awake`, out of those that are `free`.
pub fn last_awake(panes: &[Pane], free: impl Fn(&Pane) -> bool, awake: impl Fn(u32) -> bool) -> Option<&Pane> {
    let mut left: Vec<_> = panes.iter().filter(|pane| free(pane)).collect();
    // The last one is nearly always awake, and to ask costs a call.
    while let Some(pane) = last(left.iter().copied()) {
        if awake(pane.number) {
            return Some(pane);
        }
        left.retain(|other| other.number != pane.number);
    }
    None
}

/// After this one went to sleep, or ended: to where somebody was last, whichever session has it.
///
/// If that's nowhere, to one where nobody was yet, such as what a command opened out of sight: of this session, or else of
/// those that are `near`.
pub fn after(panes: &[Pane], left: &Pane, near: impl Fn(&Pane) -> bool, awake: impl Fn(u32) -> bool) -> Option<u32> {
    let new = |free: &dyn Fn(&Pane) -> bool| {
        panes.iter().find(|pane| {
            pane.visited == 0
                && !pane.covered
                && !pane.way
                && pane.number != left.number
                && free(pane)
                && awake(pane.number)
        })
    };
    last_awake(panes, |pane| pane.number != left.number, &awake)
        .or_else(|| new(&|pane| pane.session == left.session))
        .or_else(|| new(&near))
        .map(|pane| pane.number)
}

/// Where somebody was before this session, whichever that is, of what is awake: who goes to and fro wakes nothing.
pub fn before(panes: &[Pane], session: &str, awake: impl Fn(u32) -> bool) -> Option<u32> {
    last_awake(panes, |pane| pane.session != session, awake).map(|pane| pane.number)
}
