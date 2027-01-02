//! The server as the commands use it, which show no screen: they type, wait and read.

#![expect(clippy::panic, clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    ffi::{OsStr, OsString},
    fs::{self, DirBuilder},
    io::Write as _,
    os::unix::{fs::DirBuilderExt as _, net::UnixStream},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, Start};
use sofya_wire::{
    Action, Activity, Capture, Colors, Details, How, Inbox, Key, Part, QUIET, Reply, Request, Size, Step, Stop, Typing,
    Until, VERSIONS, pack,
};

#[path = "commands/bash.rs"]
mod bash;
#[path = "commands/conversations.rs"]
mod conversations;
#[path = "commands/downs.rs"]
mod downs;
#[path = "commands/drafts.rs"]
mod drafts;
#[path = "commands/drawn.rs"]
mod drawn;
#[path = "commands/killed.rs"]
mod killed;
#[path = "commands/outputs.rs"]
mod outputs;
#[path = "commands/reports.rs"]
mod reports;
#[path = "commands/tell.rs"]
mod tell;
#[path = "commands/way_back.rs"]
mod way_back;

const PATIENCE: Duration = Duration::from_secs(30);
const SIZE: Size = Size { cols: 80, rows: 24, cell: [10, 20] };
/// Reports how it is, as an agent does, and answers just after it has said that it's done.
const AGENT: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=idle:app=agent'
while read -r line; do
  case $line in
    quit) say 'state=clear'; exit 4 ;;
    ask) say 'state=blocked:kind=permission:msg=bGV0IG1l' ;;
    hush) ;;
    *) say 'state=working'; sleep 0.1; printf '\033]7501;state=done\aanswer to %s\n' "$line" ;;
  esac
done
"#;

struct Home {
    folder: PathBuf,
    list: List,
}

