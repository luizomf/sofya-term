//! What the app does to call its user: it follows what runs in each window, with a tab or without one, takes what they did
//! in its windows, and shows what there is to say. When to call is in `../calls.rs`, and when the screen is free for it in
//! `../notice.rs`.

use std::{collections::HashMap, io::ErrorKind, time::Instant};

use sofya_panes::{Pane, index, is_plain, is_spent};

use super::{App, TerminalWindow};
use crate::{
    Outcome,
    calls::Heard,
    far::{self, machine_of},
    notice::{self, Notice, Room},
    system,
    tab::{AppEvent, one_line},
    view::View,
};

impl App {
    /// Hears what the program in each window that is awake does, with a tab or without one.
    ///
    /// # Errors
    /// When there's nothing left to follow the rest with.
    pub(super) fn follow_agents(&mut self, panes: &[Pane]) -> Outcome<()> {
        for (pane, details) in self.list.details() {
            let was_there = || panes.iter().any(|one| one.number == pane && one.visited > 0);
            if details.is_some() {
                self.calls.meet(pane, was_there(), Instant::now());
            }
            let Some((details, reports, doing, past)) = details else {
                self.hear_agent(pane, None);
                continue;
            };
            let before = past.map(Heard::Past).into_iter().chain(doing.map(Heard::Doing));
            for heard in before.chain([Heard::Does(details, reports)]) {
                self.hear_agent(pane, Some(heard));
            }
        }
        for (pane, word) in self.list.take_words() {
            self.hear_agent(pane, Some(Heard::Word(word)));
        }
        for &Pane { number, visited, .. } in panes.iter().filter(|pane| machine_of(pane.number).is_none()) {
            if self.followed.contains(&number) {
                continue;
            }
            let proxy = self.proxy.clone();
            // It fails when the app is leaving, and nobody is left to call.
            let tell = move |heard| drop(proxy.send_event(AppEvent::Agent(number, heard)));
            match self.list.follow(number, tell) {
                Ok(true) => {
                    self.followed.insert(number);
                    self.calls.meet(number, visited > 0, Instant::now());
                }
                Ok(false) => {}
                Err(error) if is_spent(&error) => return Err(error.into()),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {} // the next time, if it answers by then
                Err(error) => eprintln!("nobody will be called for %{number}: {error}"),
            }
        }
        Ok(())
    }

    pub(super) fn hear_agent(&mut self, pane: u32, heard: Option<Heard>) {
        match heard {
            Some(heard) => self.calls.hear(pane, heard, Instant::now()),
            None => self.calls.forget(pane),
        }
    }

    /// Takes what its user did in the windows: what they gave to an agent, and what they had in front of them.
    pub(super) fn note_hands(&mut self) {
        for window in &mut self.windows {
            for pane in window.take_left() {
                self.calls.see(pane, Instant::now());
                self.board.see(pane, Instant::now());
            }
            for pane in window.take_given() {
                self.calls.give(pane, Instant::now());
            }
        }
    }

    /// Calls its user for the agents that ended or need them, where nobody looks, and marks those.
    pub(super) fn look_after_agents(&mut self) {
        self.note_hands();
        let now = Instant::now();
        let eyes: HashMap<_, _> = self.windows.iter().filter_map(TerminalWindow::eyes).collect();
        for (pane, touched) in &eyes {
            self.board.see(*pane, *touched);
        }
        let said: Vec<_> = self.windows.iter_mut().flat_map(TerminalWindow::take_notices).collect();
        let calls = self.calls.look(&eyes, now);
        let calls: Vec<_> = calls.into_iter().filter_map(|(pane, what)| self.call(pane, &what)).collect();
        for notice in said.into_iter().chain(calls) {
            self.board.add(notice, now);
        }
        if self.board.sends(now) {
            let proxy = self.proxy.clone();
            // It fails when the app is leaving, and then nothing shows any more.
            system::answer(Room::now, move |room| drop(proxy.send_event(AppEvent::Looked(room))));
        }
        let told = self.calls.told();
        self.windows.iter_mut().for_each(|window| window.show_told(&told));
    }

    /// Shows what there is to show, if the screen is its user's alone.
    pub(super) fn show_notice(&mut self, room: Room) {
        for (notice, loud) in self.board.take(room, Instant::now()) {
            notice::show(&notice, loud);
            if notice.calls {
                self.windows.first().into_iter().for_each(TerminalWindow::jump);
            }
        }
    }

    /// What to tell its user of an agent there. The window may have no tab, and then nothing here knows what it's called.
    fn call(&self, pane: u32, what: &str) -> Option<Notice> {
        let panes = self.list.read().unwrap_or_default();
        let pane = panes.iter().find(|one| one.number == pane)?;
        let mut view = View::new(pane.clone());
        if let Some(status) = self.list.status(pane.number) {
            view.note(status);
        }
        let host = self.list.known(pane.number).map(|known| known.host);
        let place = if is_plain(&panes, &pane.session) {
            view.place() + &host.map_or_default(|host| format!(" · {host}"))
        } else {
            format!("{} · {}", far::address(&pane.session, index(&panes, pane), host.as_deref()), view.label())
        };
        let subtitle = view.own_title().unwrap_or_default().into();
        Some(Notice { pane: pane.number, title: place, subtitle, body: one_line(what), calls: true })
    }
}
