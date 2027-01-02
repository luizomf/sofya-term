//! `sofya set status off`, typed somewhere: which windows of the app it's for.

use super::{App, Outcome, SavedWindow, TerminalWindow};

impl App {
    /// In the window that shows this pane, or in all of them and those that open later, or again.
    pub(super) fn show_status(&mut self, pane: Option<u32>, shows: bool) -> Outcome<()> {
        let Some(pane) = pane else {
            self.windows.iter_mut().for_each(|window| window.show_status(shows));
            // While there's no window, the next one is as the last.
            let closed = || self.saved.closed.last().map(|closed| closed.window.clone());
            self.last.get_or_insert_with(|| closed().unwrap_or_else(SavedWindow::first)).no_status = !shows;
            self.saved.closed.iter_mut().for_each(|closed| closed.window.no_status = !shows);
            self.stale = true;
            return Ok(());
        };
        let has = |window: &&mut TerminalWindow| window.tabs().any(|tab| tab.is_here(pane));
        let window = self.windows.iter_mut().find(has).ok_or("no window of the app here shows it")?;
        window.show_status(shows);
        Ok(())
    }
}
