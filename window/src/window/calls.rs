//! What a window knows for the calls to its user: what they gave to a program, where they are and what they left, and what
//! programs say to them. The app takes it from here, and gives back the signs to show. When to call is in `../calls.rs`,
//! which knows of no window.

use std::{collections::HashMap, mem, time::Instant};

use sofya_wire::Request;
use winit::event::{Ime, WindowEvent};

use super::TerminalWindow;
use crate::{calls::Told, keys, notice, prefix::is_modifier};

impl TerminalWindow {
    /// What comes of an Enter is for whoever pressed it: see `../calls.rs`.
    pub(super) fn note_enter(&mut self, request: &Request) {
        if keys::is_enter(request) {
            self.given.push(self.view().pane.number);
        }
    }

    pub fn take_given(&mut self) -> Vec<u32> {
        mem::take(&mut self.given)
    }

    pub fn take_notices(&mut self) -> Vec<notice::Notice> {
        mem::take(&mut self.notices)
    }

    pub fn take_left(&mut self) -> Vec<u32> {
        mem::take(&mut self.left)
    }

    pub(super) fn note_leaving(&mut self) {
        self.left.extend(self.eyes().map(|(pane, _)| pane));
    }

    /// The window that somebody has in front of them, and when they last did something here. None if they're elsewhere.
    pub fn eyes(&self) -> Option<(u32, Instant)> {
        (self.is_focused() && !self.hidden && !self.is_empty()).then(|| (self.view().pane.number, self.touched))
    }

    /// Shows what agents do, in the windows where there's something to say of that.
    pub fn show_told(&mut self, told: &HashMap<u32, Told>) {
        if self.told != *told && !self.is_empty() {
            self.told.clone_from(told);
            self.name(false);
        }
    }
}

/// Whether somebody is there, to do this.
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

/// Whether they typed or clicked there, whatever that did. Command alone is only the beginning of it.
pub(super) fn is_act(event: &WindowEvent) -> bool {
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
