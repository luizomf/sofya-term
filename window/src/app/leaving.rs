//! How the app leaves where no system does it: by a key of its own, and when the desktop ends with everything in it. What it
//! has open is there the next time.

use winit::event_loop::ActiveEventLoop;

use super::App;
use crate::{quit::before_quitting, system, tab::AppEvent};

impl App {
    /// Asks first, if something may be missed. Its windows go on meanwhile, and one question is enough.
    pub(super) fn quit(&mut self, events: &ActiveEventLoop) {
        if self.asks {
            return;
        }
        self.save_all(); // the question goes by the tabs that are written down
        let Some(question) = before_quitting() else { return events.exit() };
        let proxy = self.proxy.clone();
        self.asks = true;
        // It fails when the app has left meanwhile.
        system::answer(question, move |yes| drop(proxy.send_event(AppEvent::Leaves(yes))));
    }

    /// The answer came.
    pub(super) fn leave_if(&mut self, events: &ActiveEventLoop, yes: bool) {
        self.asks = false;
        if yes {
            events.exit();
        }
    }
}
