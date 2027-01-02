//! `sofya type --help`, the help of one command, and `sofya help agents`, what `sofya --help` leaves for whoever asks.

use std::ffi::OsStr;

/// A page for each command: how it's typed, its other names, and its options. What it does is in `EVERY`.
const PAGES: &str = include_str!("commands.txt");
/// All the commands, each with what it does. `USAGE` has the ones used most, so that it fits in a screen.
const EVERY: &str = include_str!("every.txt");
/// What a script or an agent reads once, and needs nothing else to use another window.
const AGENTS: &str = include_str!("agents.txt");
/// What a `-t` takes.
const WINDOW: &str = include_str!("window.txt");
/// What `sofya help` and one of these words prints. None is the beginning of a command's name, which `sofya help`
/// takes too.
const TOPICS: [(&str, &str); 3] = [("commands", EVERY), ("agents", AGENTS), ("window", WINDOW)];
/// The column of `USAGE` where the descriptions begin.
const COLUMN: usize = 24;

const WAITS: &str = "\
How a wait ends, as it prints it
  ended CODE            a command ended with this exit code
  idle                  the shell is at its prompt
  done                  an agent finished its turn. Some say so only once the
                        commands that they left running are over too, which a
                        server never is: give a --timeout. What others left
                        may still go on
  error WHY             a program says that it failed
  blocked WHY           a program asks something, and says so itself, as agents
                        do: look, and answer with send-keys. One that only
                        reads, such as read, less or an editor, is a command
                        that still runs
  found                 the WORDS of --text came
  quiet                 only from wait-window, after a type --enter --no-wait to
                        a program that never says how it is: it has printed
                        nothing for 5 seconds. It may be done, ask something
                        or hang: look. This exits with 1";

