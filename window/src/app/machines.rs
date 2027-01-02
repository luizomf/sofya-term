//! What the app does with other machines: it goes to one, begins windows there, and does what was asked for once that
//! machine answers. Nothing here blocks.

use std::{cmp::Reverse, io, time::Instant};

use sofya_cli::{Answer, Beginning, Hop, Order, can_bring};
use sofya_panes::SHELLS;
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Arrival, Asked, Closed, Fate, Named, Outcome, SavedTab, SavedWindow, SpawnRequest, Spot, TerminalWindow,
    WindowId,
    come::{Asker, give_up},
    offer::may_offer,
};
use crate::{
    coming::Ended,
    door::Caller,
    far::{self, Far, NoWay, Told, machine_of},
    notice::{self, Notice},
    quit::may_end,
    system,
    tab::{AppEvent, Tab},
    view::View,
};

/// What to do with the pane that a machine answers with: one that has just begun, or the last one used there.
pub(super) enum Then {
    Show(Spot),
    /// In a new tab of this window, after the one with this id.
    ShowAfter(WindowId, Option<u64>),
    /// Opens it in a window of its own, asked for in the tab with the pane `from`.
    Open {
        beside: Option<WindowId>,
        from: u32,
    },
    /// Shows what opened a file beside this pane. If it didn't, that pane says why.
    Look(u32),
    /// This pane went to sleep, and its user goes on to that one.
    Leave(u32),
    /// Brings back this, now that it's known what is still there.
    Reopen(Closed),
    /// The same, with the new pane in place of one that ended.
    Replace {
        closed: Closed,
        ended: u32,
    },
    /// Somebody typed `sofya` there, in an ssh: see `come.rs`.
    Come(Asker),
    /// The answer to that. It shows this pane, unless they named another.
    Turn(Asker, Option<u32>),
}

impl Then {
    /// What is to come back, if that's what it's about.
    const fn closed(&self) -> Option<&Closed> {
        match self {
            Self::Reopen(closed) | Self::Replace { closed, .. } => Some(closed),
            _ => None,
        }
    }

    /// Who typed `sofya`, if that's what it's about.
    pub(super) const fn asker(&self) -> Option<&Asker> {
        match self {
            Self::Come(asker) | Self::Turn(asker, _) => Some(asker),
            _ => None,
        }
    }
}

pub(super) struct Wait {
    /// None until it's known which machine it is.
    pub(super) machine: Option<u32>,
    pub(super) then: Then,
    /// The process that asked through the door, if any.
    pub(super) caller: Option<Caller>,
    /// When the user asked. None if they didn't wait for it, or if `then` tells whether they do.
    pub(super) asked: Option<Asked>,
}

impl App {
    /// Goes to a machine: to the last window that was used there, or to a new one.
    pub(super) fn visit(&mut self, way: Vec<Hop>, caller: Option<Caller>, asked: Option<Asked>) -> Outcome<()> {
        let visit = self.list.visit_machine(way)?;
        self.waiting.insert(visit, Wait { machine: None, then: Then::Show(Spot::default()), caller, asked });
        Ok(())
    }

    /// Begins a shell on the machine of this pane: `beside` it in its session, or in a new session without a name.
    pub(super) fn begin_there(&mut self, like: u32, beside: bool, then: Then) -> Outcome<()> {
        self.begin_there_as(like, Beginning { beside, ..Beginning::default() }, then)
    }

    /// The same, for a session that may have a name.
    pub(super) fn begin_there_as(&mut self, like: u32, beginning: Beginning, then: Then) -> Outcome<()> {
        self.ask_there(like, |like| Order::Begin(Beginning { like: Some(like), ..beginning }), then)
    }

    /// Asks the machine of this pane for a pane to go to. What its user types until then is for that one.
    pub(super) fn ask_there(&mut self, like: u32, order: impl FnOnce(u32) -> Order, then: Then) -> Outcome<()> {
        let id = self.ask_to_move(like, order, then)?;
        if let Some(window) = self.windows.iter_mut().find(|window| window.view().pane.number == like) {
            window.expect_window(id);
        }
        Ok(())
    }

