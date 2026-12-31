//! Keeps what is selected for the middle button, which pastes it in any program. A Mac doesn't do that by itself.

use sofya_wire::{Action, Button, Key, Request};

use super::TerminalWindow;
use crate::system;

impl TerminalWindow {
    /// Asks for the selected text. The answer only comes if there is some.
    pub(super) fn ask_for_selected(&mut self) {
        if system::PASTES_SELECTED {
            self.seeks = false;
            self.send(&Request::Selected);
        }
    }

    /// Whether this key moves the end of the selection: see `stretch` in the server.
    pub(super) fn selects(&self, request: &Request) -> bool {
        let Request::Key(Key { code, shift: true, ctrl: false, alt: false, action, .. }) = request else {
            return false;
        };
        let moves = ["Arrow", "Page"].iter().any(|start| code.starts_with(start)) || ["Home", "End"].contains(&&**code);
        moves && *action != Action::Release && self.view().frame().selected.iter().any(Option::is_some)
    }

    pub(super) fn seek_selected(&mut self) {
        self.seeks = true;
        self.send(&Request::Selected);
    }

    pub(super) fn take_selected(&mut self, text: &str) {
        if self.seeks {
            self.view_mut().search_for(text);
            self.show_bar();
        } else {
            system::select(text);
        }
    }

    /// Handles the left button, which may have selected something as it came up, and the middle one, which pastes. A
    /// program with the whole screen may use the middle button itself, and nothing here tells whether it does. So there
    /// it takes Shift, as the rest of the mouse does.
    pub(super) fn follow_click(&mut self, button: Button, pressed: bool) {
        if button == Button::Left && !pressed {
            self.ask_for_selected();
        }
        let is_ours = self.modifiers.shift_key() || self.view().alternate != Some(true);
        if button == Button::Middle && pressed && is_ours && self.view().notice().is_none() && system::PASTES_SELECTED {
            self.paste_selected();
        }
    }
}
