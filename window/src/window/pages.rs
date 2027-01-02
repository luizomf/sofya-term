//! Opens the address that somebody clicks on. In a tab of another machine, `localhost` is that machine.

use super::{TerminalWindow, teller};
use crate::{
    far::{Page, machine_of},
    open::open,
    tab::AppEvent,
};

impl TerminalWindow {
    pub(super) fn open_address(&mut self, pane: u32, address: &str) {
        if let Some((path, line)) = sofya_panes::address::place(address) {
            self.sendings.complain(pane, None); // there may be room by now
            return teller(&self.proxy)(AppEvent::Look { pane, path, line });
        }
        if machine_of(pane).is_none() {
            return open(address);
        }
        let host = self.view_of(pane).and_then(|view| view.host()).unwrap_or("its machine").to_owned();
        let Some(wanted) = Page::of(address) else { return open(address) };
        self.sendings.complain(pane, None); // it may work this time
        let what = format!("{} of {host}", wanted.name());
        let said = move |why: &str| format!("{what} didn't open: {why}");
        let (tell, later) = (teller(&self.proxy), said.clone());
        let begun = self.list.open_page(pane, wanted, move |why| tell(AppEvent::Unopened(pane, later(&why))));
        if let Err(why) = begun {
            self.sendings.complain(pane, Some(said(&why.to_string())));
        }
        self.show_notice();
    }

    /// Shows over this pane, if it's here, why something that was asked for in it failed, such as a page. It stays
    /// until its user types.
    pub fn complain(&mut self, pane: u32, why: &str) {
        if self.tabs.iter().any(|tab| tab.has(pane)) {
            self.sendings.complain(pane, Some(why.into()));
            self.show_notice();
        }
    }

    /// Shows over this pane, if it's here, that something is on its way, or nothing any more.
    pub fn await_there(&mut self, pane: u32, words: Option<String>) {
        if let Some(view) = self.view_of(pane) {
            view.awaits = words;
            self.show_notice();
        }
    }
}
