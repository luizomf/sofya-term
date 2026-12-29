//! What a window does with what another program copied, or has selected. That one may take its time to give it, and the window goes on
//! meanwhile. What comes is for the place where it was asked for, or for nobody if its user has gone elsewhere.

use sofya_wire::Request;

use super::{TerminalWindow, teller};
use crate::{
    far::{self, Load},
    sending,
    system::{self, Piece},
    tab::AppEvent,
};

/// What another program had.
#[derive(Debug, Default)]
pub struct Found {
    pieces: Vec<Piece>,
    /// Only if that's what it's for.
    picture: Option<Vec<u8>>,
}

/// What it's for.
#[derive(Clone, Debug)]
pub enum Use {
    Paste,
    /// The middle button pastes it in the terminal, whoever has the keyboard.
    Click,
    /// The key that asks a program on another machine for a picture. It's that one's if there's none here.
    Picture(Request),
}

/// The pane, and whether the bar or the panel had the keyboard.
pub type Place = (u32, bool, bool);

impl TerminalWindow {
    /// A picture alone is of use only to another machine: here whoever wants it reads the same clipboard.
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

    /// False if there's no picture, and `key` is for the program there. True too as long as nobody knows.
    pub(super) fn send_picture(&mut self, key: Request) -> bool {
        self.fetch(&Use::Picture(key), || {
            let pieces = system::copied();
            // A file that is no picture may come with one of its icon.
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

    /// It took its time.
    pub fn take_fetched(&mut self, place: Place, what: Use, found: Found) {
        if place == self.place()
            && !self.take_found(&what, found)
            && let Use::Picture(key) = what
        {
            self.give(key);
        }
    }

    /// Whether it was of use.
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