    /// The same about a pane that there is already, so what its user types meanwhile goes to it as always.
    pub(super) fn ask_to_move(&mut self, pane: u32, order: impl FnOnce(u32) -> Order, then: Then) -> Outcome<u64> {
        let id = self.list.ask(pane, order)?;
        self.waiting.insert(id, Wait { machine: machine_of(pane), then, caller: None, asked: Some(self.asked()) });
        Ok(id)
    }

    /// Whether these tabs have to wait for a machine that isn't connected, since nobody knows what became of them. They
    /// come back when it answers. If it doesn't, they come back as they were last known.
    pub(super) fn has_to_wait(&mut self, closed: &Closed, asked: Asked) -> bool {
        let is_away = |tab: &&SavedTab| self.list.known(tab.pane).is_some_and(|known| known.trouble.is_some());
        let Some(tab) = closed.window.tabs.iter().find(is_away) else { return false };
        let Some(visit) = self.list.way(tab.pane).and_then(|way| self.list.visit_machine(way).ok()) else {
            return false;
        };
        let then = Then::Reopen(closed.clone());
        self.waiting.insert(visit, Wait { machine: machine_of(tab.pane), then, caller: None, asked: Some(asked) });
        true
    }

    /// Whether this has to wait for a machine that is still ending what the closed tab left. It would still be in the
    /// list, and the tab would go as soon as it came. The machine is told that the pane has a tab again, which may
    /// still save it.
    pub(super) fn has_to_wait_for_its_end(&mut self, closed: &Closed, asked: Asked) -> bool {
        let mut tabs = closed.window.tabs.iter();
        let Some((tab, id)) = tabs.find_map(|tab| Some(tab.pane).zip(self.list.closing(tab.pane))) else {
            return false;
        };
        let then = Then::Reopen(closed.clone());
        self.waiting.insert(id, Wait { machine: machine_of(tab), then, caller: None, asked: Some(asked) });
        self.stale = true;
        true
    }

    /// What was closed and is about to come back. The last one to be closed is at the end, as in `Saved`: it was asked
    /// for first.
    pub(super) fn coming_back(&self) -> Vec<&Closed> {
        let coming = self.waiting.iter().filter_map(|(id, wait)| Some((id, wait.then.closed()?)));
        let mut coming: Vec<_> = coming.collect();
        coming.sort_unstable_by_key(|(id, _)| Reverse(**id));
        coming.into_iter().map(|(_, closed)| closed).collect()
    }

    /// Begins another shell for one that ended with its tab, in the same folder. The tab comes back with that.
    pub(super) fn begin_there_again(&mut self, closed: Closed, ended: u32, folder: &str, asked: Asked) -> Outcome<()> {
        let folder = (!folder.is_empty()).then(|| folder.into());
        let id = self.list.ask(ended, |_| Order::Begin(Beginning { folder, ..Beginning::default() }))?;
        let then = Then::Replace { closed, ended };
        self.waiting.insert(id, Wait { machine: machine_of(ended), then, caller: None, asked: Some(asked) });
        Ok(())
    }

    /// Puts a window of another machine to sleep, or ends it, after a question if something runs there.
    pub(super) fn end_there(&mut self, pane: u32, fate: Fate) -> Outcome<()> {
        let busy = self.runs_there(pane);
        let proxy = self.proxy.clone();
        let process = self.shell_there(pane);
        let later = move || drop(proxy.send_event(AppEvent::Sure { pane, process, fate }));
        if may_end(fate, busy.as_slice(), later) { self.end_there_now(pane, fate) } else { Ok(()) }
    }

    /// What runs in a window of another machine besides its shell, as far as that machine has said.
    pub(super) fn runs_there(&self, pane: u32) -> Option<String> {
        let known = self.list.known(pane).unwrap_or_default();
        let front = known.status.and_then(|status| status.programs.into_iter().next());
        front.filter(|program| known.awake && !SHELLS.contains(&program.trim_start_matches('-')))
    }

    /// The process of the shell in a window of another machine, as far as that machine has said.
    pub(super) fn shell_there(&self, pane: u32) -> Option<u32> {
        self.list.known(pane).filter(|known| known.awake)?.status?.shell
    }

    pub(super) fn end_there_now(&mut self, pane: u32, fate: Fate) -> Outcome<()> {
        match fate {
            Fate::End => self.list.ask(pane, Order::End).map(drop),
            Fate::Sleep => {
                let id = self.list.ask(pane, Order::Sleep)?;
                let asked = Some(self.asked());
                let wait = Wait { machine: machine_of(pane), then: Then::Leave(pane), caller: None, asked };
                self.waiting.insert(id, wait);
                Ok(())
            }
        }
    }