impl Home {
    fn new(name: &str) -> Self {
        // Short: a socket's path has at most 104 bytes.
        let folder = PathBuf::from("/tmp").join(format!("sofya-do-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        // A shell writes its history as it ends, when this folder may be gone.
        fs::write(folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
        let list = List::at(&folder).unwrap();
        Self { folder, list }
    }

    fn open(&self, command: &[&str]) -> u32 {
        self.open_with(Path::new(env!("CARGO_BIN_EXE_sofya-server")), command, false)
    }

    fn open_in(&self, shell: &str, command: &[&str], more: &[(&str, &OsStr)]) -> u32 {
        let variables = [&[("SHELL", shell.as_ref())], more].concat();
        self.start(Path::new(env!("CARGO_BIN_EXE_sofya-server")), command, &variables, false)
    }

    fn open_with(&self, server: &Path, command: &[&str], from_afar: bool) -> u32 {
        self.start(server, command, &[("SHELL", "/bin/zsh".as_ref())], from_afar)
    }

    fn start(&self, server: &Path, command: &[&str], more: &[(&str, &OsStr)], from_afar: bool) -> u32 {
        let pane = |_: &[Pane]| {
            Ok::<_, std::io::Error>(Pane { session: "a".into(), folder: Some(self.folder.clone()), ..Pane::default() })
        };
        let pane = self.list.add(pane).unwrap();
        let variables = [
            ("HOME", self.folder.as_os_str()),
            ("USER", "me".as_ref()), // what a machine has for every shell may count on it
            ("PATH", "/usr/bin:/bin".as_ref()),
            ("SOFYA_STATE_DIR", self.folder.as_os_str()),
        ];
        let environment: Vec<_> =
            variables.iter().chain(more).map(|(name, value)| (name.into(), (*value).to_owned())).collect();
        let command: Vec<OsString> = command.iter().map(OsString::from).collect();
        let size = Some([SIZE.cols, SIZE.rows]);
        let how = Start { command: &command, environment: Some(&environment), size, from_afar };
        self.list.start_with(server, &pane, how).unwrap();
        pane.number
    }

    fn talk(&self, pane: u32) -> Talk {
        let stream = self.list.knock(pane).unwrap().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut talk = Talk { stream, inbox: Inbox::default() };
        talk.ask(&Request::Hello(*VERSIONS.end()));
        talk
    }

    fn wait_to_see(&self, pane: u32, text: &str) {
        let end = Instant::now() + PATIENCE;
        while !self.talk(pane).capture(Part::Rows([None, None])).contains(text) {
            assert!(Instant::now() < end, "it never showed {text}");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for pane in self.list.read().unwrap_or_default() {
            let _ = self.list.sleep(pane.number);
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

struct Talk {
    stream: UnixStream,
    inbox: Inbox,
}

impl Talk {
    fn ask(&mut self, request: &Request) {
        self.ask_all([request]);
    }

    /// In one write, for a server that may leave after the first.
    fn ask_all<'a>(&mut self, requests: impl IntoIterator<Item = &'a Request>) {
        let mut bytes = vec![];
        requests.into_iter().for_each(|request| pack(request, &mut bytes).unwrap());
        self.stream.write_all(&bytes).unwrap();
    }

    fn next(&mut self) -> Option<Reply> {
        loop {
            if let Some(reply) = self.inbox.take().unwrap() {
                return Some(reply);
            }
            match self.inbox.fill(&mut self.stream) {
                Ok(true) => {}
                Ok(false) => return None,
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn hear(&mut self) -> Reply {
        self.next().unwrap()
    }

    fn write(&mut self, typing: Typing) -> Reply {
        self.ask(&Request::Type(Box::new(typing)));
        self.hear()
    }

    /// As `type --enter`.
    fn give(&mut self, line: &str) -> Stop {
        assert!(matches!(self.write(line_of(line)), Reply::Typed(_)), "{line}");
        self.stop()
    }

    fn stop(&mut self) -> Stop {
        self.ask(&Request::Wait(Until::Stop));
        match self.hear() {
            Reply::Waited { how: How::Stopped(stop), .. } => stop,
            other => panic!("{other:?}"),
        }
    }

    /// Waits for the prompt. What is typed between the end of a command and the prompt shows twice.
    fn see_prompt(&mut self) {
        let end = Instant::now() + PATIENCE;
        while !self.capture(Part::Rows([None, None])).trim_end().ends_with("\n%") {
            assert!(Instant::now() < end, "there's no prompt");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn capture(&mut self, part: Part) -> String {
        self.ask(&Request::Capture(Capture { part, joined: true, colored: false }));
        match self.hear() {
            Reply::Captured { text, .. } => without_complaint(text),
            other => panic!("{other:?}"),
        }
    }

    fn details(&mut self, wanted: &str, done: impl Fn(&Details) -> bool) -> Details {
        let end = Instant::now() + PATIENCE;
        loop {
            match self.hear() {
                Reply::Details(details) | Reply::Reported { details, .. } if done(&details) => return *details,
                other => assert!(Instant::now() < end, "it never came to {wanted}: {other:?}"),
            }
        }
    }

    fn attach(&mut self, size: Size) {
        let colors = Colors { foreground: [1; 3], background: [2; 3], cursor: [3; 3], palette: [[4; 3]; 16] };
        self.ask(&Request::Attach { size, colors: Box::new(colors) });
    }
}

/// Without what any bash says now and then on a Mac. It puts each command in a process group of its own from both sides, itself
/// and the new process. When both ask at once, the kernel may refuse one of them, though the group is there.
fn without_complaint(mut text: String) -> String {
    const END: &str = "): Operation not permitted";
    while let Some(start) = text.find("bash: child setpgid (") {
        let line = text[start..].lines().next().unwrap_or_default();
        let Some(length) = line.find(END) else { break };
        let end = start + length + END.len();
        let has_more = text[end..].starts_with('\n');
        text.replace_range(start..end + usize::from(has_more), "");
        if !has_more && text.ends_with('\n') {
            text.pop();
        }
    }
    text
}

#[test]
fn a_complaint_of_bash_goes_with_its_line() {
    let complaint = "bash: child setpgid (24172 to 24172): Operation not permitted";
    for (before, after) in [
        (complaint.into(), ""),
        (format!("{complaint}\n1 0"), "1 0"),
        (format!("said\n{complaint}"), "said"),
        (format!("no line of its own{complaint}\nabove\n{complaint}\n$"), "no line of its ownabove\n$"),
        (
            "bash: child setpgid (1 to 2): No such process\nrm (it): Operation not permitted".into(),
            "bash: child setpgid (1 to 2): No such process\nrm (it): Operation not permitted",
        ),
    ] {
        assert_eq!(without_complaint(before.clone()), after, "{before}");
    }
}

fn enter() -> Key {
    Key { code: "Enter".into(), action: Action::Press, shift: false, ctrl: false, alt: false, plain: None, text: None }
}

fn line_of(line: &str) -> Typing {
    Typing {
        steps: vec![Step::Paste(line.into()), Step::Key(enter())],
        patience: Some(10_000),
        anyway: false,
        awaited: true,
    }
}

fn agent(home: &Home) -> u32 {
    fs::write(home.folder.join("agent"), AGENT).unwrap();
    home.open(&["/bin/sh", "agent"])
}

/// Holds a program as macOS does in the Desktop folder, until somebody at the screen says whether it may be there.
#[cfg(target_os = "macos")]
#[test]
fn a_server_that_the_login_holds_is_ended_and_one_starts_without_it() {
    use std::{os::unix::fs::PermissionsExt as _, process::Command};

    let screen = format!("gui/{}", rustix::process::geteuid().as_raw());
    if !Command::new("launchctl").args(["print", &screen]).output().unwrap().status.success() {
        return; // nobody is logged in to the desktop
    }
    let home = Home::new("held");
    let folder = home.folder.display();
    let server = home.folder.join("server");
    let script = format!(
        "#!/bin/sh\nmkdir '{folder}/held' 2>/dev/null && echo $$ > '{folder}/held/process' && exec sleep 100\nexec '{}' \"$@\"\n",
        env!("CARGO_BIN_EXE_sofya-server")
    );
    let turn = sofya_kernel::alone();
    fs::write(&server, script).unwrap();
    drop(turn);
    fs::set_permissions(&server, fs::Permissions::from_mode(0o700)).unwrap();
    let pane = home.open_with(&server, &["/bin/sh", "-c", "echo once >> runs; echo ready; sleep 100"], true);
    home.wait_to_see(pane, "ready");
    let held = fs::read_to_string(home.folder.join("held/process")).unwrap();
    let held = rustix::process::Pid::from_raw(held.trim().parse().unwrap()).unwrap();
    let end = Instant::now() + PATIENCE;
    while rustix::process::test_kill_process(held).is_ok() {
        assert!(Instant::now() < end, "it's still there, and would go on");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(home.folder.join("runs")).unwrap(), "once\n");
    let left = fs::read_dir(&home.folder).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap());
    let left: Vec<_> = left.filter(|name| name.contains("start")).collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_command_is_over_when_it_ends_and_never_before() {
    let home = Home::new("over");
    fs::write(
        home.folder.join(".zshrc"),
        "PS1='%% '\nunset HISTFILE\nzmodload zsh/zselect\nprecmd() { zselect -t 3 }\n",
    )
    .unwrap();
    let pane = home.open(&[]);
    for code in 0..20 {
        let line = format!("sleep 0.0{}; print {code} > there; (exit {code})", code % 5);
        assert_eq!(home.talk(pane).give(&line), Stop::Ended(code));
        assert_eq!(fs::read_to_string(home.folder.join("there")).unwrap().trim(), code.to_string());
    }
    for (line, stop) in
        [("true", Stop::Ended(0)), ("", Stop::Idle), ("no-such-thing", Stop::Ended(127)), ("kill -KILL $$", Stop::Gone)]
    {
        let mut talk = home.talk(pane);
        talk.ask_all(&[Request::Type(Box::new(line_of(line))), Request::Wait(Until::Stop)]);
        assert!(matches!(talk.hear(), Reply::Typed(_)));
        let how = match talk.next() {
            Some(Reply::Waited { how: How::Stopped(how), .. }) => how,
            None => Stop::Gone,
            other => panic!("{other:?}"),
        };
        assert_eq!(how, stop, "{line}");
    }
}

/// A wait that ends too early is worse than none, and it would be rare. So this tries many: at once, after a while,
/// with a slow prompt, and typed while the last one still runs.
#[test]
#[ignore = "two minutes, for just test-slow"]
fn five_hundred_waits_of_each_kind_and_none_is_early() {
    const SLOW: &str = "PS1='%% '\nunset HISTFILE\nzmodload zsh/zselect\nprecmd() { zselect -t 3 }\n\
                        late() { zselect -t 8 }\nprecmd_functions+=(late)\n";
    let waits = |home: &Home, pane, times, pause: &str, ahead: bool| {
        for number in 0..times {
            let code = number % 200;
            let mut talk = home.talk(pane);
            if ahead {
                let before = format!("sleep 0.{}; (exit 201)", number % 4);
                talk.write(Typing { awaited: false, ..line_of(&before) });
            }
            let line = format!("{pause} print {number} > there{pane}; (exit {code})");
            talk.write(Typing { awaited: !ahead, ..line_of(&line) });
            assert_eq!(talk.stop(), Stop::Ended(code), "{number} of {line}");
            let there = fs::read_to_string(home.folder.join(format!("there{pane}"))).unwrap();
            assert_eq!(there.trim(), number.to_string(), "{line}");
        }
    };
    let ends = |home: &Home, code: i32| {
        for number in 0..500 {
            let pane = home.open(&["/bin/sh", "-c", &format!("exit {code}")]);
            thread::sleep(Duration::from_millis(number % 20));
            // A pane that ended well may have left the list by now, and only then does the list say how it ended.
            let stream = home.list.knock(pane).unwrap();
            let how = stream.and_then(|stream| {
                let mut talk = Talk { stream, inbox: Inbox::default() };
                let mut bytes = vec![];
                pack(&Request::Hello(*VERSIONS.end()), &mut bytes).unwrap();
                pack(&Request::Wait(Until::Stop), &mut bytes).unwrap();
                talk.stream.write_all(&bytes).ok()?;
                talk.next()
            });
            match how {
                Some(Reply::Waited { how: How::Stopped(Stop::Ended(ended)), .. }) => assert_eq!(ended, code),
                Some(other) => panic!("{other:?}"),
                None => assert_eq!(home.list.end_of(pane).unwrap(), Some(code), "{number}"),
            }
            let _ = home.list.sleep(pane);
        }
    };
    let homes = ["w1", "w2"].map(Home::new);
    fs::write(homes[1].folder.join(".zshrc"), SLOW).unwrap();
    let others = ["w3", "w4"].map(Home::new);
    thread::scope(|scope| {
        for home in &homes {
            for pause in ["", "sleep 0.05;"] {
                scope.spawn(move || waits(home, home.open(&[]), 500, pause, false));
            }
            for _ in 0..5 {
                scope.spawn(move || waits(home, home.open(&[]), 100, "", true));
            }
        }
        for (home, code) in others.iter().zip([0, 3]) {
            scope.spawn(move || ends(home, code));
        }
    });
}

#[test]
fn a_command_typed_while_another_runs_is_waited_for_too() {
    let home = Home::new("ahead");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    let ahead = |line| Typing { awaited: false, ..line_of(line) };
    assert_eq!(talk.write(ahead("sleep 0.3")), Reply::Typed(1));
    assert_eq!(talk.write(ahead("sleep 0.3; print over > there; (exit 5)")), Reply::Typed(2));
    assert_eq!(talk.stop(), Stop::Ended(5));
    assert!(home.folder.join("there").exists());
}

#[test]
fn a_command_that_has_just_begun_may_be_about_to_end() {
    let home = Home::new("begins");
    let pane = home.open(&[]);
    let ahead = |line| Typing { awaited: false, ..line_of(line) };
    let mut talk = home.talk(pane);
    talk.write(ahead("sleep 0.5; print one >> there"));
    talk.ask(&Request::Follow);
    talk.details("a command that runs", |details| details.activity == Activity::Working);
    let mut other = home.talk(pane);
    assert_eq!(other.give("print two >> there"), Stop::Ended(0));
    assert_eq!(fs::read_to_string(home.folder.join("there")).unwrap(), "one\ntwo\n");

    other.write(ahead("sleep 60"));
    let start = Instant::now();
    assert!(matches!(other.write(line_of("true")), Reply::Failed(_)), "this one says nothing");
    assert!(start.elapsed() < Duration::from_secs(10));
}

#[test]
fn how_a_window_with_a_command_ended_is_known_before_and_after_it_goes() {
    let home = Home::new("ended");
    let pane = home.open(&["/bin/sh", "-c", "sleep 0.3"]);
    assert_eq!(home.talk(pane).stop(), Stop::Ended(0));
    let end = Instant::now() + PATIENCE;
    while home.list.has(pane).unwrap() {
        assert!(Instant::now() < end, "it never left the list");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(home.list.end_of(pane).unwrap(), Some(0));

    let pane = home.open(&["/bin/sh", "-c", "exit 3"]);
    let mut talk = home.talk(pane);
    assert_eq!((talk.stop(), talk.stop()), (Stop::Ended(3), Stop::Ended(3)), "it stays there");
    assert!(matches!(talk.write(line_of("x")), Reply::Failed(_)), "that would run it again");
    let again = Typing { steps: vec![Step::Key(enter())], anyway: true, awaited: false, ..line_of("") };
    assert_eq!(talk.write(again), Reply::Typed(1));
    assert_eq!(talk.stop(), Stop::Ended(3));
}

#[test]
fn an_agent_is_waited_for_by_what_it_says_and_its_answer_is_there() {
    let home = Home::new("agent");
    let pane = agent(&home);
    let mut talk = home.talk(pane);
    assert_eq!(talk.stop(), Stop::Idle, "it started");
    for line in ["one", "two"] {
        assert_eq!(talk.give(line), Stop::Done(String::new()));
        let screen = talk.capture(Part::Rows([Some(0), None]));
        assert!(screen.contains(&format!("answer to {line}")), "{screen}");
    }
    let blocked = Stop::Blocked { kind: "permission".into(), why: "let me".into() };
    assert_eq!(talk.give("ask"), blocked);
    assert!(matches!(talk.write(line_of("no")), Reply::Failed(_)), "that Enter would be an answer");
    let answer = Typing { anyway: true, ..line_of("three") };
    assert!(matches!(talk.write(answer), Reply::Typed(_)));
    assert_eq!(talk.stop(), Stop::Done(String::new()));
    assert_eq!(talk.give("quit"), Stop::Ended(4));
}

#[test]
fn whoever_follows_hears_what_goes_on() {
    let home = Home::new("follow");
    let pane = agent(&home);
    let mut talk = home.talk(pane);
    talk.ask(&Request::Follow);
    talk.details("rest", |details| details.activity == Activity::Stopped(Stop::Idle));
    assert!(matches!(home.talk(pane).write(line_of("one")), Reply::Typed(1)));
    talk.details("the end", |details| details.activity == Activity::Stopped(Stop::Done(String::new())));
}

#[test]
fn a_program_that_says_nothing_is_waited_for_by_what_it_prints() {
    let home = Home::new("silent");
    let pane = home.open(&["/bin/sh", "-c", "while read -r line; do sleep 0.2; echo \"got $line\"; done"]);
    let mut talk = home.talk(pane);
    assert!(matches!(talk.write(line_of("one")), Reply::Failed(_)), "nobody would say when it's done");
    assert!(matches!(talk.write(Typing { awaited: false, ..line_of("two") }), Reply::Typed(1)));
    talk.ask(&Request::Wait(Until::Text("got two".into())));
    assert!(matches!(talk.hear(), Reply::Waited { turn: 1, how: How::Appeared, .. }));
    assert!(!talk.capture(Part::Rows([None, None])).contains("one"));
    talk.ask(&Request::Capture(Capture { part: Part::Output, joined: false, colored: false }));
    assert!(matches!(talk.hear(), Reply::Failed(_)), "nobody marked where that begins");
}

#[test]
fn a_text_is_looked_for_only_since_the_last_enter() {
    let home = Home::new("text");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("print first"), Stop::Ended(0));
    assert_eq!(talk.capture(Part::Output), "first");
    assert!(matches!(talk.write(line_of("sleep 0.2; print an''other")), Reply::Typed(_)));
    talk.ask(&Request::Wait(Until::Text("first".into())));
    assert!(matches!(talk.hear(), Reply::Waited { how: How::Stopped(Stop::Ended(0)), .. }), "that was before");
    talk.ask(&Request::Wait(Until::Text("another".into())));
    assert!(matches!(talk.hear(), Reply::Waited { how: How::Appeared, .. }), "though it was there before this wait");
    assert_eq!(talk.give("seq 1 10; printf '\\033[H\\033[2J\\033[3J'; print ne''w"), Stop::Ended(0));
    assert_eq!(talk.capture(Part::Output), "new", "all that's left of it");
    talk.ask(&Request::Wait(Until::Text("new".into())));
    assert!(
        matches!(talk.hear(), Reply::Waited { how: How::Appeared, .. }),
        "that it's above the line typed says nothing"
    );
    assert_eq!(talk.give("seq 1 100"), Stop::Ended(0));
    let output = talk.capture(Part::Output);
    assert_eq!((output.lines().next(), output.lines().count()), (Some("1"), 100), "though most scrolled away");
    let last = talk.capture(Part::Rows([Some(-2), Some(0)]));
    assert_eq!(last.lines().count(), 3, "{last}");
}

/// People press Escape in an agent all day, to stop it.
#[test]
fn a_lone_escape_in_a_program_holds_nobody() {
    let home = Home::new("escape");
    let pane = agent(&home);
    let mut window = home.talk(pane);
    window.attach(SIZE);
    let mut talk = home.talk(pane);
    assert_eq!(talk.stop(), Stop::Idle);
    window.ask(&Request::Key(Key { code: "Escape".into(), ..enter() }));
    thread::sleep(Duration::from_millis(100));
    let quick = Typing { patience: Some(300), awaited: false, ..line_of("one") };
    assert!(matches!(talk.write(quick), Reply::Typed(_)));
}

/// The program reads one letter and never the rest, and the Enter waits for that.
#[test]
fn who_types_in_a_program_that_ends_meanwhile_is_told() {
    let home = Home::new("leaves");
    let pane = home.open(&["/bin/sh", "-c", "stty raw -echo; echo ready; dd bs=1 count=1 > /dev/null 2>&1; exit 3"]);
    let mut talk = home.talk(pane);
    talk.ask(&Request::Wait(Until::Text("ready".into())));
    talk.hear();
    let steps = vec![Step::Text("abc".into()), Step::Key(enter())];
    talk.stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let typed = talk.write(Typing { steps, awaited: false, anyway: true, ..line_of("") });
    assert!(matches!(typed, Reply::Failed(_)), "{typed:?}");
    assert_eq!(talk.stop(), Stop::Ended(3));
}

/// Some agents take an Enter that comes soon after a paste for one more line of it. This one is slow to read, and counts
/// from then on.
#[test]
fn an_enter_comes_well_after_the_text_was_read() {
    const TIMES: &str = r#"
zmodload zsh/datetime zsh/mathfunc; stty raw -echo; print -n 'ready\r\n'
for time in 1 2 3; do
    sleep 0.1; read -k 5; typeset -F read=$EPOCHREALTIME
    read -k 1; print -n "after $(( int((EPOCHREALTIME - read) * 1000) )) ms\r\n"
done
sleep 60
"#;
    let home = Home::new("enter-later");
    fs::write(home.folder.join("times"), TIMES).unwrap();
    let pane = home.open(&["/bin/zsh", "-f", "times"]);
    home.wait_to_see(pane, "ready");
    let mut times: Vec<u32> = (1..=3)
        .map(|time| {
            let typed = home.talk(pane).write(Typing { awaited: false, anyway: true, ..line_of("hello") });
            assert!(matches!(typed, Reply::Typed(_)), "{typed:?}");
            let end = Instant::now() + PATIENCE;
            loop {
                let all = home.talk(pane).capture(Part::Rows([None, None]));
                if let Some(line) = all.lines().filter_map(|line| line.strip_prefix("after ")).nth(time - 1) {
                    break line.trim_end_matches(" ms").parse().unwrap();
                }
                assert!(Instant::now() < end, "{all}");
                thread::sleep(Duration::from_millis(10));
            }
        })
        .collect();
    times.sort_unstable();
    assert!(times[1] > 80, "{times:?}, and a busy machine only holds one of them up");
}

#[test]
fn a_text_waits_while_somebody_has_a_line_begun() {
    let home = Home::new("begun");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    window.attach(SIZE);
    assert_eq!(home.talk(pane).give("true"), Stop::Ended(0));
    window.ask(&Request::Text("print by hand".into()));
    home.wait_to_see(pane, "print by hand");
    let mut other = home.talk(pane);
    assert_eq!(other.write(Typing { patience: Some(100), ..line_of("print by an agent") }), Reply::Held);
    other.ask(&Request::Type(Box::new(line_of("print by an agent"))));
    thread::sleep(Duration::from_millis(100));
    window.ask(&Request::Key(enter()));
    let typed = other.hear();
    assert!(matches!(typed, Reply::Typed(_)), "{typed:?}");
    assert_eq!(other.stop(), Stop::Ended(0));
    let screen = other.capture(Part::Rows([None, None]));
    let said = screen.lines().filter(|line| line.starts_with("by")).collect::<Vec<_>>();
    assert_eq!(said, ["by hand", "by an agent"], "{screen}");
}

#[test]
fn what_waits_for_its_turn_is_dropped_with_who_asked() {
    let home = Home::new("left");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    window.attach(SIZE);
    assert_eq!(home.talk(pane).give("true"), Stop::Ended(0));
    window.ask(&Request::Text("print mine >> there".into()));
    home.wait_to_see(pane, "print mine");
    let mut other = home.talk(pane);
    other.ask(&Request::Type(Box::new(line_of("print too late >> there"))));
    thread::sleep(Duration::from_millis(100));
    drop(other);
    thread::sleep(Duration::from_millis(100));
    window.ask(&Request::Key(enter()));
    assert_eq!(home.talk(pane).give("print last >> there"), Stop::Ended(0));
    assert_eq!(fs::read_to_string(home.folder.join("there")).unwrap(), "mine\nlast\n");
}

#[test]
fn texts_of_any_size_arrive_whole_and_none_in_another() {
    let home = Home::new("whole");
    let pane = home.open(&["/bin/sh", "-c", "stty -echo; echo ready; cat > got; sleep 100"]);
    let mut talk = home.talk(pane);
    talk.ask(&Request::Wait(Until::Text("ready".into())));
    assert!(matches!(talk.hear(), Reply::Waited { .. }));
    let text = |who: char| -> String {
        let line = |line| [who.to_string(), format!("{line} \"it's\" $(no) `nor this` \\ \t é\n")].join(" ");
        (0..8000).map(line).collect::<Vec<_>>().concat()
    };
    let typing = |who| Typing { steps: vec![Step::Paste(text(who))], awaited: false, ..line_of("") };
    thread::scope(|scope| {
        for who in ['a', 'b', 'c'] {
            let (home, typing) = (&home, typing(who));
            scope.spawn(move || assert!(matches!(home.talk(pane).write(typing), Reply::Typed(_))));
        }
    });
    talk.ask(&Request::Key(Key {
        ctrl: true,
        code: "KeyD".into(),
        plain: Some('d'),
        text: Some("d".into()),
        ..enter()
    }));
    let end = Instant::now() + PATIENCE;
    let wanted: usize = ['a', 'b', 'c'].map(|who| text(who).len()).iter().sum();
    let mut got = String::new();
    while got.len() < wanted && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
        got = fs::read_to_string(home.folder.join("got")).unwrap_or_default();
    }
    let mut order: Vec<char> = got.lines().filter_map(|line| line.chars().next()).collect();
    order.dedup();
    assert_eq!(order.len(), 3, "each in one piece");
    assert_eq!(got, order.into_iter().map(text).collect::<String>());
}

#[test]
fn two_agents_and_a_person_never_mix() {
    mix(&Home::new("mix"), 40);
}

#[test]
#[ignore = "twenty seconds, for just test-slow"]
fn two_agents_and_a_person_never_mix_in_many_messages() {
    mix(&Home::new("mix2"), 200);
}

fn mix(home: &Home, messages: usize) {
    let pane = home.open(&["/bin/sh", "-c", "stty -echo; echo ready; cat > got"]);
    let mut talk = home.talk(pane);
    talk.ask(&Request::Wait(Until::Text("ready".into())));
    assert!(matches!(talk.hear(), Reply::Waited { .. }));
    let mut window = home.talk(pane);
    window.attach(SIZE);
    let message = |who: &str, number| format!("{who} {number} first\n{who} {number} then the rest of it");
    let agents_left = AtomicUsize::new(2);
    let typed = thread::scope(|scope| {
        for who in ["one", "two"] {
            let agents_left = &agents_left;
            scope.spawn(move || {
                for number in 0..messages {
                    let typing = Typing { awaited: false, ..line_of(&message(who, number)) };
                    let typed = home.talk(pane).write(typing);
                    assert!(matches!(typed, Reply::Typed(_)), "{who} {number}: {typed:?}");
                }
                agents_left.fetch_sub(1, Ordering::Relaxed);
            });
        }
        let mut lines = 0;
        let end = Instant::now() + 2 * PATIENCE;
        while agents_left.load(Ordering::Relaxed) > 0 && Instant::now() < end {
            for letter in format!("person {lines}").chars() {
                window.ask(&Request::Text(letter.into()));
                thread::sleep(Duration::from_millis(3));
            }
            window.ask(&Request::Key(enter()));
            lines += 1;
            thread::sleep(Duration::from_millis(15));
        }
        lines
    });
    let end = Instant::now() + PATIENCE;
    let mut got = String::new();
    while got.lines().count() < 4 * messages + typed && Instant::now() < end {
        thread::sleep(Duration::from_millis(20));
        got = fs::read_to_string(home.folder.join("got")).unwrap();
    }
    for (who, wanted) in [("one", messages), ("two", messages)] {
        let place = |number| got.find(&format!("{}\n", message(who, number)));
        let places = (0..wanted).map(place).collect::<Option<Vec<_>>>();
        assert!(places.is_some_and(|places| places.is_sorted()), "each of {who}'s is whole, and in order");
    }
    let person: Vec<_> = got.lines().filter(|line| line.starts_with("person")).collect();
    assert_eq!(person, (0..typed).map(|line| format!("person {line}")).collect::<Vec<_>>());
    assert!(typed > 10, "the person had their turns: {typed}");
    assert_eq!(got.lines().count(), 4 * messages + typed, "and there's nothing else");
}

#[test]
fn the_commands_leave_the_window_and_its_size_alone() {
    let home = Home::new("alone");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    window.attach(Size { cols: 101, rows: 31, ..SIZE });
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("stty size"), Stop::Ended(0));
    assert_eq!(talk.capture(Part::Output), "31 101");
    window.ask(&Request::Find([0, 0]));
    loop {
        match window.hear() {
            Reply::Taken => panic!("the window lost its shell"),
            Reply::Link(_) => break,
            _ => {}
        }
    }
}

#[test]
fn a_zsh_that_marks_its_commands_is_the_one_of_its_user() {
    let home = Home::new("zsh");
    let own = home.folder.join(".zshenv");
    fs::write(&own, "FROM_ZSHENV=yes\nalias local=false typeset=false print=false\n").unwrap();
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\nFROM_ZSHRC=yes\n").unwrap();
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    let line = "echo $FROM_ZSHENV $FROM_ZSHRC ${ZDOTDIR-none} ${SOFYA_ZDOTDIR-none}; env | grep -c ZDOTDIR";
    assert_eq!(talk.give(line), Stop::Ended(1), "grep finds none");
    assert_eq!(talk.capture(Part::Output), "yes yes none none\n0");
}

/// As when the row of tabs comes and goes: the shell finds the size that it had, and draws nothing.
#[test]
fn a_prompt_is_still_there_after_a_size_that_came_and_went() {
    let home = Home::new("prompt");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols, rows| Size { cols, rows, ..SIZE };
    window.attach(size(100, 30));
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("echo before"), Stop::Ended(0));
    for (cols, rows) in [(100, 29), (60, 30)] {
        for time in 0..3 {
            talk.see_prompt();
            for size in [size(cols, rows), size(100, 30)] {
                window.ask(&Request::Resize(size));
            }
            thread::sleep(Duration::from_millis(700)); // or it's only on its way
            let screen = talk.capture(Part::Rows([None, None]));
            assert!(screen.trim_end().ends_with("\n%"), "{cols}x{rows}, {time}: {screen}");
        }
    }
}

/// As when somebody closes a panel right after an Enter.
#[test]
fn a_prompt_is_still_there_after_a_size_that_came_with_enter() {
    let home = Home::new("enter");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols, rows| Size { cols, rows, ..SIZE };
    window.attach(size(100, 30));
    let mut talk = home.talk(pane);
    // As in many a shell: it has read the line, and hasn't said yet that it runs.
    assert_eq!(talk.give("preexec() { sleep 0.1 }"), Stop::Ended(0));
    for time in 0..4 {
        let line = format!("echo {time}{time}");
        window.ask(&Request::Text(line.clone()));
        home.wait_to_see(pane, &line);
        window.ask(&Request::Key(enter()));
        thread::sleep(Duration::from_millis(30));
        window.ask(&Request::Resize(size(if time % 2 == 0 { 60 } else { 100 }, 30)));
        thread::sleep(Duration::from_millis(700));
        let screen = talk.capture(Part::Rows([None, None]));
        assert!(screen.trim_end().ends_with(&format!("% {line}\n{time}{time}\n%")), "{screen}");
    }
}

/// A shell may take long between reading a line and saying that it runs, as with a hook that looks something up, or
/// on a busy machine. It draws nothing again then, so nothing of it may be erased.
#[test]
fn a_line_is_still_there_after_a_size_that_came_while_its_shell_was_slow_to_run_it() {
    let home = Home::new("slow");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols| Size { cols, rows: 30, ..SIZE };
    window.attach(size(100));
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("preexec() { sleep 0.9 }"), Stop::Ended(0));
    window.ask(&Request::Text("echo kept".into()));
    home.wait_to_see(pane, "echo kept");
    window.ask(&Request::Key(enter()));
    thread::sleep(Duration::from_millis(30));
    window.ask(&Request::Resize(size(60)));
    home.wait_to_see(pane, "\nkept\n%");
    let screen = talk.capture(Part::Rows([None, None]));
    assert!(screen.trim_end().ends_with("% echo kept\nkept\n%"), "{screen}");
    // The size waited for the shell, and is there once that said that it runs the line.
    assert_eq!(talk.give("stty size"), Stop::Ended(0));
    home.wait_to_see(pane, "\n30 60\n");
}

/// A shell of somebody else, inside, whose prompt has a mark and nothing more. It never says that it runs a line, so
/// a size waits for it as for any that says nothing, and its command has it: late, the size would also erase all that
/// the command printed until then.
#[test]
fn a_size_is_not_late_for_a_shell_inside_whose_marks_tell_of_prompts_alone() {
    let home = Home::new("inside");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols| Size { cols, rows: 30, ..SIZE };
    window.attach(size(100));
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("true"), Stop::Ended(0));
    window.ask(&Request::Text("PS1=$'%{\\e]133;A\\a%}other%# ' zsh -f".into()));
    window.ask(&Request::Key(enter()));
    home.wait_to_see(pane, "\nother%");
    window.ask(&Request::Text("sleep 1.5; stty size; echo over".into()));
    home.wait_to_see(pane, "echo over");
    window.ask(&Request::Key(enter()));
    thread::sleep(Duration::from_millis(30));
    window.ask(&Request::Resize(size(60)));
    home.wait_to_see(pane, "\nover\n");
    let screen = talk.capture(Part::Rows([None, None]));
    assert!(screen.contains("30 60\nover\n"), "{screen}");
}

/// A shell that hasn't read its line yet didn't end its row: the cursor is after what was typed. The longer wait is
/// for a word that comes after that, and not for a shell that is busy or stopped.
#[test]
fn a_size_waits_no_longer_for_a_shell_that_has_not_read_its_line() {
    let home = Home::new("unread");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols| Size { cols, rows: 30, ..SIZE };
    window.attach(size(100));
    let mut talk = home.talk(pane);
    let shell = home.folder.join("shell");
    assert_eq!(talk.give(&format!("echo $$ > {}", shell.display())), Stop::Ended(0));
    let shell = fs::read_to_string(shell).unwrap();
    let signal = |name: &str| {
        let sent = std::process::Command::new("kill").args([name, shell.trim()]).status();
        assert!(sent.unwrap().success());
    };
    window.ask(&Request::Text("stty size; echo over".into()));
    home.wait_to_see(pane, "echo over");
    signal("-STOP");
    window.ask(&Request::Key(enter()));
    thread::sleep(Duration::from_millis(30));
    window.ask(&Request::Resize(size(60)));
    thread::sleep(Duration::from_secs(1));
    signal("-CONT");
    home.wait_to_see(pane, "\nover\n");
    let screen = talk.capture(Part::Rows([None, None]));
    assert!(screen.contains("30 60\nover\n"), "the size was there before the shell went on: {screen}");
}

/// A key of the line editor may ask something, under the line, and take the Enter that answers it: the row ended,
/// and the shell runs nothing. It shows its prompt again, so the size waits no longer for a word, and the next command
/// has it.
#[test]
fn a_size_waits_no_longer_once_the_line_editor_took_the_enter_for_itself() {
    let home = Home::new("asks");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols| Size { cols, rows: 30, ..SIZE };
    window.attach(size(100));
    let mut talk = home.talk(pane);
    // Slow to draw again, so that the row is seen as it ended.
    let asks = "asks() { print; read -k 1; sleep 0.2; zle reset-prompt }; zle -N asks; bindkey '^X' asks";
    assert_eq!(talk.give(asks), Stop::Ended(0));
    window.ask(&Request::Key(Key { ctrl: true, code: "KeyX".into(), plain: Some('x'), text: None, ..enter() }));
    thread::sleep(Duration::from_millis(300));
    window.ask(&Request::Key(enter()));
    thread::sleep(Duration::from_millis(30));
    window.ask(&Request::Resize(size(60)));
    thread::sleep(Duration::from_millis(1200));
    window.ask(&Request::Text("stty size; echo over".into()));
    window.ask(&Request::Key(enter()));
    home.wait_to_see(pane, "\nover\n");
    let screen = talk.capture(Part::Rows([None, None]));
    assert!(screen.contains("30 60\nover\n"), "{screen}");
}

#[test]
fn a_command_runs_with_the_size_that_came_before_it() {
    let home = Home::new("before");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols| Size { cols, ..SIZE };
    window.attach(size(100));
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("echo before"), Stop::Ended(0));
    for cols in 101..121 {
        window.ask(&Request::Resize(size(cols)));
        window.ask(&Request::Text("stty size".into()));
        window.ask(&Request::Key(enter()));
        home.wait_to_see(pane, &format!("{} {cols}", SIZE.rows));
    }
    let screen = talk.capture(Part::Rows([None, None]));
    assert_eq!(screen.matches("% stty size").count(), 20, "{screen}");
}

#[test]
fn a_shell_has_one_prompt_after_the_width_changes() {
    let home = Home::new("width");
    let pane = home.open(&[]);
    let mut window = home.talk(pane);
    let size = |cols| Size { cols, ..SIZE };
    window.attach(size(102));
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("seq 1 5"), Stop::Ended(0));
    let long = format!("print {}", "x".repeat(114));
    let going_on = "for each in 1 2; do\nprint this";
    for (line, wanted) in [(long.as_str(), vec![format!("% {long}")]), (going_on, vec![])] {
        talk.see_prompt();
        window.ask(&Request::Text(if line == going_on { line.replace('\n', "\r") } else { line.into() }));
        home.wait_to_see(pane, line.lines().last().unwrap());
        thread::sleep(Duration::from_millis(500));
        let before = talk.capture(Part::Rows([None, None]));
        for cols in [146, 102, 146, 90, 102] {
            window.ask(&Request::Resize(size(cols)));
            thread::sleep(Duration::from_millis(400));
        }
        // A prompt too many stays, and one that is missing may be on its way.
        let (end, mut after) = (Instant::now() + PATIENCE, talk.capture(Part::Rows([None, None])));
        while after != before && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
            after = talk.capture(Part::Rows([None, None]));
        }
        assert_eq!(after, before);
        assert!(wanted.iter().all(|line| after.contains(line)), "{after}");
        assert!(after.contains("% seq 1 5\n1\n2\n3\n4\n5\n%"), "{after}");
        window.ask(&Request::Key(Key { ctrl: true, code: "KeyC".into(), plain: Some('c'), text: None, ..enter() }));
    }
}
