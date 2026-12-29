//! What a window does with the address that its user clicks on. In a tab of another machine, `localhost` is that one.

use super::{TerminalWindow, teller};
use crate::{
    far::{Page, machine_of},
    open::open,
    tab::AppEvent,
};

impl TerminalWindow {
    pub(super) fn open_address(&mut self, address: &str) {
        let pane = self.view().pane.number;
        let Some(wanted) = machine_of(pane).and_then(|_| Page::of(address)) else { return open(address) };
        self.sendings.complain(pane, None); // it may do better now
        let what = format!("{} of {}", wanted.name(), self.view().host().unwrap_or("its machine"));
        let said = move |why: &str| format!("{what} didn't open: {why}");
        let (tell, later) = (teller(&self.proxy), said.clone());
        let begun = self.list.open_page(pane, wanted, move |why| tell(AppEvent::Unopened(pane, later(&why))));
        if let Err(why) = begun {
            self.sendings.complain(pane, Some(said(&why.to_string())));
        }
        self.show_notice();
    }

    /// Says over this window, if it's one of these, why a page didn't open.
    pub fn take_unopened(&mut self, pane: u32, why: &str) {
        if self.tabs.iter().any(|tab| tab.has(pane)) {
            self.sendings.complain(pane, Some(why.into()));
            self.show_notice();
        }
    }
}
