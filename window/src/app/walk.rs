//! Goes through the windows that are awake in the order of the panel: see `../walk.rs`.

use std::{collections::HashMap, time::Instant};

use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{App, TerminalWindow};
use crate::{Outcome, tab::Tab, walk::Way, window::NOWHERE};

impl App {
    /// Goes to the next pane on the way, as Enter in the panel would, and never to one that sleeps. If there's no
    /// other, it says so.
    pub(super) fn walk(&mut self, events: &ActiveEventLoop, id: WindowId, way: Way) -> Outcome<()> {
        let listed = self.list.read()?;
        // A tab knows at once that a window woke, or went to sleep. Another machine takes a moment to say so.
        let views = self.windows.iter().flat_map(TerminalWindow::tabs).flat_map(Tab::views);
        let shown: HashMap<_, _> = views.map(|view| (view.pane.number, view.is_awake())).collect();
        let list = self.list.clone();
        let is_awake = |pane| shown.get(&pane).copied().unwrap_or_else(|| list.is_awake(pane));
        // The order knows which windows have a shell that sleeps, but a moment later than a tab does.
        let windows = listed.clone();
        let is_awake = |pane| windows.is_all_awake(pane, is_awake);
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return Ok(()) };
        let from = window.view().pane.number;
        let (order, here) = window.order(listed);
        let walk = self.walk.get_or_insert_default();
        let Some(next) = walk.step(&order, here, way, is_awake) else {
            window.remark(NOWHERE.into());
            return Ok(());
        };
        self.windows.iter_mut().for_each(|window| window.hold_rows(true));
        self.show(events, next, Some(self.tab_for(next, from)))?;
        self.walk.get_or_insert_default().arrive(from, next, Instant::now());
        Ok(())
    }

    /// Their user does something else, or stays where they are. To go back leads to where they were before, and not to
    /// a pane that they only passed. They may have left the last one already, by another way.
    pub(super) fn end_walk(&mut self) {
        let Some(walk) = self.walk.take() else { return };
        self.landing = walk.last();
        self.windows.iter_mut().for_each(|window| window.hold_rows(false));
        let mut stays = walk.stays();
        let here = self.used_index().map(|index| self.windows[index].view().pane.number);
        stays.extend(here.filter(|here| stays.last().is_some_and(|last| last != here)));
        for pane in stays {
            self.list.visit(pane);
        }
    }

    /// Goes where a window wants to, now that its user has let go of Control: see `../recent.rs`.
    pub(super) fn finish_recent(&mut self, events: &ActiveEventLoop) {
        let wishes: Vec<_> =
            self.windows.iter_mut().filter_map(|window| Some((window.id(), window.finish_recent()?))).collect();
        for (id, wish) in wishes {
            self.grant(events, id, Some(wish));
        }
    }

    /// Whether this pane is in front only on the way to another, as far as anybody can tell yet.
    pub(super) fn passes(&self, pane: u32) -> bool {
        let now = Instant::now();
        self.walk.as_ref().is_some_and(|walk| walk.passes(pane, now))
            || self.landing.is_some_and(|landing| landing.passes(pane, now))
    }
}
