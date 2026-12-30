//! What comes late: a window that another machine began, or one that a command wants to show. Its user may be doing something
//! else by then, and the end of a line would run where they never looked. So it comes to the front only for who still waits for
//! it. For anybody else it takes its place among the tabs, with a mark, and the keyboard stays where it is. While a question of the
//! app is open that has the keyboard, whatever they wait for: behind it an Enter would be for a shell.

use std::time::Instant;

use winit::event_loop::ActiveEventLoop;

use super::{App, Outcome, SavedTab, Tab, TerminalWindow};
use crate::{notice, system};

/// How a window comes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Arrival {
    /// To the front, with the app.
    Raised,
    /// To the front, of its window alone for whoever is in another app by now: they stay there.
    InFront,
    Aside,
}

/// Where a window was asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Spot {
    /// The pane, if anybody knows.
    pub(super) from: Option<u32>,
    /// It's for a tab of its own, and not for the one that has that pane.
    pub(super) new_tab: bool,
}

/// When its user asked for something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    when: Instant,
    /// This app had the keyboard.
    here: bool,
}

impl App {
    /// The window of the app that had the keyboard last.
    pub(super) fn used(&self) -> Option<&TerminalWindow> {
        self.used_index().map(|index| &self.windows[index])
    }

    pub(super) fn used_index(&self) -> Option<usize> {
        let used = self.windows.iter().position(|window| Some(window.id()) == self.used);
        used.or_else(|| self.windows.len().checked_sub(1))
    }

    /// Its user asks for something now.
    pub(super) fn asked(&self) -> Asked {
        Asked { when: Instant::now(), here: self.windows.iter().any(TerminalWindow::is_focused) }
    }

    /// How comes what they asked for then: aside, once they typed or clicked anywhere, or went to another app.
    pub(super) fn arrival_since(&self, Asked { when, here }: Asked) -> Arrival {
        let went_on = self.windows.iter().any(|window| window.acted() > when);
        let left = here && !self.windows.iter().any(TerminalWindow::is_focused);
        if went_on || left || system::is_asking() { Arrival::Aside } else { Arrival::Raised }
    }

    /// The same for what a command asks for, from the pane `from` if it says so. Nobody knows when its user ran it: a script may
    /// ask long after. So it comes to the front if that's where they are, and they aren't in the middle of a line.
    pub(super) fn arrival_from(&self, from: Option<u32>) -> Arrival {
        let from = from.filter(|from| self.tabs().any(|tab| tab.has(*from)));
        let Some(window) = self.used() else { return Arrival::Raised };
        match from {
            _ if system::is_asking() => Arrival::Aside,
            // From another app, where they typed it.
            None if !window.is_focused() => Arrival::Raised,
            _ if !window.is_at_rest() => Arrival::Aside,
            // What an editor runs by itself says where.
            None if window.view().is_whole() => Arrival::Aside,
            None => Arrival::Raised,
            Some(from) if window.view().pane.number == from => Arrival::InFront,
            Some(_) => Arrival::Aside,
        }
    }

    /// Shows a pane to whoever asked for it.
    pub(super) fn bring(
        &mut self,
        events: &ActiveEventLoop,
        pane: u32,
        Spot { from, new_tab }: Spot,
        arrival: Arrival,
    ) -> Outcome<()> {
        let turned = from.filter(|_| !new_tab);
        match arrival {
            Arrival::Aside if !self.windows.is_empty() => self.put_aside(pane, Spot { from, new_tab }),
            // Another window of the app may be the one that shows it.
            Arrival::InFront if !self.windows.iter().any(TerminalWindow::is_focused) => {
                self.show_here(events, pane, turned).map(drop)
            }
            _ => self.show(events, pane, turned),
        }
    }

    /// In the tab that has it. If there's none, in the one where it was asked for, as long as nobody sees that one, or in a new
    /// one beside it.
    fn put_aside(&mut self, pane: u32, Spot { from, new_tab }: Spot) -> Outcome<()> {
        let panes = self.list.read()?;
        let found = panes.iter().find(|one| one.number == pane).ok_or_else(|| format!("there's no window %{pane}"))?;
        self.follow_list(&panes, true);
        self.drop_empty();
        self.forget_closed(found);
        if self.windows.iter_mut().any(|window| window.mark(pane)) {
            return Ok(());
        }
        let new = || Tab::new(&SavedTab::from(found), &panes);
        let turn = |window: &mut TerminalWindow| {
            from.filter(|_| !new_tab).zip(new()).is_some_and(|(from, tab)| window.turn_aside(from, tab))
        };
        if self.windows.iter_mut().any(turn) {
            return Ok(());
        }
        let beside = |window: &TerminalWindow| window.tabs().position(|tab| from.is_some_and(|from| tab.has(from)));
        let found = self.windows.iter().enumerate().find_map(|(index, window)| Some((index, beside(window)? + 1)));
        let place = found.or_else(|| self.used_index().map(|index| (index, self.windows[index].next())));
        if let Some(((index, place), tab)) = place.zip(new()) {
            self.windows[index].add_aside(tab, place);
        }
        Ok(())
    }

    /// Says what became of something that never came. A box would take the keyboard from whoever does something else by now.
    pub(super) fn tell_late(&mut self, done: Outcome<()>, arrival: Arrival) -> Outcome<()> {
        let Err(why) = done else { return Ok(()) };
        if arrival != Arrival::Aside || self.windows.is_empty() {
            return Err(why);
        }
        eprintln!("sofya: {why}");
        self.board.add(notice::aside("What you asked for didn't come", &why.to_string()), Instant::now());
        Ok(())
    }
}
