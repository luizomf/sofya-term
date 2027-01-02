//! What the app does when the system has no files or memory left for it. That ended nothing, so everything stays as it
//! was. The user is told once, in a line, and it tries again soon.

use std::{
    error::Error,
    io, mem,
    time::{Duration, Instant},
};

use sofya_panes::{Damage, List, Pane, is_spent};

use super::App;
use crate::{Outcome, tab::Tab, view::View, window::TerminalWindow};

const SOON: Duration = Duration::from_secs(2);
/// How many damaged windows a message lists. With more of them its buttons could be below the screen.
const LINES: usize = 4;

impl App {
    /// Takes the list as it is now, or as much of it as can be read.
    pub(super) fn refresh(&mut self, asked: bool) {
        let taken = self.take_list(asked);
        self.stale |= mem::take(&mut self.unsaved);
        let was_short = mem::replace(&mut self.is_short, taken.is_err());
        self.again = taken.is_err().then(|| Instant::now() + SOON);
        if let Err(error) = taken
            && !was_short
        {
            self.tell_short(&*error);
        }
    }

    fn take_list(&mut self, asked: bool) -> Outcome<()> {
        let listed = self.read_list()?;
        let followed = self.follow_agents(&listed.panes);
        self.move_on(&listed.panes);
        self.follow_list(&listed, asked);
        let missed = self.tabs().flat_map(Tab::views).find_map(View::shortage);
        let missed = missed.or_else(|| self.windows.iter().find_map(TerminalWindow::shortage));
        missed.map_or(followed, |why| Err(why.into()))
    }

    pub(super) fn look_again(&mut self) -> bool {
        let is_time = self.again.is_some_and(|again| again <= Instant::now());
        if is_time {
            self.refresh(false);
        }
        is_time
    }

    /// Not in a box, which would need files too, and would cover what the user is doing.
    pub(super) fn tell_short(&mut self, error: &(dyn Error + 'static)) {
        eprintln!("sofya can't open more now, and looks again soon: {error}");
        let words = format!("Sofya can't open more now, and nothing ended for it: {error}");
        self.windows.iter_mut().for_each(|window| window.remark(words.clone()));
    }
}

/// Whether the error is a lack of files or memory, which may pass.
pub(super) fn is_short(error: &(dyn Error + 'static)) -> bool {
    error.downcast_ref::<io::Error>().is_some_and(is_spent)
}

/// What to tell the user, who may repair the files or drop them. It offers to drop only those that are known to be
/// damaged: ending any other also ends what runs in it.
pub(super) fn tell_damaged(list: &List, panes: &[&Pane]) -> String {
    let tell = |pane: &&Pane| {
        let (number, file) = (pane.number, list.place(pane.number).file);
        let file = file.display();
        match &pane.damage {
            Some(Damage::Unread(why)) => {
                format!("A window can't be read now, and may be as good as ever: {file}: {why}")
            }
            damage => {
                let damage = damage.as_ref().map_or_default(ToString::to_string);
                let end = format!("To end it: sofya kill-window -t %{number}");
                format!("A window can't be read, and may have no tab: {file}: {damage}. {end}")
            }
        }
    };
    let mut lines: Vec<_> = panes.iter().take(LINES).map(tell).collect();
    if let more @ 1.. = panes.len().saturating_sub(LINES) {
        lines.push(format!("And {more} more. sofya list-windows -a has them all."));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::Folder;

    fn told(count: u32, damage: impl Fn() -> Damage) -> String {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let panes: Vec<_> =
            (1..=count).map(|number| Pane { number, damage: Some(damage()), ..Pane::default() }).collect();
        tell_damaged(&list, &panes.iter().collect::<Vec<_>>())
    }

    #[test]
    fn a_notice_fits_the_screen_however_many_are_damaged() {
        let broken = || Damage::Broken("expected value".into());
        assert_eq!(told(1, broken).lines().count(), 1);
        assert_eq!(told(4, broken).lines().count(), 4);
        let many = told(200, broken);
        assert_eq!(many.lines().count(), 5);
        assert!(many.ends_with("And 196 more. sofya list-windows -a has them all."), "{many}");
    }

    #[test]
    fn it_says_how_to_end_only_what_is_good_for_nothing() {
        assert!(told(1, || Damage::Broken("expected value".into())).contains("sofya kill-window -t %1"));
        let unread = told(9, || Damage::Unread("Permission denied".into()));
        assert!(unread.contains("Permission denied") && !unread.contains("kill"), "{unread}");
    }
}
