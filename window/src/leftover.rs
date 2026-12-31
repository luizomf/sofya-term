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

use sofya_panes::Pane;

use crate::{far::machine_of, saved::Saved, shells::Shells, tab::Tab};

#[derive(Default)]
struct Had {
    /// Those of the session that it shows.
    shown: HashSet<u32>,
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

#[derive(Default)]
pub struct Leftovers {
    tabs: HashMap<u64, Had>,
    endings: Vec<Ending>,
}

impl Leftovers {
    /// Takes the tabs as they are now. Ends the panes that only closed tabs had, if they may end.
    pub fn follow<'a>(&mut self, list: &Shells, tabs: impl Iterator<Item = &'a Tab>) {
        let mut before = mem::take(&mut self.tabs);
        for tab in tabs {
            let shown: HashSet<_> = tab.views.iter().map(|view| view.pane.number).collect();
            let behind: HashSet<_> = tab.behind().collect();
            let mut ever = before.remove(&tab.id).unwrap_or_default().ever;
            ever.extend(shown.union(&behind));
            // Its user left that session, as one leaves a tmux, and it goes on without a tab.
            if let Some(left) = tab.before.as_ref().filter(|spot| spot.left && !shown.contains(&spot.pane)) {
                ever.remove(&left.pane);
            }
            self.tabs.insert(tab.id, Had { shown, behind, ever });
        }
        let is_had = |pane: u32| self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane));
        self.endings.iter().filter(|ending| is_had(ending.pane)).for_each(|ending| ending.stops.store(true, Relaxed));
        let closed = before.values().flat_map(|tab| &tab.shown).copied().filter(|pane| !is_had(*pane));
        let closed: HashSet<_> = closed.collect();
        let others = before.values().flat_map(|tab| &tab.ever).copied();
        let others: HashSet<_> = others.filter(|pane| !closed.contains(pane) && !self.panes().contains(pane)).collect();
        for pane in closed {
            self.end(list, pane, true);
        }
        // Its user may have put one of these to sleep, to use it later.
        for pane in others {
            self.end(list, pane, false);
        }
    }

    /// Ends a pane that a tab went through and won't go back to. Nobody can see it any more.
    pub fn end_way(&mut self, list: &Shells, pane: u32) {
        if !self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane)) {
            self.end(list, pane, true);
        }
    }

    /// After a crash, hides the panes that a tab goes through again, and ends those of tabs that are gone. A pane that
    /// an app on another machine came through stays, since that app has a tab with it: see `List::may_end`.
    pub fn sweep(&mut self, list: &Shells, panes: &[Pane], saved: &Saved) {
        let has = |pane: &Pane| saved.windows.iter().flat_map(|window| &window.tabs).any(|tab| tab.has_behind(pane));
        for pane in panes.iter().filter(|pane| pane.covered && machine_of(pane.number).is_none()) {
            if !has(pane) {
                self.end(list, pane.number, true);
            } else if let Err(error) = sofya_cli::cover_again(list.here(), pane.number) {
                eprintln!("%{} shows in the lists, though a tab goes back to it: {error}", pane.number);
            }
        }
    }

    /// All panes that the tabs have, or had before what they show now.
    pub fn panes(&self) -> HashSet<u32> {
        self.tabs.values().flat_map(|tab| &tab.ever).copied().collect()
    }

    /// Ends a pane that no tab has any more, if it may. One that sleeps only if `asleep_too`, and one that is awake
    /// only if its shell waits.
    fn end(&mut self, list: &Shells, pane: u32, asleep_too: bool) {
        self.endings.retain(|ending| !ending.thread.is_finished());
        // Another machine does this by itself. It's told now, or as soon as there's a connection.
        if machine_of(pane).is_some() {
            // Its machine said that it's gone, so nobody has closed it. That may have been wrong, and this would end
            // it.
            if !list.is_there(pane) {
                return;
            }
            let told = if asleep_too { list.close_plain(pane) } else { list.end_plain(pane) };
            if let Err(error) = told {
                eprintln!("a shell stays there, though its tab is closed: {error}");
            }
            return;
        }
        let list = list.here().clone();
        let stops = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stops);
        let thread = thread::Builder::new().name("leftover".into()).spawn(move || {
            if let Err(error) = list.close(pane, asleep_too, || stopped.load(Relaxed)) {
                eprintln!("%{pane} stays, though its tab is closed: {error}");
            }
        });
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
