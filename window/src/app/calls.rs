//! How the app calls its user: it follows what runs in each window, with or without a tab, notes what they did, and
//! shows the notifications. `../calls.rs` decides when to call, and `../notice.rs` when the screen is free for it.

use std::{collections::HashMap, io::ErrorKind, iter, mem, time::Instant};

use sofya_panes::{Pane, is_spent};
use winit::window::WindowId;

use super::{App, TerminalWindow};
use crate::{
    Outcome,
    calls::{Calls, Hand, Heard, Moment, Sign, count_calls},
    far::{self, Does, machine_of},
    notice::{self, Notice, Room},
    system,
    tab::{AppEvent, one_line, place},
    view::View,
};

/// What a mark does where it doesn't show at once, or what the key did in the window in front.
const NOT_SEEN: &str = "is marked as not seen until you come back to it";
const SEEN: &str = "is no longer marked as not seen";
const LATER: &str = "is marked as not seen, and has its check once it's done";
const NEEDS: &str = "needs you, and its sign stays until you answer";

/// What another machine says of a window, as the rules hear it: how the window is comes last, after what it's about.
fn said((details, reports, doing, past, asked, since): Does) -> impl Iterator<Item = Heard> {
    let before = iter::once(Heard::Asked(asked)).chain(past.map(Heard::Past)).chain(doing.map(Heard::Doing));
    before.chain([Heard::Does(details, reports, since)])
}

/// Tells the rules what was typed for the programs, each key at its own time: it went to its server before this, and
/// an agent may have answered by now.
fn press_all(calls: &mut Calls, typed: Vec<(u32, Hand, Moment)>) {
    for (pane, hand, at) in typed {
        calls.press(pane, hand, at);
    }
}

