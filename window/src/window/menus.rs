//! What was chosen in the menus, done as its key would do it in this window.

use super::{ALONE, TerminalWindow};
use crate::{
    app::Wish,
    menu::{Bars, Choice, Panel, Part},
    panel,
    prefix::Command,
};

/// The panel shows other windows, and its user might mean one of those.
const IN_PANEL: &str = "That's for the window behind the panel: close the panel first";

impl TerminalWindow {
    /// How it is, for the menus to say what a click would do to it.
    pub fn bars(&self) -> Bars {
        // As where the key that pins it closes it: a pinned one with no room beside the terminal is out of sight.
        let panel = match (self.panel.is_pinned() && self.panel.area().is_some(), self.panel.is_typing()) {
            (true, typing) => Panel::Beside { typing },
            (false, true) => Panel::Card,
            (false, false) => Panel::Closed,
        };
        // Whether something could show at all, and whether it does.
        let part = |could: bool, shows: bool| match (could, shows) {
            (false, _) => Part::Absent,
            (true, true) => Part::Shown,
            (true, false) => Part::Hidden,
        };
        Bars {
            bar: part(self.window.fullscreen().is_none(), self.chrome.has_bar()),
            tabs: part(self.tabs.len() > 1, self.chrome.in_row() > 1),
            status: part(self.chrome.lists_windows(), self.chrome.has_strip()),
            panel,
        }
    }

    pub fn choose(&mut self, choice: Choice) -> Option<Wish> {
        self.end_remark(true);
        self.glide.stop();
        self.wait_for_key(false);
        let in_panel = self.panel.is_typing();
        match choice {
            Choice::Press(shortcut) if in_panel && panel::takes(shortcut) => {
                let wish = self.panel.choose_shortcut(shortcut);
                self.grant(wish)
            }
            Choice::After(Command::Panel) => self.command(Command::Panel),
            Choice::Press(_) | Choice::After(_) if in_panel => {
                self.remark(IN_PANEL.into());
                None
            }
            // Its key would be the program's, or do something else.
            Choice::Press(shortcut) if shortcut.needs_several() && !self.tab().group().is_split() => {
                self.remark(ALONE.into());
                None
            }
            Choice::Press(shortcut) => self.obey(shortcut),
            Choice::After(command) => self.command(command),
            Choice::Page(_) | Choice::Report => None,
        }
    }
}
