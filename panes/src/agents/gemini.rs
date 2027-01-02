//! Gemini CLI. It reports nothing, and says how it is in the title that it gives its window: a sign, two spaces, some
//! words and the folder, as in `✦  Working… (sofya)`. Only the sign counts, since with `ui.showStatusInTitle` the words
//! are what it thinks about. With `ui.dynamicWindowTitle` off the title has no sign: what it said before is taken back
//! then, and it's a program that doesn't say how it is. With `ui.hideWindowTitle` it sets none at all. None of that is
//! promised, and so it is with a later version that says it in another way: silent here, and not wrong.
//!
//! "Action Required" is also what it says 30 seconds after a command of it last printed something, whoever that waits
//! for.

use std::{ffi::OsString, path::Path};

use super::{Says, Titled, options_after};

pub const GEMINI: Titled = Titled { app: "gemini-cli", is, says };

/// As a program of its own, or the `node` that its script from npm starts.
fn is(arguments: &[OsString]) -> bool {
    let is_named = |program: &OsString| Path::new(program).file_name() == Some("gemini".as_ref());
    arguments.first().is_some_and(is_named) || options_after(arguments, "gemini").is_some()
}

fn says(title: &str) -> Option<Says> {
    let (sign, words) = title.split_once("  ")?;
    // Words always follow, so a title that is one of these characters alone is somebody else's.
    if words.trim().is_empty() {
        return None;
    }
    match sign {
        "◇" => Some(Says::Rests),
        // The second while a command of it has printed nothing for a long time.
        "✦" | "⏲" => Some(Says::Works),
        // For a permission, a question of its own, or a command that printed something and then nothing for a while.
        "✋" => Some(Says::Asks),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_title_says_how_it_is_by_the_sign_alone() {
        for (title, said) in [
            // As 0.74.1 sets them, each filled to 80 columns.
            ("◇  Ready (sofya)", Some(Says::Rests)),
            ("✦  Working… (sofya)", Some(Says::Works)),
            ("✦  Reading the tests of the server (sofya)", Some(Says::Works)),
            ("⏲  Working… (sofya)", Some(Says::Works)),
            ("✋  Action Required (sofya)", Some(Says::Asks)),
            ("Gemini CLI (sofya)", None),
            ("✦", None),
            ("✦  ", None),
            ("✦ one space (sofya)", None),
            ("vim  notes", None),
            ("", None),
        ] {
            assert_eq!(says(&format!("{title:<80}")), said, "{title}");
        }
    }

    #[test]
    fn only_its_own_process_is_it() {
        for (line, is_it) in [
            ("node /usr/local/bin/gemini", true),
            ("/opt/homebrew/bin/node /opt/homebrew/bin/gemini --resume", true),
            ("gemini", true),
            ("/usr/local/bin/gemini -m pro", true),
            ("node /usr/local/bin/other gemini", false),
            ("/bin/sh -c gemini", false),
            ("vim gemini", false),
            ("", false),
        ] {
            let words: Vec<_> = line.split(' ').map(OsString::from).collect();
            assert_eq!(is(&words), is_it, "{line}");
        }
    }
}
