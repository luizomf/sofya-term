//! What somebody chose in the menus of a Mac, which `../menu.rs` has.

use std::thread;

use winit::event_loop::ActiveEventLoop;

use super::App;
use crate::{
    keys::{Shortcut, needs_no_window},
    menu::Choice,
    open::open,
    settings, system,
    tab::AppEvent,
};

impl App {
    pub(super) fn show_menus(&self) {
        let proxy = self.proxy.clone();
        // It fails when the app is leaving.
        system::show_menus(move |choice, in_window| drop(proxy.send_event(AppEvent::Chosen(choice, in_window))));
    }

    /// Does this in the window in front, as its key would there.
    pub(super) fn choose(&mut self, events: &ActiveEventLoop, choice: Choice, in_window: bool) {
        if choice == Choice::Settings
            && let Some(file) = settings::written()
        {
            thread::spawn(move || system::edit(&file)); // somebody has to wait for its end
            return;
        }
        if let Some(address) = choice.address() {
            return open(&address);
        }
        if choice == Choice::Press(Shortcut::Close) && !in_window {
            return system::close_aside();
        }
        let window = self.used_index().filter(|_| in_window).map(|index| &mut self.windows[index]);
        match (window, choice) {
            (Some(window), _) => {
                let (id, wish) = (window.id(), window.choose(choice));
                self.grant(events, id, wish);
            }
            (None, Choice::Press(shortcut)) if needs_no_window(shortcut) => self.obey(events, &shortcut),
            (None, _) => {}
        }
    }
}
