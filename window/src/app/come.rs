//! The gesture: somebody typed `sofya` at the end of an ssh, and the tab goes on with that machine. The way there is the
//! one of the ssh that its server sees in front, and that machine says whether anybody asked for it: what was printed is only a word,
//! which any file may have. The window where the ssh runs is out of sight until its user comes back: see `Tab::through`.
//!
//! The machine at the end of an ssh prints what it likes, and answers what it likes. So the word is taken from one where a tab
//! was before, by this way, or when the keys that were pressed here typed the command: see `is_wanted`. Whoever is at the other
//! end of an ssh that somebody only logged in by gets no tab, no file and no visit of the app that way.

use std::{ffi::OsString, time::Instant};

use sofya_cli::{Beginning, Hop, Order};
use sofya_panes::{Pane, last, readable};
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Arrival, Outcome, Spot, TerminalWindow,
    machines::{Then, Wait},
};
use crate::{
    far::{Far, machine_of},
    missing::Missing,
    notice::{self, Notice},
    system,
    tab::Tab,
};

/// Where it was typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asker {
    pub(super) from: u32,
    /// The tab that it was typed in, which nobody wants any more once it's closed.
    tab: Option<u64>,
    word: Word,
    /// Through an ssh that runs in it, or else in a shell of that machine that shows here.
    by_ssh: bool,
}

/// What was heard from there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Word {
    /// What the `sofya` that waits there calls itself.
    Token(String),
    /// Nothing of a `sofya`: the shell knows of none. See `offer.rs`.
    Nobody(Missing),
}

impl Asker {
    /// What the shell said, when there was no `sofya` to answer.
    pub(super) const fn to_nobody(&self) -> Option<&Missing> {
        match &self.word {
            Word::Token(_) => None,
            Word::Nobody(missing) => Some(missing),
        }
    }
}

/// Nobody has to know: it was no more than a word on a screen. Who typed it waits there, and says what may be wrong.
pub(super) fn give_up(why: &str) {
    eprintln!("an ssh asked for its tab to go there, and it stays: {}", readable(why));
}

impl App {
    /// Goes to the machine of whoever typed it.
    pub(super) fn come(
        &mut self,
        events: &ActiveEventLoop,
        from: u32,
        word: Word,
        ssh: Option<&[OsString]>,
    ) -> Outcome<()> {
        // One at a time, or a file with many of these would begin as many.
        if self.is_going(from) {
            return Ok(());
        }
        let hop = ssh.and_then(Hop::of);
        let tab = self.tabs().find(|tab| tab.has(from)).map(|tab| tab.id);
        let asker = Asker { from, tab, word, by_ssh: hop.is_some() };
        let Some(hop) = hop else { return self.receive(events, machine_of(from), asker) };
        let mut way = self.list.way(from).unwrap_or_default();
        way.push(hop);
        if !self.is_wanted(from, &way) {
            give_up("nobody typed sofya there, and no tab went that way before");
            return Ok(());
        }
        let visit = match asker.to_nobody() {
            None => self.list.visit_machine(way)?,
            Some(missing) => self.list.look_at(way, missing.prompt.clone())?,
        };
        self.waiting.insert(visit, Wait { machine: None, then: Then::Come(asker), caller: None, asked: None });
        Ok(())
    }

    /// Whether something is on its way for who typed it in this pane.
    fn is_going(&self, from: u32) -> bool {
        self.waiting.values().any(|wait| wait.then.asker().is_some_and(|asker| asker.from == from))
    }

