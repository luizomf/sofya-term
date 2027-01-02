//! Ends what a closed tab leaves behind: a session with no name, if its shell only waits at the prompt. `List::close`
//! decides that, on the machine that has it. It takes a moment, so it runs on a thread.

use std::{
    collections::{HashMap, HashSet},
    mem,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
};

use sofya_panes::{Closing, Closings, List, Pane};

use crate::{
    far::machine_of,
    group::Group,
    saved::Saved,
    shells::{Shells, SplitOff},
    tab::Tab,
};

#[derive(Default)]
struct Had {
    /// Those of the session that it shows. The ones with the keyboard in their windows come first.
    shown: Vec<u32>,
    behind: HashSet<u32>,
    /// All that it ever had, including the above. A tab that changes sessions still has the first one.
    ever: HashSet<u32>,
}

/// A thread that ends a pane, if it may.
struct Ending {
    pane: u32,
    /// Tells it to give up soon.
    stops: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// A pane that is being closed out of a split window. Until this is dropped it shows nowhere.
pub struct Leaving {
    pane: u32,
    hidden: SplitOff,
    closing: Closing,
}

#[derive(Default)]
pub struct Leftovers {
    tabs: HashMap<u64, Had>,
    endings: Vec<Ending>,
    /// The panes that are being closed out of split windows. If the last one of such a window is closed meanwhile, it
    /// has to wait, or it would find the others there and take the window for one in use.
    closings: Closings,
}

impl Leftovers {
    /// Takes the tabs as they are now. Ends the panes that only closed tabs had, if they may end.
    pub fn follow<'a>(&mut self, list: &Shells, tabs: impl Iterator<Item = &'a Tab>) {
        let mut before = mem::take(&mut self.tabs);
        for tab in tabs {
            let fronts = tab.groups.iter().map(Group::front);
            let mut shown: Vec<_> = fronts.chain(tab.views().map(|view| view.pane.number)).collect();
            let mut seen = HashSet::new();
            shown.retain(|pane| seen.insert(*pane));
            let behind: HashSet<_> = tab.behind().collect();
            let mut ever = before.remove(&tab.id).unwrap_or_default().ever;
            ever.retain(|pane| !tab.carried.contains(pane));
            ever.extend(shown.iter().chain(&behind));
            // Its user left that session, as one leaves a tmux, and it goes on without a tab.
            let left: Vec<_> = tab.left().collect();
            if left.iter().all(|pane| !shown.contains(pane)) {
                ever.retain(|pane| !left.contains(pane));
            }
            self.tabs.insert(tab.id, Had { shown, behind, ever });
        }
        let is_had = |pane: u32| self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane));
        self.endings.iter().filter(|ending| is_had(ending.pane)).for_each(|ending| ending.stops.store(true, Relaxed));
        let closed = before.values().flat_map(|tab| &tab.shown).copied().filter(|pane| !is_had(*pane));
        let closed: Vec<_> = closed.collect();
        let others = before.values().flat_map(|tab| &tab.ever).copied();
        let others: HashSet<_> = others.filter(|pane| !closed.contains(pane) && !self.panes().contains(pane)).collect();
        if closed.is_empty() && others.is_empty() {
            return;
        }
        // A window that is split ends whole or not at all, so it's closed once, by the first of its panes here.
        let listed = list.read().unwrap_or_default(); // without the list, each is closed by itself, and none that shares a window ends
        let (windows, mut seen) = (listed.windows(), HashSet::new());
        // Its user may have put one of the others to sleep, to use it later.
        let (closed, others) =
            (closed.into_iter().map(|pane| (pane, true)), others.into_iter().map(|pane| (pane, false)));
        for (pane, asleep_too) in closed.chain(others) {
            let window = windows.of_pane(pane).filter(|window| window.is_split());
            if seen.insert(pane) {
                seen.extend(window.iter().flat_map(|window| window.panes()).map(|pane| pane.number));
                self.end(list, pane, window.is_some(), asleep_too);
            }
        }
    }

    /// Ends a pane that a tab went through and won't go back to. Nobody can see it any more.
    pub fn end_way(&mut self, list: &Shells, pane: u32) {
        if !self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane)) {
            self.end(list, pane, false, true);
        }
    }

    /// Hides a pane of this machine that `close_split` is about to close. The tabs have to read the list in between: on a
    /// busy machine it may be a window of its own before they do, and they would stay with it.
    pub fn hide(&mut self, list: &Shells, pane: u32) -> Leaving {
        Leaving { pane, hidden: list.split_off(pane), closing: self.closings.begin() }
    }

    /// Closes one pane of a split window, and not the others. `done` is called once it ended, or is a window of its
    /// own. Until then it shows nowhere.
    pub fn close_split(&mut self, list: &Shells, leaving: Leaving, done: impl FnOnce() + Send + 'static) {
        let Leaving { pane, hidden, closing } = leaving;
        self.spawn(list, pane, move |list, stops| {
            let closed = list.machine().and_then(|app| list.close_split(pane, &app, || stops.load(Relaxed)));
            if let Err(error) = closed {
                eprintln!("%{pane} stays where it is, though it was closed: {error}");
            }
            drop((hidden, closing));
            done();
        });
    }

    /// After a crash, hides the panes that a tab goes through again, and ends those of tabs that are gone. A pane that
    /// an app on another machine came through stays, since that app has a tab with it: see `List::may_end`.
    pub fn sweep(&mut self, list: &Shells, panes: &[Pane], saved: &Saved) {
        let has = |pane: &Pane| saved.windows.iter().flat_map(|window| &window.tabs).any(|tab| tab.has_behind(pane));
        for pane in panes.iter().filter(|pane| pane.covered && machine_of(pane.number).is_none()) {
            if !has(pane) {
                self.end(list, pane.number, false, true);
            } else if let Err(error) = sofya_cli::cover_again(list.here(), pane.number) {
                eprintln!("%{} shows in the lists, though a tab goes back to it: {error}", pane.number);
            }
        }
    }

    /// All panes that the tabs have, or had before what they show now.
    pub fn panes(&self) -> HashSet<u32> {
        self.tabs.values().flat_map(|tab| &tab.ever).copied().collect()
    }

    /// Ends a pane that no tab has any more, if it may, with those of its window if that is split. One that sleeps only
    /// if `asleep_too`, and one that is awake only if its shell waits.
    fn end(&mut self, list: &Shells, pane: u32, is_split: bool, asleep_too: bool) {
        // Another machine does this by itself. It's told now, or as soon as there's a connection.
        if machine_of(pane).is_some() {
            // Its machine said that it's gone, so nobody has closed it. That may have been wrong, and this would end
            // it.
            if !list.is_there(pane) {
                return;
            }
            let told = match (is_split, asleep_too) {
                (true, _) => list.close_window_there(pane, asleep_too),
                (_, true) => list.close_plain(pane).map(drop).map_err(Into::into),
                _ => list.end_plain(pane).map(drop).map_err(Into::into),
            };
            if let Err(error) = told {
                eprintln!("a shell stays there, though its tab is closed: {error}");
            }
            return;
        }
        let before = self.closings.clone();
        self.spawn(list, pane, move |list, stops| {
            before.wait(|| stops.load(Relaxed));
            if let Err(error) = list.close_window(pane, asleep_too, || stops.load(Relaxed)) {
                eprintln!("%{pane} stays, though its tab is closed: {error}");
            }
        });
    }

    fn spawn(&mut self, list: &Shells, pane: u32, ends: impl FnOnce(&List, &AtomicBool) + Send + 'static) {
        self.endings.retain(|ending| !ending.thread.is_finished());
        let list = list.here().clone();
        let stops = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stops);
        let thread = thread::Builder::new().name("leftover".into()).spawn(move || ends(&list, &stopped));
        match thread {
            Ok(thread) => self.endings.push(Ending { pane, stops, thread }),
            Err(error) => eprintln!("%{pane} stays, though its tab is closed: {error}"),
        }
    }

    /// Waits until each of them has ended, or stays.
    pub fn wait(&mut self) {
        for ending in self.endings.drain(..) {
            let _ = ending.thread.join(); // if it panicked, that was printed, and the pane is still in the list
        }
    }

    /// The same for somebody who can't wait long. A shell that has just started stays, and so does a pane whose window
    /// is slow to leave.
    pub fn hurry(&mut self) {
        self.endings.iter().for_each(|ending| ending.stops.store(true, Relaxed));
        self.wait();
    }
}

