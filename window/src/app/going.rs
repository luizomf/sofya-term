//! Where its user goes by something else than a tab or a row: to a session that they name as it begins.

use sofya_cli::Beginning;
use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{App, HERE, Then};
use crate::{
    Outcome,
    sessions::{Named, begin},
};

impl App {
    /// Begins a session with this name in the tab that shows, in the folder of the window there and on its machine.
    pub(super) fn begin_as(&mut self, events: &ActiveEventLoop, id: WindowId, name: String) -> Outcome<()> {
        let Some(window) = self.windows.iter().find(|window| window.id() == id) else { return Ok(()) };
        let from = window.view().pane.number;
        if let Some(pane) = Self::elsewhere(window) {
            let beginning = Beginning { name: Some(name), ..Beginning::default() };
            return self.begin_there_as(pane, beginning, Then::Show { from: Some(from) });
        }
        let pane = begin(self.list.here(), window.spawn_request(), Named::As(name))?;
        self.show(events, pane.number, Some(self.tab_for(HERE, from)))
    }
}
