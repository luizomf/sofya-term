//! What sessions and windows are called.

use std::{env, path::Path};

use crate::list::Pane;

/// For what begins in this folder. The user's own is `home`, and `~` would not do: a shell makes a path of it.
#[must_use]
pub fn name_after(folder: Option<&Path>) -> String {
    let Some(folder) = folder else { return "shell".into() };
    if env::home_dir().is_some_and(|home| home == folder) {
        return "home".into();
    }
    let name = folder.file_name().unwrap_or(folder.as_os_str()); // the root has none
    readable(&name.to_string_lossy())
}

/// In one line, and with nothing that a terminal obeys: a folder may be called anything.
#[must_use]
pub fn readable(name: &str) -> String {
    name.chars().map(|character| if is_hidden(character) { '?' } else { character }).collect()
}

/// Whether it can't be seen, but changes where the others go: a control code, the end of a line, or a turn
/// to the other direction.
const fn is_hidden(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whether a session may be called that: there has to be a way to say `session:window`, and to tell a name
/// from an option and from the number of a pane.
pub fn check_session(name: &str) -> Result<(), String> {
    let why = if name.trim().is_empty() {
        "is empty"
    } else if name.contains(':') {
        "can't have a colon"
    } else if name.starts_with(['%', '=', '-']) {
        "can't start with %, = or -"
    } else if name.contains(is_hidden) {
        "has something that can't be read"
    } else {
        return Ok(());
    };
    Err(format!("the name of a session {why}: {name:?}"))
}

/// This name, or the next one that no session has: `notes`, `notes-2` and so on.
#[must_use]
pub fn free_session(wanted: &str, panes: &[Pane]) -> String {
    let wanted = readable(wanted).replace(':', "-");
    let wanted = wanted.trim_start_matches(|first: char| first.is_whitespace() || "%=-".contains(first)).trim_end();
    let wanted = if ["", "/"].contains(&wanted) { "shell" } else { wanted };
    let is_taken = |name: &str| panes.iter().any(|pane| pane.session == name);
    let mut name = wanted.to_owned();
    let mut number = 1_u32;
    while is_taken(&name) {
        number += 1;
        name = format!("{wanted}-{number}");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_has_the_name_of_its_folder_and_a_number_when_that_is_taken() {
        let pane = |session: &str| Pane { session: session.into(), ..Pane::default() };
        let panes = ["notes", "notes-2", "a-b"].map(pane);
        for (folder, name) in [
            (Some("/me/code"), "code"),
            (Some("/me/notes"), "notes-3"),
            (Some("/me/a:b"), "a-b-2"),
            (Some("/me/--=%x"), "x"),
            (Some("/me/ -x"), "x"),
            (Some("/me/- = -x "), "x"),
            (Some("/me/%"), "shell"),
            (Some("/me/two\nlines"), "two?lines"),
            (Some("/"), "shell"),
            (None, "shell"),
            (env::home_dir().unwrap().to_str(), "home"),
        ] {
            let found = free_session(&name_after(folder.map(Path::new)), &panes);
            assert_eq!(found, name);
            assert_eq!(check_session(&found), Ok(()), "{found}");
        }
    }

    #[test]
    fn a_name_that_could_not_be_told_from_something_else_is_refused() {
        for name in ["", " ", "a:b", "%1", "=a", "-t", "a\nb", "a\u{202e}b"] {
            assert!(check_session(name).is_err(), "{name:?}");
        }
        for name in ["a", "my notes", "sofya.com", "1", "ç", "a%b"] {
            assert_eq!(check_session(name), Ok(()), "{name:?}");
        }
    }
}
