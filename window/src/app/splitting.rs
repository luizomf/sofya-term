//! Opening a shell beside another in the same window, and making one a window of its own.

use std::path::PathBuf;

use sofya_cli::{Look, NO_ROOM, Order};
use sofya_panes::{Side, Spot as Place};
use winit::{event_loop::ActiveEventLoop, window::WindowId};

use super::{App, Outcome, SavedTab, Spot, Tab, machines::Then};
use crate::{
    carry::HALF,
    far::{machine_of, number},
};

impl App {
    /// Opens a shell at this side of the one with the keyboard, in its folder, and goes there.
    pub(super) fn split(&mut self, events: &ActiveEventLoop, id: WindowId, side: Side) {
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        let beside = window.view().pane.clone();
        let spot = Place { of: beside.number, whole: false, with: None, side, share: HALF };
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

    /// Says over this pane why something that was asked for in it failed.
    pub(super) fn complain(&mut self, pane: u32, why: &str) {
        self.windows.iter_mut().for_each(|window| window.complain(pane, why));
    }

    /// Opens a file at the right of this shell, on its machine, and goes there.
    pub(super) fn look(&mut self, events: &ActiveEventLoop, pane: u32, path: PathBuf, line: Option<u32>) {
        let Some(window) = self.windows.iter().find(|window| window.tab().group().shows(pane)) else { return };
        let spot = Place { of: pane, whole: false, with: None, side: Side::Right, share: HALF };
        let look = Look { beside: pane, has_room: window.has_room(spot), path: Some(path), line };
        let done = if machine_of(pane).is_some() {
            self.ask_there(pane, |beside| Order::Look(Look { beside, ..look }), Then::Look(pane))
        } else {
            match sofya_cli::open_beside(self.list.here(), look) {
                Ok(new) => self.show(events, new, Some(pane)),
                Err(why) => return self.complain(pane, &why.to_string()),
            }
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

    /// Takes a shell to a place beside one of another session, and goes there with it.
    pub(super) fn carry_to(&mut self, events: &ActiveEventLoop, pane: u32, spot: Place) {
        let done = if machine_of(pane).is_some() {
            let spot = spot.renumbered(number);
            self.ask_to_move(pane, |pane| Order::Join(pane, spot), Then::Show(Spot::default())).map(drop)
        } else {
            let joined = self.list.join(pane, spot).map_err(Into::into);
            joined.and_then(|()| self.show(events, pane, None))
        };
        self.settle(events, done);
    }

    /// Makes a shell a session of its own, in a new tab of this window after the one with the id `after`.
    pub(super) fn carry_out(&mut self, events: &ActiveEventLoop, id: WindowId, pane: u32, after: Option<u64>) {
        let done = if machine_of(pane).is_some() {
            self.ask_to_move(pane, Order::Alone, Then::ShowAfter(id, after)).map(drop)
        } else {
            self.alone_here(pane).and_then(|()| self.show_after(events, id, pane, after))
        };
        self.settle(events, done);
    }

    pub(super) fn show_after(
        &mut self,
        events: &ActiveEventLoop,
        id: WindowId,
        pane: u32,
        after: Option<u64>,
    ) -> Outcome<()> {
        let listed = self.list.read()?;
        self.follow_list(&listed, true);
        self.drop_empty();
        let found = listed.pane(pane);
        let tab = found.and_then(|found| Tab::new(&SavedTab::from(found), &listed.windows()));
        let window = self.windows.iter_mut().find(|window| window.id() == id);
        let Some(((window, tab), found)) = window.zip(tab).zip(found) else { return self.show(events, pane, None) };
        window.add(tab, window.place_after(after));
        self.forget_closed(found);
        Ok(())
    }

    fn alone_here(&self, pane: u32) -> Outcome<()> {
        self.list.here().set_splits_aside()?;
        Ok(self.list.here().alone(pane)??)
    }

    fn break_off_here(&mut self, pane: u32) -> Outcome<()> {
        self.list.here().break_off(pane)??;
        self.refresh(true);
        Ok(())
    }
}
