//! The panes of a window that show together: which of them has the keyboard and which the mouse, and how each one comes
//! and goes. `../group.rs` has what a tab remembers of them, and `../layout.rs` where each one is.

use std::{cmp::Reverse, iter, time::Instant};

use sofya_panes::{Shape, Side, Spot};
use sofya_wire::{Request, Size};

use super::{TerminalWindow, scale, teller};
use crate::{
    app::Wish,
    calls::Told,
    carry::{self, HALF, Target},
    chrome::{Landing, Pulled, Touch},
    far::machine_of,
    header::{self, Button},
    layout::{Given, Layout},
    panel::{name_of, readable},
    row::Slot,
    tab::{AppEvent, Tab},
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

    /// Shows those that didn't `before`, another shell that took the place of one that ended, and in a split window one
    /// that somebody else woke, or that another window had and left. This isn't the doing of whoever is here, so nothing
    /// wakes. And while another window has the pane in front, it has the others too.
    pub(super) fn show_new(&mut self, before: &[u32]) {
        let (mut is_new, is_split) = (false, self.tab().group().is_split());
        let is_ours = !self.view().is_elsewhere() || is_split && self.view().is_given_back();
        for pane in self.shown() {
            let is_back = self.view_of(pane).is_some_and(|view| view.is_back());
            let is_left_out = is_split && self.view_of(pane).is_some_and(|view| view.is_left_out());
            if before.contains(&pane) && !is_back && !is_left_out {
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

    /// Goes to the next pane, or to the one before, in the order of the shape. After the last comes the first.
    pub(super) fn move_along(&mut self, forward: bool) {
        let group = self.tab().group();
        let panes = group.shape().panes();
        let Some(at) = panes.iter().position(|pane| *pane == group.front()) else { return };
        let by = if forward { 1 } else { panes.len() - 1 };
        self.move_to(panes[(at + by) % panes.len()], false);
    }

    /// Whether another one at this place would leave room for both.
    pub fn has_room(&self, spot: Spot) -> bool {
        self.has_room_in(self.current, spot)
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
        let others = views.iter().filter(|other| other.pane.number != pane);
        let said = self.said_of(view, others);
        self.chrome.say_in_header(said);
    }

    /// What a header says of this one, where it shows beside these `others`.
    fn said_of<'a>(&self, view: &'a View, others: impl Iterator<Item = &'a View>) -> header::Said {
        let (pane, folder) = (view.pane.number, view.folder());
        let is_shared = others.map(View::folder).any(|other| other == folder);
        let folder = folder.filter(|_| !is_shared);
        let Told { sign, words, since, marked } = self.told.get(&pane).cloned().unwrap_or_default();
        header::Said {
            agent: view.agent(),
            name: name_of(view),
            sign,
            marked,
            since,
            words,
            // On another machine this one's home means nothing.
            folder: folder.map_or_default(|folder| match machine_of(pane) {
                Some(_) => sofya_panes::readable(&folder.to_string_lossy()),
                None => readable(&folder),
            }),
        }
    }

    /// Goes to the tab or the window that was pressed in its row. It may have ended since it was painted.
    pub(super) fn press_row(&mut self, touch: &Touch) {
        self.came_from = self.view().pane.number;
        match *touch {
            Touch::Tab(id) => {
                if let Some(index) = self.tabs.iter().position(|tab| tab.id == id) {
                    self.show(index);
                }
            }
            Touch::Window(pane) => {
                if let Some(index) = self.tab().groups.iter().position(|group| group.target().id == pane) {
                    self.show_window(index);
                }
            }
            _ => {}
        }
    }

    /// Takes the only shell of a tab, or of a window, out of its row by that tab or window, if the mouse pulled it far
    /// enough. From then on it's carried as by its header, over what was in front before.
    pub(super) fn lift(&mut self) -> Option<Touch> {
        let pulled = self.chrome.pulled()?;
        let (tab, view) = (self.tab(), self.view());
        let is_all = pulled == Pulled::Window || tab.groups.len() == 1;
        if !is_all || tab.group().is_split() || view.pane.covered {
            return None;
        }
        let (pane, said) = (view.pane.number, self.said_of(view, iter::empty()));
        let before = Some(self.came_from).filter(|before| *before != pane);
        let before = before.or_else(|| self.last_window().filter(|_| pulled == Pulled::Window));
        self.chrome.lift(pane, said);
        if let Some(before) = before {
            self.go_to(before);
        }
        Some(Touch::Carry(pane, self.chrome.at()))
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

    /// Moves the line beside the pane in front to this side, or the one above or below it.
    pub(super) fn stretch(&mut self, side: Side) {
        let down = matches!(side, Side::Up | Side::Down);
        let group = self.tab().group();
        let line = group.shape().line_of(group.front(), down).map(|line| line.between);
        let line = self.layout.lines().iter().find(|one| Some(one.between) == line);
        // A row is about twice as high as a column is wide.
        let step = if down { 1 } else { 2 };
        let step = if matches!(side, Side::Left | Side::Up) { -step } else { step };
        let Some((between, share)) = line.and_then(|line| Some((line.between, line.moved(step)?))) else { return };
        self.move_line(between, share);
        self.keep_line(between, share);
    }

    /// Gives all the panes the same room, as far as the lines between them allow.
    pub(super) fn even(&mut self) {
        for (between, share) in self.tab().group().shape().evened() {
            self.move_line(between, share);
            self.keep_line(between, share);
        }
    }

    /// Writes in the list where a line stays. That is only now, so one that lost a terminal halfway changes nothing.
    pub(super) fn keep_line(&mut self, between: [u32; 2], share: f64) {
        if let Err(error) = self.list.share(between, share) {
            eprintln!("the line between two splits goes back to where it was: {error}");
        } else if machine_of(between[0]).is_some() {
            // What the list has is older until that machine answers, and the line would go back and forth. If it refuses, the
            // app reads the list again: see `end_move`.
            return;
        }
        self.catch_up();
    }

    /// Where this pane would go from here in the tab in front, and how that would be then. `Err` if there's no room for it
    /// there.
    fn target(&self, pane: u32, at: [f64; 2]) -> Option<Result<(Target, Layout), NoRoom>> {
        if is_barred(self.tab(), pane) {
            return None;
        }
        let roof = f64::from(self.chrome.slot().0);
        let target = carry::find(&self.layout, pane, at, roof, self.window.scale_factor())?;
        let shape = target.apply(self.tab().group().shape(), pane)?;
        let layout = Layout::new(&Given { is_split: true, ..self.given(&shape) });
        let has_room = match target {
            Target::Beside(spot) => layout.has_room([pane, spot.of]),
            Target::Swap(_) => true,
        };
        Some(if has_room { Ok((target, layout)) } else { Err(NoRoom) })
    }

    /// Where it is over the tabs. Its own, where that is in front, has nothing to do with it but to come after it, where a new tab does.
    fn slot(&self, pane: u32) -> Option<Slot> {
        match self.chrome.slot() {
            (_, Some(Slot::On(index)), ids) if ids.get(index) == Some(&self.tab().id) && self.tab().has(pane) => {
                Some(Slot::Between(index + 1))
            }
            (_, slot, _) => slot,
        }
    }

    /// Whether it's all that there is in its tab, so that a tab of its own is the one that it has.
    fn is_alone(&self, pane: u32) -> bool {
        self.tabs.iter().any(|tab| tab.has(pane) && tab.views().count() == 1)
    }

    /// The tab under the mouse where this pane may go, or where it is.
    fn tab_under(&self, pane: u32) -> Option<usize> {
        let (_, Some(Slot::On(index)), ids) = self.chrome.slot() else { return None };
        let is_it = |tab: &Tab| ids.get(index) == Some(&tab.id) && !is_barred(tab, pane);
        self.tabs.iter().position(is_it)
    }

    /// That tab if it isn't its own and has room, and where it would be there: at the right of all.
    fn tab_for(&self, pane: u32) -> Option<(usize, Spot)> {
        let index = self.tab_under(pane).filter(|index| !self.tabs[*index].has(pane))?;
        let spot =
            Spot { of: self.tabs[index].group().front(), whole: true, with: None, side: Side::Right, share: HALF };
        self.has_room_in(index, spot).then_some((index, spot))
    }

    /// Whether the window in front of that tab has room for one more there.
    fn has_room_in(&self, tab: usize, spot: Spot) -> bool {
        const NEW: u32 = 0; // no pane has this number
        let shape = self.tabs[tab].group().shape().with(NEW, spot);
        let layout = shape.map(|shape| Layout::new(&Given { is_split: true, front: spot.of, ..self.given(&shape) }));
        layout.is_some_and(|layout| layout.has_room([NEW, spot.of]))
    }

    /// Shows where a pane that goes with the mouse would land.
    pub(super) fn carry(&mut self, pane: u32, at: [f64; 2]) {
        self.point_out(None);
        let landing = match self.slot(pane) {
            Some(Slot::Between(index)) => Some(Landing::Between(index, !self.is_alone(pane))),
            Some(Slot::On(_)) => match self.tab_for(pane) {
                Some((tab, _)) => Some(Landing::Tab(self.tabs[tab].id)),
                None => self.tab_under(pane).filter(|tab| !self.tabs[*tab].has(pane)).map(|_| Landing::Nowhere),
            },
            None => self.target(pane, at).and_then(|found| {
                let Ok((target, after)) = found else { return Some(Landing::Nowhere) };
                Some(Landing::In(after.place(pane).block?, matches!(target, Target::Swap(_))))
            }),
        };
        let opens = self.tab_under(pane).filter(|tab| *tab != self.current).map(|tab| self.tabs[tab].id);
        let barred = self.tabs.iter().filter(|tab| is_barred(tab, pane)).map(|tab| tab.id).collect();
        self.chrome.show_landing(landing, barred, opens);
    }

    /// Shows the tab where the mouse has been for a while with a pane in its hand, to choose a place in there.
    pub fn open_under_carried(&mut self) {
        let opened = self.chrome.opened(Instant::now());
        if let Some(index) = self.tabs.iter().position(|tab| Some(tab.id) == opened) {
            self.show(index);
        }
    }

    /// What is under a pane that is carried may be something else now, or that one may have ended.
    pub(super) fn follow_carried(&mut self) {
        let Some(pane) = self.chrome.carried() else { return };
        if self.tabs.iter().any(|tab| tab.has(pane)) {
            self.carry(pane, self.chrome.at());
        } else {
            self.give_up();
        }
    }

    /// Ends what the mouse does with a pane or a line, and goes back to the tab where that began. False if it does none of
    /// that.
    pub(super) fn give_up(&mut self) -> bool {
        let carried = self.chrome.carried();
        if !self.chrome.give_up() {
            return false;
        }
        if let Some(pane) = carried {
            self.go_to(pane);
        }
        true
    }

    /// Puts it there. If that is no place for it, it stays where it was, and so does its user. What goes to another tab is
    /// for the app to do.
    pub(super) fn put_pane(&mut self, pane: u32, at: [f64; 2]) -> Option<Wish> {
        let wish = self.land(pane, at);
        if wish.is_none() {
            self.go_to(pane);
        }
        wish
    }

    fn land(&mut self, pane: u32, at: [f64; 2]) -> Option<Wish> {
        if let Some(slot) = self.slot(pane) {
            let (_, _, ids) = self.chrome.slot();
            return match slot {
                Slot::Between(index) if self.is_alone(pane) => {
                    let own = self.tabs.iter().position(|tab| tab.has(pane))?;
                    let left: Vec<_> = ids.iter().take(index).copied().filter(|id| *id != self.tabs[own].id).collect();
                    self.show(own);
                    self.move_after(&left);
                    None
                }
                Slot::Between(index) => {
                    Some(Wish::CarryOut(pane, index.checked_sub(1).and_then(|before| ids.get(before).copied())))
                }
                Slot::On(_) => self.tab_for(pane).map(|(_, spot)| Wish::CarryTo(pane, spot)),
            };
        }
        let moved = match self.target(pane, at)?.ok()?.0 {
            Target::Beside(spot) if !self.tab().has(pane) => return Some(Wish::CarryTo(pane, spot)),
            Target::Beside(spot) => self.list.join(pane, spot),
            Target::Swap(other) => self.list.exchange(pane, other),
        };
        if let Err(error) = moved {
            eprintln!("%{pane} stays where it is: {error}");
        }
        self.catch_up();
        None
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
    pub(super) fn send_under(&self, request: &Request) -> bool {
        let view = self.tab().group().views.iter().find(|view| view.pane.number == self.under);
        view.unwrap_or_else(|| self.view()).send(request)
    }
}

/// A shell would have almost nothing to show in there.
struct NoRoom;

/// Whether this pane can't go to that tab: its program doesn't change machines.
fn is_barred(tab: &Tab, pane: u32) -> bool {
    machine_of(tab.view().pane.number) != machine_of(pane)
}
