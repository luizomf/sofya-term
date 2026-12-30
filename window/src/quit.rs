//! What ends shells, and asks first when something runs in them: Command Q puts them all to sleep, and
//! Control B one, or ends it for good as Shift Command W does. Command Q asks too when some have no tab:
//! they're easily forgotten. Of these, those that nobody named and that only wait aren't missed, and leave the list,
//! unless their user leaves what runs.

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    ffi::OsString,
    io::ErrorKind,
    mem,
    path::Path,
    process::Command,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
};

use sofya_panes::{List, SHELLS};

use crate::{
    Outcome, report, reserve,
    saved::{Saved, SavedTab},
    system::{Question, ask, confirm},
};

/// The server of a pane, and whether somebody sees what it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Server {
    pane: u32,
    process: u32,
    seen: bool,
    /// Nobody would miss it: see `List::end_plain`.
    is_leftover: bool,
}

/// What the question left out. They end as the app leaves, when it knows which panes its tabs have: what is written
/// down may be older, and the server of a tab that isn't in front hears that nobody shows it.
static LEFTOVERS: Mutex<Vec<Server>> = Mutex::new(vec![]);

/// Whether its user quits the app, and was asked what there was to ask.
static QUITS: AtomicBool = AtomicBool::new(false);

/// Whether the app leaves because its user quit it: its shells sleep by then, or stay because they said so, and nothing is
/// left to wait for.
pub fn is_quitting() -> bool {
    QUITS.load(Relaxed)
}

/// All that run, of whatever version.
fn servers(list: &List) -> Outcome<Vec<Server>> {
    let panes = list.read_all()?; // those that can't be read run too
    let tabs: Vec<_> =
        Saved::read(list)?.unwrap_or_default().windows.into_iter().flat_map(|window| window.tabs).collect();
    let mut found = vec![];
    for pane in &panes {
        if let Some(process) = list.process(pane.number)? {
            // The terminal that a tab was before its session is a part of it.
            let is_in = |tab: &SavedTab| tab.is_of(pane) || tab.session == pane.session || tab.has_behind(pane);
            let has_tab = tabs.iter().any(is_in) || list.has_tab(pane.number)?;
            let shown = match list.status(pane.number) {
                Err(error) if error.kind() == ErrorKind::WouldBlock => false, // it hangs, and says nothing
                status => status?.is_some_and(|status| status.shown),
            };
            let seen = has_tab || shown;
            // Whatever its server says: it may not know yet that a window has just left. `end_plain` waits. One that a tab
            // of this app came by goes with the others, and its ssh is no question. That of another machine's app is
            // theirs: it has a tab, and something runs in it.
            let is_way = pane.covered && tabs.iter().any(|tab| tab.has_behind(pane));
            let is_leftover = (!has_tab || is_way) && list.is_idle_plain(pane.number);
            found.push(Server { pane: pane.number, process, seen, is_leftover });
        }
    }
    Ok(found)
}

/// The options of ssh that have a value, which may be the next word.
const VALUED: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// What to ask before the app quits. With nothing to ask its shells end, and it may.
pub fn before_quitting() -> Option<Question> {
    QUITS.store(true, Relaxed);
    // With what's kept for the question it knows more of what to ask.
    let look = || {
        let found = List::open().map_err(Into::into).and_then(|list| servers(&list))?;
        let (leftovers, found): (Vec<_>, Vec<_>) = found.into_iter().partition(|server| server.is_leftover);
        let asked = what_to_ask(&found, &what_runs(&found));
        Ok::<_, Box<dyn Error>>((leftovers, found, asked))
    };
    let (leftovers, found, asked) = match reserve::with(look) {
        Ok(looked) => looked,
        Err(error) => {
            let trouble = error.to_string(); // on Linux the question is asked in another thread
            return Some(Box::new(move || note_quits(may_quit_blindly(&trouble))));
        }
    };
    let Some((question, details)) = asked else {
        leave(leftovers);
        if let Err(error) = end_all(&found) {
            report(&*error); // the shells are safe, and come back with the next window
        }
        return None;
    };
    Some(Box::new(move || note_quits(may_quit(&question, &details, &found, leftovers))))
}

fn note_quits(quits: bool) -> bool {
    QUITS.store(quits, Relaxed);
    quits
}

/// The same when nobody can tell what runs. It could be anything, so nothing ends.
fn may_quit_blindly(trouble: &str) -> bool {
    let details = format!("{trouble}\n\nWhatever runs goes on, and is there when you open Sofya again.");
    ask("Quit Sofya? It can't tell now what runs in your windows.", &details, &["Quit and Leave Them"]).is_some()
}

/// Has them end as the app leaves.
fn leave(leftovers: Vec<Server>) {
    *LEFTOVERS.lock().unwrap_or_else(PoisonError::into_inner) = leftovers;
}

