//! What the user is asked before something that can't be undone.

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
use objc2_foundation::{NSString, ns_string};

use crate::tab::one_line;

/// How much of a paste is shown.
const LINES: usize = 8;
const COLUMNS: usize = 80;

/// Waits for the answer. Enter says yes, and Escape no.
pub fn confirm(question: &str, details: &str, yes: &str) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let alert = NSAlert::new(main);
    alert.setMessageText(&NSString::from_str(question));
    alert.setInformativeText(&NSString::from_str(details));
    alert.addButtonWithTitle(&NSString::from_str(yes));
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.runModal() == NSAlertFirstButtonReturn
}

/// Whether to paste this into a program that takes each line for a command.
pub fn confirm_paste(text: &str) -> bool {
    let question = match text.lines().count() {
        1 => "Paste this line and run it?".into(),
        lines => format!("Paste these {lines} lines and run them?"),
    };
    let why = "This program can't tell a paste from typing, so each line runs as soon as it arrives.";
    confirm(&question, &format!("{why}\n\n{}", preview(text)), "Paste")
}

/// Its beginning, as it can be read.
fn preview(text: &str) -> String {
    let short = |line: &str| {
        let line = one_line(line);
        let start: String = line.chars().take(COLUMNS).collect();
        if start.len() < line.len() { start + "…" } else { start }
    };
    let mut lines: Vec<String> = text.lines().take(LINES).map(short).collect();
    if text.lines().nth(LINES).is_some() {
        lines.push("…".into());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_shows_what_can_be_read_of_a_paste_and_no_more_than_fits() {
        assert_eq!(preview("ls\r\n  rm \u{202e}x\x1b[2J\n"), "ls\nrm x[2J");
        let long = "é".repeat(1000);
        assert_eq!(preview(&long), "é".repeat(COLUMNS) + "…");
        let many = preview(&"a\n".repeat(100_000));
        assert_eq!(many, "a\n".repeat(LINES) + "…");
    }
}
