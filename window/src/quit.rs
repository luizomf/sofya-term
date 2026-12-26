//! What ends shells: Command Q all of them, and Shift Command W the one that shows. When something
//! runs in them the user is asked first, and may have second thoughts.

use std::{collections::HashMap, path::Path, process::Command};

use objc2::MainThreadMarker;
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn};
use objc2_foundation::{NSAppleEventManager, NSString, ns_string};
use rustix::process::{Pid, Signal, kill_process};
use sofya_wire::Place;

use crate::{
    Outcome,
    note::forget,
    report,
    sessions::{Server, alive, servers},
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
    let busy = what_runs(&found);
    if !busy.is_empty() && !QUIT.confirm(&busy) {
        return Ok(false);
    }
    // The answer may have taken long. Those that left meanwhile may have left their number to
    // another program, and nobody was asked about those that came.
    let asked = |server: &Server| found.iter().any(|before| before.process == server.process);
    servers()?.into_iter().filter(asked).try_for_each(|server| end(&server))?;
    Ok(true)
}

/// Ends the shell of one session, if its user doesn't mind. Its tab closes when it's gone.
pub fn end_one(place: &Place) -> Outcome<()> {
    // One that isn't there has just left, and its tab is about to know.
    let Some(process) = alive(place) else { return Ok(()) };
    let server = [Server { place: place.clone(), process, seen: true }];
    let busy = what_runs(&server);
    // The answer may have taken long here too.
    if (busy.is_empty() || END.confirm(&busy)) && alive(place) == Some(process) {
        server.iter().try_for_each(end)?;
    }
    Ok(())
}

/// The shell hears that its terminal is gone.
fn end(server: &Server) -> Outcome<()> {
    forget(&server.place);
    let process = server.process.try_into().ok().and_then(Pid::from_raw).ok_or("a server has a strange number")?;
    let _ = kill_process(process, Signal::TERM); // it fails when that one has just left
    Ok(())
}

struct Question {
    text: &'static str,
    /// What leaves the shells alone.
    instead: &'static str,
    yes: &'static str,
}

const QUIT: Question = Question {
    text: "Quit Sofya and end what is running?",
    instead: "Command W closes a tab and leaves its shell running.",
    yes: "Quit",
};

const END: Question = Question {
    text: "End this shell and what is running in it?",
    instead: "Command W closes the tab and leaves its shell running.",
    yes: "End",
};

impl Question {
    fn confirm(&self, busy: &[String]) -> bool {
        let Some(main) = MainThreadMarker::new() else { return false };
        let alert = NSAlert::new(main);
        alert.setMessageText(&NSString::from_str(self.text));
        let still = format!("Still running: {}.\n\n{}", busy.join(", "), self.instead);
        alert.setInformativeText(&NSString::from_str(&still));
        alert.addButtonWithTitle(&NSString::from_str(self.yes));
        alert.addButtonWithTitle(ns_string!("Cancel"));
        alert.runModal() == NSAlertFirstButtonReturn
    }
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

fn what_runs(servers: &[Server]) -> Vec<String> {
    let listed = Command::new("/bin/ps").args(["-axww", "-o", "pid=,ppid=,tty=,args="]).output();
    let listed = listed.map(|listed| String::from_utf8_lossy(&listed.stdout).into_owned()).unwrap_or_default();
    busy(servers, &parse(&listed))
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
    use std::{
        env, fs,
        os::unix::{net::UnixListener, process::ExitStatusExt},
        process,
    };

    use super::*;
    use crate::note::Note;

    fn server(process: u32, seen: bool) -> Server {
        let place = Place::inside(&env::temp_dir().join(format!("sofya-busy-{}", process::id())), "main").unwrap();
        Server { place, process, seen }
    }

    fn found(listed: &str) -> Vec<String> {
        let servers = [server(10, true), server(20, false)];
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
        let servers = [server(10, true)];
        assert_eq!(busy(&servers, &parse("")).len(), 1, "ps failed");
        assert_eq!(busy(&servers, &parse("11 1 ?? something\n")).len(), 1);
        assert_eq!(busy(&[], &parse("")), [""; 0], "nothing to lose");
    }

    #[test]
    fn a_command_instead_of_a_shell_is_busy() {
        assert_eq!(found("11 10 ttys001 top\n"), ["top"]);
    }

    /// A program that runs nothing stands for a server whose shell waits.
    #[test]
    fn ending_one_shell_leaves_the_others() {
        let directory = env::temp_dir().join(format!("sofya-end-{}", process::id()));
        let [mut one, mut other] = [(); 2].map(|()| Command::new("/bin/sleep").arg("100").spawn().unwrap());
        let [mine, theirs, left] = ["main", "2", "3"].map(|name| Place::inside(&directory, name).unwrap());
        fs::write(&mine.lock, format!("{} 5", one.id())).unwrap();
        fs::write(&theirs.lock, format!("{} 5", other.id())).unwrap();
        fs::write(&left.lock, format!("{} 5", other.id())).unwrap();
        let _listening = [&mine, &theirs].map(|place| UnixListener::bind(&place.socket).unwrap());
        for place in [&mine, &theirs] {
            Note::default().write(place);
        }
        end_one(&left).unwrap(); // nobody answers there, and the number may be anyone's
        end_one(&mine).unwrap();
        assert_eq!(one.wait().unwrap().signal(), Some(Signal::TERM.as_raw()));
        assert_eq!(other.try_wait().unwrap(), None, "it goes on");
        assert_eq!((Note::read(&mine), Note::read(&theirs)), (None, Some(Note::default())), "and may come back");
        other.kill().unwrap();
        other.wait().unwrap();
        fs::remove_dir_all(&directory).unwrap();
    }
}
