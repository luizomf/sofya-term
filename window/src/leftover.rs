//! What a tab leaves behind: a session that nobody named, with a shell that only waits, ends when the tab that had it
//! is gone. Whether it may, and for how long to look, is for `List::close` to say, on the machine that has it. It takes a
//! moment, and nobody waits for it here.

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

/// The windows of a tab.
#[derive(Default)]
struct Had {
    /// Those of the session that it shows, in front or not.
    shown: HashSet<u32>,
    /// Those that it can go back to.
    behind: HashSet<u32>,
    /// All that it ever had, those above too. A tab that goes from one to another goes on having the first.
    ever: HashSet<u32>,
}

/// A thread that ends one, if it may.
struct Ending {
    pane: u32,
    /// Whether it's to look no more, but for what it's in the middle of.
    stops: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

#[derive(Default)]
pub struct Leftovers {
    /// By the `id` of the tab.
    tabs: HashMap<u64, Had>,
    endings: Vec<Ending>,
}

impl Leftovers {
    /// Takes the tabs as they are now. What only those had that are gone ends, if it may.
    pub fn follow<'a>(&mut self, list: &Shells, tabs: impl Iterator<Item = &'a Tab>) {
        let mut before = mem::take(&mut self.tabs);
        for tab in tabs {
            let shown: HashSet<_> = tab.views.iter().map(|view| view.pane.number).collect();
            let behind: HashSet<_> = tab.behind().collect();
            let mut ever = before.remove(&tab.id).unwrap_or_default().ever;
            ever.extend(shown.union(&behind));
            // Its user left that session, which goes on with no tab, as after a tmux that they left.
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
        // Its user may have put one of these to sleep, to have it later.
        for pane in others {
            self.end(list, pane, false);
        }
    }

    /// Ends one that a tab went through and won't go back to. Nobody sees it any more.
    pub fn end_way(&mut self, list: &Shells, pane: u32) {
        if !self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane)) {
            self.end(list, pane, true);
        }
    }

    /// Has those that are the way of a tab out of sight again, as the app that did it is no more, and ends those of a tab that is no
    /// more: that one left with no time to do it. One that the app of another machine came by stays, as `List::may_end` has it: that one
    /// has a tab with it.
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

    /// All that the tabs have, or had before what they show now.
    pub fn panes(&self) -> HashSet<u32> {
        self.tabs.values().flat_map(|tab| &tab.ever).copied().collect()
    }

    /// Ends one that no tab has any more, if it may: one that sleeps `too`, or only one whose shell waits.
    fn end(&mut self, list: &Shells, pane: u32, asleep_too: bool) {
        self.endings.retain(|ending| !ending.thread.is_finished());
        // Another machine does it by itself, and has to be told while there's still a way to it, or as soon as there's one again.
        if machine_of(pane).is_some() {
            // One that it says it hasn't any more is no tab that somebody closed. It may have been wrong, and would end it.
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

    /// Until each of them ended, or stays.
    pub fn wait(&mut self) {
        for ending in self.endings.drain(..) {
            let _ = ending.thread.join(); // one that panicked said so, and its window is in the list
        }
    }

    /// The same for who can't wait long: a shell that has only begun stays, and so does one whose window is slow to leave.
    /// What's in the middle of ending does end.
    pub fn hurry(&mut self) {
        self.endings.iter().for_each(|ending| ending.stops.store(true, Relaxed));
        self.wait();
    }
}
