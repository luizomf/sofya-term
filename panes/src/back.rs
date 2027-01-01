//! Where to go when somebody leaves a window: to the last one that they were in, among those that are awake.

use crate::{Pane, last};

/// For a command that asks for the last window, or the last session, when there's none.
pub const NO_WINDOW: &str = "no other window that you were in is awake in this session";
pub const NO_SESSION: &str = "no other session that you were in is awake";

/// The last pane that somebody was in, among those that are `free` and `awake`.
pub fn last_awake<'a>(
    panes: impl IntoIterator<Item = &'a Pane>,
    free: impl Fn(&Pane) -> bool,
    awake: impl Fn(u32) -> bool,
) -> Option<&'a Pane> {
    let mut left: Vec<_> = panes.into_iter().filter(|pane| free(pane)).collect();
    // The last one is nearly always awake, and asking costs a call.
    while let Some(pane) = last(left.iter().copied()) {
        if awake(pane.number) {
            return Some(pane);
        }
        left.retain(|other| other.number != pane.number);
    }
    None
}

/// Where to go after this pane went to sleep, or ended: where somebody was last, in any session.
///
/// If there's no such pane, one where nobody has been yet, such as one that a command opened out of sight: first of
/// this session, then of those that are `near`.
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

/// Where somebody was before this session, among the panes that are awake. So going back and forth wakes nothing.
pub fn before(panes: &[Pane], session: &str, awake: impl Fn(u32) -> bool) -> Option<u32> {
    last_awake(panes, |pane| pane.session != session, awake).map(|pane| pane.number)
}
