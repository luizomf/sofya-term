//! What the app does with other machines: it goes to one, begins windows there, and does what was asked for once that
//! machine answers. Nothing here waits.

use std::{cmp::Reverse, io};

use sofya_cli::{Answer, Beginning, Hop, Order, can_bring};
use sofya_panes::SHELLS;
use winit::event_loop::ActiveEventLoop;

use super::{
    App, Area, Closed, Fate, Named, Outcome, SavedTab, SavedWindow, SpawnRequest, TerminalWindow, begin,
    come::{Asker, give_up},
    offer::may_offer,
};
use crate::{
    door::Caller,
    far::{self, Far, NoWay, Told, machine_of},
    quit::may_end,
    tab::{AppEvent, Tab},
    view::View,
};

/// What to do with the window that a machine has just begun, or where somebody was last.
pub(super) enum Then {
    /// To show it in the tab that has the pane `from`, or in a new one.
    Show { from: Option<u32> },
    /// In a window of the app, here.
    Open(Option<Area>),
    /// It went to sleep, and its user goes on to another.
    Leave(u32),
    /// To bring this back, now that it's known what's there.
    Reopen(Closed),
    /// The same, with the window in the place of one that ended.
    Replace { closed: Closed, ended: u32 },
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
}

/// Something that another machine is about to answer.
pub(super) struct Wait {
    /// None while nobody knows which one it is.
    pub(super) machine: Option<u32>,
    pub(super) then: Then,
    /// Whoever asked for it at the door.
    pub(super) caller: Option<Caller>,
}

impl App {
    /// Goes to a machine: to the last window where somebody was there, or to a new one.
    pub(super) fn visit(&mut self, way: Vec<Hop>, caller: Option<Caller>) -> Outcome<()> {
        let visit = self.list.visit_machine(way)?;
        self.waiting.insert(visit, Wait { machine: None, then: Then::Show { from: None }, caller });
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
        self.waiting.insert(id, Wait { machine: machine_of(like), then, caller: None });
        if let Some(window) = self.windows.iter_mut().find(|window| window.view().pane.number == like) {
            window.expect_window(id);
        }
        Ok(())
    }

    /// Whether what was closed has a tab of a machine that nobody follows now, so that nobody knows what became of it.
    /// Then it comes back once there's an answer, or with what was known if there's none.
    pub(super) fn has_to_wait(&mut self, closed: &Closed) -> bool {
        let is_away = |tab: &&SavedTab| self.list.known(tab.pane).is_some_and(|known| known.trouble.is_some());
        let Some(tab) = closed.window.tabs.iter().find(is_away) else { return false };
        let Some(visit) = self.list.way(tab.pane).and_then(|way| self.list.visit_machine(way).ok()) else {
            return false;
        };
        let then = Then::Reopen(closed.clone());
        self.waiting.insert(visit, Wait { machine: machine_of(tab.pane), then, caller: None });
        true
    }

