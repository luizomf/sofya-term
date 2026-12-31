//! What to do with a window that comes late, from another machine or because a command asked for it. Its user may be
//! typing elsewhere by then, and the rest of their line would run in a shell that they never looked at. So it comes to
//! the front only for somebody who still waits for it. Otherwise it gets a tab with a mark, and the keyboard stays
//! where it is. The same goes while a question of the app is open: a window that came behind it would get the next
//! Enter.

use std::time::Instant;

use winit::event_loop::ActiveEventLoop;

use super::{App, Outcome, SavedTab, Tab, TerminalWindow};
use crate::{notice, system};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Arrival {
    /// To the front, with the app.
    Raised,
    /// To the front inside of the app. If its user is in another app by now, they stay there.
    InFront,
    Aside,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Spot {
    /// The pane where somebody asked, if that's known.
    pub(super) from: Option<u32>,
    /// It gets a tab of its own, instead of the one with `from`.
    pub(super) new_tab: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Asked {
    when: Instant,
    /// The app had the keyboard.
    here: bool,
}

impl App {
    pub(super) fn used(&self) -> Option<&TerminalWindow> {
        self.used_index().map(|index| &self.windows[index])
    }

    pub(super) fn used_index(&self) -> Option<usize> {
        let used = self.windows.iter().position(|window| Some(window.id()) == self.used);
        used.or_else(|| self.windows.len().checked_sub(1))
    }

    pub(super) fn asked(&self) -> Asked {
        Asked { when: Instant::now(), here: self.windows.iter().any(TerminalWindow::is_focused) }
    }

    /// How to show what was asked for then: aside, if its user has typed or clicked anywhere since, or went to another
    /// app.
    pub(super) fn arrival_since(&self, Asked { when, here }: Asked) -> Arrival {
        let went_on = self.windows.iter().any(|window| window.acted() > when);
        let left = here && !self.windows.iter().any(TerminalWindow::is_focused);
        if went_on || left || system::is_asking() { Arrival::Aside } else { Arrival::Raised }
    }

    /// How to show what a command asks for, from the pane `from` if that's known. A script may ask long after it was
    /// started. So it comes to the front only if its user is in that pane, and not in the middle of a line.
    pub(super) fn arrival_from(&self, from: Option<u32>) -> Arrival {
        let from = from.filter(|from| self.tabs().any(|tab| tab.has(*from)));
        let Some(window) = self.used() else { return Arrival::Raised };
        match from {
            _ if system::is_asking() => Arrival::Aside,
            // It was typed in another app, so its user is there.
            None if !window.is_focused() => Arrival::Raised,
            _ if !window.is_at_rest() => Arrival::Aside,
            // A full-screen program such as an editor would have said in which pane it runs.
            None if window.view().is_whole() => Arrival::Aside,
            None => Arrival::Raised,
            Some(from) if window.view().pane.number == from => Arrival::InFront,
            Some(_) => Arrival::Aside,
        }
    }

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
            // A window of the app has the keyboard: the pane may be in another one, which `show` brings to the front.
            Arrival::InFront if !self.windows.iter().any(TerminalWindow::is_focused) => {
                self.show_here(events, pane, turned).map(drop)
            }
            _ => self.show(events, pane, turned),
        }
    }

    /// Puts it in the tab that has it. If there's none, in the tab where it was asked for, unless that one is in front,
    /// or in a new one beside it.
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

    /// Says why something never came. If its user went on, it's a notification: a box would take the keyboard from
    /// them.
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
