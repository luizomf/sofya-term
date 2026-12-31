//! Pastes what another program copied or selected. That program may take long to hand it over, and the window goes on
//! meanwhile. The text only goes to the place where it was asked for, and is dropped if its user has left that.

use sofya_wire::Request;

use super::{TerminalWindow, teller};
use crate::{
    far::{self, Load},
    sending,
    system::{self, Piece},
    tab::AppEvent,
};

#[derive(Debug, Default)]
pub struct Found {
    pieces: Vec<Piece>,
    /// Only read for `Use::Picture`.
    picture: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub enum Use {
    Paste,
    /// The middle button pastes in the terminal, even if the panel has the keyboard.
    Click,
    /// The key that asks a program on another machine for a picture. The program gets it if there's no picture here.
    Picture(Request),
}

/// The pane, and whether the search bar and the panel had the keyboard.
pub type Place = (u32, bool, bool);

impl TerminalWindow {
    /// A picture alone is only of use to another machine: a program here reads the same clipboard.
    pub(super) fn paste(&mut self) {
        let is_there = self.is_in_terminal() && far::machine_of(self.view().pane.number).is_some();
        self.fetch(&Use::Paste, move || {
            let pieces = system::copied();
            let picture = (is_there && pieces.is_empty()).then(system::copied_picture).flatten();
            Found { pieces, picture }
        });
    }

    pub(super) fn paste_selected(&mut self) {
        self.fetch(&Use::Click, || {
            let pieces = system::selected().map_or_default(|text| vec![Piece::Text(text)]);
            Found { pieces, picture: None }
        });
    }

    /// Sends the picture of the clipboard to the other machine. False if there's none, and then `key` is for the
    /// program there. True while that isn't known yet.
    pub(super) fn send_picture(&mut self, key: Request) -> bool {
        self.fetch(&Use::Picture(key), || {
            let pieces = system::copied();
            // A file may come with a picture of its icon.
            let picture = sending::loads(&pieces).is_none().then(system::copied_picture).flatten();
            Found { pieces, picture }
        })
    }

    fn fetch(&mut self, what: &Use, look: impl FnOnce() -> Found + Send + 'static) -> bool {
        let (id, place, tell) = (self.id(), self.place(), teller(&self.proxy));
        let later = what.clone();
        let found = system::soon(look, move |found| tell(AppEvent::Fetched(id, place, later, found)));
        found.is_none_or(|found| self.take_found(what, found))
    }

    /// Takes what came after a while.
    pub fn take_fetched(&mut self, place: Place, what: Use, found: Found) {
        if place == self.place()
            && !self.take_found(&what, found)
            && let Use::Picture(key) = what
        {
            self.give(key);
        }
    }

    /// Returns whether it was of use.
    fn take_found(&mut self, what: &Use, Found { pieces, picture }: Found) -> bool {
        match what {
            Use::Picture(_) if let Some(loads) = sending::pictures(&pieces) => self.send_there(pieces, loads),
            Use::Picture(_) | Use::Paste if let Some(picture) = picture => {
                self.send_there(vec![], vec![Load::Picture(picture)]);
            }
            Use::Picture(_) => return false,
            _ if pieces.is_empty() => return false,
            Use::Click => self.give_pieces(pieces),
            Use::Paste if self.is_in_bar() => self.insert_in_bar(&system::typed(&pieces)),
            Use::Paste => self.take_dropped(pieces),
        }
        true
    }

    fn place(&self) -> Place {
        (self.view().pane.number, self.is_in_bar(), self.panel.is_typing())
    }
}
