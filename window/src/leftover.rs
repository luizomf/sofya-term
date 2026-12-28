//! What a tab leaves behind: a session that nobody named, with a shell that only waits, ends when the tab that had it
//! is gone. Whether it may is for `List::end_plain` to say. It takes a moment, and nobody waits for it here.

use std::{
    collections::{HashMap, HashSet},
    io, mem,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use sofya_panes::Pane;

use crate::{far::machine_of, saved::Saved, shells::Shells, tab::Tab};

/// Between two looks at a shell that has yet to come to its first prompt.
const AGAIN: Duration = Duration::from_millis(50);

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
            self.tabs.insert(tab.id, Had { shown, behind, ever });
        }
        let is_had = |pane: u32| self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane));
        self.endings.iter().filter(|ending| is_had(ending.pane)).for_each(|ending| ending.stops.store(true, Relaxed));
        let closed = before.values().flat_map(|tab| &tab.shown).copied().filter(|pane| !is_had(*pane));
        let closed: HashSet<_> = closed.collect();
        let others = before.values().flat_map(|tab| &tab.ever).copied();
        let others: HashSet<_> = others.filter(|pane| !closed.contains(pane) && !self.panes().contains(pane)).collect();
        for pane in closed {
            self.end(list, pane, Shells::close_plain);
        }
        // Its user may have put one of these to sleep, to have it later.
        for pane in others {
            self.end(list, pane, Shells::end_plain);
        }
    }

    /// Ends one that a tab went through and won't go back to. Nobody sees it any more.
    pub fn end_way(&mut self, list: &Shells, pane: u32) {
        if !self.tabs.values().any(|tab| tab.shown.contains(&pane) || tab.behind.contains(&pane)) {
            self.end(list, pane, Shells::close_plain);
        }
    }

    /// Ends those that are out of sight for a tab that is no more: the app left with no time to do it.
    pub fn sweep(&mut self, list: &Shells, panes: &[Pane], saved: &Saved) {
        let has = |pane: &Pane| saved.windows.iter().flat_map(|window| &window.tabs).any(|tab| tab.has_behind(pane));
        for pane in panes.iter().filter(|pane| pane.covered && machine_of(pane.number).is_none() && !has(pane)) {
            self.end(list, pane.number, Shells::close_plain);
        }
    }

    /// All that the tabs have, or had before what they show now.
    pub fn panes(&self) -> HashSet<u32> {
        self.tabs.values().flat_map(|tab| &tab.ever).copied().collect()
    }

    fn end(&mut self, list: &Shells, pane: u32, end: fn(&Shells, u32) -> io::Result<bool>) {
        self.endings.retain(|ending| !ending.thread.is_finished());
        // Another machine does it by itself, and has to be told while there's still a way to it.
        if machine_of(pane).is_some() {
            if let Err(error) = end(list, pane) {
                eprintln!("a shell stays there, though its tab is closed: {error}");
            }
            return;
        }
        let list = list.clone();
        let stops = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stops);
        let thread = thread::Builder::new().name("leftover".into()).spawn(move || {
            let mut ended = end(&list, pane);
            // A tab may be closed before its shell is there, which is busy until then. One that went to sleep since
            // the first look had something to lose, so from here on only a shell that waits may end.
            while matches!(ended, Ok(false)) && list.here().is_new(pane) && !stopped.load(Relaxed) {
                thread::sleep(AGAIN);
                ended = list.end_plain(pane);
            }
            if let Err(error) = ended {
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

    /// The same for who can't wait long: a shell that has only begun stays.
    pub fn hurry(&mut self) {
        self.endings.iter().for_each(|ending| ending.stops.store(true, Relaxed));
        self.wait();
    }
}
