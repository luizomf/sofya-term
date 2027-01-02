//! Ending the pane in front, and what the user of the panel chose, by its key or its menu.

use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::App;
use crate::{
    far::{self, machine_of},
    quit::{Asleep, Ending, Fate, Whole},
    system,
    tab::AppEvent,
};

impl App {
    pub(super) fn end_shown(&mut self, events: &ActiveEventLoop, id: WindowId) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        let ended = window.end_window(Fate::End).map(|_| self.refresh(true));
        self.settle(events, ended);
    }

    /// Ends all the shells of the window that shows, after a single question if something runs in any of them.
    pub(super) fn end_all_shown(&mut self, events: &ActiveEventLoop, id: WindowId) {
        let Some(window) = self.windows.iter().find(|window| window.id() == id) else { return };
        let panes: Vec<_> = window.tab().group().views.iter().map(|view| view.pane.number).collect();
        let Ok(listed) = self.list.read() else { return };
        let windows = listed.windows();
        let name = panes.first().and_then(|pane| windows.of_pane(*pane)).map(|window| {
            let (session, address) = (window.session(), windows.address(window));
            format!("{}{}", far::name(session), address.strip_prefix(session).unwrap_or_default())
        });
        let Some(name) = name else { return };
        let ending = Ending::new(name, Whole::Window, panes.clone(), Fate::End);
        if panes.iter().all(|pane| machine_of(*pane).is_none()) {
            return self.end_chosen(events, id, ending);
        }
        let shells: Vec<_> = panes.iter().filter_map(|pane| Some((*pane, self.shell_there(*pane)?))).collect();
        let busy: Vec<_> = panes.iter().filter_map(|pane| self.runs_there(*pane)).collect();
        let proxy = self.proxy.clone();
        let later = move |ending| drop(proxy.send_event(AppEvent::Agreed(id, ending)));
        if let Some(ending) = ending.ask_there(shells, &busy, later) {
            self.end_agreed(events, id, &ending);
        }
    }

    /// Asks first, if something runs there by now.
    pub(super) fn end_chosen(&mut self, events: &ActiveEventLoop, id: WindowId, ending: Ending) {
        if system::is_asking() {
            return; // where the app goes on during a question, one is enough
        }
        let proxy = self.proxy.clone();
        let later = move |ending| drop(proxy.send_event(AppEvent::Agreed(id, ending)));
        match ending.ask(self.list.here(), later) {
            Ok(Some(ending)) => self.end_agreed(events, id, &ending),
            Ok(None) => {}
            Err(error) => self.settle(events, Err(error)),
        }
    }

    /// Ends them, after the question if there was one.
    pub(super) fn end_agreed(&mut self, events: &ActiveEventLoop, id: WindowId, ending: &Ending) {
        if ending.panes.iter().any(|pane| machine_of(*pane).is_some()) {
            // One that has another shell by now isn't what they were asked about.
            let end = |pane: &u32| {
                let is_same = ending.is_same(*pane, self.shell_there(*pane));
                if is_same { self.end_there_now(*pane, ending.fate) } else { Ok(()) }
            };
            let ended = ending.panes.iter().try_for_each(end);
            return self.settle(events, ended);
        }
        let (asleep, done) = ending.carry_out(self.list.here());
        if let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) {
            window.note_ending(ending, &asleep, done.is_ok());
        } else if ending.fate == Fate::End {
            // Its window closed before the answer, so nobody can want them back.
            for Asleep { pane, last } in asleep {
                if let Err(error) = self.list.here().remove_asleep(pane, last) {
                    eprintln!("%{pane} stays in the list, asleep: {error}");
                }
            }
        }
        self.refresh(true);
        self.settle(events, done);
    }
}