    /// The tab for a pane whose session has none, when its user picks it in the tab with the pane `from`. Each machine
    /// keeps its own tabs, so it's the last one used for that machine.
    pub(super) fn tab_for(&self, pane: u32, from: u32) -> u32 {
        let machine = machine_of(pane);
        if machine_of(from) == machine {
            return from;
        }
        self.last_shown(machine).unwrap_or(from)
    }

    pub(super) fn hear_far(&mut self, events: &ActiveEventLoop, told: Told) {
        match told {
            Told::Listed => {
                self.refresh(false);
                self.settle(events, Ok(()));
            }
            Told::Arrived(visit, how) => {
                let Some(wait) = self.waiting.remove(&visit) else { return };
                let machine = how.as_ref().map_or(wait.machine, |machine| *machine);
                if wait.then.asker().is_some_and(|asker| self.is_given_up(asker)) {
                    return self.forget_arrival(events, machine, None);
                }
                let comes_back = wait.then.closed().is_some();
                let asker = wait.then.asker().cloned();
                let arrival = self.arrival_of(&wait);
                let done = match how {
                    Ok(machine) => self.arrive(events, machine, wait, arrival),
                    Err(_) if matches!(wait.then, Then::Reopen(_)) => self.go_on(events, None, wait, arrival),
                    Err(NoWay { bare: Some(bare), .. }) if may_offer(&wait) => {
                        self.offer(*bare, wait);
                        Ok(())
                    }
                    Err(NoWay { said, .. }) => match &wait.then {
                        // The shell there has said that already.
                        Then::Come(asker) if asker.to_nobody().is_some() && !can_bring() => Ok(()),
                        Then::Come(asker) if asker.to_nobody().is_some() => Err(said.into()),
                        Then::Come(_) => {
                            give_up(&said);
                            Ok(())
                        }
                        _ => answer(wait.caller, Err(said.into())),
                    },
                };
                if comes_back {
                    self.open_if_nothing_comes(events);
                }
                self.tell_who_asked(events, asker.as_ref(), done, arrival);
                self.let_go(machine);
            }
            Told::Answered(Answer { id, pane, wrong }) => {
                let Some(wait) = self.waiting.remove(&id) else {
                    if self.list.was_a_move(id) {
                        self.end_move(wrong);
                    }
                    return;
                };
                if let Then::Turn(asker, last) = &wait.then
                    && self.is_given_up(asker)
                {
                    let begun = pane.filter(|_| last.is_none() && asker.to_nobody().is_some());
                    return self.forget_arrival(events, wait.machine, begun);
                }
                let ended = self.windows.iter_mut().find_map(|window| Some((window.id(), window.end_wait(id)?)));
                let is_used = |window| self.used().is_some_and(|used| used.id() == window);
                let arrival = match &ended {
                    Some((window, ended)) if ended.is_awaited && is_used(*window) && !system::is_asking() => {
                        Arrival::InFront
                    }
                    Some(_) => Arrival::Aside,
                    None => self.arrival_of(&wait),
                };
                let machine = wait.machine;
                let comes_back = wait.then.closed().is_some();
                let asker = wait.then.asker().cloned();
                // Only a plain number of that machine, or it could name a window of another one here.
                let pane = pane.filter(|pane| far::number(*pane) == *pane);
                let pane = machine.zip(pane).map(|(machine, pane)| Far::pane(machine, pane));
                let done = match wrong {
                    None => self.go_on(events, pane, wait, arrival),
                    Some(why) if asker.as_ref().is_some_and(|asker| asker.to_nobody().is_none()) => {
                        give_up(&why);
                        Ok(())
                    }
                    Some(why) if let Then::Look(pane) = wait.then => {
                        self.complain(pane, &why);
                        Ok(())
                    }
                    // That machine can't be reached, so the tab comes back as it was last known.
                    Some(_) if matches!(wait.then, Then::Reopen(_)) => self.go_on(events, None, wait, arrival),
                    Some(wrong) => {
                        if let Then::Replace { closed, .. } = wait.then {
                            self.keep_missed(closed);
                        }
                        answer(wait.caller, Err(wrong.into()))
                    }
                };
                let done = match (pane, ended) {
                    (Some(pane), Some((_, ended))) => {
                        self.give_typed(pane, &ended, arrival);
                        done
                    }
                    (None, Some((_, ended))) if ended.has_typed() => {
                        done.map_err(|why| format!("{why}, and what you typed for the new window is gone").into())
                    }
                    _ => done,
                };
                if comes_back {
                    self.open_if_nothing_comes(events);
                }
                self.tell_who_asked(events, asker.as_ref(), done, arrival);
                self.let_go(machine);
            }
        }
    }

