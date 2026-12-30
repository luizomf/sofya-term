//! What comes into a window with its user in another tab, or in the middle of a line: it has a mark, and what shows stays. When
//! that's so is in `../app/late.rs`.

use std::time::Instant;

use sofya_wire::Request;

use super::{TerminalWindow, teller};
use crate::tab::{AppEvent, Tab};

impl TerminalWindow {
    /// When its user last did something here.
    pub const fn acted(&self) -> Instant {
        self.acted
    }

    /// Whether what they type next is for nothing that they began here, be it a line or an accent that waits for its letter. What's
    /// typed in the panel stays there, whatever shows.
    pub fn is_at_rest(&self) -> bool {
        let is_for_another = || self.coming.takes(self.view().pane.number);
        let is_begun = || !self.composing.is_empty() || self.view().is_typed_in() || is_for_another();
        let is_done = || !self.is_in_bar() && !self.prefix.is_waiting() && !is_begun();
        self.panel.is_typing() || is_done()
    }

    /// Marks this pane, if it's here, and has it be the one that its tab shows once its user goes there.
    pub fn mark(&mut self, pane: u32) -> bool {
        let Some(index) = self.tabs.iter().position(|tab| tab.has(pane)) else { return false };
        let shown = self.view().pane.number;
        let tab = &mut self.tabs[index];
        let view = tab.views.iter().position(|view| view.pane.number == pane).unwrap_or(0);
        if index != self.current {
            tab.front = view;
        }
        tab.views[view].rang |= pane != shown;
        self.stale = true;
        self.name(true);
        true
    }

    /// Has the tab with the pane `from` show the session of another, as `turn` does. False if it's not here, or if it's the one
    /// that shows.
    pub fn turn_aside(&mut self, from: u32, other: Tab) -> bool {
        let index = self.tabs.iter().position(|tab| tab.has(from)).filter(|index| *index != self.current);
        let Some(index) = index else { return false };
        let pane = other.view().pane.number;
        self.tabs[index].turn_to(other);
        self.tabs[index].listen(&self.list, teller(&self.proxy));
        self.mark(pane)
    }

    /// Puts a tab at this place of the row.
    pub fn add_aside(&mut self, mut tab: Tab, place: usize) {
        let (place, pane) = (place.min(self.tabs.len()), tab.view().pane.number);
        tab.listen(&self.list, teller(&self.proxy));
        self.tabs.insert(place, tab);
        self.current += usize::from(place <= self.current);
        self.mark(pane);
    }

    /// Has this pane begin, which doesn't show, and gives it what was typed for it.
    pub fn give_aside(&mut self, pane: u32, typed: &[Request]) {
        let (list, tell, grid) = (self.list.clone(), teller(&self.proxy), self.layout.grid);
        let Some(view) = self.view_of(pane) else { return };
        view.wake(&list, move |id, news| tell(AppEvent::Link(id, news)));
        // Its shell begins with the size of its first window, and not before there's one.
        view.attach(grid);
        view.detach();
        for request in typed {
            view.note_typed(request);
            view.send(request);
        }
    }
}
