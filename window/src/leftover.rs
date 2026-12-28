//! What a tab leaves behind: a session that nobody named, with a shell that only waits, ends when no tab has it any
//! more. Whether that's so is for `List::end_plain` to say. It takes a moment, and nobody waits for it here.

use std::{
    collections::HashSet,
    io, mem,
    thread::{self, JoinHandle},
};

use sofya_panes::List;

use crate::tab::Tab;

/// The windows that the tabs have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Had {
    /// Those of the sessions that they show, in front or not.
    shown: HashSet<u32>,
    /// Those that they can go back to.
    behind: HashSet<u32>,
}

#[derive(Default)]
pub struct Leftovers {
    had: Had,
    ending: Vec<JoinHandle<()>>,
}

impl Leftovers {
    /// Takes the tabs as they are now. What none of them has any more ends, if it may.
    pub fn follow<'a>(&mut self, list: &List, tabs: impl Iterator<Item = &'a Tab> + Clone) {
        let had = Had {
            shown: tabs.clone().flat_map(|tab| &tab.views).map(|view| view.pane.number).collect(),
            behind: tabs
                .flat_map(|tab| tab.before.as_ref().map(|spot| spot.pane).into_iter().chain(tab.shell))
                .collect(),
        };
        let before = mem::replace(&mut self.had, had);
        let Had { shown, behind } = self.had.clone();
        let is_left = |pane: &u32| !shown.contains(pane) && !behind.contains(pane);
        for pane in before.shown.iter().copied().filter(is_left) {
            self.end(list, pane, List::close_plain);
        }
        // Its user may have put one of these to sleep, to have it later.
        for pane in before.behind.difference(&before.shown).copied().filter(is_left) {
            self.end(list, pane, List::end_plain);
        }
    }

    fn end(&mut self, list: &List, pane: u32, end: fn(&List, u32) -> io::Result<bool>) {
        self.ending.retain(|ending| !ending.is_finished());
        let list = list.clone();
        let ending = thread::Builder::new().name("leftover".into()).spawn(move || {
            if let Err(error) = end(&list, pane) {
                eprintln!("%{pane} stays, though its tab is closed: {error}");
            }
        });
        match ending {
            Ok(ending) => self.ending.push(ending),
            Err(error) => eprintln!("%{pane} stays, though its tab is closed: {error}"),
        }
    }

    /// Until each of them ended, or stays.
    pub fn wait(&mut self) {
        for ending in self.ending.drain(..) {
            let _ = ending.join(); // one that panicked said so, and its window is in the list
        }
    }
}