impl App {
    /// Follows the program in each window that is awake, with or without a tab.
    ///
    /// # Errors
    /// When the system has no room to follow the rest.
    pub(super) fn follow_agents(&mut self, panes: &[Pane]) -> Outcome<()> {
        // A pane that can't be read now isn't in `panes`, and neither are those of a machine without a tab.
        self.calls.drop_marks(|number| match machine_of(number) {
            None => panes.iter().all(|pane| pane.number != number) && self.list.is_gone(number),
            Some(_) => !self.list.is_there(number),
        });
        for (pane, details) in self.list.details() {
            let was_there = || panes.iter().any(|one| one.number == pane && one.visited > 0);
            if details.is_some() {
                self.calls.meet(pane, was_there(), Instant::now());
            }
            let Some(does) = details else {
                self.hear_agent(pane, None);
                continue;
            };
            for heard in said(does) {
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
            // It fails when the app is leaving.
            let tell = move |heard| drop(proxy.send_event(AppEvent::Agent(number, heard)));
            match self.list.follow(number, tell) {
                Ok(true) => {
                    self.followed.insert(number);
                    self.calls.meet(number, visited > 0, Instant::now());
                }
                Ok(false) => {}
                Err(error) if is_spent(&error) => return Err(error.into()),
                Err(error) if error.kind() == ErrorKind::WouldBlock => {} // tried again the next time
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

    /// Marks this pane as not seen, or as seen. `name` is what the panel calls it. None if it's the one in front.
    pub(super) fn mark(&mut self, id: WindowId, pane: u32, name: Option<&str>) {
        self.look_after_agents(); // or if they have just come here, that would count as coming back
        let Some(window) = self.windows.iter_mut().find(|window| window.id() == id) else { return };
        let told = self.calls.told().remove(&pane).unwrap_or_default();
        let is_busy = matches!(told.sign, Some(Sign::Works | Sign::OtherWorks));
        let unseen = told.unseen(name.is_none());
        let words = match unseen {
            None => NEEDS,
            Some(true) => SEEN,
            Some(false) if is_busy => LATER,
            Some(false) => NOT_SEEN,
        };
        // In the panel its sign says the rest.
        if name.is_none() || is_busy || unseen.is_none() {
            window.remark(format!("{} {words}", name.unwrap_or("this window")));
        }
        if let Some(was_unseen) = unseen {
            self.calls.mark(pane, was_unseen);
        }
    }

    /// Collects from the windows what the user typed for the programs of which panes, and which panes were in front of
    /// them. Those of a walk that went on at once aren't among them.
    pub(super) fn note_hands(&mut self) {
        for index in 0..self.windows.len() {
            let mut left = self.windows[index].take_left();
            // A window that was only passed showed all its shells for that moment.
            left.retain(|shown| !shown.iter().any(|pane| self.passes(*pane)));
            let left: Vec<_> = left.into_iter().flatten().collect();
            self.calls.see(&left, Instant::now());
            for pane in left {
                self.board.see(pane, Instant::now());
            }
            press_all(&mut self.calls, self.windows[index].take_typed_for_programs());
        }
    }

    /// Decides which agents to call the user for, and marks them.
    pub(super) fn look_after_agents(&mut self) {
        self.note_hands();
        let now = Instant::now();
        let eyes = self.windows.iter().filter_map(TerminalWindow::eyes);
        // A window that is only passed shows all its shells for that moment.
        let eyes = eyes.filter(|(panes, _)| !panes.iter().any(|pane| self.passes(*pane)));
        let eyes = eyes.flat_map(|(panes, touched)| panes.into_iter().map(move |pane| (pane, touched)));
        let eyes: HashMap<_, _> = eyes.collect();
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
            // It fails when the app is leaving.
            system::answer(Room::now, move |room| drop(proxy.send_event(AppEvent::Looked(room))));
        }
        let mut told = self.calls.told();
        self.windows.iter_mut().for_each(|window| window.show_told(&told));
        told.retain(|pane, _| self.list.lists(*pane) && !self.damaged.contains_key(pane)); // as in `go_to_call`
        let count = count_calls(&told, &eyes);
        if mem::replace(&mut self.counted, count) != count {
            system::show_count(count);
        }
    }

    pub(super) fn show_notice(&mut self, room: Room) {
        for (notice, loud) in self.board.take(room, Instant::now()) {
            notice::show(&notice, loud);
            if notice.calls {
                self.windows.first().into_iter().for_each(TerminalWindow::jump);
            }
        }
    }

    /// The notification for an agent. Its window may have no tab, so the name comes from the list.
    fn call(&self, pane: u32, what: &str) -> Option<Notice> {
        let listed = self.list.read().unwrap_or_default();
        let (pane, windows) = (listed.pane(pane)?, listed.windows());
        let mut view = View::new(pane.clone());
        if let Some(status) = self.list.status(pane.number) {
            view.note(status);
        }
        let host = self.list.known(pane.number).map(|known| known.host);
        let place = if windows.is_plain(&pane.session) {
            place(&view.place(), None, host.as_deref())
        } else {
            place(&pane.session, Some((&far::spot(&windows, pane), &view.label())), host.as_deref())
        };
        let subtitle = view.own_title().unwrap_or_default().into();
        Some(Notice { pane: pane.number, title: place, subtitle, body: one_line(what), calls: true })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use sofya_wire::{Activity, Details, Doing};

    use std::collections::HashMap;

    use sofya_wire::Stop;

    use super::{press_all, said};
    use crate::{
        calls::{Calls, Hand, Heard, Moment, Since},
        tab::place,
    };

    /// An agent may answer between the key and the moment the app gets to note it, when the machine is busy. The
    /// answer began after the key, so it's the answer to it.
    #[test]
    fn an_enter_has_the_time_of_its_key_and_not_of_when_the_app_noted_it() {
        let (mut calls, heard) = (Calls::default(), Moment::now());
        let now = heard.steady;
        let details = |activity| Details { at_prompt: Some(false), activity };
        let since = |at, lasted| Some(Since { at, lasted: Duration::from_secs(lasted), heard });
        calls.hear(7, Heard::Does(details(Activity::Stopped(Stop::Idle)), Some(true), since(5, 9)), now);
        // The key was three seconds ago, and it was done two seconds ago.
        let ago = Duration::from_secs(3);
        let key = Moment { steady: now.checked_sub(ago).unwrap(), clock: heard.clock.checked_sub(ago).unwrap() };
        press_all(&mut calls, vec![(7, Hand::Enter, key)]);
        calls.hear(7, Heard::Does(details(Activity::Stopped(Stop::Done(String::new()))), Some(true), since(9, 2)), now);
        let called = calls.look(&HashMap::new(), now + Duration::from_secs(60));
        assert_eq!(called, [(7, "Done".into())]);
    }

    /// The rules tell two stops apart by this time, and know by it whether one is older than an Enter.
    #[test]
    fn how_a_window_of_another_machine_is_comes_last_and_with_since_when() {
        let details = Details { at_prompt: Some(false), activity: Activity::Working };
        let since = Since { at: 40, lasted: Duration::from_secs(5), heard: Moment::now() };
        let doing = Doing { words: "Tests".into(), since: 90 };
        let heard: Vec<_> =
            said((details.clone(), Some(true), Some(doing.clone()), None, vec![], Some(since))).collect();
        assert_eq!(heard, [Heard::Asked(vec![]), Heard::Doing(doing), Heard::Does(details, Some(true), Some(since))]);
    }

    #[test]
    fn a_call_from_another_machine_says_which_however_long_its_names() {
        assert_eq!(place("bash · home", None, Some("box")), "bash · home · box");
        assert_eq!(place("home\u{1f}1", Some(("2", "vim · my-mac")), Some("box")), "home:2 · box · vim · my-mac");
        assert_eq!(place("home", Some(("2", "vim")), None), "home:2 · vim");
        // A shell with others in its window, as `-t` takes it, and one that the list no longer has.
        assert_eq!(place("home\u{1f}1", Some(("2.1", "vim")), Some("box")), "home:2.1 · box · vim");
        assert_eq!(place("home", Some(("2.1", "vim")), None), "home:2.1 · vim");
        assert_eq!(place("home\u{1f}1", Some(("", "vim")), Some("box")), "home · box · vim");
        for window in [None, Some(("1", "vim")), Some(("1.12", "vim"))] {
            let called = place(&"a ".repeat(200), window, Some("box"));
            let long = window.map(|(number, _)| (number, "b ".repeat(200)));
            let called =
                [called, place("a", long.as_ref().map(|(number, name)| (*number, name.as_str())), Some("box"))];
            for called in called {
                let at = called.find(" · box").map(|at| called[..at].chars().count());
                assert!(at.is_some_and(|at| at < 60) && called.chars().count() < 120, "{called:?}");
            }
        }
    }
}
