//! Ways to a session other than its tab or its row: beginning one in a folder or with a name, and going to the agent
//! that calls.

use std::path::PathBuf;

use sofya_cli::Beginning;
use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{App, HERE, Spot, Then};
use crate::{
    Outcome,
    calls::{Sign, next_call},
    sessions::{Named, SpawnRequest, begin},
};

impl App {
    /// Begins a session in this folder of this machine. It's shown in the tab in front if that's of this machine, or
    /// else in a new one.
    pub(super) fn begin_in(
        &mut self,
        events: &ActiveEventLoop,
        id: WindowId,
        folder: PathBuf,
        new_tab: bool,
    ) -> Outcome<()> {
        let Some(window) = self.windows.iter().find(|window| window.id() == id) else { return Ok(()) };
        let from = window.view().pane.number;
        let from = (!new_tab).then(|| self.tab_for(HERE, from));
        let request = SpawnRequest { folder: Some(folder), ..SpawnRequest::default() };
        let pane = begin(self.list.here(), request, Named::ByItsUser)?;
        self.show(events, pane.number, from)
    }

    /// Begins a session with this name in the tab in front, in the same folder and on the same machine.
    pub(super) fn begin_as(&mut self, events: &ActiveEventLoop, id: WindowId, name: String) -> Outcome<()> {
        let Some(window) = self.windows.iter().find(|window| window.id() == id) else { return Ok(()) };
        let from = window.view().pane.number;
        if let Some(pane) = Self::elsewhere(window) {
            let beginning = Beginning { name: Some(name), ..Beginning::default() };
            return self.begin_there_as(pane, beginning, Then::Show(Spot { from: Some(from), new_tab: false }));
        }
        let pane = begin(self.list.here(), window.spawn_request(), Named::As(name))?;
        self.show(events, pane.number, Some(self.tab_for(HERE, from)))
    }

    /// Goes to the next pane, on any machine, whose agent needs its user or has answered. If there's none, it says so.
    pub(super) fn go_to_call(&mut self, events: &ActiveEventLoop, id: WindowId) -> Outcome<()> {
        let panes = self.list.read()?;
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return Ok(()) };
        let here = window.view().pane.number;
        let mut told = self.calls.told();
        told.retain(|number, _| panes.iter().any(|pane| pane.number == *number)); // one may have just ended
        let Some(next) = next_call(&told, here) else {
            let is_here = told.get(&here).and_then(|told| told.sign) == Some(Sign::Needs);
            // That one is for whoever gave it the work. But they may be gone, and its user looks for who waits.
            let asks_another = told.values().any(|told| told.sign == Some(Sign::OtherAsks));
            window.remark(
                match (is_here, asks_another) {
                    (true, _) => "no other window needs you",
                    (false, true) => "no window needs you, but one asks another agent",
                    (false, false) => "no window needs you",
                }
                .into(),
            );
            return Ok(());
        };
        self.show(events, next, Some(self.tab_for(next, here)))
    }
}