#[cfg(test)]
mod tests {
    use std::{iter, time::Duration};

    use sofya_panes::{Side, Spot};

    use super::*;
    use crate::folder::Folder;

    /// It would find the other one still beside it, and take the window for one in use.
    #[test]
    fn a_tab_that_was_closed_waits_for_the_shell_that_was_closed_out_of_it() {
        let folder = Folder::new();
        let list = Shells::new(List::at(&folder).unwrap(), |_| ()).unwrap();
        let name = "garden".to_owned();
        let pane = Pane { session: name.clone(), automatic: Some(name), ..Pane::default() };
        let pane = list.here().add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number;
        let mut leftovers = Leftovers::default();
        let closing = leftovers.closings.begin();
        leftovers.end(&list, pane, false, true);
        thread::sleep(Duration::from_millis(300)); // for what must not come
        assert!(list.here().has(pane).unwrap());
        drop(closing);
        leftovers.wait();
        assert!(!list.here().has(pane).unwrap());
    }

    /// Somebody put it there, where no tab may have it. Later this tab would end it as its own.
    #[test]
    fn a_tab_forgets_a_shell_that_was_carried_to_another_session() {
        let folder = Folder::new();
        let list = Shells::new(List::at(&folder).unwrap(), |_| ()).unwrap();
        let add = |name: &str| {
            let pane = Pane { session: name.into(), automatic: Some(name.into()), ..Pane::default() };
            list.here().add(|_| Ok::<_, std::io::Error>(pane)).unwrap()
        };
        let [one, two, other] = ["a", "a", "b"].map(add);
        let mut tab = Tab::new(&(&one).into(), &list.read().unwrap().windows()).unwrap();
        let mut leftovers = Leftovers::default();
        leftovers.follow(&list, iter::once(&tab));
        assert_eq!(leftovers.panes(), HashSet::from([one.number, two.number]));
        let spot = Spot { of: other.number, whole: false, with: None, side: Side::Right, share: 0.5 };
        list.here().join(two.number, spot).unwrap().unwrap();
        tab.follow(&list.read().unwrap(), |_| false);
        leftovers.follow(&list, iter::once(&tab));
        assert_eq!(leftovers.panes(), HashSet::from([one.number]));
    }
}
