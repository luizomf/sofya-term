//! What was chosen in the menus, done as its key would do it in this window.

use super::{ALONE, TerminalWindow};
use crate::{app::Wish, menu::Choice, panel, prefix::Command};

/// The panel shows other windows, and its user might mean one of those.
const IN_PANEL: &str = "That's for the window behind the panel: close the panel first";

impl TerminalWindow {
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
