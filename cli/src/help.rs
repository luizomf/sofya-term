//! What `sofya --help` says of one command, for whoever asks with that: `sofya type --help`.

use std::ffi::OsStr;

use crate::USAGE;

/// Whether this asks for it. No command has an option called so.
pub fn asks(argument: &OsStr) -> bool {
    argument == "--help" || argument == "-h"
}

/// Its lines, and where the rest is.
pub fn about(command: &str) -> String {
    let blocks = blocks();
    let begins = |block: &&String| header(block).any(|name| name == command);
    // One that is another name of a command is only mentioned there.
    let mentions = |block: &&String| words(block).any(|word| word == command);
    let block = blocks.iter().find(begins).or_else(|| blocks.iter().find(mentions));
    format!("{}\nsofya --help has the other commands, and says what a WINDOW is.\n", block.map_or("", String::as_str))
}

/// What there is of each command: a line, and those below it that begin further in.
fn blocks() -> Vec<String> {
    let mut blocks: Vec<String> = vec![];
    for line in USAGE.lines() {
        let deep = line.len() - line.trim_start().len();
        match blocks.last_mut() {
            _ if deep == 4 => blocks.push([line, "\n"].concat()),
            Some(block) if deep > 4 => block.extend([line, "\n"]),
            _ => {}
        }
    }
    blocks.retain(|block| !block.trim_start().starts_with("sofya ")); // the examples
    blocks
}

/// The names that a command has: all but the last have a comma.
fn header(block: &str) -> impl Iterator<Item = &str> {
    let mut goes_on = true;
    let names = block.split_whitespace().take_while(move |word| std::mem::replace(&mut goes_on, word.ends_with(',')));
    names.map(|name| name.trim_end_matches(','))
}

fn words(block: &str) -> impl Iterator<Item = &str> {
    block.split(|character: char| !(character.is_ascii_lowercase() || character == '-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::COMMANDS;

    #[test]
    fn the_lines_for_bash_are_those_of_the_docs() {
        let docs = include_str!("../../docs/using.md");
        let ours: Vec<_> = USAGE.lines().map(str::trim_start).filter(|line| line.starts_with("PS")).collect();
        assert!(ours.len() == 2 && docs.contains(&format!("\n{}\n", ours.join("\n"))), "{ours:?}");
    }

    #[test]
    fn each_command_has_lines_of_its_own() {
        for (long, short, _) in COMMANDS {
            let said = about(long);
            let block = said.split("\nsofya --help").next().unwrap();
            assert!(words(block).any(|word| word == long), "{long}: {said}");
            assert!(short.is_empty() || words(block).any(|word| word == short), "{short}: {said}");
        }
        assert!(about("type").starts_with("    type ") && about("type").contains("--anyway"));
        assert!(about("kill-pane").starts_with("    killw, kill-window "));
        assert_eq!(about("new-window").lines().count(), 3, "and nothing of the others");
    }
}