/// Ends what the question said nothing of, as the app leaves. One of a tab only sleeps, as the others did, and so does
/// one that can't leave the list. What began to run since then goes on: nobody was asked about it.
pub fn end_leftovers(list: &List, tabs: &HashSet<u32>) {
    // The Mac may be about to go, and the server of an older build writes down no conversation.
    for pane in list.read().unwrap_or_default() {
        if let Err(error) = list.keep_conversation(pane.number) {
            eprintln!("%{} won't offer to go on with what was said there: {error}", pane.number);
        }
    }
    let leftovers = mem::take(&mut *LEFTOVERS.lock().unwrap_or_else(PoisonError::into_inner));
    let end = |server: &Server| {
        let is_gone = !tabs.contains(&server.pane) && list.end_plain(server.pane)?;
        let sleeps = !is_gone && list.process(server.pane)? == Some(server.process) && list.is_idle_plain(server.pane);
        if sleeps { list.sleep(server.pane).map(drop) } else { Ok(()) }
    };
    thread::scope(|scope| {
        for server in &leftovers {
            scope.spawn(move || {
                if let Err(error) = end(server) {
                    eprintln!("%{} goes on, though the app has left: {error}", server.pane);
                }
            });
        }
    });
}

/// Whether it's what the user wants, now that the shells are gone, or stay. Who leaves them leaves the `leftovers` too,
/// of which the question says nothing.
fn may_quit(question: &str, details: &str, found: &[Server], leftovers: Vec<Server>) -> bool {
    let answers = match found {
        [_] => ["Quit and Leave It", "Quit and End It"],
        _ => ["Quit and Leave Them", "Quit and End Them"],
    };
    // Enter is for what can be undone: Command Q is beside Command W.
    let answer = ask(question, details, &answers);
    if answer == Some(1) {
        leave(leftovers);
        if let Err(error) = end_all(found) {
            report(&*error); // those that are left come back with the next window
        }
    }
    answer.is_some()
}

/// They stay in the list, asleep. The answer may have taken long, and nobody was asked about those that
/// came meanwhile.
fn end_all(found: &[Server]) -> Outcome<()> {
    let list = List::open()?;
    let asked = found.iter().filter(|server| list.process(server.pane).is_ok_and(|now| now == Some(server.process)));
    // All at once, or the last would wait for the slowest of each of the others.
    #[expect(clippy::needless_collect, reason = "or each would begin after the one before it ended")]
    let ended: Vec<_> = thread::scope(|scope| {
        let ends: Vec<_> = asked.map(|server| scope.spawn(|| list.sleep(server.pane))).collect();
        ends.into_iter().filter_map(|end| end.join().ok()).collect()
    });
    ended.into_iter().try_for_each(|end| end.map(drop)).map_err(Into::into)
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
        1 if all == 1 => "It has no tab.".into(),
        _ if unseen == all => "None of them has a tab.".into(),
        1 => "1 of them has no tab.".into(),
        _ => format!("{unseen} of them have no tab."),
    };
    let running = if busy.is_empty() { String::new() } else { still_running(busy) };
    let later = "What you leave goes on, and is there when you open Sofya again.";
    let details: Vec<_> = [&windows, &running, later].into_iter().filter(|part| !part.is_empty()).collect();
    Some((format!("Quit Sofya with {shells} open?"), details.join("\n\n")))
}

fn still_running(busy: &[String]) -> String {
    format!("Still running: {}.", busy.join(", "))
}

/// What to do with a window: put it to sleep, or end it for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Sleep,
    End,
}

/// Whether its user doesn't mind, if anything runs there. `later` is as in `confirm`.
pub fn may_end(fate: Fate, busy: &[String], later: impl FnOnce() + Send + 'static) -> bool {
    let (question, yes) = match fate {
        Fate::Sleep => ("Put this window to sleep, and end what is running in it?", "Sleep"),
        Fate::End => ("End this window and what is running in it?", "End"),
    };
    busy.is_empty() || confirm(question, &still_running(busy), yes, later)
}

/// Does it, if its user doesn't mind. `later` is as in `confirm`, and gets the process of its server.
pub fn end_one(list: &List, pane: u32, fate: Fate, later: impl FnOnce(Option<u32>) + Send + 'static) -> Outcome<()> {
    let process = list.process(pane)?;
    if let Some(process) = process {
        let busy = what_runs(&[Server { pane, process, seen: true, is_leftover: false }]);
        if !may_end(fate, &busy, move || later(Some(process))) {
            return Ok(());
        }
    }
    end_same(list, pane, process, fate).map(drop)
}

