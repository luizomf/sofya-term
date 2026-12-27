//! What ends shells: Command Q all of them, and Shift Command W the one that shows. The user is asked
//! first when something runs in them, or when some have no window: they're easily forgotten.

use std::{collections::HashMap, ffi::OsString, path::Path, process::Command};

use rustix::process::{Pid, Signal, kill_process};
use sofya_app::{Question, ask};
use sofya_wire::Place;

use crate::{
    Outcome,
    note::forget,
    question::confirm,
    report,
    sessions::{Server, alive, servers},
};

/// The options of ssh that have a value, which may be the next word.
const VALUED: &str = "BbcDEeFIiJLlmOoPpQRSWw";

const SHELLS: [&str; 12] = ["bash", "csh", "dash", "elvish", "fish", "ksh", "login", "nu", "pwsh", "sh", "tcsh", "zsh"];

/// What to ask before the app quits. With nothing to ask its shells end, and it may.
pub fn before_quitting() -> Option<Question> {
    let asked = servers().and_then(|found| {
        let Some((question, details)) = what_to_ask(&found, &what_runs(&found)) else {
            return end_all(&found).map(|()| None);
        };
        let ask: Question = Box::new(move || may_quit(&question, &details, &found));
        Ok(Some(ask))
    });
    asked.unwrap_or_else(|error| {
        report(&*error);
        None // the shells are safe, and come back with the next window
    })
}

/// Whether it's what the user wants, now that the shells are gone, or stay.
fn may_quit(question: &str, details: &str, found: &[Server]) -> bool {
    let answers = match found {
        [_] => ["Quit and Leave It", "Quit and End It"],
        _ => ["Quit and Leave Them", "Quit and End Them"],
    };
    // Enter is for what can be undone: Command Q is beside Command W.
    let answer = ask(question, details, &answers);
    if answer == Some(1)
        && let Err(error) = end_all(found)
    {
        report(&*error); // those that are left come back with the next window
    }
    answer.is_some()
}

/// The answer may have taken long. Those that left meanwhile may have left their number to another
/// program, and nobody was asked about those that came.
fn end_all(found: &[Server]) -> Outcome<()> {
    let asked = |server: &Server| found.iter().any(|before| before.process == server.process);
    servers()?.into_iter().filter(asked).try_for_each(|server| end(&server))
}

/// The question and its details, or None if nobody would miss these: shells in sight that only wait.
fn what_to_ask(servers: &[Server], busy: &[String]) -> Option<(String, String)> {
    let all = servers.len();
    let unseen = servers.iter().filter(|server| !server.seen).count();
    if unseen == 0 && busy.is_empty() {
        return None;
    }
    let shells = if all == 1 { "a shell".into() } else { format!("{all} shells") };
    let windows = match unseen {
        0 => String::new(),
        1 if all == 1 => "It has no window.".into(),
        _ if unseen == all => "None of them has a window.".into(),
        1 => "1 of them has no window.".into(),
        _ => format!("{unseen} of them have no window."),
    };
    let running = if busy.is_empty() { String::new() } else { still_running(busy) };
    let later = "What you leave goes on, and is there when you open Sofya again.";
    let details: Vec<_> = [&windows, &running, later].into_iter().filter(|part| !part.is_empty()).collect();
    Some((format!("Quit Sofya with {shells} open?"), details.join("\n\n")))
}

fn still_running(busy: &[String]) -> String {
    format!("Still running: {}.", busy.join(", "))
}

