//! Goes through the windows that are awake in the order of the panel: see `../walk.rs`.

use std::{collections::HashMap, time::Instant};

use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{App, TerminalWindow};
use crate::{Outcome, walk::Way};

const NOWHERE: &str = "no other window is awake";

impl App {
    /// Goes to the next pane on the way, as Enter in the panel would, and never to one that sleeps. If there's no
    /// other, it says so.
    pub(super) fn walk(&mut self, events: &ActiveEventLoop, id: WindowId, way: Way) -> Outcome<()> {
        let panes = self.list.read()?;
        // A tab knows at once that a window woke, or went to sleep. Another machine takes a moment to say so.
        let views = self.windows.iter().flat_map(TerminalWindow::tabs).flat_map(|tab| &tab.views);
        let shown: HashMap<_, _> = views.map(|view| (view.pane.number, view.is_awake())).collect();
        let list = self.list.clone();
        let is_awake = |pane| shown.get(&pane).copied().unwrap_or_else(|| list.is_awake(pane));
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return Ok(()) };
        let from = window.view().pane.number;
        let (order, here) = window.order(panes);
        let walk = self.walk.get_or_insert_default();
        let Some(next) = walk.next(&order, here, way, is_awake) else {
            window.remark(NOWHERE.into());
            return Ok(());
        };
        self.windows.iter_mut().for_each(|window| window.hold_rows(true));
        self.show(events, next, Some(self.tab_for(next, from)))?;
        self.walk.get_or_insert_default().arrive(next, Instant::now());
        Ok(())
    }

    /// Their user does something else, or stays where they are.
    pub(super) fn end_walk(&mut self) {
        if self.walk.take().is_some() {
            self.windows.iter_mut().for_each(|window| window.hold_rows(false));
        }
    }

    /// Whether this pane is in front only on the way to another, as far as anybody can tell yet.
    pub(super) fn passes(&self, pane: u32) -> bool {
        self.walk.as_ref().is_some_and(|walk| walk.passes(pane, Instant::now()))
    }
}