    /// Something that the user moved on another machine is there now, or has to go back to where that machine has it.
    fn end_move(&mut self, wrong: Option<String>) {
        let Some(why) = wrong else { return };
        self.refresh(false);
        if let Some(used) = self.used_index() {
            self.windows[used].remark(format!("it stays where it was: {why}"));
        }
    }

    /// Says how it went: over the pane, if it was asked for at the end of an ssh.
    fn tell_who_asked(&mut self, events: &ActiveEventLoop, asker: Option<&Asker>, done: Outcome<()>, arrival: Arrival) {
        let done = if let Some(asker) = asker {
            self.tell_there(asker, done);
            Ok(())
        } else {
            self.tell_late(done, arrival)
        };
        self.settle(events, done);
    }

    /// Drops it, since the tab that was to go there was closed. A pane that has `begun` there for it ends, since nobody
    /// ever saw it.
    fn forget_arrival(&mut self, events: &ActiveEventLoop, machine: Option<u32>, begun: Option<u32>) {
        let begun = begun.filter(|pane| far::number(*pane) == *pane);
        let ended = machine
            .zip(begun)
            .map_or(Ok(()), |(machine, pane)| self.list.ask(Far::pane(machine, pane), Order::Close).map(drop));
        if let Err(error) = ended {
            eprintln!("what began there for a closed tab stays: {error}");
        }
        self.settle(events, Ok(())); // this may have been all that the app waited for
        self.let_go(machine);
    }

    /// How to show it, by when or where it was asked for.
    pub(super) fn arrival_of(&self, wait: &Wait) -> Arrival {
        match &wait.then {
            Then::Come(asker) | Then::Turn(asker, _) => self.arrival_for(asker),
            _ => wait.asked.map_or(Arrival::Aside, |asked| self.arrival_since(asked)),
        }
    }

    /// Gives a new window what was typed while it was on its way. If it comes long after, its user may have given up on
    /// that command, so its last Enter is left to them.
    fn give_typed(&mut self, pane: u32, ended: &Ended, arrival: Arrival) {
        let is_aside = arrival == Arrival::Aside;
        let is_there = !is_aside && self.windows.iter().any(TerminalWindow::is_focused);
        let typed = if is_there { &ended.typed } else { ended.typed_for_nobody() };
        for window in self.windows.iter_mut().filter(|window| !window.is_empty()) {
            if is_aside {
                window.give_aside(pane, typed);
            } else if window.view().pane.number == pane {
                window.take_typed(ended.order, typed);
            }
        }
        if typed.len() < ended.typed.len() {
            let why = "what you typed for it is there up to its first Enter, and ran nothing: go there and press it";
            self.board.add(Notice { pane, ..notice::aside("A window came late", why) }, Instant::now());
        }
    }

    /// Lets the connection to this machine go, if nothing else waits for it.
    pub(super) fn let_go(&mut self, machine: Option<u32>) {
        if let Some(machine) = machine.filter(|_| self.waiting.values().all(|wait| wait.machine != machine)) {
            self.list.expect(machine, false);
            self.stale = true;
        }
    }

    /// Shows the machine that answered. If it's this one, its own windows are shown, without the way around through
    /// another.
    fn arrive(&mut self, events: &ActiveEventLoop, machine: Option<u32>, wait: Wait, arrival: Arrival) -> Outcome<()> {
        if matches!(wait.then, Then::Reopen(_)) {
            return self.go_on(events, None, wait, arrival);
        }
        let wait = Wait { machine, ..wait };
        if let Then::Come(asker) = wait.then {
            return self.receive(events, machine, asker);
        }
        let last = self.last_shown(machine).map_or_else(
            || match machine {
                Some(machine) => Ok(self.list.last_of(machine, |_| true)),
                None => Ok::<_, io::Error>(sofya_panes::last(&self.list.read_here()?).map(|pane| pane.number)),
            },
            |shown| Ok(Some(shown)),
        )?;
        if last.is_some() {
            return self.go_on(events, last, wait, arrival);
        }
        let Some(machine) = machine else {
            let begun = self.list.begin(SpawnRequest::default(), Named::Automatically)?;
            return self.go_on(events, Some(begun.number), wait, arrival);
        };
        match self.list.ask(Far::any_of(machine), |_| Order::Begin(Beginning::default())) {
            Ok(id) => {
                self.waiting.insert(id, wait);
                Ok(())
            }
            Err(error) => answer(wait.caller, Err(error)),
        }
    }

