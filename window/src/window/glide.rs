//! Scrolls on after the fingers leave a touchpad, where the system leaves that to each program. `../glide.rs` has how
//! far.

use std::time::Instant;

use winit::event::{MouseScrollDelta, TouchPhase};

use super::TerminalWindow;
use crate::system;

impl TerminalWindow {
    pub(super) fn scroll_by_hand(&mut self, delta: MouseScrollDelta, phase: TouchPhase) {
        if system::GLIDES {
            self.glide.follow(delta, phase, Instant::now());
        }
        self.scroll(delta);
    }

    pub fn glide(&mut self) {
        if let Some(delta) = self.glide.step(Instant::now()) {
            self.scroll(delta);
        }
    }
}