    /// Says over the window where it was typed why its tab stays, if it does. A box would have nothing to do with that window: it would
    /// be over all others, of any app, for as long as nobody clicks on it. Who isn't there hears of it as of anything that comes late.
    pub(super) fn tell_there(&mut self, asker: &Asker, done: Outcome<()>) {
        if !self.is_going(asker.from) {
            self.windows.iter_mut().for_each(|window| window.await_there(asker.from, None));
        }
        let Err(why) = done else { return };
        // They may have gone to another session in it meanwhile.
        let stays = self.tabs().any(|tab| tab.has(asker.from));
        let why = readable(&why.to_string());
        eprintln!("sofya: {why}");
        if self.is_given_up(asker) {
            return;
        }
        let said = if stays { format!("This tab stays where it is. {why}") } else { why.clone() };
        self.windows.iter_mut().for_each(|window| window.complain(asker.from, &said));
        if self.arrival_for(asker) == Arrival::Aside {
            let notice = notice::aside("What you asked for didn't come", &why); // whoever reads it may be in any tab
            self.board.add(Notice { pane: asker.from, ..notice }, Instant::now());
        }
    }

    /// Whether who typed it closed the tab: they changed their mind, and what they asked for would open it again.
    pub(super) fn is_given_up(&self, asker: &Asker) -> bool {
        asker.tab.is_some_and(|tab| self.tabs().all(|one| one.id != tab))
    }

    /// Whether its user asked for the tab with the pane `from` to go this way: they went there before, or have just typed it in
    /// that pane. Without either it's only what a machine printed.
    fn is_wanted(&self, from: u32, way: &[Hop]) -> bool {
        let typed = || self.tabs().flat_map(|tab| &tab.views).any(|view| view.pane.number == from && view.was_asked());
        self.list.went(way) || typed()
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
                && !(pane.covered || pane.way)
                && Some(pane.session.as_str()) != own
                && (is_same || !taken.contains(&pane.session))
        };
        let there = || panes.iter().filter(is_free);
        let last = match machine {
            Some(machine) => self.list.last_of(machine, |pane| is_free(&pane)),
            None => last(there()).or_else(|| there().next()).map(|pane| pane.number),
        };
        let Some(there) = machine else {
            // An ssh to this machine, where the shell didn't find what runs here.
            let Word::Token(word) = &asker.word else { return Ok(()) };
            return match sofya_cli::receive(self.list.here(), word, last.is_none()) {
                Ok(pane) => self.turn(events, pane.or(last), &asker),
                Err(why) => {
                    give_up(&why.to_string());
                    Ok(())
                }
            };
        };
        let order = match (&asker.word, last) {
            (Word::Token(word), last) => Order::Come { token: word.clone(), begins: last.is_none() },
            (Word::Nobody(_), None) => Order::Begin(Beginning::default()),
            (Word::Nobody(_), last) => return self.turn(events, last, &asker),
        };
        let id = self.list.ask(Far::any_of(there), |_| order)?;
        self.waiting.insert(id, Wait { machine, then: Then::Turn(asker, last), caller: None, asked: None });
        Ok(())
    }

    /// Has the tab where it was typed show this, unless another has it already.
    pub(super) fn turn(&mut self, events: &ActiveEventLoop, pane: Option<u32>, asker: &Asker) -> Outcome<()> {
        let pane = pane.ok_or("nothing began there")?;
        let tab = self.tabs().find(|tab| tab.has(asker.from)).map(|tab| tab.id);
        let arrival = self.arrival_for(asker);
        self.bring(events, pane, Spot { from: Some(asker.from), new_tab: false }, arrival)?;
        let mut tabs = self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut);
        let turned = tabs.find(|one| Some(one.id) == tab && one.has(pane) && !one.has(asker.from));
        if let Some(turned) = turned.filter(|_| asker.by_ssh) {
            turned.come_through(asker.from);
            self.stale = true;
            self.list.cover(asker.from, true)?;
        }
        Ok(())
    }

    /// How it comes to who typed `sofya` there. One that waits takes what they type meanwhile, so they wait too for as long as they
    /// are there. With none it's the shell that gets it.
    pub(super) fn arrival_for(&self, asker: &Asker) -> Arrival {
        if asker.to_nobody().is_some() {
            return self.arrival_from(Some(asker.from));
        }
        let waits =
            self.used().is_some_and(|window| window.view().pane.number == asker.from && window.is_in_terminal());
        if waits && !system::is_asking() { Arrival::InFront } else { Arrival::Aside }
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
