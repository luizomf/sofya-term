//! Opening a shell beside another in the same window, and making one a window of its own.

use sofya_cli::Order;
use sofya_panes::{Side, Spot as Place};
use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{App, Outcome, Spot, closing::HALF, machines::Then};
use crate::far::machine_of;

const NO_ROOM: &str = "there's no room here for another shell";

impl App {
    /// Opens a shell at this side of the one with the keyboard, in its folder, and goes there.
    pub(super) fn split(&mut self, events: &ActiveEventLoop, id: WindowId, side: Side) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        let beside = window.view().pane.clone();
        let spot = Place { of: beside.number, whole: false, side, share: HALF };
        if !window.has_room(spot) {
            return window.remark(NO_ROOM.into());
        }
        let done = if machine_of(beside.number).is_some() {
            let then = Then::Show(Spot { from: Some(beside.number), new_tab: false });
            self.ask_there(beside.number, |of| Order::Split(Place { of, ..spot }, None), then)
        } else {
            let new = sofya_cli::split(self.list.here(), spot, self.list.folder_in_sight(&beside));
            new.map_err(Into::into).and_then(|new| self.show(events, new, Some(beside.number)))
        };
        self.settle(events, done);
    }

    /// Makes the shell with the keyboard a window of its own, the last of its session, and stays with it.
    pub(super) fn break_off(&mut self, events: &ActiveEventLoop, id: WindowId) {
        let Some(window) = self.windows.iter().find(|window| window.id() == id) else { return };
        let pane = window.view().pane.number;
        let done = if machine_of(pane).is_some() {
            self.ask_there(pane, Order::Break, Then::Show(Spot { from: Some(pane), new_tab: false }))
        } else {
            self.break_off_here(pane)
        };
        self.settle(events, done);
    }

    fn break_off_here(&mut self, pane: u32) -> Outcome<()> {
        self.list.here().break_off(pane)??;
        self.refresh(true);
        Ok(())
    }
}
