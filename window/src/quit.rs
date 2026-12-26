//! Command Q: the shells end with the windows, unless one is busy and its user has second thoughts.

use std::{collections::HashMap, path::Path, process::Command};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
use objc2_foundation::{NSAppleEventManager, NSString, ns_string};
use rustix::process::{Pid, Signal, kill_process};

use crate::{
    Outcome, report,
    sessions::{Server, servers},
};

/// In the event that ends the user's session: why it does. One from the Dock doesn't say.
const REASON: u32 = u32::from_be_bytes(*b"why?");

const SHELLS: [&str; 12] = ["bash", "csh", "dash", "elvish", "fish", "ksh", "login", "nu", "pwsh", "sh", "tcsh", "zsh"];

/// Whether the app may quit, now that its shells are gone.
pub fn may_quit() -> bool {
    // A shutdown doesn't wait for anyone, and ends the shells by itself.
    let event = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent();
    if event.is_some_and(|event| event.attributeDescriptorForKeyword(REASON).is_some()) {
        return true;
    }
    end_all().unwrap_or_else(|error| {
        report(&*error);
        true // the shells are safe, and come back with the next window
    })
}

/// False if the user would rather not.
fn end_all() -> Outcome<bool> {
    let found = servers()?;
    let listed = Command::new("/bin/ps").args(["-axww", "-o", "pid=,ppid=,tty=,args="]).output();
    let listed = listed.map(|listed| String::from_utf8_lossy(&listed.stdout).into_owned()).unwrap_or_default();
    let busy = busy(&found, &parse(&listed));
    if !busy.is_empty() && !confirm(&busy) {
        return Ok(false);
    }
    // The answer may have taken long. Those that left meanwhile may have left their number to
    // another program, and nobody was asked about those that came.
    let asked = |server: &Server| found.iter().any(|before| before.process == server.process);
    for Server { process, .. } in servers()?.into_iter().filter(asked) {
        let process = process.try_into().ok().and_then(Pid::from_raw).ok_or("a server has a strange number")?;
        // It fails when that one has just left. The shell hears that its terminal is gone.
        let _ = kill_process(process, Signal::TERM);
    }
    Ok(true)
}

fn confirm(busy: &[String]) -> bool {
    let Some(main) = MainThreadMarker::new() else { return false };
    let alert = NSAlert::new(main);
    alert.setMessageText(ns_string!("Quit Sofya and end what is running?"));
    alert.setInformativeText(&NSString::from_str(&format!(
        "Still running: {}.\n\nCommand W closes a window and leaves its shell running.",
        busy.join(", ")
    )));
    alert.addButtonWithTitle(ns_string!("Quit"));
    alert.addButtonWithTitle(ns_string!("Cancel"));
    alert.runModal() == NSAlertFirstButtonReturn
}

struct Process<'a> {
    id: u32,
    parent: u32,
    /// It's on some terminal. One that isn't was left on purpose, as a helper of a shell's prompt.
    attached: bool,
    /// As it was started, with its arguments.
    line: &'a str,
}

fn parse(listed: &str) -> Vec<Process<'_>> {
    let parse_line = |line| {
        let (id, rest) = word(line)?;
        let (parent, rest) = word(rest)?;
        let (terminal, line) = word(rest)?;
        Some(Process { id: id.parse().ok()?, parent: parent.parse().ok()?, attached: !terminal.contains('?'), line })
    };
    listed.lines().filter_map(parse_line).collect()
}

/// The first one, and what comes after it.
fn word(line: &str) -> Option<(&str, &str)> {
    let line = line.trim_start();
    line.split_once(' ').or_else(|| (!line.is_empty()).then_some((line, "")))
}

/// What would be lost: the names of programs that aren't a shell waiting for its user. A server
/// that isn't among the processes means that they're not all there, and nobody can tell.
fn busy(servers: &[Server], processes: &[Process<'_>]) -> Vec<String> {
    if servers.iter().any(|server| processes.iter().all(|process| process.id != server.process)) {
        return vec!["something that Sofya could not see".into()];
    }
    let mut children: HashMap<u32, Vec<&Process<'_>>> = HashMap::new();
    for process in processes.iter().filter(|process| process.attached) {
        children.entry(process.parent).or_default().push(process);
    }
    let mut busy = vec![];
    for server in servers {
        let mut left = vec![server.process];
        while let Some(parent) = left.pop() {
            for process in children.get(&parent).into_iter().flatten() {
                match name(process.line) {
                    // Its sessions have a server of their own, which stays.
                    "tmux" => {}
                    shell if SHELLS.contains(&shell) && !has_script(process.line) => left.push(process.id),
                    // What it runs in turn is its own business.
                    program => busy.push(format!("{program}{}", if server.seen { "" } else { " (no window)" })),
                }
            }
        }
    }
    busy
}

/// Of a program, without its folder and the dash that says it's the first shell.
fn name(line: &str) -> &str {
    let program = word(line).map_or("", |(program, _)| program);
    Path::new(program).file_name().and_then(|name| name.to_str()).unwrap_or(program).trim_start_matches('-')
}

/// A shell that was given something to do, and not only options.
fn has_script(line: &str) -> bool {
    line.split_whitespace().skip(1).any(|argument| !argument.starts_with('-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(listed: &str) -> Vec<String> {
        let servers = [Server { process: 10, seen: true }, Server { process: 20, seen: false }];
        busy(&servers, &parse(&format!("10 1 ?? sofya-server\n20 1 ?? sofya-server\n{listed}")))
    }

    #[test]
    fn a_shell_that_waits_is_not_busy() {
        assert_eq!(found(" 11 10 ttys001 -zsh\n 21 20 ttys002 /bin/bash -l\n 12 11 ttys001 zsh\n"), [""; 0]);
    }

    #[test]
    fn tmux_keeps_its_own() {
        assert_eq!(found(" 11 10 ttys001 /bin/zsh -l\n 12 11 ttys001 /opt/homebrew/bin/tmux attach\n"), [""; 0]);
    }

    #[test]
    fn programs_are_named_wherever_they_are() {
        let listed = "\
            11 10 ttys001 /bin/zsh -l\n\
            12 11 ttys001 vim notes.md\n\
            13 12 ttys001 /usr/bin/helper\n\
            14 11 ttys001 sleep 100\n\
            15 11 ?? prompt-helper\n\
            21 20 ttys002 /bin/bash build.sh\n\
            30 1 ttys003 someone-else\n";
        assert_eq!(found(listed), ["vim", "sleep", "bash (no window)"]);
    }

    #[test]
    fn it_asks_when_it_cannot_tell() {
        let servers = [Server { process: 10, seen: true }];
        assert_eq!(busy(&servers, &parse("")).len(), 1, "ps failed");
        assert_eq!(busy(&servers, &parse("11 1 ?? something\n")).len(), 1);
        assert_eq!(busy(&[], &parse("")), [""; 0], "nothing to lose");
    }

    #[test]
    fn a_command_instead_of_a_shell_is_busy() {
        assert_eq!(found("11 10 ttys001 top\n"), ["top"]);
    }
}
