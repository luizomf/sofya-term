//! How the app ends where the system doesn't do it: with a key of its own, and when the desktop session ends. What is
//! open is there at the next start.

use winit::event_loop::ActiveEventLoop;

use super::App;
use crate::{quit::before_quitting, system, tab::AppEvent};

impl App {
    /// Asks first, if something would be lost. The windows go on meanwhile, so this may be called again.
    pub(super) fn quit(&mut self, events: &ActiveEventLoop) {
        if self.asks {
            return;
        }
        self.save_all(); // the question is about the tabs that were saved
        let Some(question) = before_quitting() else { return events.exit() };
        let proxy = self.proxy.clone();
        self.asks = true;
        system::answer(question, move |yes| drop(proxy.send_event(AppEvent::Leaves(yes))));
    }

    pub(super) fn leave_if(&mut self, events: &ActiveEventLoop, yes: bool) {
        self.asks = false;
        if yes {
            events.exit();
        }
    }
}
