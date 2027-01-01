//! The panes of a window that show together: which of them has the keyboard and which the mouse, and how each one comes
//! and goes. `../group.rs` has what a tab remembers of them, and `../layout.rs` where each one is.

use std::{cmp::Reverse, iter, time::Instant};

use sofya_panes::{Shape, Side, Spot};
use sofya_wire::{Request, Size};

use super::{TerminalWindow, scale, teller};
use crate::{
    app::Wish,
    calls::Told,
    carry::{self, Target},
    far::machine_of,
    header::{self, Button},
    layout::{Given, Layout},
    panel::{name_of, readable},
    tab::AppEvent,
    view::{SILENCE, View},
};

impl TerminalWindow {
    /// The panes that show, with the one in front first.
    pub(super) fn shown(&self) -> Vec<u32> {
        let Some(tab) = self.tabs.get(self.current) else { return vec![] };
        let front = tab.group().front();
        let others = tab.group().shown_views().map(|view| view.pane.number).filter(|pane| *pane != front);
        iter::once(front).chain(others).collect()
    }

    /// The size of each one that shows.
    pub(super) fn grids(&self) -> Vec<(u32, Size)> {
        self.layout.places().map(|place| (place.pane, place.grid)).collect()
    }

    /// Where these would be.
    pub(super) fn layout_of(&self, shape: &Shape) -> Layout {
        Layout::new(&self.given(shape))
    }

