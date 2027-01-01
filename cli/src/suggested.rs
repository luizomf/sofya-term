//! What an agent suggests in its input box while that's empty, which looks typed in plain text.
//!
//! On the screen it's faint, and tmux doesn't say so either without `-e`. Whoever reads the text may be another agent,
//! which then takes it for a line that somebody left begun. The text stays as it is, for those who parse it.

use sofya_panes::agents::{AGENTS, Input};

/// How the server begins faint text, and how it ends any style.
const FAINT: &str = "\x1b[2m";
const PLAIN: &str = "\x1b[0m";
/// A cell between two words where the program wrote nothing, which plain text has as a space.
const GAP: &str = "\x1b[1C";

/// Whether `text` has such a suggestion. `colored` is the same screen with its colors.
pub fn is_in(text: &str, colored: &str) -> bool {
    AGENTS.iter().filter_map(|agent| agent.input.as_ref()).filter_map(|input| find(colored, input)).any(|suggested| {
        text.contains(&suggested) // a part of the screen may have been asked for
    })
}

/// The line of the box, as plain text, if all that's in it is faint.
fn find(colored: &str, Input { rule, prompt, gap, .. }: &Input) -> Option<String> {
    let begins = format!("{prompt}{gap}");
    let lines = || colored.lines();
    let boxes = lines().zip(lines().skip(1)).filter(|(over, _)| over.contains(*rule));
    boxes.filter_map(|(_, line)| line.split_once(&begins)).find_map(|(before, inside)| {
        let inside = inside.replace(GAP, " ");
        let faint = |part| if str::trim(part).is_empty() { Some(part) } else { part.strip_prefix(FAINT) };
        let words: String = inside.split(PLAIN).map(faint).collect::<Option<_>>()?;
        let words = Some(words).filter(|words| !words.trim().is_empty() && !words.contains('\x1b'))?;
        before.trim_end_matches(PLAIN).is_empty().then(|| format!("{begins}{words}").trim_end().into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the server gives the screen of Claude Code 2.1.358, and its plain text.
    fn screen(line: &str) -> [String; 2] {
        let rule = "─".repeat(20);
        let colored = format!("done\n{PLAIN}\x1b[38;2;136;136;136m{rule}{PLAIN}\n{line}\n{PLAIN}{rule}{PLAIN}\n  auto");
        let plain = [FAINT, PLAIN, "\x1b[38;2;136;136;136m", "\x1b[1m"]
            .iter()
            .fold(colored.clone(), |text, code| text.replace(code, ""));
        [plain, colored]
    }

    fn has(line: &str) -> bool {
        let [plain, colored] = screen(line);
        is_in(&plain, &colored)
    }

    #[test]
    fn only_what_nobody_typed_is_a_suggestion() {
        let suggested = "❯\u{a0}\x1b[0m\x1b[2mcommit this\x1b[0m";
        assert!(has(suggested));
        assert!(is_in("❯\u{a0}commit this", &screen("❯\u{a0}\x1b[0m\x1b[2mcommit\x1b[1Cthis\x1b[0m")[1]));
        assert!(has("\x1b[0m❯\u{a0}\x1b[0m\x1b[2mTry \"fix the tests\"\x1b[0m   "));
        for line in [
            "❯\u{a0}",
            "❯\u{a0}commit this",
            "❯\u{a0}commit\x1b[0m\x1b[2m this\x1b[0m",
            "❯\u{a0}\x1b[0m\x1b[1mcommit this\x1b[0m",
            "❯ \x1b[0m\x1b[2mcommit this\x1b[0m",
            "he said ❯\u{a0}\x1b[0m\x1b[2mcommit this\x1b[0m",
        ] {
            assert!(!has(line), "{line:?}");
        }
        let [plain, colored] = screen(suggested);
        assert!(!is_in(plain.lines().next().unwrap(), &colored), "what was asked for doesn't have it");
        assert!(!is_in(&plain, &colored.replace('─', "-")), "it's in no box");
    }
}
