//! What the window tells the app about its user: what they gave to a program, where they are and what they left. The
//! app gives back the signs to show. `../calls.rs` decides when to call the user.

use std::{collections::HashMap, mem, time::Instant};

use sofya_wire::Request;
use winit::event::{Ime, WindowEvent};

use super::TerminalWindow;
use crate::{
    calls::{Hand, Moment, Told},
    keys::{self, Shortcut},
    notice,
    prefix::is_modifier,
};

impl TerminalWindow {
    /// Notes what was typed for a program, in its order. The answer to an Enter is for whoever pressed it, whoever
    /// stops a program knows that it stopped, and any key may answer what it asks: see `../calls.rs`.
    /// Before the key goes to its server: whatever comes of it there comes after this moment.
    pub(super) fn note_hand(&mut self, request: &Request) {
        let pane = self.view().pane.number;
        note_hand(&mut self.typed, pane, request);
    }

    /// What was typed for the programs, and when.
    pub fn take_typed_for_programs(&mut self) -> Vec<(u32, Hand, Moment)> {
        mem::take(&mut self.typed)
    }

    pub fn take_notices(&mut self) -> Vec<notice::Notice> {
        mem::take(&mut self.notices)
    }

    pub fn take_left(&mut self) -> Vec<Vec<u32>> {
        mem::take(&mut self.left)
    }

    pub(super) fn note_leaving(&mut self) {
        self.left.extend(self.eyes().map(|(panes, _)| panes));
    }

    /// The panes that the user has in front of them, and when they last did something there. None if they're elsewhere.
    pub fn eyes(&self) -> Option<(Vec<u32>, Instant)> {
        (self.is_focused() && !self.hidden && !self.is_empty()).then(|| (self.shown(), self.touched))
    }

    /// Whether this is the key that goes to the next pane of a walk, or a repeat of it, which does nothing.
    pub fn walks(&self, event: &WindowEvent) -> bool {
        let WindowEvent::KeyboardInput { event, .. } = event else { return false };
        matches!(keys::shortcut(event, self.modifiers), Some(Shortcut::Walk(_)))
    }

    pub fn show_told(&mut self, told: &HashMap<u32, Told>) {
        if self.told != *told && !self.is_empty() {
            self.told.clone_from(told);
            self.name(false);
        }
    }
}

/// Adds what this request is for the program of that pane, if it was typed.
pub(super) fn note_hand(typed: &mut Vec<(u32, Hand, Moment)>, pane: u32, request: &Request) {
    let Some(hand) = keys::hand(request) else { return };
    // A line of letters is one thing.
    if hand != Hand::Other || typed.last().is_none_or(|last| (last.0, last.1) != (pane, hand)) {
        typed.push((pane, hand, Moment::now()));
    }
}

/// Whether somebody has to be there for this event.
pub(super) const fn is_by_hand(event: &WindowEvent) -> bool {
    matches!(
        event,
        WindowEvent::KeyboardInput { is_synthetic: false, .. }
            | WindowEvent::Ime(Ime::Commit(_) | Ime::Preedit(..))
            | WindowEvent::MouseInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::Focused(true)
    )
}

/// Whether somebody typed or clicked. Command alone doesn't count yet.
pub fn is_act(event: &WindowEvent) -> bool {
    match event {
        WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => {
            event.state.is_pressed() && !is_modifier(&event.logical_key)
        }
        WindowEvent::Ime(Ime::Preedit(text, _)) => !text.is_empty(),
        WindowEvent::Ime(Ime::Commit(_)) => true,
        WindowEvent::MouseInput { state, .. } => state.is_pressed(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use sofya_wire::{Action, Key};

    use super::*;

    /// The rules ask whether an agent stopped before an Enter or after it. An agent may answer before the app gets to
    /// note the key, so the key has its own time.
    #[test]
    fn a_key_is_noted_with_its_time_and_a_line_of_letters_once() {
        let enter = Key {
            code: "Enter".into(),
            action: Action::Press,
            shift: false,
            ctrl: false,
            alt: false,
            plain: None,
            text: None,
        };
        let (mut typed, before) = (vec![], Instant::now());
        for request in [Request::Text("g".into()), Request::Text("o".into()), Request::Key(enter)] {
            note_hand(&mut typed, 7, &request);
        }
        let hands: Vec<_> = typed.iter().map(|(pane, hand, _)| (*pane, *hand)).collect();
        assert_eq!(hands, [(7, Hand::Other), (7, Hand::Enter)]);
        assert!(typed.iter().all(|(.., at)| (before..=Instant::now()).contains(&at.steady)));
    }
}
