//! Whether an agent has this terminal for itself, with no tmux between. The window asks because of Control B: at the end
//! of an ssh it's for a tmux there, and an agent on the whole screen looks like one.
//!
//! tmux and screen keep to themselves what programs in them report (OSC 7501), so a report that comes this far tells
//! them apart, but only that of an agent that Sofya knows: zellij reports too, in its own name. And only until
//! something else takes the screen, since an agent that was killed takes nothing back, and a tmux may begin after it.
//! In doubt there may be a tmux: its user can't do without the key, and an agent's user has other ways.

use sofya_panes::agents::Agent;

const ESCAPE: u8 = 0x1b;
/// The modes that change to the alternate screen and back. tmux, screen and zellij all begin with the last one.
const SCREENS: [u16; 3] = [47, 1047, 1049];

/// How much of a sequence that sets modes has come. The rest may come with the next output.
#[derive(Clone, Copy, Debug, Default)]
enum Begun {
    #[default]
    Nothing,
    Escape,
    Bracket,
    Modes {
        /// The one that is coming.
        number: u16,
        /// One before it was of `SCREENS`.
        has_screen: bool,
    },
}

#[derive(Debug, Default)]
pub struct Direct {
    begun: Begun,
    pub stands: bool,
}

impl Direct {
    /// Takes a report with this name. One without a name is of whoever reported last.
    pub fn report(&mut self, app: &str) {
        if !app.is_empty() {
            *self = Self { begun: Begun::Nothing, stands: Agent::called(app).is_some() };
        }
    }

    /// Follows the output after the report. Changing to the screen that is already there changes nothing in the terminal,
    /// so only the output tells of it.
    pub fn follow(&mut self, output: &[u8]) {
        for byte in output {
            if !self.stands {
                return;
            }
            self.begun = match (self.begun, *byte) {
                (_, ESCAPE) => Begun::Escape,
                (Begun::Escape, b'[') => Begun::Bracket,
                (Begun::Bracket, b'?') => Begun::Modes { number: 0, has_screen: false },
                (Begun::Modes { number, has_screen }, digit @ b'0'..=b'9') => {
                    let number = number.saturating_mul(10).saturating_add((digit - b'0').into());
                    Begun::Modes { number, has_screen }
                }
                (Begun::Modes { number, has_screen }, end @ (b';' | b'h' | b'l')) => {
                    let has_screen = has_screen || SCREENS.contains(&number);
                    self.stands = end == b';' || !has_screen;
                    if end == b';' { Begun::Modes { number: 0, has_screen } } else { Begun::Nothing }
                }
                _ => Begun::Nothing,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use sofya_panes::agents::AGENTS;

    use super::*;

    fn stands_after(pieces: &[&str]) -> bool {
        let mut direct = Direct::default();
        direct.report(AGENTS[0].app);
        for piece in pieces {
            direct.follow(piece.as_bytes());
        }
        direct.stands
    }

    #[test]
    fn a_report_stands_until_something_takes_the_screen_or_leaves_it() {
        for takes in ["\x1b[?1049h", "\x1b[?1049l", "\x1b[?47h", "\x1b[?1047h", "\x1b[?25;1049h", "\x1b[?1049;25h"] {
            let output = format!("a\x1b\x1b[31m{takes}b");
            for at in 0..=output.len() {
                assert!(!stands_after(&<[&str; 2]>::from(output.split_at(at))), "{output:?} at {at}");
            }
        }
        let others =
            "1049h [?1049h \x1b[1049h \x1b[?1049$p \x1b[?2026h \x1b[?1049\x1b[?25h \x1b[?10490h \x1b[?47;1049m \x1b[?";
        assert!(stands_after(&[others]));
    }

    #[test]
    fn only_the_name_of_an_agent_that_is_known_counts() {
        let mut direct = Direct::default();
        for (app, stands) in [("", false), (AGENTS[1].app, true), ("", true), ("zellij", false), ("", false)] {
            direct.report(app);
            assert_eq!(direct.stands, stands, "{app:?}");
        }
    }
}
