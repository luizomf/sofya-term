//! What a window does with what is selected in it, for the middle button of the mouse, which pastes that in any program: on a
//! Mac nothing does.

use sofya_wire::{Action, Button, Key, Request};

use super::TerminalWindow;
use crate::system::{self, Piece};

impl TerminalWindow {
    /// Something may have just been selected. The answer comes only if it was.
    pub(super) fn ask_for_selected(&mut self) {
        if system::PASTES_SELECTED {
            self.seeks = false;
            self.send(&Request::Selected);
        }
    }

    /// Whether this key moves the end of what is selected: see `stretch` in the server.
    pub(super) fn selects(&self, request: &Request) -> bool {
        let Request::Key(Key { code, shift: true, ctrl: false, alt: false, action, .. }) = request else {
            return false;
        };
        let moves = ["Arrow", "Page"].iter().any(|start| code.starts_with(start)) || ["Home", "End"].contains(&&**code);
        moves && *action != Action::Release && self.view().frame().selected.iter().any(Option::is_some)
    }

    /// The same, for its user, who wants to look for it.
    pub(super) fn seek_selected(&mut self) {
        self.seeks = true;
        self.send(&Request::Selected);
    }

    /// It's this, and whoever asked last wants it.
    pub(super) fn take_selected(&mut self, text: &str) {
        if self.seeks {
            self.view_mut().search_for(text);
            self.show_bar();
        } else {
            system::select(text);
        }
    }

    /// The left button may have selected something as it came up, and the middle one pastes. A program that takes the whole
    /// screen may have a use of its own for that, and nobody here knows if it does: there it takes Shift, as whatever else the
    /// mouse does here.
    pub(super) fn follow_click(&mut self, button: Button, pressed: bool) {
        if button == Button::Left && !pressed {
            self.ask_for_selected();
        }
        let is_ours = self.modifiers.shift_key() || self.view().alternate != Some(true);
        if button == Button::Middle
            && pressed
            && is_ours
            && self.view().notice().is_none()
            && let Some(text) = system::selected()
        {
            self.give_pieces(vec![Piece::Text(text)]);
        }
    }
}
