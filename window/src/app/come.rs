//! The gesture: somebody typed `sofya` at the end of an ssh, and the tab goes on with that machine. The way there is the
//! one of the ssh that its server sees in front, and that machine says whether anybody asked for it: what was printed is only a word,
//! which any file may have. The window where the ssh runs is out of sight until its user comes back: see `Tab::through`.

use std::ffi::OsString;

use sofya_cli::{Hop, Order};
use sofya_panes::{Pane, last};
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Outcome, TerminalWindow,
    machines::{Then, Wait},
};
use crate::{
    far::{Far, machine_of},
    tab::Tab,
};

/// Where it was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asker {
    from: u32,
    token: String,
    /// Through an ssh that runs in it, or else in a shell of that machine that shows here.
    by_ssh: bool,
}

/// Nobody has to know: it was no more than a word on a screen. Who typed it waits there, and says what may be wrong.
pub(super) fn give_up(why: &str) {
    eprintln!("an ssh asked for its tab to go there, and it stays: {why}");
}

impl App {
    /// Goes to the machine of whoever typed it.
    pub(super) fn come(
        &mut self,
        events: &ActiveEventLoop,
        from: u32,
        token: String,
        ssh: Option<&[OsString]>,
    ) -> Outcome<()> {
        // One at a time, or a file with many of these would begin as many.
        let is_same =
            |wait: &Wait| matches!(&wait.then, Then::Come(asker) | Then::Turn(asker, _) if asker.from == from);
        if self.waiting.values().any(is_same) {
            return Ok(());
        }
        let hop = ssh.and_then(Hop::of);
        let asker = Asker { from, token, by_ssh: hop.is_some() };
        let Some(hop) = hop else { return self.receive(events, machine_of(from), asker) };
        let mut way = self.list.way(from).unwrap_or_default();
        way.push(hop);
        let visit = self.list.visit_machine(way)?;
        self.waiting.insert(visit, Wait { machine: None, then: Then::Come(asker), caller: None });
        Ok(())
    }

    /// There, asks what they want. It's somewhere that no tab has, or a new window: the tab is to be of that machine. In the
    /// one where it was already, it's the last one where they were, whatever tab it has.
    pub(super) fn receive(&mut self, events: &ActiveEventLoop, machine: Option<u32>, asker: Asker) -> Outcome<()> {
        let panes = self.list.read()?;
        let own = panes.iter().find(|pane| pane.number == asker.from).map(|pane| pane.session.as_str());
        let taken = self.taken(&panes);
        let is_same = machine == machine_of(asker.from);
        let is_free = |pane: &&Pane| {
            machine_of(pane.number) == machine
                && !pane.covered
                && Some(pane.session.as_str()) != own
                && (is_same || !taken.contains(&pane.session))
        };
        let there = || panes.iter().filter(is_free);
        let last = last(there()).or_else(|| there().next()).map(|pane| pane.number);
        let Some(there) = machine else {
            return match sofya_cli::receive(self.list.here(), &asker.token, last.is_none()) {
                Ok(pane) => self.turn(events, pane.or(last), &asker),
                Err(why) => {
                    give_up(&why.to_string());
                    Ok(())
                }
            };
        };
        let order = Order::Come { token: asker.token.clone(), begins: last.is_none() };
        let id = self.list.ask(Far::any_of(there), |_| order)?;
        self.waiting.insert(id, Wait { machine, then: Then::Turn(asker, last), caller: None });
        Ok(())
    }

    /// Has the tab where it was typed show this, unless another has it already.
    pub(super) fn turn(&mut self, events: &ActiveEventLoop, pane: Option<u32>, asker: &Asker) -> Outcome<()> {
        let pane = pane.ok_or("nothing began there")?;
        let tab = self.tabs().find(|tab| tab.has(asker.from)).map(|tab| tab.id);
        self.show(events, pane, Some(asker.from))?;
        let mut tabs = self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut);
        let turned = tabs.find(|one| Some(one.id) == tab && one.has(pane) && !one.has(asker.from));
        if let Some(turned) = turned.filter(|_| asker.by_ssh) {
            turned.come_through(asker.from);
            self.stale = true;
            self.list.cover(asker.from, true)?;
        }
        Ok(())
    }

    /// What shows is out of sight no more, however its user came back to it.
    pub(super) fn uncover(&mut self) {
        for view in self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut).flat_map(|tab| &mut tab.views) {
            if view.pane.covered {
                view.pane.covered = false;
                if let Err(error) = self.list.cover(view.pane.number, false) {
                    eprintln!("%{} shows here, and in no list: {error}", view.pane.number);
                }
            }
        }
    }

    /// Ends the windows that no tab goes through any more.
    pub(super) fn leave_ways(&mut self) {
        let over = |tab: &mut Tab| std::mem::take(&mut tab.over);
        let over: Vec<_> = self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut).flat_map(over).collect();
        for pane in over {
            self.leftovers.end_way(&self.list, pane);
        }
    }
}
