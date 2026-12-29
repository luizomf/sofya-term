//! What a window does with a touchpad, where the system leaves to each program what goes on once the fingers leave. How far that
//! goes is in `../glide.rs`.

use std::time::Instant;

use winit::event::{MouseScrollDelta, TouchPhase};

use super::TerminalWindow;
use crate::system;

impl TerminalWindow {
    /// A wheel turned, or fingers moved on a touchpad.
    pub(super) fn scroll_by_hand(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        if system::GLIDES {
            self.glide.follow(delta, phase, Instant::now());
        }
        self.scroll(delta);
    }

    /// Scrolls what goes on by itself.
    pub fn glide(&mut self) {
        if let Some(delta) = self.glide.step(Instant::now()) {
            self.scroll(delta);
        }
    }
}