    /// The pane of this machine that is in front, or the last one that was seen in a tab.
    fn last_shown(&self, machine: Option<u32>) -> Option<u32> {
        let front = self.used().map(TerminalWindow::view);
        let is_there = |view: &&View| machine_of(view.pane.number) == machine;
        let shown = || self.tabs().map(Tab::view).filter(is_there).max_by_key(|view| view.pane.visited);
        front.filter(is_there).or_else(shown).map(|view| view.pane.number)
    }

    fn go_on(&mut self, events: &ActiveEventLoop, pane: Option<u32>, wait: Wait, arrival: Arrival) -> Outcome<()> {
        let Wait { then, mut caller, asked, .. } = wait;
        let since = asked.unwrap_or_else(|| self.asked());
        if caller.as_mut().is_some_and(|caller| !caller.waits()) {
            return Ok(());
        }
        let done = match (then, pane) {
            (Then::Leave(_), _) if arrival == Arrival::Aside => Ok(()), // the user went on with something else, or has left already
            (Then::Leave(slept), _) => self.leave(events, slept),
            (Then::Reopen(closed), _) => self.reopen(events, closed, since).map(drop),
            (Then::Show(spot), Some(pane)) => self.bring(events, pane, spot, arrival),
            (Then::Look(from), Some(pane)) => {
                self.bring(events, pane, Spot { from: Some(from), new_tab: false }, arrival)
            }
            (Then::ShowAfter(..), Some(pane)) if arrival == Arrival::Aside => {
                self.bring(events, pane, Spot { from: None, new_tab: true }, arrival)
            }
            (Then::ShowAfter(window, after), Some(pane)) => self.show_after(events, window, pane, after),
            // A new window would open over the one where they type.
            (Then::Open { from, .. }, Some(pane)) if arrival == Arrival::Aside => {
                self.bring(events, pane, Spot { from: Some(from), new_tab: true }, arrival)
            }
            (Then::Open { beside, .. }, Some(pane)) => self.open_there(events, pane, beside),
            (Then::Turn(asker, last), pane) => return self.turn(events, pane.or(last), &asker),
            (Then::Come(_), _) => Ok(()),
            (Then::Replace { mut closed, ended }, Some(pane)) => {
                self.replace_closed(ended, pane);
                closed.window.tabs.iter_mut().filter(|tab| tab.pane == ended).for_each(|tab| tab.pane = pane);
                if self.regrow_there(&mut closed, pane, ended, since) {
                    return Ok(());
                }
                self.reopen(events, closed, since).map(drop)
            }
            (then, None) => {
                if let Then::Replace { closed, .. } = then {
                    self.keep_missed(closed);
                }
                Err("nothing began there".into())
            }
        };
        answer(caller, done)
    }

    fn open_there(&mut self, events: &ActiveEventLoop, pane: u32, beside: Option<WindowId>) -> Outcome<()> {
        let area = self.area_beside(beside);
        let listed = self.list.read()?;
        let found = listed.pane(pane).ok_or("it ended already")?;
        let window = SavedWindow { area, tabs: vec![SavedTab::from(found)], ..SavedWindow::default() };
        self.open(events, window, &listed.windows())
    }

    /// The machine of the pane in front, if it's another one.
    pub(super) fn elsewhere(window: &TerminalWindow) -> Option<u32> {
        let pane = window.view().pane.number;
        machine_of(pane).map(|_| pane)
    }
}

/// If somebody asked through the door, the error goes there and nowhere else.
pub(super) fn answer(caller: Option<Caller>, done: Outcome<()>) -> Outcome<()> {
    let Some(caller) = caller else { return done };
    caller.answer(&done);
    Ok(())
}
