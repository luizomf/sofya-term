//! Ending the pane in front, and what the user of the panel chose, by its key or its menu.

use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::App;
use crate::{
    quit::{Asleep, Ending, Fate},
    system,
    tab::AppEvent,
};

impl App {
    pub(super) fn end_shown(&mut self, events: &ActiveEventLoop, id: WindowId) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        let ended = window.end_window(Fate::End).map(|_| self.refresh(true));
        self.settle(events, ended);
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
