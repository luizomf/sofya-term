//! Closing one shell of a split window, and bringing back what was closed: that one beside the others, or a whole window
//! as it was.

use sofya_cli::Order;
use sofya_panes::{Former, Pane, Side, Spot as Place, Window};
use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{
    App, Asked, Closed, Outcome, Spot,
    machines::{Then, Wait},
};
use crate::{
    back,
    carry::HALF,
    far::{self, machine_of},
    saved::ClosedSplit,
    shells::Listed,
    tab::AppEvent,
};

impl App {
    /// Closes the shell with the keyboard out of its window, and the others stay. If it only waits it ends, and any
    /// other goes on as a window of its own.
    pub(super) fn close_split(&mut self, events: &ActiveEventLoop, id: WindowId) {
        let window = self.windows.iter().find(|window| window.id() == id);
        let Some((pane, closed)) = window.and_then(super::TerminalWindow::closed_split) else { return };
        self.keep_closed(closed);
        if machine_of(pane).is_some() {
            if let Err(error) = self.list.close_split_there(pane) {
                eprintln!("a shell stays where it is, though it was closed: {error}");
            }
            self.refresh(true);
        } else {
            let leaving = self.leftovers.hide(&self.list, pane);
            self.refresh(true);
            let proxy = self.proxy.clone();
            // If it fails the app is leaving, and nobody looks any more.
            self.leftovers.close_split(&self.list, leaving, move || drop(proxy.send_event(AppEvent::Listed)));
        }
        self.settle(events, Ok(()));
    }

    /// Closes the tab that shows, whose shells go on, and shows the last used one of those beside it.
    pub(super) fn close_tab(&mut self, events: &ActiveEventLoop, id: WindowId) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        let shown = window.tab().id;
        let is_beside = |pane: &Pane| window.tabs().any(|tab| tab.id != shown && tab.has(pane.number));
        let Listed { panes, .. } = self.list.read().unwrap_or_default(); // without the list, the tab beside this one is shown
        let next = back::last_awake(&panes, is_beside, |pane| self.list.is_free(pane));
        let closed = window.close(next.map(|pane| pane.number));
        self.keep_closed(closed);
        self.settle(events, Ok(()));
    }

    /// Puts a shell back beside the one that it was beside, or begins another there if it ended. If that one is gone it
    /// goes to the right of a window of its session. False if nothing is left of that either, or if both ended and the
    /// session had no name: another may have the same automatic name by now.
    pub(super) fn join_again(
        &mut self,
        events: &ActiveEventLoop,
        closed: Closed,
        ClosedSplit { spot, folder }: ClosedSplit,
        asked: Asked,
    ) -> Outcome<bool> {
        let Some(tab) = closed.window.tabs.first() else { return Ok(false) };
        let pane = tab.pane;
        let listed = self.list.read()?;
        let windows = listed.windows();
        let found = windows.pane(pane);
        let session = found.map_or(&tab.session, |pane| &pane.session);
        let others = windows.session(session).filter(|window| !window.has(pane));
        let last = others.map(Window::current).max_by_key(|pane| pane.visited);
        let last = last.filter(|last| found.is_some() || !last.is_unnamed());
        let aside = last.map(|last| Place { of: last.number, whole: true, with: None, side: Side::Right, share: HALF });
        let is_beside = windows.of_pane(pane).is_some_and(Window::is_split);
        let spot = if windows.pane(spot.of).is_some() { Some(spot) } else { aside }.filter(|_| !is_beside);
        let show = Spot::default();
        let machine = machine_of(pane);
        let there = |spot: Place| spot.renumbered(far::number);
        let shown = match (found, spot) {
            (None, None) => return Ok(false),
            (Some(_), None) => pane,
            (Some(_), Some(spot)) if machine.is_some() => {
                let id = self.list.ask(pane, |pane| Order::Join(pane, there(spot)))?;
                let wait = Wait { machine, then: Then::Show(show), caller: None, asked: Some(asked) };
                self.waiting.insert(id, wait);
                return Ok(true);
            }
            (Some(_), Some(spot)) => {
                self.list.here().set_splits_aside()?;
                if let Err(why) = self.list.here().join(pane, spot)? {
                    eprintln!("%{pane} stays a window of its own: {why}");
                }
                pane
            }
            (None, Some(spot)) if machine.is_some() => {
                let folder = folder.map(Into::into);
                let id = self.list.ask(pane, |_| Order::Split(there(spot), folder))?;
                let then = Then::Replace { closed, ended: pane };
                self.waiting.insert(id, Wait { machine, then, caller: None, asked: Some(asked) });
                return Ok(true);
            }
            (None, Some(spot)) => {
                let new = sofya_cli::split(self.list.here(), spot, folder.map(Into::into))?;
                self.replace_closed(pane, new);
                new
            }
        };
        self.bring(events, shown, show, self.arrival_since(asked)).map(|()| true)
    }

    /// Begins again what showed with a shell that ended with them, now that there's another in its place.
    pub(super) fn regrow(&mut self, pane: u32, ended: u32, former: &Former) {
        match sofya_cli::regrow(self.list.here(), pane, ended, former) {
            Ok(begun) => begun.into_iter().for_each(|(ended, pane)| self.replace_closed(ended, pane)),
            Err(error) => eprintln!("the tab comes back without all of its splits: {error}"),
        }
    }

    /// The same on another machine. The tab comes back once that has answered, or as it is if it can't do that.
    pub(super) fn regrow_there(&mut self, closed: &mut Closed, pane: u32, ended: u32, asked: Asked) -> bool {
        let former = closed.window.tabs.iter_mut().find(|tab| tab.pane == pane).and_then(|tab| tab.former.take());
        let Some(former) = former else { return false };
        let Ok(id) = self.list.ask(pane, |pane| Order::Regrow(pane, ended, former)) else { return false };
        let then = Then::Reopen(closed.clone());
        self.waiting.insert(id, Wait { machine: machine_of(pane), then, caller: None, asked: Some(asked) });
        true
    }
}