    fn given<'a>(&self, shape: &'a Shape) -> Given<'a> {
        Given {
            shape,
            front: self.view().pane.number,
            is_split: self.tab().group().is_split(),
            size: self.size,
            scale: scale(&self.window),
            tabs: self.chrome.in_row(),
            aside: self.panel.room(),
            cell: self.layout.cell,
            capital: self.painter.metrics().capital(),
            has_strip: self.chrome.has_strip(),
        }
    }

    /// Shows a pane where the layout has it. One that sleeps, or that another window shows, only if `wakes`.
    pub(super) fn show_pane(&mut self, pane: u32, wakes: bool) {
        let (list, tell) = (self.list.clone(), teller(&self.proxy));
        let Some(view) = self.view_of(pane) else { return };
        // One of another machine has no connection until it shows, even when it's awake.
        let wakes = wakes || view.host().is_some() && view.is_awake();
        if wakes {
            view.wake(&list, move |id, news| tell(AppEvent::Link(id, news)));
        }
        if !wakes && view.is_elsewhere() && !list.is_free(pane) {
            view.lose();
        } else {
            self.begin_to_show(pane);
        }
    }

    /// Asks the server of a pane to show it here, if there's a connection to it.
    pub(super) fn begin_to_show(&mut self, pane: u32) {
        let (grid, focused) = (self.layout.place(pane).grid, self.is_focused());
        let Some(view) = self.view_of(pane) else { return };
        view.attach(grid);
        view.rang &= !focused;
        if pane == self.view().pane.number {
            self.arrive();
        }
    }

    /// Gives the keyboard to the pane in front, and notes that its user is there.
    fn arrive(&mut self) {
        let (list, focused) = (self.list.clone(), self.is_focused());
        let view = self.view_mut();
        view.learn(&list);
        if view.is_reached() {
            if focused {
                view.send(&Request::Focus(true));
            }
            if let Some(at) = list.visit(view.pane.number) {
                view.pane.visited = at; // the next arrow may come before the list says it
            }
        }
    }

    pub(super) fn is_waited_for(&mut self, pane: u32) -> bool {
        self.view_of(pane).is_some_and(|view| view.is_owed() || view.is_awaited())
    }

    /// Sets when to look whether those that show have answered.
    pub(super) fn wait_for_answers(&mut self) {
        let waits = self.shown().into_iter().any(|pane| self.is_waited_for(pane));
        self.answer = waits.then(|| Instant::now() + SILENCE);
    }

    /// Lets go of those that showed `before` and no longer do.
    pub(super) fn leave_hidden(&mut self, before: &[u32]) {
        let shown = self.shown();
        for pane in before.iter().filter(|pane| !shown.contains(pane)) {
            if let Some(view) = self.view_of(*pane) {
                view.detach();
            }
        }
    }

    /// Shows those that didn't `before`, and another shell that took the place of one that ended. This isn't the doing
    /// of whoever is here, so nothing wakes. And while another window has the pane in front, it has the others too.
    pub(super) fn show_new(&mut self, before: &[u32]) {
        let is_ours = !self.view().is_elsewhere();
        let mut is_new = false;
        for pane in self.shown() {
            let is_back = self.view_of(pane).is_some_and(|view| view.is_back());
            if before.contains(&pane) && !is_back {
                continue;
            }
            is_new = true;
            if is_ours {
                self.show_pane(pane, is_back);
            } else if let Some(view) = self.view_of(pane) {
                view.lose();
            }
        }
        if is_new {
            self.wait_for_answers();
        }
    }

    /// Wakes the pane in front, or brings it back, with all the others here that another window took.
    pub(super) fn bring_back(&mut self) {
        let front = self.view().pane.number;
        let others = self.tab().group().shown_views().filter(|view| view.is_elsewhere());
        let back: Vec<_> = others.map(|view| view.pane.number).chain([front]).collect();
        self.enter_and_wake(|pane| back.contains(&pane));
    }

    /// Gives the keyboard to another pane of the window in front. One that sleeps, or that another window shows, only
    /// shows here if it `wakes`. If it's behind one that has all the room, they all show again.
    pub(super) fn move_to(&mut self, pane: u32, wakes: bool) {
        let group = self.tab().group();
        if pane == group.front() || !group.has(pane) {
            return;
        }
        let before = self.shown();
        self.leave_pane();
        self.tabs[self.current].turn_to_pane(pane);
        self.fit();
        for other in self.shown() {
            if other != pane && !before.contains(&other) {
                self.show_pane(other, false);
            }
        }
        let is_here = before.contains(&pane) && self.view().notice().is_none();
        if is_here || before.contains(&pane) && !wakes {
            self.arrive();
        } else {
            self.show_pane(pane, wakes);
        }
        self.wait_for_answers();
        self.last_key = Instant::now(); // shows the cursor at once
        self.touched = self.last_key;
        self.stale = true;
        self.name(true);
        self.follow();
    }

    /// Goes to the pane at this side. If there are several, to the one where its user was last. At the edge it stays.
    pub(super) fn move_toward(&mut self, side: Side) {
        // Also from one that has all the room: the others are where they were.
        let group = self.tab().group();
        let visited = |pane: &u32| {
            let view = group.views.iter().position(|view| view.pane.number == *pane)?;
            Some((group.views[view].pane.visited, Reverse(view)))
        };
        if let Some(pane) = group.shape().toward(group.front(), side).into_iter().max_by_key(visited) {
            self.move_to(pane, false);
        }
    }

    /// Whether another one at this place would leave room for both.
    pub fn has_room(&self, spot: Spot) -> bool {
        const NEW: u32 = 0; // no pane has this number
        let shape = self.tab().group().shape().with(NEW, spot);
        let layout = shape.map(|shape| Layout::new(&Given { is_split: true, ..self.given(&shape) }));
        layout.is_some_and(|layout| layout.has_room([NEW, spot.of]))
    }

    /// Gives all the room to the pane in front, or back to the others of its window.
    pub(super) fn zoom(&mut self) {
        if !self.tab().group().is_split() {
            return;
        }
        let before = self.shown();
        let group = self.tabs[self.current].group_mut();
        group.zoom(!group.is_zoomed());
        self.leave_hidden(&before);
        self.fit();
        self.show_new(&before);
        self.stale = true;
        self.name(true);
        self.follow();
    }

    /// Says what runs in the terminal whose header shows.
    pub(super) fn tell_header(&mut self) {
        let (Some(pane), Some(tab)) = (self.chrome.headed(), self.tabs.get(self.current)) else { return };
        let views = &tab.group().views;
        let Some(view) = views.iter().find(|view| view.pane.number == pane) else { return };
        let folder = view.folder();
        let others = views.iter().filter(|other| other.pane.number != pane);
        let is_shared = others.map(View::folder).any(|other| other == folder);
        let folder = folder.filter(|_| !is_shared);
        let Told { sign, words, since } = self.told.get(&pane).cloned().unwrap_or_default();
        let said = header::Said {
            agent: view.agent(),
            name: name_of(view),
            sign,
            since,
            words,
            // On another machine this one's home means nothing.
            folder: folder.map_or_default(|folder| match machine_of(pane) {
                Some(_) => sofya_panes::readable(&folder.to_string_lossy()),
                None => readable(&folder),
            }),
        };
        self.chrome.say_in_header(said);
    }

    /// A click on the header of a terminal gives it the keyboard, and one on a button does that there.
    pub(super) fn press_header(&mut self, pane: u32, button: Option<Button>) -> Option<Wish> {
        self.point_out(None);
        self.move_to(pane, button.is_none());
        if self.view().pane.number != pane {
            return None; // it ended
        }
        match button? {
            Button::Split(side) => return Some(Wish::Split(side)),
            Button::Close => return Some(Wish::Close),
            Button::Zoom => self.zoom(),
        }
        None
    }

    /// Moves the line between two terminals, in this window alone.
    pub(super) fn move_line(&mut self, between: [u32; 2], share: f64) {
        self.point_out(None);
        if self.tabs[self.current].group_mut().move_line(between, share) {
            self.fit();
            self.window.request_redraw();
        }
    }

    /// Writes in the list where a line stays. That is only now, so one that lost a terminal halfway changes nothing.
    pub(super) fn keep_line(&mut self, between: [u32; 2], share: f64) {
        if let Err(error) = self.list.share(between, share) {
            eprintln!("the line between two shells goes back to where it was: {error}");
        }
        self.catch_up();
    }

    /// Where this pane would go from here, and how the window would be then. None if there's no room for it there.
    fn target(&self, pane: u32, at: [f64; 2]) -> Option<(Target, Layout)> {
        let target = carry::find(&self.layout, pane, at, self.window.scale_factor())?;
        let shape = target.apply(self.tab().group().shape(), pane)?;
        let layout = self.layout_of(&shape);
        let has_room = match target {
            Target::Beside(spot) => layout.has_room([pane, spot.of]),
            Target::Swap(_) => true,
        };
        has_room.then_some((target, layout))
    }

    /// Shows where a pane that goes with the mouse would land.
    pub(super) fn carry(&mut self, pane: u32, at: [f64; 2]) {
        self.point_out(None);
        let found = self.target(pane, at);
        let zone =
            found.and_then(|(target, after)| Some((after.place(pane).block?, matches!(target, Target::Swap(_)))));
        self.chrome.show_zone(zone);
    }

    /// Puts it there, if that is a place for it.
    pub(super) fn put_pane(&mut self, pane: u32, at: [f64; 2]) {
        let moved = match self.target(pane, at) {
            Some((Target::Beside(spot), _)) => self.list.join(pane, spot),
            Some((Target::Swap(other), _)) => self.list.exchange(pane, other),
            None => return,
        };
        if let Err(error) = moved {
            eprintln!("%{pane} stays where it is: {error}");
        }
        self.catch_up();
    }

    /// Finds the pane under the mouse, and where the mouse is in it. True if that changed. Between two panes it's still
    /// the last one, and so it is while a button that went down there isn't up.
    pub(super) fn aim(&mut self) -> bool {
        let shows = |pane: u32| self.layout.places().any(|place| place.pane == pane);
        if !shows(self.under) {
            self.held.clear(); // that one is gone with what went down in it, and no other hears that it's up
        }
        let found = self.layout.under(self.mouse).filter(|_| self.held.is_empty() || !shows(self.under));
        let under = found.or_else(|| Some(self.under).filter(|pane| shows(*pane)));
        let under = under.unwrap_or_else(|| self.layout.front().pane);
        let [left, top] = self.layout.place(under).origin.map(f64::from);
        #[expect(clippy::cast_possible_truncation, reason = "a screen has a few thousand pixels")]
        let pointer = [self.mouse[0] - left, self.mouse[1] - top].map(|at| at.floor() as i32);
        let has_moved = (under, pointer) != (self.under, self.pointer);
        if under != self.under {
            self.point_out(None); // it was about the other one
            self.wheel = [0.0; 2];
            self.glide.stop();
        }
        (self.under, self.pointer) = (under, pointer);
        has_moved
    }

    /// Sends this to the pane under the mouse, which may be another than the one in front.
    pub(super) fn send_under(&self, request: &Request) {
        let view = self.tab().group().views.iter().find(|view| view.pane.number == self.under);
        view.unwrap_or_else(|| self.view()).send(request);
    }
}
