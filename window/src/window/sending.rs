//! Pastes and drops into a tab of another machine: files are sent there first, and the pane gets their paths.
//! `../sending.rs` has the queue of what is on its way.

use std::sync::atomic::{AtomicU64, Ordering};

use sofya_wire::Request;
use winit::{
    event::KeyEvent,
    keyboard::{Key, ModifiersState, NamedKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

use super::{TerminalWindow, teller};
use crate::{
    far::{self, Load},
    keys,
    sending::{self, Way},
    system::{self, Piece},
    tab::AppEvent,
    view::View,
};

impl TerminalWindow {
    /// Pastes these, after sending them if the pane is on another machine, which can't open files of this one.
    pub(super) fn give_pieces(&mut self, pieces: Vec<Piece>) {
        match sending::loads(&pieces).filter(|_| far::machine_of(self.view().pane.number).is_some()) {
            Some(loads) => self.send_there(pieces, loads),
            None => match Request::paste(system::typed(&pieces)) {
                Ok(paste) => self.give(paste),
                Err(why) => self.complain(self.view().pane.number, why),
            },
        }
    }

    /// Sends these to the machine of the current pane, and pastes their paths once they're there.
    pub(super) fn send_there(&mut self, pieces: Vec<Piece>, loads: Vec<Load>) {
        static COUNT: AtomicU64 = AtomicU64::new(1);
        let view = self.view();
        if view.notice().is_some() {
            return;
        }
        let (pane, host) = (view.pane.number, view.host().unwrap_or_default());
        let (id, tell) = (COUNT.fetch_add(1, Ordering::Relaxed), teller(&self.proxy));
        let names = [sending::name(&loads), host.to_owned()];
        if self.coming.takes(pane) {
            self.sendings.refuse(pane, &names, "the new window isn't there yet");
        } else {
            match self.list.send_files(pane, loads, move |how| tell(AppEvent::Sent(id, how))) {
                Ok(courier) => self.sendings.begin(id, pane, names, pieces, courier),
                Err(why) => self.sendings.refuse(pane, &names, &why.to_string()),
            }
        }
        self.show_notice();
    }

    pub fn waits_for(&self, id: u64) -> bool {
        self.sendings.has(id)
    }

    pub fn take_sent(&mut self, id: u64, how: Result<Vec<String>, String>) {
        self.sendings.end(id, how);
        self.follow_sendings();
    }

    pub(super) fn view_of(&mut self, pane: u32) -> Option<&mut View> {
        self.tabs.iter_mut().flat_map(|tab| &mut tab.views).find(|view| view.pane.number == pane)
    }

    /// Gives panes what they waited for, and shows how much has gone.
    pub fn follow_sendings(&mut self) {
        if self.sendings.is_empty() {
            return;
        }
        for pane in self.sendings.look() {
            if let Some(view) = self.view_of(pane) {
                view.ask();
            }
        }
        let views: Vec<_> = self.tabs.iter().flat_map(|tab| &tab.views).collect();
        let free = self
            .sendings
            .go_on(|pane| views.iter().find(|view| view.pane.number == pane).map_or(Way::Gone, |view| view.way()));
        for (view, requests) in free.iter().filter_map(|(pane, requests)| {
            views.iter().find(|view| view.pane.number == *pane).map(|view| (view, requests))
        }) {
            for request in requests {
                view.send(request);
                if keys::is_enter(request) {
                    self.given.push(view.pane.number); // it was typed by hand, though it waited
                }
            }
        }
        self.show_notice();
    }

    /// Whether this key is for what goes to another machine. Control V is, where a program there would look for a
    /// picture in the clipboard of its own machine. So is Escape, while something can be given up. Control C gives up
    /// on everything, and also goes to the program.
    pub(super) fn is_for_sending(&mut self, event: &KeyEvent) -> bool {
        let (pane, modifiers) = (self.view().pane.number, self.modifiers);
        if modifiers.is_empty() && event.logical_key == Key::Named(NamedKey::Escape) {
            let gave_up = self.sendings.give_up(pane);
            self.follow_sendings();
            return gave_up;
        }
        if modifiers != ModifiersState::CONTROL {
            return false;
        }
        match event.key_without_modifiers().as_ref() {
            Key::Character("c") => {
                self.sendings.forget(pane);
                false
            }
            Key::Character("v") if self.view().seeks_pictures_there() => {
                self.send_picture(keys::translate(event, modifiers, self.option)) // without a picture it sends the key itself
            }
            _ => false,
        }
    }
}