/// Ends the shell of one session, if its user doesn't mind. Its tab closes when it's gone.
pub fn end_one(place: &Place) -> Outcome<()> {
    // One that isn't there has just left, and its tab is about to know.
    let Some(process) = alive(place) else { return Ok(()) };
    let server = [Server { place: place.clone(), process, seen: true }];
    let busy = what_runs(&server);
    let instead = "Command W closes the tab and leaves its shell running.";
    let details = format!("{}\n\n{instead}", still_running(&busy));
    let may_end = busy.is_empty() || confirm("End this shell and what is running in it?", &details, "End");
    // The answer may have taken long here too.
    if may_end && alive(place) == Some(process) {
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
    busy(servers, &parse(&listed), |process| host(&sofya_kernel::arguments(process)?).map(Into::into))
}

/// What would be lost: the names of programs that aren't a shell waiting for its user. A server
/// that isn't among the processes means that they're not all there, and nobody can tell.
fn busy(servers: &[Server], processes: &[Process<'_>], host: impl Fn(u32) -> Option<String>) -> Vec<String> {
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
                    program => {
                        // Two of these would look the same. Nothing else that it was started with is
                        // shown: there may be a password.
                        let host = if program == "ssh" { host(process.id) } else { None };
                        let host = host.map(|host| format!(" to {host}")).unwrap_or_default();
                        busy.push(format!("{program}{host}{}", if server.seen { "" } else { " (no window)" }));
                    }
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

/// Where an ssh goes, by what it was started with. None if that doesn't look like the name of a host.
fn host(arguments: &[OsString]) -> Option<&str> {
    let (program, mut words) = arguments.split_first().map(|(program, words)| (program, words.iter()))?;
    if name(program.to_str()?) != "ssh" {
        return None; // the one that was listed has just left, and this one took its number
    }
    while let Some(word) = words.next() {
        let word = word.to_str()?;
        let Some(options) = word.strip_prefix('-') else {
            let host = word.rsplit_once('@').map_or(word, |(_, host)| host);
            let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b".-_:".contains(&byte);
            return Some(host).filter(|host| !host.is_empty() && host.bytes().all(is_part));
        };
        if options.find(|option| VALUED.contains(option)).is_some_and(|at| at + 1 == options.len()) {
            words.next();
        }
    }
    None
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
        let host = |process| (process == 13).then(|| "somewhere".into());
        busy(&servers, &parse(&format!("10 1 ?? sofya-server\n20 1 ?? sofya-server\n{listed}")), host)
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
    fn an_ssh_says_where_it_goes_and_nothing_else() {
        let listed = "\
            11 10 ttys001 ssh -o User secret somewhere\n\
            12 10 ttys001 sshpass -p secret ssh somewhere\n\
            13 10 ttys001 /usr/bin/ssh -o User secret somewhere\n\
            14 10 ttys001 mysql -psecret somewhere\n";
        assert_eq!(found(listed), ["ssh", "sshpass", "ssh to somewhere", "mysql"], "only one of them could be read");
    }

    #[test]
    fn the_host_of_an_ssh_is_no_other_word() {
        for (arguments, shown) in [
            (&["ssh", "somewhere"][..], Some("somewhere")),
            (&["/usr/bin/ssh", "-tt", "-p", "22", "-i", "key", "me@some.where", "tmux", "attach"], Some("some.where")),
            (&["ssh", "-p22", "-4Cl", "me", "::1"], Some("::1")),
            (&["ssh", "-o", "ProxyCommand=connect --password secret %h %p", "me:pw@real.host"], Some("real.host")),
            (&["ssh", "-oProxyCommand=connect --password secret", "real.host"], Some("real.host")),
            (&["ssh", "-o", "User secret", "real.host"], Some("real.host")),
            (&["ssh", "-o", "SendEnv A B", "-E", "/logs/my log", "real.host"], Some("real.host")),
            (&["ssh", "-o", "", "--", "real.host", "secret"], Some("real.host")),
            (&["ssh", "ssh://me:secret@somewhere"], Some("somewhere")),
            (&["ssh", "ssh://me:secret@somewhere:22/"], None),
            (&["ssh", "me:secret word"], None),
            (&["ssh", ""], None),
            (&["ssh", "-o"], None),
            (&["ssh"], None),
            (&["mysql", "secret"], None),
            (&[], None),
        ] {
            let arguments: Vec<_> = arguments.iter().map(OsString::from).collect();
            assert_eq!(host(&arguments), shown, "{arguments:?}");
        }
    }

    #[test]
    fn it_asks_when_it_cannot_tell() {
        let servers = [server(10, true)];
        assert_eq!(busy(&servers, &parse(""), |_| None).len(), 1, "ps failed");
        assert_eq!(busy(&servers, &parse("11 1 ?? something\n"), |_| None).len(), 1);
        assert_eq!(busy(&[], &parse(""), |_| None), [""; 0], "nothing to lose");
    }

    #[test]
    fn a_command_instead_of_a_shell_is_busy() {
        assert_eq!(found("11 10 ttys001 top\n"), ["top"]);
    }

    #[test]
    fn it_asks_before_quitting_when_something_may_be_missed() {
        let asked = |seen: &[bool], busy: &[&str]| {
            let servers: Vec<_> = seen.iter().map(|seen| server(10, *seen)).collect();
            let busy: Vec<_> = busy.iter().map(|program| (*program).to_owned()).collect();
            what_to_ask(&servers, &busy).map(|(question, details)| {
                let details = details.strip_suffix("What you leave goes on, and is there when you open Sofya again.");
                format!("{question} {}", details.unwrap().trim_end().replace("\n\n", " "))
            })
        };
        assert_eq!(asked(&[], &[]), None);
        assert_eq!(asked(&[true, true, true], &[]), None, "they're in sight, and only wait");
        for (seen, busy, question) in [
            (&[true][..], &["vim"][..], "Quit Sofya with a shell open? Still running: vim."),
            (&[false], &[], "Quit Sofya with a shell open? It has no window."),
            (&[false, false], &[], "Quit Sofya with 2 shells open? None of them has a window."),
            (&[true, false], &[], "Quit Sofya with 2 shells open? 1 of them has no window."),
            (
                &[true, false, false],
                &["vim", "sleep (no window)"],
                "Quit Sofya with 3 shells open? 2 of them have no window. Still running: vim, sleep (no window).",
            ),
        ] {
            assert_eq!(asked(seen, busy).as_deref(), Some(question));
        }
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