/// The answer may have taken long, and what runs there now may be something else: then it's left alone, and this is false.
pub fn end_same(list: &List, pane: u32, process: Option<u32>, fate: Fate) -> Outcome<bool> {
    if list.process(pane)? != process {
        return Ok(false);
    }
    match fate {
        Fate::Sleep => drop(list.sleep(pane)?),
        Fate::End => list.kill(pane)?,
    }
    Ok(true)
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
    let listed = sofya_kernel::output(Command::new("/bin/ps").args(["-axww", "-o", "pid=,ppid=,tty=,args="]));
    let listed = listed.map_or_default(|listed| String::from_utf8_lossy(&listed.stdout).into_owned());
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
                        let host = host.map_or_default(|host| format!(" to {host}"));
                        busy.push(format!("{program}{host}{}", if server.seen { "" } else { " (no tab)" }));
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
pub fn host(arguments: &[OsString]) -> Option<&str> {
    let (program, mut words) = arguments.split_first().map(|(program, words)| (program, words.iter()))?;
    if name(program.to_str()?) != "ssh" {
        return None; // the one that was listed has just left, and this one took its number
    }
    while let Some(word) = words.next() {
        let word = word.to_str()?;
        let Some(options) = word.strip_prefix('-') else {
            let host = word.rsplit_once('@').map_or(word, |(_, host)| host);
            return Some(host).filter(|host| is_host(host));
        };
        if options.find(|option| VALUED.contains(option)).is_some_and(|at| at + 1 == options.len()) {
            words.next();
        }
    }
    None
}

/// Whether this looks like the name of a host, whoever says it.
pub fn is_host(name: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b".-_:".contains(&byte);
    (1..=253).contains(&name.len()) && name.bytes().all(is_part)
}

/// A shell that was given something to do, and not only options.
fn has_script(line: &str) -> bool {
    line.split_whitespace().skip(1).any(|argument| !argument.starts_with('-'))
}

#[cfg(test)]
mod tests {
    use std::{fs, os::unix::process::ExitStatusExt};

    use rustix::process::Signal;
    use sofya_panes::{Pane, listen};

    use super::*;
    use crate::folder::Folder;

    const fn server(process: u32, seen: bool) -> Server {
        Server { pane: 1, process, seen, is_leftover: false }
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
        assert_eq!(found(listed), ["vim", "sleep", "bash (no tab)"]);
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
            (&[false], &[], "Quit Sofya with a shell open? It has no tab."),
            (&[false, false], &[], "Quit Sofya with 2 shells open? None of them has a tab."),
            (&[true, false], &[], "Quit Sofya with 2 shells open? 1 of them has no tab."),
            (
                &[true, false, false],
                &["vim", "sleep (no tab)"],
                "Quit Sofya with 3 shells open? 2 of them have no tab. Still running: vim, sleep (no tab).",
            ),
        ] {
            assert_eq!(asked(seen, busy).as_deref(), Some(question));
        }
    }

    /// A program that runs nothing stands for a server whose shell waits.
    #[test]
    fn one_window_ends_or_sleeps_and_the_others_go_on() {
        let folder = Folder::new();
        let list = List::at(&folder).unwrap();
        let add =
            || list.add(|_| Ok::<_, std::io::Error>(Pane { session: "a".into(), ..Pane::default() })).unwrap().number;
        let numbers = [add(), add(), add(), add()];
        let mut programs = numbers.map(|_| sofya_kernel::start(Command::new("/bin/sleep").arg("100")).unwrap());
        for (number, program) in numbers.iter().zip(&programs) {
            fs::write(list.place(*number).lock, format!("{} 1 1", program.id())).unwrap();
        }
        // The last one's isn't there: nobody answers, and the number may be anyone's.
        let listening = [0, 1, 2].map(|index| listen(&list.place(numbers[index]).socket).unwrap());
        let mut listening = listening.into_iter().peekable();
        for (index, fate) in [(0, Fate::End), (1, Fate::Sleep), (3, Fate::End)] {
            let server = listening.next_if(|_| index != 3).zip(programs.get_mut(index));
            thread::scope(|scope| {
                if let Some((listener, program)) = server {
                    scope.spawn(move || {
                        program.wait().unwrap(); // until it's told to end
                        drop(listener);
                    });
                }
                end_one(&list, numbers[index], fate, |_| ()).unwrap();
            });
        }
        let ended = [0, 1].map(|index: usize| programs[index].wait().unwrap().signal());
        assert_eq!(ended, [Some(Signal::TERM.as_raw()); 2]);
        assert!([2, 3].iter().all(|index| programs[*index].try_wait().unwrap().is_none()), "they go on");
        let left: Vec<_> = list.read().unwrap().iter().map(|pane| pane.number).collect();
        assert_eq!(left, numbers[1..3], "the one that sleeps is still there");
        for program in &mut programs[2..] {
            program.kill().unwrap();
            program.wait().unwrap();
        }
    }
}
