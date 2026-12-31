//! What the user of the panel ends: it sleeps, crossed out in the panel, and leaves the list when they leave the panel.

use std::mem;

use super::TerminalWindow;
use crate::quit::{Asleep, Ending, Fate};

impl TerminalWindow {
    /// Shows that these sleep now. Those that were to end can come back while their user is in the panel. After an error,
    /// which `is_done` tells, the app says why the others go on.
    pub fn note_ending(&mut self, ending: &Ending, asleep: &[Asleep], is_done: bool) {
        if is_done && asleep.len() < ending.panes.len() {
            self.remark(match ending.panes.len() {
                1 => format!("{} goes on: something has just begun there", ending.name),
                _ => format!("not all of {} ended: something has just begun there", ending.name),
            });
        }
        if ending.fate == Fate::End {
            let panes: Vec<_> = asleep.iter().map(|one| one.pane).collect();
            if self.panel.note_ended(ending, &panes) {
                self.ended.retain(|one| !panes.contains(&one.pane)); // from before an undo
                self.ended.extend(asleep);
            } else {
                self.remove(asleep); // the answer came after they left the panel
            }
        }
        self.show_panel();
    }

    /// Takes off the list what was ended in the panel. This ends no shell: what somebody woke meanwhile stays, even if
    /// it sleeps again.
    pub fn let_go_of_ended(&mut self) {
        let (panes, mut ended) = (self.panel.take_ended(), mem::take(&mut self.ended));
        ended.retain(|one| panes.contains(&one.pane));
        self.remove(&ended);
    }

    fn remove(&mut self, ended: &[Asleep]) {
        let mut stay = 0;
        for Asleep { pane, last } in ended {
            match self.list.here().remove_asleep(*pane, *last) {
                Ok(true) => {}
                Ok(false) => stay += 1,
                Err(error) => {
                    eprintln!("%{pane} stays in the list, asleep: {error}");
                    stay += 1;
                }
            }
        }
        if stay > 0 && !self.is_empty() {
            self.remark(format!(
                "{stay} of the windows that you ended stayed: somebody woke them, or the list is busy"
            ));
        }
    }
}