const FORMATS: &str = "\
A FORMAT has these names of tmux, as in '#{pane_id} #{pane_title}':
session_name (#S), session_windows, session_attached, window_id, window_index
(#I), window_name (#W), window_active, window_activity, window_panes, pane_id
(#D), pane_index (#P), pane_active, pane_pid, pane_tty, pane_current_command,
pane_current_path, pane_title (#T), pane_width and pane_height. These are
Sofya's: window_asleep and pane_asleep, 1 or 0, pane_activity, and pane_status,
which is working, or how a wait there would end, or nothing in one that sleeps
or doesn't say. There are no conditions.";

const BEGINS: &str = "\
Without a COMMAND, -d leaves the window asleep until somebody uses it. A window
with a COMMAND closes when that ends well, and what it printed goes with it. The
exit code is kept for a day after that, and wait-window says it. To read the
output too, leave the COMMAND out, and type --enter it there. One that fails
stays, to be read.
A program in a window here that has no terminal to type in shows the new one to
nobody, even without -d. Few variables go with it: -e adds one.";

/// Whether this asks for the page of a command. Where tmux has a `-h` of its own, it isn't that.
pub fn asks(command: &str, argument: &OsStr) -> bool {
    argument == "--help" || argument == "-h" && !["split-window", "join-pane", "move-pane"].contains(&command)
}

/// The page behind a word that is no command, as in `sofya help agents`.
pub fn topic(word: &str) -> Option<&'static str> {
    TOPICS.iter().find(|(name, _)| *name == word).map(|(_, page)| *page)
}

pub fn about(command: &str) -> String {
    let (head, rest) = page(command).unwrap_or_default();
    // The page is typed with the long name. Another name shows only what it's short for.
    let mut names =
        head.split_whitespace().skip(1).filter(|word| word.starts_with(|first: char| first.is_ascii_lowercase()));
    let does = names.find_map(summary).unwrap_or_default();
    let (first, others) = does.split_at_checked(1).unwrap_or_default();
    let codes = AGENTS.split("\n\n").find(|part| part.starts_with("Exit codes")).unwrap_or_default();
    let mut said = format!("{}\n\n{}{others}.\n\n{}\n\n", head.trim_end(), first.to_uppercase(), rest.trim_end());
    for (name, text) in [("<waits>", WAITS), ("<codes>", codes), ("<formats>", FORMATS), ("<begins>", BEGINS)] {
        said = said.replace(name, text);
    }
    let end = "sofya help commands has the others, and sofya help window what a -t takes.";
    format!("{}\n\n{end}\n", said.trim_end())
}

fn page(command: &str) -> Option<(&'static str, &'static str)> {
    let mut pages = PAGES.split("---\n").map(|page| page.split_once("\n\n").unwrap_or((page, "")));
    pages.find(|(head, _)| head.split_whitespace().any(|word| word.trim_end_matches(',') == command))
}

fn summary(command: &str) -> Option<&'static str> {
    let mut lines = EVERY.lines().filter_map(|line| line.split_at_checked(COLUMN));
    lines
        .find(|(name, _)| name.starts_with("  ") && name.split_whitespace().last() == Some(command))
        .map(|(_, does)| does)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{COMMANDS, USAGE};

    /// Every line begins at one of two columns, and fits in 80.
    fn check_shape(text: &str) {
        let mut is_example = false;
        for line in text.lines() {
            assert!(line.is_ascii() && line.len() <= 80 && line.trim_end() == line, "{line:?}");
            is_example = line.starts_with("  $ ") || is_example && !line.is_empty();
            if is_example || !line.starts_with(' ') {
                continue;
            }
            let (name, does) = line.split_at_checked(COLUMN).expect(line);
            let is_name = name.starts_with("  ") && !name.starts_with("   ") && name.ends_with("  ");
            assert!((is_name || name.trim().is_empty()) && !does.starts_with(' ') && !does.is_empty(), "{line:?}");
        }
    }

    #[test]
    fn all_of_it_has_one_shape() {
        check_shape(USAGE);
        for (_, page) in TOPICS {
            check_shape(page);
        }
        for (long, ..) in COMMANDS {
            check_shape(&about(long));
        }
    }

    /// Nobody pipes it to a pager to read its beginning. A new window has 39 lines: the command, the prompt after it, a
    /// title bar, a row of tabs and a status line take five, and the app adds a line of its own.
    #[test]
    fn what_sofya_help_prints_fits_in_the_screen_of_a_new_window() {
        assert!(USAGE.lines().count() <= 33, "{} lines", USAGE.lines().count());
    }

    /// The rest is one command away, and each line there is the one that the whole list has.
    #[test]
    fn it_has_the_commands_used_most_and_says_where_the_others_and_the_examples_are() {
        let is_row = |line: &&str| line.starts_with("  ") && !line.starts_with("  sofya ");
        let rows: Vec<_> = USAGE.lines().filter(is_row).collect();
        assert!(rows.len() >= 15 && rows.iter().all(|row| EVERY.contains(&format!("\n{row}\n"))), "{rows:#?}");
        for (word, page) in TOPICS {
            assert!(USAGE.contains(&format!("\n  sofya help {word} ")) && topic(word) == Some(page), "{word}");
            assert!(crate::commands(word).is_empty(), "{word} is no command, nor the beginning of one");
        }
        assert_eq!(topic("type"), None);
        let end = "\n\nsofya help commands has the others, and sofya help window what a -t takes.\n";
        assert!(about("type").ends_with(end) && !about("type").contains("sofya --help"), "where its page sends to");
        // An agent reads one page, and has there how to open a window, type in it, wait and read, and what a -t takes.
        for needed in
            ["$ sofya new-window -dP", "$ sofya type -t %17 --enter", "$ sofya wait-window", "\n  %17  ", "\n  124  "]
        {
            assert!(AGENTS.contains(needed), "{needed}");
        }
        assert!(AGENTS.contains(WINDOW.trim_end()), "the same words for a -t in both");
    }

    #[test]
    fn each_command_says_what_it_does_and_has_a_page() {
        for (long, short, _) in COMMANDS {
            assert!(summary(long).is_some_and(|does| !does.is_empty()), "{long} is in sofya --help");
            let (head, _) = page(long).expect(long);
            assert!(short.is_empty() || page(short).is_some_and(|(other, _)| other == head), "{short} is {long}");
            assert!(!about(long).contains("<waits>") && !about(long).contains("\n\n\n"), "{long}");
        }
        assert!(about("type").starts_with("sofya type -t WINDOW") && about("type").contains("  --anyway "));
        assert_eq!(about("kill-pane"), about("kill-window"));
        assert!(!about("new-window").contains("new-session"), "and nothing of the others");
    }

    /// Whoever writes a script looks for this here, and nowhere else.
    #[test]
    fn what_waits_says_how_that_ends_and_with_which_code() {
        for command in ["type", "wait-window"] {
            let said = about(command);
            for how in [
                "ended CODE",
                "idle",
                "done",
                "error WHY",
                "blocked WHY",
                crate::drive::FOUND,
                crate::drive::QUIET,
                "0",
                "1",
                "2",
                "3",
                "124",
            ] {
                assert!(said.contains(&format!("\n  {how} ")), "{command}: {how}");
            }
        }
    }

    #[test]
    fn a_format_says_all_its_names() {
        for name in crate::format::names() {
            assert!(FORMATS.contains(name), "{name}");
        }
    }

    #[test]
    fn the_lines_for_bash_are_those_of_the_docs() {
        let docs = include_str!("../../docs/agents.md");
        let said = about("type");
        let ours: Vec<_> = said.lines().filter(|line| line.starts_with("PS")).collect();
        assert!(ours.len() == 2 && docs.contains(&format!("\n{}\n", ours.join("\n"))), "{ours:?}");
    }
}