    /// The same for one whose machine is still closing what the tab left: it's in the list until that's done, and a tab with it
    /// would go as soon as it came. The machine hears that it has a tab again, and ends it no more if it's not too late.
    pub(super) fn has_to_wait_for_its_end(&mut self, closed: &Closed) -> bool {
        let mut tabs = closed.window.tabs.iter();
        let Some((tab, id)) = tabs.find_map(|tab| Some(tab.pane).zip(self.list.closing(tab.pane))) else {
            return false;
        };
        let then = Then::Reopen(closed.clone());
        self.waiting.insert(id, Wait { machine: machine_of(tab), then, caller: None });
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
    pub(super) fn begin_there_again(&mut self, closed: Closed, ended: u32, folder: &str) -> Outcome<()> {
        let folder = (!folder.is_empty()).then(|| folder.into());
        let id = self.list.ask(ended, |_| Order::Begin(Beginning { folder, ..Beginning::default() }))?;
        let then = Then::Replace { closed, ended };
        self.waiting.insert(id, Wait { machine: machine_of(ended), then, caller: None });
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
                let wait = Wait { machine: machine_of(pane), then: Then::Leave(pane), caller: None };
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
                let followed = self.refresh(false);
                self.settle(events, followed);
            }
            Told::Arrived(visit, how) => {
                let Some(wait) = self.waiting.remove(&visit) else { return };
                let machine = how.as_ref().map_or(wait.machine, |machine| *machine);
                let comes_back = wait.then.closed().is_some();
                let done = match how {
                    Ok(machine) => self.arrive(events, machine, wait),
                    Err(_) if matches!(wait.then, Then::Reopen(_)) => self.go_on(events, None, wait),
                    Err(NoWay { bare: Some(bare), .. }) if may_offer(&wait) => {
                        self.offer(*bare, wait);
                        Ok(())
                    }
                    Err(NoWay { said, .. }) => match &wait.then {
                        // The shell said that already.
                        Then::Come(asker) if asker.to_nobody().is_some() && !can_bring() => Ok(()),
                        Then::Come(asker) if asker.to_nobody().is_some() => {
                            Err(format!("This tab stays where it is. {said}").into())
                        }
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
                self.settle(events, done);
                self.let_go(machine);
            }
            Told::Answered(Answer { id, pane, wrong }) => {
                let Some(wait) = self.waiting.remove(&id) else { return };
                let typed = self.windows.iter_mut().find_map(|window| window.end_wait(id));
                let machine = wait.machine;
                let comes_back = wait.then.closed().is_some();
                // A number as a list gives them, or it would be a window of another machine here.
                let pane = pane.filter(|pane| far::number(*pane) == *pane);
                let pane = machine.zip(pane).map(|(machine, pane)| Far::pane(machine, pane));
                let done = match wrong {
                    None => self.go_on(events, pane, wait),
                    Some(why) if matches!(wait.then, Then::Turn(..)) => {
                        give_up(&why);
                        Ok(())
                    }
                    // The way to it is gone, and it comes back with what was known.
                    Some(_) if matches!(wait.then, Then::Reopen(_)) => self.go_on(events, None, wait),
                    Some(wrong) => {
                        if let Then::Replace { closed, .. } = wait.then {
                            self.keep_missed(closed);
                        }
                        answer(wait.caller, Err(wrong.into()))
                    }
                };
                let mut windows = self.windows.iter_mut();
                if let Some(window) = windows.find(|window| Some(window.view().pane.number) == pane) {
                    window.take_typed(&typed.unwrap_or_default());
                }
                if comes_back {
                    self.open_if_nothing_comes(events);
                }
                self.settle(events, done);
                self.let_go(machine);
            }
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
    fn arrive(&mut self, events: &ActiveEventLoop, machine: Option<u32>, wait: Wait) -> Outcome<()> {
        if matches!(wait.then, Then::Reopen(_)) {
            return self.go_on(events, None, wait);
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
            return self.go_on(events, last, wait);
        }
        let Some(machine) = machine else {
            let begun = begin(self.list.here(), SpawnRequest::default(), Named::Automatically)?;
            return self.go_on(events, Some(begun.number), wait);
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
        let used = self.windows.iter().find(|window| Some(window.id()) == self.used);
        let front = used.or_else(|| self.windows.last()).map(TerminalWindow::view);
        let is_there = |view: &&View| machine_of(view.pane.number) == machine;
        let shown = || self.tabs().map(Tab::view).filter(is_there).max_by_key(|view| view.pane.visited);
        front.filter(is_there).or_else(shown).map(|view| view.pane.number)
    }

    /// Does what waited for this window.
    fn go_on(&mut self, events: &ActiveEventLoop, pane: Option<u32>, wait: Wait) -> Outcome<()> {
        let Wait { then, mut caller, .. } = wait;
        if caller.as_mut().is_some_and(|caller| !caller.waits()) {
            return Ok(());
        }
        let done = match (then, pane) {
            (Then::Leave(slept), _) => self.leave(events, slept),
            (Then::Reopen(closed), _) => self.reopen(events, closed).map(drop),
            (Then::Show { from }, Some(pane)) => self.show(events, pane, from),
            (Then::Open(area), Some(pane)) => self.open_there(events, pane, area),
            (Then::Turn(asker, last), pane) => return self.turn(events, pane.or(last), &asker),
            (Then::Come(_), _) => Ok(()),
            (Then::Replace { mut closed, ended }, Some(pane)) => {
                self.replace_closed(ended, pane);
                closed.window.tabs.iter_mut().filter(|tab| tab.pane == ended).for_each(|tab| tab.pane = pane);
                self.reopen(events, closed).map(drop)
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

    fn open_there(&mut self, events: &ActiveEventLoop, pane: u32, area: Option<Area>) -> Outcome<()> {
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
