//! Somebody types `sofya` at the end of an ssh, and the tab goes on with that machine. The way there is taken from the
//! ssh in front, and the machine confirms that somebody asked. The window with the ssh is out of sight until its user
//! comes back: see `Tab::through`.
//!
//! What an ssh prints can't be trusted, and neither can what that machine answers. So the request counts only on a way
//! that a tab took before, or if the keys pressed here typed the command: see `is_wanted`. A machine that somebody
//! merely logs in to can't get a tab, a file or a visit from the app like that.

use std::{ffi::OsString, time::Instant};

use sofya_cli::{Beginning, Hop, Order};
use sofya_panes::{Pane, last, readable, ssh};
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Arrival, Outcome, Spot, TerminalWindow,
    machines::{Then, Wait},
};
use crate::{
    far::{Far, machine_of},
    missing::Missing,
    notice::{self, Notice},
    shells::Listed,
    system,
    tab::Tab,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asker {
    pub(super) from: u32,
    /// The tab where it was typed. Once it's closed, nobody waits.
    tab: Option<u64>,
    word: Word,
    /// Typed at the end of an ssh in that pane. Otherwise in a shell of another machine that the pane shows.
    by_ssh: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Word {
    /// The one-time word of the `sofya` that waits there.
    Token(String),
    /// The shell there found no `sofya`: see `offer.rs`.
    Nobody(Missing),
}

impl Asker {
    /// What the shell said, if it found no `sofya`.
    pub(super) const fn to_nobody(&self) -> Option<&Missing> {
        match &self.word {
            Word::Token(_) => None,
            Word::Nobody(missing) => Some(missing),
        }
    }
}

/// Only logged, since it may have been just some text on a screen. If somebody did type it, their `sofya` tells them
/// that nothing came.
pub(super) fn give_up(why: &str) {
    eprintln!("an ssh asked for its tab to go there, and it stays: {}", readable(why));
}

impl App {
    pub(super) fn come(
        &mut self,
        events: &ActiveEventLoop,
        from: u32,
        word: Word,
        ssh: Option<&[OsString]>,
    ) -> Outcome<()> {
        // One at a time, or a file with many of these words would start as many visits.
        if self.is_going(from) {
            return Ok(());
        }
        let hop = ssh.filter(|words| self.is_login(from, words)).and_then(Hop::of);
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

    /// Whether this ssh is one that somebody logged in by, and not a part of a job: see `sofya_panes::ssh`. The server
    /// of the pane says so by naming it, but that of an older build names any ssh. So its words are read here too, and
    /// on this machine the programs in front are looked at again.
    fn is_login(&self, from: u32, words: &[OsString]) -> bool {
        let front = || self.tabs().flat_map(Tab::views).find(|view| view.pane.number == from)?.front();
        let is_alone = || machine_of(from).is_some() || front().and_then(ssh::login_alone).is_some();
        ssh::logs_in(words) && is_alone()
    }

    /// Whether something is on its way for a `sofya` typed in this pane.
    fn is_going(&self, from: u32) -> bool {
        self.waiting.values().any(|wait| wait.then.asker().is_some_and(|asker| asker.from == from))
    }

    /// Says over the pane where it was typed why the tab stays, if it does. A box would cover every app until somebody
    /// clicks on it. A user who is elsewhere gets it as anything else that comes late.
    pub(super) fn tell_there(&mut self, asker: &Asker, done: Outcome<()>) {
        if !self.is_going(asker.from) {
            self.windows.iter_mut().for_each(|window| window.await_there(asker.from, None));
        }
        let Err(why) = done else { return };
        // The tab may show another session by now.
        let stays = self.tabs().any(|tab| tab.has(asker.from));
        let why = readable(&why.to_string());
        eprintln!("sofya: {why}");
        if self.is_given_up(asker) {
            return;
        }
        let said = if stays { format!("This tab stays where it is. {why}") } else { why.clone() };
        self.windows.iter_mut().for_each(|window| window.complain(asker.from, &said));
        if self.arrival_for(asker) == Arrival::Aside {
            let notice = notice::aside("What you asked for didn't come", &why); // they may be in any tab by now
            self.board.add(Notice { pane: asker.from, ..notice }, Instant::now());
        }
    }

    /// Whether the tab where it was typed was closed: its user changed their mind, and it must not open again.
    pub(super) fn is_given_up(&self, asker: &Asker) -> bool {
        asker.tab.is_some_and(|tab| self.tabs().all(|one| one.id != tab))
    }

    /// Whether the user asked for this: a tab went this way before, or they have just typed the command in this pane.
    /// Anything else is only text that a machine printed.
    fn is_wanted(&self, from: u32, way: &[Hop]) -> bool {
        let typed = || self.tabs().flat_map(Tab::views).any(|view| view.pane.number == from && view.was_asked());
        self.list.went(way) || typed()
    }

    /// On that machine, asks what the `sofya` there wants. If it names no window, the tab gets one that no other tab
    /// has, or a new one. On the machine where the tab was already, it's the last one that was used, even if another
    /// tab has it.
    pub(super) fn receive(&mut self, events: &ActiveEventLoop, machine: Option<u32>, asker: Asker) -> Outcome<()> {
        let Listed { panes, .. } = self.list.read()?;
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
            // An ssh to this same machine, whose shell didn't find `sofya`.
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

    /// Has the tab where it was typed show this pane, unless another tab has it already.
    pub(super) fn turn(&mut self, events: &ActiveEventLoop, pane: Option<u32>, asker: &Asker) -> Outcome<()> {
        let pane = pane.ok_or("nothing began there")?;
        let from = self.tabs().find(|tab| tab.has(asker.from));
        // The shells beside that ssh stay in sight.
        let new_tab = asker.by_ssh && from.is_some_and(|tab| tab.has_beside(asker.from));
        let (tab, arrival) = (from.map(|tab| tab.id), self.arrival_for(asker));
        self.bring(events, pane, Spot { from: Some(asker.from), new_tab }, arrival)?;
        let mut tabs = self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut);
        let turned = tabs.find(|one| Some(one.id) == tab && one.has(pane) && !one.has(asker.from));
        if let Some(turned) = turned.filter(|_| asker.by_ssh) {
            turned.come_through(asker.from);
            self.stale = true;
            self.list.cover(asker.from, true)?;
        }
        Ok(())
    }

    /// How the pane comes to whoever typed `sofya`. The `sofya` that waits there takes their keys, so typing doesn't
    /// mean that they went on with something else. If there's none, their keys go to the shell, and it does.
    pub(super) fn arrival_for(&self, asker: &Asker) -> Arrival {
        if asker.to_nobody().is_some() {
            return self.arrival_from(Some(asker.from));
        }
        let waits =
            self.used().is_some_and(|window| window.view().pane.number == asker.from && window.is_in_terminal());
        if waits && !system::is_asking() { Arrival::InFront } else { Arrival::Aside }
    }

    /// Uncovers every pane in front, however its user came back to it.
    pub(super) fn uncover(&mut self) {
        for view in self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut).flat_map(Tab::views_mut) {
            if view.pane.covered {
                // With no connection it stays so: its machine still refuses to have it beside others.
                match self.list.cover(view.pane.number, false) {
                    Ok(()) => view.pane.covered = false,
                    Err(error) => eprintln!("%{} shows here, and in no list: {error}", view.pane.number),
                }
            }
        }
    }

    pub(super) fn leave_ways(&mut self) {
        let over = |tab: &mut Tab| std::mem::take(&mut tab.over);
        let over: Vec<_> = self.windows.iter_mut().flat_map(TerminalWindow::tabs_mut).flat_map(over).collect();
        for pane in over {
            self.leftovers.end_way(&self.list, pane);
        }
    }
}
