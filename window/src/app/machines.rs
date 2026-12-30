//! What the app does with other machines: it goes to one, begins windows there, and does what was asked for once that
//! machine answers. Nothing here waits.

use std::{cmp::Reverse, io, time::Instant};

use sofya_cli::{Answer, Beginning, Hop, Order, can_bring};
use sofya_panes::SHELLS;
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Arrival, Asked, Closed, Fate, Named, Outcome, SavedTab, SavedWindow, SpawnRequest, Spot, TerminalWindow,
    WindowId, begin,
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

/// What to do with the window that a machine has just begun, or where somebody was last.
pub(super) enum Then {
    Show(Spot),
    /// In a window of the app, here, which was asked for in the tab with the pane `from`.
    Open {
        beside: Option<WindowId>,
        from: u32,
    },
    /// It went to sleep, and its user goes on to another.
    Leave(u32),
    /// To bring this back, now that it's known what's there.
    Reopen(Closed),
    /// The same, with the window in the place of one that ended.
    Replace {
        closed: Closed,
        ended: u32,
    },
    /// Somebody typed `sofya` there, in an ssh: see `come.rs`.
    Come(Asker),
    /// They did, and want this window, unless they said another.
    Turn(Asker, Option<u32>),
}

impl Then {
    /// What was closed and is to come back, if it's about that.
    const fn closed(&self) -> Option<&Closed> {
        match self {
            Self::Reopen(closed) | Self::Replace { closed, .. } => Some(closed),
            _ => None,
        }
    }

    /// Who typed `sofya` there, if it's about that.
    pub(super) const fn asker(&self) -> Option<&Asker> {
        match self {
            Self::Come(asker) | Self::Turn(asker, _) => Some(asker),
            _ => None,
        }
    }
}

/// Something that another machine is about to answer.
pub(super) struct Wait {
    /// None while nobody knows which one it is.
    pub(super) machine: Option<u32>,
    pub(super) then: Then,
    /// Whoever asked for it at the door.
    pub(super) caller: Option<Caller>,
    /// None if nobody waited for it even then, or if something else says whether they do.
    pub(super) asked: Option<Asked>,
}

impl App {
    /// Goes to a machine: to the last window where somebody was there, or to a new one.
    pub(super) fn visit(&mut self, way: Vec<Hop>, caller: Option<Caller>, asked: Option<Asked>) -> Outcome<()> {
        let visit = self.list.visit_machine(way)?;
        self.waiting.insert(visit, Wait { machine: None, then: Then::Show(Spot::default()), caller, asked });
        Ok(())
    }

    /// Begins a shell in the machine of this pane, `beside` it in its session or in another that nobody named.
    pub(super) fn begin_there(&mut self, like: u32, beside: bool, then: Then) -> Outcome<()> {
        self.begin_there_as(like, Beginning { beside, ..Beginning::default() }, then)
    }

    /// The same, for one that its user may have named.
    pub(super) fn begin_there_as(&mut self, like: u32, beginning: Beginning, then: Then) -> Outcome<()> {
        let begin = |like| Order::Begin(Beginning { like: Some(like), ..beginning });
        let id = self.list.ask(like, begin)?;
        self.waiting.insert(id, Wait { machine: machine_of(like), then, caller: None, asked: Some(self.asked()) });
        if let Some(window) = self.windows.iter_mut().find(|window| window.view().pane.number == like) {
            window.expect_window(id);
        }
        Ok(())
    }

    /// Whether what was closed has a tab of a machine that nobody follows now, so that nobody knows what became of it.
    /// Then it comes back once there's an answer, or with what was known if there's none.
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

    /// The same for one whose machine is still closing what the tab left: it's in the list until that's done, and a tab with it
    /// would go as soon as it came. The machine hears that it has a tab again, and ends it no more if it's not too late.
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

    /// What was closed and is about to come back. The last that was closed is at the end, as among those that aren't: it was
    /// the first to be asked for.
    pub(super) fn coming_back(&self) -> Vec<&Closed> {
        let coming = self.waiting.iter().filter_map(|(id, wait)| Some((id, wait.then.closed()?)));
        let mut coming: Vec<_> = coming.collect();
        coming.sort_unstable_by_key(|(id, _)| Reverse(**id));
        coming.into_iter().map(|(_, closed)| closed).collect()
    }

    /// Begins another shell for one that ended when its tab was closed, in its folder. The tab comes back with that one.
    pub(super) fn begin_there_again(&mut self, closed: Closed, ended: u32, folder: &str, asked: Asked) -> Outcome<()> {
        let folder = (!folder.is_empty()).then(|| folder.into());
        let id = self.list.ask(ended, |_| Order::Begin(Beginning { folder, ..Beginning::default() }))?;
        let then = Then::Replace { closed, ended };
        self.waiting.insert(id, Wait { machine: machine_of(ended), then, caller: None, asked: Some(asked) });
        Ok(())
    }

    /// Puts a window of another machine to sleep, or ends it, if its user doesn't mind.
    pub(super) fn end_there(&mut self, pane: u32, fate: Fate) -> Outcome<()> {
        let known = self.list.known(pane).unwrap_or_default();
        let front = known.status.and_then(|status| status.programs.into_iter().next());
        let busy = front.filter(|program| known.awake && !SHELLS.contains(&program.trim_start_matches('-')));
        let proxy = self.proxy.clone();
        let process = self.shell_there(pane);
        let later = move || drop(proxy.send_event(AppEvent::Sure { pane, process, fate }));
        if may_end(fate, busy.as_slice(), later) { self.end_there_now(pane, fate) } else { Ok(()) }
    }

    /// The process of the shell of a window of another machine, as far as that one has said.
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

    /// Where to show a window whose session has no tab, when its user picks it in the tab with the pane `from`: each
    /// machine has tabs of its own, and that's the last one where they were.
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
                        // The shell said that already.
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
                let Some(wait) = self.waiting.remove(&id) else { return };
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
                // A number as a list gives them, or it would be a window of another machine here.
                let pane = pane.filter(|pane| far::number(*pane) == *pane);
                let pane = machine.zip(pane).map(|(machine, pane)| Far::pane(machine, pane));
                let done = match wrong {
                    None => self.go_on(events, pane, wait, arrival),
                    Some(why) if asker.as_ref().is_some_and(|asker| asker.to_nobody().is_none()) => {
                        give_up(&why);
                        Ok(())
                    }
                    // The way to it is gone, and it comes back with what was known.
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

    /// Says what became of it, where they asked for it if that was in an ssh.
    fn tell_who_asked(&mut self, events: &ActiveEventLoop, asker: Option<&Asker>, done: Outcome<()>, arrival: Arrival) {
        let done = if let Some(asker) = asker {
            self.tell_there(asker, done);
            Ok(())
        } else {
            self.tell_late(done, arrival)
        };
        self.settle(events, done);
    }

    /// Leaves it at that, for who closed the tab that was to go there. A window that has `begun` there for it ends, as one whose
    /// tab was closed: nobody ever saw it.
    fn forget_arrival(&mut self, events: &ActiveEventLoop, machine: Option<u32>, begun: Option<u32>) {
        let begun = begun.filter(|pane| far::number(*pane) == *pane);
        let ended = machine
            .zip(begun)
            .map_or(Ok(()), |(machine, pane)| self.list.ask(Far::pane(machine, pane), Order::Close).map(drop));
        if let Err(error) = ended {
            eprintln!("what began there for a closed tab stays: {error}");
        }
        self.settle(events, Ok(())); // the app may have waited only for this
        self.let_go(machine);
    }

    /// How it comes, by when or where it was asked for.
    pub(super) fn arrival_of(&self, wait: &Wait) -> Arrival {
        match &wait.then {
            Then::Come(asker) | Then::Turn(asker, _) => self.arrival_for(asker),
            _ => wait.asked.map_or(Arrival::Aside, |asked| self.arrival_since(asked)),
        }
    }

    /// Gives a window that has just begun what was typed for it. A command that begins long after, with nobody there, may be one that
    /// they gave up on: it waits for their Enter.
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

    /// Nothing waits for this machine any more: it has a tab by now, or it never will.
    fn let_go(&mut self, machine: Option<u32>) {
        if let Some(machine) = machine.filter(|_| self.waiting.values().all(|wait| wait.machine != machine)) {
            self.list.expect(machine, false);
            self.stale = true;
        }
    }

    /// Shows a machine, which may be this one: nobody sees it by going around another.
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
            let begun = begin(self.list.here(), SpawnRequest::default(), Named::Automatically)?;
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

    /// The window of this machine that its user sees, or else the last that they saw in a tab.
    fn last_shown(&self, machine: Option<u32>) -> Option<u32> {
        let front = self.used().map(TerminalWindow::view);
        let is_there = |view: &&View| machine_of(view.pane.number) == machine;
        let shown = || self.tabs().map(Tab::view).filter(is_there).max_by_key(|view| view.pane.visited);
        front.filter(is_there).or_else(shown).map(|view| view.pane.number)
    }

    /// Does what waited for this window.
    fn go_on(&mut self, events: &ActiveEventLoop, pane: Option<u32>, wait: Wait, arrival: Arrival) -> Outcome<()> {
        let Wait { then, mut caller, asked, .. } = wait;
        let since = asked.unwrap_or_else(|| self.asked());
        if caller.as_mut().is_some_and(|caller| !caller.waits()) {
            return Ok(());
        }
        let done = match (then, pane) {
            (Then::Leave(_), _) if arrival == Arrival::Aside => Ok(()), // they went on there, or left already
            (Then::Leave(slept), _) => self.leave(events, slept),
            (Then::Reopen(closed), _) => self.reopen(events, closed, since).map(drop),
            (Then::Show(spot), Some(pane)) => self.bring(events, pane, spot, arrival),
            // It would open over the one where they type.
            (Then::Open { from, .. }, Some(pane)) if arrival == Arrival::Aside => {
                self.bring(events, pane, Spot { from: Some(from), new_tab: true }, arrival)
            }
            (Then::Open { beside, .. }, Some(pane)) => self.open_there(events, pane, beside),
            (Then::Turn(asker, last), pane) => return self.turn(events, pane.or(last), &asker),
            (Then::Come(_), _) => Ok(()),
            (Then::Replace { mut closed, ended }, Some(pane)) => {
                self.replace_closed(ended, pane);
                closed.window.tabs.iter_mut().filter(|tab| tab.pane == ended).for_each(|tab| tab.pane = pane);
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
        let panes = self.list.read()?;
        let found = panes.iter().find(|one| one.number == pane).ok_or("it ended already")?;
        let window = SavedWindow { area, tabs: vec![SavedTab::from(found)], ..SavedWindow::default() };
        self.open(events, window, &panes)
    }

    /// The machine of what shows in this window of the app, if it's another.
    pub(super) fn elsewhere(window: &TerminalWindow) -> Option<u32> {
        let pane = window.view().pane.number;
        machine_of(pane).map(|_| pane)
    }
}

/// Whoever asked at the door reads what went wrong there, and nobody else has to.
pub(super) fn answer(caller: Option<Caller>, done: Outcome<()>) -> Outcome<()> {
    let Some(caller) = caller else { return done };
    caller.answer(&done);
    Ok(())
}
