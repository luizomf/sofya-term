//! The server as a window sees it: over its socket, from another process.

#![expect(clippy::panic, clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    cell::Cell,
    env,
    fs::{self, DirBuilder, File},
    io,
    net::Shutdown,
    ops::RangeInclusive,
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::UnixStream,
    },
    path::{Path, PathBuf},
    process::{self, Child, Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process, test_kill_process};
use sofya_panes::{List, Pane, Place};
use sofya_wire::{
    ALTERNATE, Act, Action, Button, Colors, DIRECT, Frame, Inbox, Key, Matches, Notice, Picture, Pointer, Progress,
    Reply, Request, Scroll, Seek, Size, Span, State, Status, UNSEEN, VERSIONS, pack,
};

#[path = "session/ahead.rs"]
mod ahead;
#[path = "session/asks.rs"]
mod asks;
#[path = "session/echo.rs"]
mod echo;
#[path = "session/files.rs"]
mod files;
#[path = "session/killed.rs"]
mod killed;
#[cfg(target_os = "linux")]
#[path = "session/left.rs"]
mod left;
#[path = "session/scrolled.rs"]
mod scrolled;

const SIZE: Size = Size { cols: 40, rows: 10, cell: [10, 20] };
const PATIENCE: Duration = Duration::from_secs(10);

struct Server {
    process: Child,
    home: PathBuf,
    list: List,
    place: Place,
}

impl Server {
    fn start(name: &str, command: &[&str]) -> Self {
        Self::start_as(name, command, |_| {})
    }

    fn start_as(name: &str, command: &[&str], prepare: impl FnOnce(&mut Command)) -> Self {
        // bash may say on a Mac that it couldn't put a job in its group, and that would be on the screen.
        let has_jobs = command.iter().any(|word| word.contains("set -m") || *word == "-ic");
        let is_quiet = command.iter().any(|word| word.contains("exec 2</dev/tty") || word.contains("exec 2>/dev/null"));
        assert!(is_quiet || !has_jobs, "begin that script with `exec 2</dev/tty`");
        // Short: a socket's path has at most 104 bytes.
        let home = PathBuf::from("/tmp").join(format!("sofya-{name}-{}", process::id()));
        DirBuilder::new().mode(0o700).create(&home).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_sofya-server"));
        server.args(["--pane", "7"]).args(command).env("SOFYA_STATE_DIR", &home).stdin(Stdio::null());
        // Not the home of whoever runs this, where a shell would write its history. Nor is it written here, since the
        // folder goes away as the shell ends.
        server.env("HOME", &home).env("HISTFILE", "/dev/null");
        prepare(&mut server);
        let list = List::at(&home).unwrap();
        let place = list.place(7);
        fs::write(&place.file, "{}").unwrap();
        let process = server.spawn().unwrap();
        Self { process, home, list, place }
    }

    /// Waits for the file `said`, which a script writes in its home after something that no window shows.
    fn until_it_said(&self) {
        let end = Instant::now() + PATIENCE;
        while !self.home.join("said").exists() {
            assert!(Instant::now() < end, "it said nothing");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn knock(&self) -> UnixStream {
        let end = Instant::now() + PATIENCE;
        loop {
            match UnixStream::connect(&self.place.socket) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(PATIENCE)).unwrap();
                    return stream;
                }
                Err(error) => assert!(Instant::now() < end, "nobody answers: {error}"),
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// A connection that hasn't said yet what it is.
    fn stranger(&self) -> Window {
        let mut window =
            Window { stream: self.knock(), inbox: Inbox::default(), frame: Frame::default(), clipboard: None };
        window.ask(&Request::Hello(*VERSIONS.end()));
        window
    }

    fn window(&self) -> Window {
        let mut window = self.stranger();
        window.ask(&attach());
        window
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

fn at_home(server: &mut Command) {
    let home = server.get_envs().find(|(name, _)| *name == "SOFYA_STATE_DIR").and_then(|(_, home)| home);
    server.current_dir(PathBuf::from(home.unwrap()));
}

/// Not the shell of whoever runs the tests.
fn plain_shell(server: &mut Command) {
    server.env("SHELL", "/bin/sh");
}

fn attach() -> Request {
    Request::Attach { size: SIZE, colors: Box::new(colors()) }
}

const fn colors() -> Colors {
    Colors { foreground: [1; 3], background: [2; 3], cursor: [3; 3], palette: [[4; 3]; 16] }
}

struct Window {
    stream: UnixStream,
    inbox: Inbox,
    frame: Frame,
    clipboard: Option<String>,
}

impl Window {
    fn ask(&mut self, request: &Request) {
        let mut bytes = vec![];
        pack(request, &mut bytes).unwrap();
        io::Write::write_all(&mut self.stream, &bytes).unwrap();
    }

    fn type_in(&mut self, text: &str) {
        self.ask(&Request::Text(text.into()));
    }

    fn press(&mut self, code: &str, letter: Option<char>) {
        let (code, ctrl, text) = (code.into(), letter.is_some(), letter.map(String::from));
        let key = Key { code, action: Action::Press, shift: false, ctrl, alt: false, plain: letter, text };
        self.ask(&Request::Key(key));
    }

    fn point(&mut self, col: i32, row: i32, act: Act) {
        let at = [col * 10 + 9, row * 20 + 10];
        self.ask(&Request::Pointer(Pointer { act, at, shift: false, ctrl: false, alt: false }));
    }

    fn copied(&mut self) -> String {
        loop {
            match self.hear().expect("the server is there") {
                Reply::Clipboard(text) => return text,
                Reply::Screen(screen) => self.frame.apply(*screen),
                other => panic!("not a copy, but {other:?}"),
            }
        }
    }

    /// The next reply, or None once the server is gone. An error when it says nothing for as long as the socket waits.
    fn listen(&mut self) -> io::Result<Option<Reply>> {
        loop {
            if let Some(reply) = self.inbox.take().unwrap() {
                return Ok(Some(reply));
            }
            if !self.inbox.fill(&mut self.stream)? {
                return Ok(None);
            }
        }
    }

    fn hear(&mut self) -> Option<Reply> {
        self.listen().unwrap_or_else(|error| panic!("{error}, and the screen says:\n{}", self.frame.text()))
    }

    fn see(&mut self, wanted: &str) {
        self.wait(|screen| screen.contains(wanted), wanted);
    }

    fn wait(&mut self, done: impl Fn(&str) -> bool, wanted: &str) {
        self.until(|frame| done(&frame.text()), wanted);
    }

    /// A server that went silent ends this as one that goes on without it does: with what was `wanted`, which tells one
    /// `see` of a test from the next, and how many screens came meanwhile.
    fn until(&mut self, done: impl Fn(&Frame) -> bool, wanted: &str) {
        let (began, mut screens) = (Instant::now(), 0);
        while !done(&self.frame) {
            let never = |frame: &Frame| {
                let (seconds, text) = (began.elapsed().as_secs(), frame.text());
                format!("{wanted:?} never came in {seconds} s and {screens} screens; the screen says:\n{text}")
            };
            assert!(began.elapsed() < PATIENCE, "{}", never(&self.frame));
            match self.listen() {
                Ok(Some(Reply::Screen(screen))) => {
                    screens += 1;
                    self.frame.apply(*screen);
                }
                Ok(Some(Reply::Pixels { picture, size, pixels })) => self.frame.collect(picture, size, &pixels),
                Ok(Some(Reply::Clipboard(text))) => self.clipboard = Some(text),
                Ok(Some(Reply::Scrolled(scrolled))) => self.frame.scrolled = scrolled,
                Ok(other) => panic!("{wanted:?} never came, but {other:?}; the screen says:\n{}", self.frame.text()),
                Err(error) => panic!("{error}: {}", never(&self.frame)),
            }
        }
    }
}

fn files(server: &Server) -> Vec<String> {
    let files = fs::read_dir(server.list.folder()).unwrap();
    files.map(|file| file.unwrap().file_name().into_string().unwrap()).collect()
}

const fn sh(script: &str) -> [&str; 3] {
    ["/bin/sh", "-c", script]
}

#[test]
fn a_program_outlives_the_window_and_the_next_one_finds_the_screen_as_it_was() {
    let server = Server::start("outlive", &["/bin/sh"]);
    let mut first = server.window();
    first.type_in("PS1='$ '; clear; echo \"Olá 👋\"\r");
    first.wait(|screen| screen.starts_with("Olá 👋\n$"), "the greeting, and a prompt after it");
    // It counts, so the right answer tells that it's the same shell.
    first.type_in("n=0; echo now; while read -r word; do n=$((n+1)); echo \"$word number $n\"; done\r");
    first.see("\nnow"); // a shell may drop what is typed before that
    first.type_in("line\r");
    first.see("line number 1");
    let before = first.frame.text();
    drop(first); // as when the app is killed: the kernel closes the socket

    let mut second = server.window();
    second.wait(|screen| screen == before, "the same screen");
    second.type_in("line\r");
    second.see("line number 2");
}

#[test]
fn what_is_printed_with_no_window_is_there_later() {
    let server = Server::start("away", &sh("echo ready; read -r _; sleep 0.3; echo later; sleep 60"));
    let mut window = server.window();
    window.see("ready");
    window.type_in("\r");
    drop(window);
    thread::sleep(Duration::from_millis(600));
    server.window().see("later");
}

/// As when a link from another machine is cut too early. Clients that only look don't keep it awake.
#[test]
fn a_pane_that_no_window_came_to_see_sleeps_again() {
    let mut left = Server::start("no-window", &sh("echo > began; sleep 60"));
    let mut looks = watcher(&left);
    drop(left.knock());
    let mut again = vec![];
    pack(&Request::Watch, &mut again).unwrap();
    let slow = Server::start("comes-late", &sh("echo ready; sleep 60"));
    let mut window = slow.stranger();
    let end = Instant::now() + PATIENCE;
    let how = loop {
        if let Some(how) = left.process.try_wait().unwrap() {
            break how;
        }
        assert!(Instant::now() < end, "it's still there");
        drop(UnixStream::connect(&left.place.socket)); // as each command that lists the panes
        let _ = io::Write::write_all(&mut looks.stream, &again); // it may have just left
        thread::sleep(Duration::from_millis(10));
    };
    assert!(how.success(), "so that whoever was starting it tries again");
    while looks.hear().is_some() {}
    assert!(left.list.has(7).unwrap() && left.list.knock(7).unwrap().is_none() && !left.home.join("began").exists());
    thread::sleep(Duration::from_secs(1));
    // A window says first that it watches, and its size a moment later. Until now this only was there.
    window.ask(&Request::Watch);
    thread::sleep(Duration::from_secs(1));
    window.ask(&attach());
    let _ = status(&mut window, "its shell", |status| status.shell.is_some());
}

#[test]
fn only_the_user_can_reach_the_socket() {
    let server = Server::start("private", &sh("echo ready; sleep 60"));
    server.window().see("ready"); // it's ready to be reached a moment before it has these permissions
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&server.place.socket), 0o600);
    assert_eq!(mode(server.place.socket.parent().unwrap()), 0o700);
}

#[test]
fn a_second_server_leaves_the_first_alone() {
    let server = Server::start("twice", &sh("echo first; sleep 60"));
    let mut window = server.window();
    window.see("first");
    let second = Command::new(env!("CARGO_BIN_EXE_sofya-server"))
        .args(["--pane", "7", "/bin/echo", "second"])
        .env("SOFYA_STATE_DIR", &server.home)
        .env("HOME", &server.home)
        .status()
        .unwrap();
    assert!(second.success());
    drop(window);
    server.window().see("first");
}

#[test]
fn a_window_from_another_version_is_told_so() {
    let server = Server::start("version", &sh("echo hello; sleep 60"));
    let _window = server.window();
    let mut stranger = server.stranger();
    stranger.ask(&Request::Hello(VERSIONS.end() + 1));
    assert!(matches!(stranger.hear(), Some(Reply::Refused(_))));
    let mut rude = Window { stream: server.knock(), ..server.stranger() };
    rude.ask(&attach());
    assert_eq!(rude.hear(), None, "it has to say its version first");
}

#[test]
fn an_older_window_goes_on_with_a_newer_server() {
    let server = Server::start("older", &sh("printf 'hello\\033[?25l'; sleep 60"));
    for version in VERSIONS {
        let mut older = server.stranger();
        let said = fs::read_to_string(&server.place.lock).unwrap();
        let said: Vec<u32> =
            said.lines().next().unwrap().split(' ').skip(1).map(|number| number.parse().unwrap()).collect();
        assert_eq!(said, [*VERSIONS.start(), *VERSIONS.end()]);
        older.ask(&Request::Hello(version));
        older.ask(&attach());
        older.until(|frame| frame.cursor.is_none() && frame.caret == Some([5, 0]), "a hidden cursor");
    }
}

fn status(watcher: &mut Window, wanted: &str, done: impl Fn(&Status) -> bool) -> Status {
    let end = Instant::now() + PATIENCE;
    loop {
        assert!(Instant::now() < end, "it never came to be {wanted}");
        match watcher.hear().expect("the server is there") {
            Reply::Status(status) if done(&status) => return *status,
            _ => {}
        }
    }
}

fn watcher(server: &Server) -> Window {
    let mut watcher = server.stranger();
    watcher.ask(&Request::Watch);
    watcher
}

#[test]
fn whoever_watches_hears_how_the_shell_is_and_sees_nothing_of_it() {
    // The shell of Alpine asks where the cursor is, and loses what is typed before the answer. It doesn't ask when
    // there's input already.
    let server = Server::start_as("watch", &sh("read -r _; exec /bin/sh"), at_home);
    let mut watcher = watcher(&server);
    assert_eq!(status(&mut watcher, "there", |_| true), Status::default(), "nothing runs before there's a window");
    let mut window = server.window();
    let now = status(&mut watcher, "running", |status| status.shell.is_some() && status.shown);
    assert_eq!(now.folder.map(PathBuf::from), Some(server.home.canonicalize().unwrap()));
    window.type_in("\rPS1=; cd /; printf '\\033]2;a title\\a'; sleep 100\r");
    // On some systems busybox is all of these programs.
    let in_sleep = |status: &Status| [["sleep"], ["busybox"]].iter().any(|one| status.programs == one);
    let now = status(&mut watcher, "in a sleep", |status| in_sleep(status) && status.title == "a title");
    assert_eq!((now.folder, now.shown, now.printed), (Some("/".into()), true, false));
    window.ask(&Request::Detach);
    let _ = status(&mut watcher, "out of sight", |status| !status.shown);
    watcher.press("KeyC", Some('c'));
    let now = status(&mut watcher, "back at the shell", |status| status.printed && status.programs != ["sleep"]);
    assert!(!now.shown, "it showed the Control C to nobody");
    window.ask(&attach());
    let _ = status(&mut watcher, "seen again", |status| status.shown && !status.printed);
}

/// The server looks for half a second after something is printed or typed.
#[test]
fn whoever_comes_to_watch_hears_of_what_was_done_in_silence() {
    let script = r#"printf ready; while [ ! -e go ]; do sleep 0.1; done; cd /; : > "$OLDPWD/there"; exec sleep 100"#;
    let server = Server::start_as("silence", &sh(script), at_home);
    let mut window = server.window();
    window.see("ready");
    thread::sleep(Duration::from_millis(1500)); // it no longer looks
    fs::write(server.home.join("go"), "").unwrap();
    let end = Instant::now() + PATIENCE;
    while !server.home.join("there").exists() {
        assert!(Instant::now() < end, "it never went there");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(status(&mut watcher(&server), "there", |_| true).folder, Some("/".into()));
}

#[test]
fn a_window_that_comes_or_leaves_is_known_at_once() {
    let server = Server::start_as("shown", &["/bin/sh"], at_home);
    let mut window = server.window();
    let _ = status(&mut watcher(&server), "running", |status| status.shell.is_some() && status.shown);
    for _ in 0..10 {
        for (request, shown) in [(Request::Detach, false), (attach(), true)] {
            window.ask(&request);
            assert_eq!(status(&mut watcher(&server), "there", |_| true).shown, shown);
        }
    }
}

/// A window decides by this where a key goes. An older one wouldn't know the message, and hang up.
#[test]
fn whoever_watches_hears_of_the_alternate_screen_if_its_version_has_a_word_for_it() {
    let script =
        r"printf ready; read -r _; printf '\033[?1049h'; read -r _; printf '\033[?1049l\033]2;over\007'; sleep 60";
    let server = Server::start("alternate", &sh(script));
    let mut older = server.stranger();
    older.ask(&Request::Hello(ALTERNATE - 1));
    older.ask(&Request::Watch);
    let mut newer = watcher(&server);
    let mut window = server.window();
    window.see("ready");
    let mut heard = vec![];
    let mut over = false;
    while !over {
        match newer.hear().expect("the server is there") {
            Reply::Alternate(alternate) => {
                heard.push(alternate);
                window.type_in("\r");
            }
            Reply::Status(status) => over = status.title == "over",
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(heard, [false, true, false]);
    let mut late = watcher(&server);
    assert!(std::iter::from_fn(|| late.hear()).take(2).any(|reply| reply == Reply::Alternate(false)), "at first too");
    let mut over = false;
    while !over {
        match older.hear().expect("the server is there") {
            Reply::Status(status) => over = status.title == "over",
            other => panic!("{other:?}, which version 1 didn't have"),
        }
    }
}

/// By this a window tells an agent at the end of an ssh from a tmux there, which needs Control B. So whatever may be a tmux
/// has to count as one.
#[test]
fn whoever_watches_hears_when_an_agent_has_the_screen_itself() {
    const REPORT: &str = r"\033]7501;state=working:app=claude-code\a";
    const WHOLE: &str = r"\033[?1049h";
    let agent = format!(r"{WHOLE}\033[>5u{REPORT}");
    // Each begins where the one before it ended.
    let steps = [
        (agent.clone(), true, "an agent"),
        (WHOLE.into(), false, "it was killed, and a tmux began"),
        (REPORT.into(), true, "it only came back from an editor"),
        (r"\033]7501;state=clear\a".into(), false, "it takes the report back"),
        (REPORT.into(), true, "and has another"),
        (r"\033[?1049l".into(), false, "it left the whole screen"),
        (agent.clone(), true, "another"),
        (r"\033[>q".into(), false, "it was killed, and something began that keeps off the whole screen"),
        (agent.clone(), true, "a third"),
        (r"\033]7501;state=working:app=zellij\a".into(), false, "zellij, which reports by itself"),
        (agent.clone(), true, "a fourth"),
        (r"\033[<9u".into(), false, "what tmux passes on, if it's told to: it has no such keys"),
        (agent, true, "a fifth"),
        (r"\033]133;A\a".into(), false, "it was killed, and a shell has a prompt there"),
    ];
    let prints = steps.each_ref().map(|(prints, ..)| format!("read -r _; printf '{prints}'")).join("; ");
    let prints = format!(r"{prints}; read -r _; printf '\033]2;over\a'");
    let server = Server::start("direct", &sh(&format!("printf ready; {prints}; sleep 60")));
    let mut older = server.stranger();
    older.ask(&Request::Hello(DIRECT - 1));
    older.ask(&Request::Watch);
    let mut watcher = watcher(&server);
    let mut window = server.window();
    window.see("ready");
    for (prints, wanted, what) in steps {
        window.type_in("\r");
        let said = loop {
            if let Reply::Direct(direct) = watcher.hear().expect("the server is there") {
                break direct;
            }
        };
        assert_eq!(said, wanted, "{what}: {prints}");
    }
    window.type_in("\r");
    let mut over = false;
    while !over {
        match older.hear().expect("the server is there") {
            Reply::Status(status) => over = status.title == "over",
            Reply::Alternate(_) => {}
            other => panic!("{other:?}, which version 7 didn't have"),
        }
    }
}

/// The leader may be a script that runs the program that matters.
#[test]
fn a_status_names_all_the_programs_in_front() {
    let server = Server::start("programs", &sh("exec 2</dev/tty; set -m; sh -c 'cat /etc/hosts -; :'; :"));
    let _window = server.window();
    let shell = |name: &str| ["sh", "bash", "dash", "busybox", "zsh"].contains(&name);
    // It prints something once it's there, which makes the server look, however late it began.
    let shows = |name: &str| ["cat", "busybox"].contains(&name);
    let both = |programs: &[String]| matches!(programs, [first, second] if shell(first) && shows(second));
    status(&mut watcher(&server), "in both", |status| both(&status.programs));
}

/// A client asks the kernel for the arguments of the program, such as the host of an `ssh`.
#[test]
fn a_program_right_after_one_that_looks_the_same_is_told_too() {
    let server = Server::start("alike", &["/bin/sh"]);
    let mut window = server.window();
    let mut watcher = watcher(&server);
    let runs = |status: &Status| [["cat"], ["busybox"]].iter().any(|one| status.programs == one);
    // They print something, as an ssh does, since that's what makes the server look.
    window.type_in("cat /etc/hosts -; cat /etc/hosts -\r");
    status(&mut watcher, "there", runs);
    window.type_in("\u{4}");
    status(&mut watcher, "told of the next one", runs);
}

#[test]
fn a_bell_with_no_window_reaches_those_who_watch() {
    let script =
        r"stty raw -echo; printf ready; while :; do dd bs=1 count=1 2>/dev/null >&2; printf '\a\033]9;news\a'; done";
    let server = Server::start("ring-away", &sh(script));
    let (mut window, mut watcher) = (server.window(), watcher(&server));
    window.see("ready");
    window.type_in("x");
    assert_eq!([call(&mut window), call(&mut window)], [Reply::Bell, news()]);
    window.ask(&Request::Detach);
    let _ = status(&mut watcher, "out of sight", |status| status.shell.is_some() && !status.shown);
    watcher.type_in("x");
    let mut heard = vec![];
    while heard.len() < 3 {
        match watcher.hear().expect("the server is there") {
            Reply::Status(status) => heard.extend(status.rang.then_some(Reply::Status(Box::default()))),
            other => heard.push(other),
        }
    }
    assert_eq!(heard, [Reply::Bell, news(), Reply::Status(Box::default())]);
    window.ask(&attach());
    let _ = status(&mut watcher, "seen", |status| status.shown && !status.rang);
}

fn news() -> Reply {
    Reply::Notice(Notice { title: String::new(), body: "news".into() })
}

#[test]
fn a_window_that_lost_its_shell_to_another_may_have_it_back() {
    let server = Server::start("taken", &sh("stty raw -echo; echo ready; cat"));
    let mut first = server.window();
    first.see("ready");
    let mut second = server.window();
    second.see("ready");
    assert_eq!(call(&mut first), Reply::Taken);
    second.type_in("one");
    second.see("one");
    first.ask(&attach());
    first.see("one");
    assert_eq!(call(&mut second), Reply::Taken);
    first.type_in("two");
    first.see("onetwo");
    first.ask(&attach());
    first.type_in("three");
    first.see("onetwothree");
}

/// As when an ssh carries the messages, which holds megabytes of them.
#[test]
fn a_window_that_says_which_screens_it_took_has_few_on_their_way() {
    let server = Server::start("unseen", &sh("while printf x; do sleep 0.01; done"));
    let mut window = server.stranger();
    window.ask(&Request::Seen);
    window.ask(&attach());
    for _ in 0..UNSEEN {
        assert!(matches!(window.hear(), Some(Reply::Screen(_))));
    }
    window.stream.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let has_more = window.inbox.take::<Reply>().unwrap().is_some() || window.inbox.fill(&mut window.stream).is_ok();
    assert!(!has_more, "no more of them");
    window.ask(&Request::Seen);
    assert!(window.inbox.fill(&mut window.stream).unwrap(), "and then another one");
}

/// As a script does to what it starts with `&`. The shell starts no program, since a Control C at that moment may reach
/// neither.
#[test]
fn control_c_works_though_who_started_the_server_ignores_it() {
    let server = Server::start_as("deaf", &sh("trap 'echo over' INT; printf ready; read -r _; read -r _"), |server| {
        let mut deaf = Command::new("/bin/sh");
        deaf.args(["-c", "trap '' INT; exec \"$0\" \"$@\""]).arg(server.get_program()).args(server.get_args());
        deaf.envs(server.get_envs().filter_map(|(name, value)| Some((name, value?)))).stdin(Stdio::null());
        *server = deaf;
    });
    let mut window = server.window();
    window.see("ready");
    window.press("KeyC", Some('c'));
    window.see("over");
}

#[test]
fn the_server_leaves_with_the_shell() {
    let mut server = Server::start("leave", &sh("read -r _"));
    let mut window = server.window();
    window.type_in("\r");
    while window.hear().is_some() {}
    assert!(server.process.wait().unwrap().success());
    assert!(!server.place.socket.exists());
}

#[test]
fn a_pane_whose_shell_ended_leaves_the_list_and_one_that_was_killed_sleeps_in_it() {
    let mut server = Server::start("well", &sh("sleep 0.3"));
    drop(server.window());
    server.process.wait().unwrap();
    assert_eq!(files(&server), [""; 0], "nothing is left of it");
    for (end, kept) in [("exit 3", false), ("kill -9 $$", true)] {
        let mut server = Server::start_as("ends", &[], plain_shell);
        let mut window = server.window();
        window.see("$");
        window.type_in(&format!("sleep 0.3; {end}\r"));
        // Or it would leave with the window, before the line was typed. A long prompt breaks the line in two.
        window.wait(|screen| screen.replace('\n', "").contains("$ sleep"), "what was typed");
        drop(window);
        server.process.wait().unwrap();
        assert_eq!(server.place.file.exists(), kept, "{end}");
    }
}

/// A Mac that is turned off ends the two a moment apart, and many programs then give the code of success.
#[test]
fn a_shell_that_ends_just_before_its_server_is_made_to_leaves_its_pane_asleep() {
    for script in ["read -r _", "trap 'exit 0' TERM; kill $$; sleep 9"] {
        let mut server = Server::start("just", &sh(script));
        let mut window = server.window();
        window.type_in("\r");
        while window.hear().is_some() {}
        assert!(server.list.read().unwrap().is_empty() && server.place.file.exists(), "out of sight, but there");
        kill_process(Pid::from_child(&server.process), Signal::TERM).unwrap();
        server.process.wait().unwrap();
        assert_eq!(server.list.read().unwrap().len(), 1, "{script}");
        let place = server.place.file.with_file_name("7.json");
        let mut next = Command::new(env!("CARGO_BIN_EXE_sofya-server"));
        next.args(["--pane", "7", "sleep", "9"]).env("SOFYA_STATE_DIR", &server.home).env("HOME", &server.home);
        next.stdin(Stdio::null());
        server.process = next.spawn().unwrap();
        drop(server.window());
        let pane = server.list.read().unwrap().remove(0);
        assert_eq!((pane.ended, place.exists()), (None, true), "and it wakes like any other");
    }
}

#[test]
fn a_shell_goes_on_while_somebody_else_has_the_list() {
    let server = Server::start_as("busy", &[], |server| {
        plain_shell(server);
        at_home(server);
    });
    let turn = File::create(server.home.join("list.lock")).unwrap();
    turn.lock().unwrap();
    let (mut window, started) = (server.window(), Instant::now());
    for number in 0..5 {
        window.type_in(&format!("cd /usr; echo $(({number} + 70))\r"));
        window.see(&format!("{}", number + 70));
        thread::sleep(Duration::from_millis(400)); // until the server looks where the shell is
    }
    assert!(started.elapsed() < Duration::from_secs(5), "it waited: {:?}", started.elapsed());
    let folder = || server.list.read().unwrap().remove(0).folder;
    assert_eq!(folder(), None);
    drop(turn);
    let end = Instant::now() + PATIENCE;
    while folder() != Some("/usr".into()) {
        assert!(Instant::now() < end, "it never wrote it down: {:?}", folder());
        thread::sleep(Duration::from_millis(10));
    }
}

/// Holds whoever changes the list in the middle of that, as a slow disk does: the file of another pane is a pipe, and
/// reading it waits until somebody writes there. Nobody else can read the list meanwhile.
fn hold_the_list(server: &Server) -> PathBuf {
    let pipe = server.list.place(8).file;
    assert!(Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    pipe
}

/// Lets them go on, and leaves no pipe to the next reader.
fn let_go(pipe: &Path) {
    let mut file = File::options().write(true).open(pipe).unwrap();
    fs::remove_file(pipe).unwrap();
    io::Write::write_all(&mut file, b"{}").unwrap();
}

/// Whoever writes the list waits until the disk has it, and a busy disk once took longer for that than a program left
/// its words on the screen.
#[test]
fn a_disk_that_is_slow_to_take_the_list_holds_neither_the_screen_nor_the_keys() {
    let server = Server::start("slow-disk", &sh("printf ready; cat"));
    let pipe = hold_the_list(&server);
    let mut window = server.window();
    window.see("ready");
    // The first one is being written, the next one waits, and there's no room for the last one.
    for cols in [50, 60] {
        thread::sleep(Duration::from_millis(1100)); // the writer gets one a second
        window.ask(&Request::Resize(Size { cols, ..SIZE }));
    }
    thread::sleep(Duration::from_millis(1100));
    window.type_in("typed\r");
    window.see("typed\ntyped");
    let_go(&pipe);
    let size = || server.list.read().unwrap().remove(0).size;
    let end = Instant::now() + PATIENCE;
    while size() != Some([60, 10]) {
        assert!(Instant::now() < end, "it ends at {:?}", size());
        thread::sleep(Duration::from_millis(10));
    }
}

/// The server itself writes the list then, for longer than it would wait for anybody else who does.
#[test]
fn a_pane_leaves_the_list_however_long_the_disk_takes() {
    let mut server = Server::start_as("slow-end", &sh("printf ready; read -r _"), |server| {
        let home = PathBuf::from(server.get_envs().find(|(name, _)| *name == "HOME").unwrap().1.unwrap());
        server.stderr(File::create(home.join("complaints")).unwrap());
    });
    let complaints = File::open(server.home.join("complaints")).unwrap();
    let pipe = hold_the_list(&server);
    let mut window = server.window();
    window.see("ready");
    window.type_in("\r");
    thread::sleep(Duration::from_secs(6));
    let_go(&pipe);
    let end = Instant::now() + PATIENCE;
    let status = loop {
        if let Some(status) = server.process.try_wait().unwrap() {
            break status;
        }
        assert!(Instant::now() < end, "it's still there");
        thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(io::read_to_string(complaints).unwrap(), "");
    assert!(status.success() && !server.place.file.exists());
}

/// It takes these to wake it.
#[test]
fn the_list_knows_where_a_shell_is_and_how_large_and_forgets_nothing_else() {
    let server = Server::start_as("kept", &[], |server| {
        plain_shell(server);
        at_home(server);
    });
    let pane = || server.list.read().unwrap().remove(0);
    fs::write(&server.place.file, r#"{"session": "a", "order": 3, "later": [1], "folder": "/no/such/folder"}"#)
        .unwrap();
    let kept = |done: &dyn Fn(&Pane) -> bool| {
        let end = Instant::now() + PATIENCE;
        while !done(&pane()) {
            assert!(Instant::now() < end, "{:?}", pane());
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!((pane().session.as_str(), pane().order), ("a", 3));
        assert!(fs::read_to_string(&server.place.file).unwrap().contains("later"), "a newer build's");
    };
    let mut window = server.window();
    kept(&|pane| pane.size == Some([40, 10]));
    assert_eq!(pane().folder, Some("/no/such/folder".into()), "it may be there the next time");
    window.type_in("cd /usr\r");
    kept(&|pane| pane.folder == Some("/usr".into()));
    window.ask(&Request::Resize(Size { cols: 50, ..SIZE }));
    kept(&|pane| pane.size == Some([50, 10]));
    server.list.remove(7).unwrap();
    window.type_in("cd /\r");
    thread::sleep(Duration::from_millis(1500));
    assert!(!server.place.file.exists(), "nobody brings it back");
}

#[test]
fn a_server_for_a_pane_that_is_not_in_the_list_does_not_start() {
    let server = Server::start("nobody", &sh("sleep 60"));
    let mut other = Command::new(env!("CARGO_BIN_EXE_sofya-server"));
    other.args(["--pane", "8"]).env("SOFYA_STATE_DIR", &server.home).env("HOME", &server.home);
    let other = other.output().unwrap();
    assert_eq!(String::from_utf8_lossy(&other.stderr), "sofya-server: there's no pane %8\n");
}

/// As a command opens one while its user is elsewhere.
#[test]
fn with_a_size_a_program_starts_before_there_is_a_window() {
    let script = "stty size > size; echo \"$SOFYA_PANE\" > pane; echo ready; sleep 60";
    let server = Server::start_as("sized", &sh(script), |server| {
        let command: Vec<_> = server.get_args().skip(2).map(ToOwned::to_owned).collect();
        let mut sized = Command::new(server.get_program());
        sized.args(["--pane", "7", "--size", "90x20"]).args(command);
        sized.envs(server.get_envs().filter_map(|(name, value)| Some((name, value?)))).stdin(Stdio::null());
        *server = sized;
        at_home(server);
    });
    let end = Instant::now() + PATIENCE;
    while !fs::read_to_string(server.home.join("pane")).is_ok_and(|pane| pane == "%7\n") {
        assert!(Instant::now() < end, "it never started");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read_to_string(server.home.join("size")).unwrap(), "20 90\n");
    server.window().see("ready");
}

/// As an ssh does with no network yet.
#[test]
fn a_command_that_failed_stays_until_its_user_decides() {
    let script = "echo \"$(cat tries)x\" > tries; printf '\\033[?1049h\\033[?1003h\\033[>1u'; cat tries; exit 7";
    let mut server = Server::start_as("again", &sh(script), at_home);
    let mut window = server.window();
    window.see("sh ended with status 7");
    drop(window);
    let mut window = server.window();
    window.see("sh ended with status 7");
    let tries = || fs::read_to_string(server.home.join("tries")).unwrap();
    assert_eq!(tries(), "x\n", "it doesn't try again by itself, nor for a new window");
    window.point(3, 3, Act::Move); // the program that asked for the mouse is gone
    window.press("Enter", None);
    let end = Instant::now() + PATIENCE;
    while tries() != "xx\n" {
        assert!(Instant::now() < end, "Enter did nothing");
        thread::sleep(Duration::from_millis(10));
    }
    window.wait(|screen| screen.matches("status 7").count() == 2, "the second failure");
    assert!(server.place.file.exists(), "it comes back if the Mac is turned off now");
    window.press("KeyD", Some('d'));
    while window.hear().is_some() {}
    server.process.wait().unwrap();
    assert!(!server.place.file.exists(), "its user is done with it");
}

/// On a Mac, writing to a PTY whose program is gone fails, and that once closed the window with the reason in it.
#[test]
fn whoever_types_on_as_a_program_ends_sees_how_it_ended() {
    for round in 0..20 {
        let script = "stty raw -echo; echo ready; dd bs=1 count=30 > /dev/null 2>&1; exit 7";
        let server = Server::start(&format!("types-on-{round}"), &sh(script));
        let mut window = server.window();
        window.see("ready");
        let mut hand = window.stream.try_clone().unwrap();
        let mut letter = vec![];
        pack(&Request::Text("a".into()), &mut letter).unwrap();
        let hand = thread::spawn(move || {
            for _ in 0..300 {
                if io::Write::write_all(&mut hand, &letter).is_err() {
                    return; // the server left, which the window hears too
                }
                thread::sleep(Duration::from_micros(50));
            }
        });
        window.see("ended with status 7");
        hand.join().unwrap();
    }
}

#[test]
fn a_window_hears_that_a_shell_did_not_start_and_why() {
    let mut server = Server::start_as("absent", &[], |server| {
        server.env("SHELL", "/no/such/shell");
    });
    let mut window = server.window();
    let Some(Reply::Refused(reason)) = window.hear() else { panic!("no reason came") };
    assert!(reason.starts_with("/no/such/shell") && reason.contains("No such file"), "{reason}");
    assert_eq!(window.hear(), None);
    assert!(!server.process.wait().unwrap().success());
    assert!(server.place.file.exists(), "nobody ended it, and it may start the next time");
}

#[test]
fn a_failure_is_told_below_the_last_one() {
    let server = Server::start("below", &sh("echo one; exit 7"));
    let mut window = server.window();
    window.see("status 7");
    window.press("Enter", None);
    window.wait(|screen| screen.matches("status 7").count() == 2, "another failure");
    let screen = window.frame.text();
    assert_eq!(screen.lines().filter(|line| *line == "one").count(), 2, "nothing written over:\n{screen}");
}

/// It may be on a disk that isn't there yet.
#[test]
fn a_command_that_did_not_start_stays_too() {
    let server = Server::start("missing", &["/no/such/program"]);
    server
        .window()
        .wait(|screen| screen.replace('\n', "").contains("/no/such/program didn't start: No such file"), "why");
}

#[test]
fn the_program_starts_with_the_size_of_the_window() {
    let server = Server::start("size", &sh("stty size; sleep 60"));
    server.window().see("10 40");
}

/// The loop ends with the server, since a hangup that comes while it starts a program may be lost.
#[test]
fn a_resize_reaches_the_program_and_the_screen() {
    let server =
        Server::start("resize", &sh("trap 'stty size' WINCH; echo ready; while kill -0 $PPID; do sleep 0.05; done"));
    let mut window = server.window();
    window.see("ready");
    window.ask(&Request::Resize(Size { cols: 30, rows: 6, ..SIZE }));
    window.see("6 30");
    assert_eq!((window.frame.cols, window.frame.cells.len()), (30, 180));
}

#[test]
fn a_program_that_asks_who_we_are_gets_an_answer() {
    let server = Server::start("who", &sh("stty raw -echo; printf '\\033[c'; head -c 12 | tr '\\033' E; sleep 60"));
    server.window().see("E[?62;22;52c"); // with colors and a clipboard
}

/// Neovim chooses its colors by this.
#[test]
fn a_program_knows_whether_the_window_is_light_and_hears_when_that_changes() {
    let script = "stty raw -echo; printf '\\033[?996n\\033[?2031h'; head -c 9 | tr '\\033' E; \
                  head -c 9 | tr '\\033' E; sleep 60";
    let server = Server::start("scheme", &sh(script));
    server.window().see("E[?997;2n");
    let colors = Colors { foreground: [2; 3], background: [1; 3], ..colors() };
    let mut window = server.stranger();
    window.ask(&Request::Attach { size: SIZE, colors: Box::new(colors) });
    window.see("E[?997;1n");
}

/// It never turned off the reports of the theme, the size and the focus.
#[test]
fn a_shell_hears_nothing_that_a_program_that_died_asked_for() {
    // With `set -m` each program is a job, as in an interactive shell. It needs a terminal in the place of the errors, and
    // this one can't be written to: on a Mac bash now and then complains there that it can't make a job, and still does.
    // `head` would read more than the byte it's asked for.
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m
        sh -c 'printf "\033[?1004;2031;2048h\r\nasked"; until [ "$(dd bs=1 count=1 2>/dev/null)" = q ]; do :; done'
        printf '\r\nprompt '; read -r line; set +m; printf %s "$line" | tr '\033' E; sleep 60"#;
    let server = Server::start("reports", &sh(script));
    let mut window = server.window();
    window.see("asked");
    window.ask(&Request::Text("q".into()));
    window.see("prompt");
    let mut window = server.stranger();
    let colors = Colors { foreground: [2; 3], background: [1; 3], ..colors() };
    window.ask(&Request::Attach { size: SIZE, colors: Box::new(colors) });
    window.ask(&Request::Resize(Size { cols: 50, ..SIZE }));
    window.ask(&Request::Focus(false));
    window.type_in("typed\n");
    window.see("prompt typed");
}

#[test]
fn the_program_after_one_that_died_still_hears_what_it_asked_for() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m
        sh -c 'printf "\033[?1004h\r\nasked"; dd bs=1 count=1 2>/dev/null >&2'
        sh -c 'printf "\033[?1004h\r\nagain "; head -c 3 | tr "\033" E; sleep 60'"#;
    let server = Server::start("reports-again", &sh(script));
    let mut window = server.window();
    window.see("asked");
    window.ask(&Request::Text("q".into()));
    window.see("again");
    window.ask(&Request::Focus(false));
    window.see("again E[O");
}

/// The earlier one was stopped and is then killed, or leaves a child running for a while.
#[test]
fn a_program_goes_on_hearing_what_it_asked_for_when_one_from_before_ends() {
    let stopped = r#"sh -c 'printf "\033[?1004h\r\nasked"; dd bs=1 count=1 2>/dev/null >&2; kill -STOP $$'
        first=$(jobs -p); (sleep 1; kill -9 $first) &"#;
    let leaves = r#"sh -c 'printf "\033[?1004h\r\nasked"; dd bs=1 count=1 2>/dev/null >&2; sleep 1 &'"#;
    for (name, first) in [("stopped", stopped), ("leaves", leaves)] {
        let script = format!(
            r#"stty raw -echo; exec 2</dev/tty; set -m
            {first}
            stty raw -echo # which the shell undid for the one that stopped
            sh -c 'printf "\033[?1004h\r\nagain "; head -c 3 | tr "\033" E; sleep 60'
            :"# // or the shell would become its last program
        );
        // Only an interactive shell goes on when a program is stopped.
        let server = Server::start(&format!("reports-{name}"), &["/bin/sh", "-ic", &script]);
        let mut window = server.window();
        window.see("asked");
        window.type_in("q");
        window.see("again");
        thread::sleep(Duration::from_millis(1500)); // until nothing is left of the first
        window.ask(&Request::Focus(false));
        window.see("again E[O");
    }
}

#[test]
fn a_shell_inside_another_hears_nothing_that_a_program_that_died_asked_for() {
    let inner = r#"set -m; printf inner; read -r _ # by itself, as a shell does at its prompt
        sh -c 'printf "\r\nanother "; sleep .3' # which is in front right before the one that asks
        sh -c 'printf "\033[?1004h\r\nasked"; dd bs=1 count=1 2>/dev/null >&2'
        printf "\r\nprompt "; read -r line; set +m; printf %s "$line" | tr "\033" E; sleep 60"#;
    let server = Server::start_as(
        "reports-inner",
        &sh(r#"stty raw -echo; exec 2</dev/tty; set -m; sh -c "$INNER"; :"#),
        |server| {
            server.env("INNER", inner);
        },
    );
    let mut window = server.window();
    window.see("inner");
    window.type_in("\n");
    window.see("asked");
    window.type_in("q");
    window.see("prompt");
    window.ask(&Request::Focus(false));
    window.type_in("typed\n");
    window.see("prompt typed");
}

/// The first is stopped in one shell and killed later, while the second runs in a shell inside that one.
#[test]
fn a_shell_inside_another_hears_nothing_though_one_that_asked_before_was_outside() {
    let inner = r#"set -m; stty raw -echo; printf "\033[H\033[2Jinner"; read -r _
        (until [ -e go ]; do sleep 0.05; done; kill -9 $FIRST; printf gone) &
        sh -c 'printf "\033[?1004h\033[H\033[2Jagain "; head -c 3 | tr "\033" E'
        printf "\r\nprompt "; read -r line; set +m; printf %s "$line" | tr "\033" E; sleep 60"#;
    let outer = r#"stty raw -echo; exec 2</dev/tty; set -m
        sh -c 'printf "\033[?1004h\r\nasked"; dd bs=1 count=1 2>/dev/null >&2; kill -STOP $$'
        FIRST=$(jobs -p) sh -c "$INNER"; :"#;
    let server = Server::start_as("reports-outside", &["/bin/sh", "-ic", outer], |server| {
        at_home(server);
        server.env("INNER", inner);
    });
    let mut window = server.window();
    window.see("asked");
    window.type_in("q");
    window.see("inner");
    window.type_in("\n");
    window.see("again");
    fs::write(server.home.join("go"), "").unwrap();
    window.see("gone");
    thread::sleep(Duration::from_millis(300)); // until the outer shell has noticed
    window.ask(&Request::Focus(false));
    window.see("E[O");
    window.see("prompt");
    window.ask(&Request::Focus(false));
    window.type_in("typed\n");
    window.see("prompt typed");
}

/// No process group is in front when the server hears of it: the shell hasn't taken its terminal back.
#[test]
fn a_shell_hears_nothing_that_a_program_that_died_at_once_asked_for() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; echo $$ > shell; printf ready; dd bs=1 count=1 2>/dev/null >&2; sleep 0.5
        sh -c 'kill -STOP $PPID; printf "\033[?1004h\r\nasked"; echo > done'
        printf '\r\nprompt '; read -r line; set +m; printf %s "$line" | tr '\033' E; sleep 60"#;
    let server = Server::start_as("reports-at-once", &sh(script), at_home);
    let signal = |process: u32, signal| {
        let process = i32::try_from(process).ok().and_then(Pid::from_raw).unwrap();
        kill_process(process, signal).unwrap();
    };
    let mut window = server.window();
    window.see("ready");
    window.type_in("q");
    thread::sleep(Duration::from_millis(100)); // it has to reach the shell
    signal(server.process.id(), Signal::STOP);
    let end = Instant::now() + PATIENCE;
    while !server.home.join("done").exists() {
        assert!(Instant::now() < end, "it never asked");
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(200)); // until it's gone
    signal(server.process.id(), Signal::CONT);
    window.see("asked");
    let shell = fs::read_to_string(server.home.join("shell")).unwrap();
    signal(shell.trim().parse().unwrap(), Signal::CONT);
    window.see("prompt");
    window.ask(&Request::Focus(false));
    window.type_in("typed\n");
    window.see("prompt typed");
}

/// One that asked and ended at once is taken for the shell, until the next one ends.
#[test]
fn what_nobody_was_seen_to_ask_for_ends_with_the_next_program() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf '\033[?1004h\r\nasked'; dd bs=1 count=1 2>/dev/null >&2
        sh -c 'printf "\r\nnext "; dd bs=1 count=1 2>/dev/null >&2'
        printf '\r\nprompt '; read -r line; set +m; printf %s "$line" | tr '\033' E; sleep 60"#;
    let server = Server::start("reports-unseen", &sh(script));
    let mut window = server.window();
    window.see("asked");
    window.type_in("q");
    window.see("next");
    window.type_in("q");
    window.see("prompt");
    window.ask(&Request::Focus(false));
    window.type_in("typed\n");
    window.see("prompt typed");
}

/// As fish does at each prompt.
#[test]
fn a_shell_hears_what_it_asked_for_itself() {
    let script = r#"stty raw -echo; exec 2</dev/tty; set -m; printf '\033[?1004hfirst'; head -c 3 | tr '\033' E
        printf '\033[?1004l'; sh -c 'printf "\r\nprogram "; dd bs=1 count=1 2>/dev/null >&2'
        printf '\033[?1004h\r\nsecond '; IFS= read -r -n 3 heard; set +m; printf %s "$heard" | tr '\033' E; sleep 60"#;
    let server = Server::start("reports-own", &sh(script));
    let mut window = server.window();
    window.see("first");
    window.ask(&Request::Focus(false));
    window.see("firstE[O");
    window.type_in("q");
    window.see("second");
    window.ask(&Request::Focus(false));
    window.see("second E[O");
}

/// Programs that draw pictures ask for the pixels.
#[test]
fn a_program_that_asks_for_the_size_gets_it_and_hears_when_it_changes() {
    let script = "stty raw -echo; printf '\\033[14t\\033[16t\\033[18t'; head -c 32 | tr '\\033' E; \
                  printf '\\r\\n\\033[?2048h'; head -c 19 | tr '\\033' E; \
                  printf '\\r\\n'; head -c 17 | tr '\\033' E; sleep 60";
    let server = Server::start("ask-size", &sh(script));
    let mut window = server.window();
    window.see("E[4;200;400tE[6;20;10tE[8;10;40t");
    window.see("E[48;10;40;200;400t");
    window.ask(&Request::Resize(Size { cols: 38, rows: 6, cell: [5, 10] }));
    window.see("E[48;6;38;60;190t");
}

/// On both screens, and after a reset, which must not turn images off.
#[test]
fn a_program_that_asks_whether_we_draw_images_hears_yes() {
    let ask = "\\033_Gi=31,a=q,s=1,v=1,f=24,t=d;AAAA\\033\\\\";
    let script = format!(
        "stty raw -echo; for before in '' '\\033[?1049h' '\\033c' '\\033[?1049h'; do printf \"$before\"; \
         printf '{ask}'; head -c 12 | tr '\\033' E; done; printf ' done'; sleep 60"
    );
    let server = Server::start("images", &sh(&script));
    let mut window = server.window();
    window.see("done");
    assert_eq!(window.frame.text().trim(), "E_Gi=31;OKE\\ done");
}

fn picture(frame: &Frame) -> Option<&Picture> {
    frame.pictures.get(&frame.placements.first()?.picture)
}

#[test]
fn an_image_reaches_each_window_whole_and_goes_when_it_is_deleted() {
    // Red and blue, in PNG.
    const PIXELS: &str =
        "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAIAAAB7QOjdAAAADUlEQVR4nGP4zwAE/wEHAAH/4iOeWQAAAABJRU5ErkJggg==";
    let script =
        format!("printf '\\033_Ga=T,f=100,q=2;{PIXELS}\\033\\\\'; read x; printf '\\033_Ga=d\\033\\\\'; sleep 60");
    let server = Server::start("image", &sh(&script));
    let shown = |window: &Window| picture(&window.frame).map(|picture| (picture.size, picture.pixels.to_vec()));
    let red_and_blue = Some(([2, 1], vec![255, 0, 0, 255, 0, 0, 255, 255]));
    let mut window = server.window();
    window.until(|frame| picture(frame).is_some(), "an image");
    assert_eq!(shown(&window), red_and_blue);
    window.type_in("more");
    window.see("more");
    assert_eq!(shown(&window), red_and_blue, "it isn't sent again");
    let another = Server::start("another-image", &sh(&script));
    let mut tab = another.window();
    tab.until(|frame| picture(frame).is_some(), "an image");
    let number = |window: &Window| window.frame.placements[0].picture;
    assert_ne!(number(&window), number(&tab), "the tabs of a window share what it draws with");
    drop(window);
    let mut window = server.window();
    window.until(|frame| picture(frame).is_some(), "an image");
    assert_eq!(shown(&window), red_and_blue, "to one that comes later");
    window.type_in("\r");
    window.until(|frame| frame.placements.is_empty(), "no image");
}

#[test]
fn a_file_that_would_hold_whoever_opens_it_is_refused() {
    // On a Mac, mktemp alone doesn't look at $TMPDIR.
    let script = "stty raw -echo; d=$(mktemp -d ${TMPDIR:-/tmp}/sofya-XXXXXX); mkfifo $d/pipe; printf abc > $d/tty-graphics-protocol; \
                  ask() { printf '\\033_Ga=q,i=1,t=%s,f=24,s=1,v=1;%s\\033\\' $1 $(printf $2 | base64); \
                  IFS= read -r -d '\\' answer; printf '%s\\r\\n' \"${answer#?}\"; }; \
                  for file in pipe tty-graphics-protocol; do ask f $d/$file; ask t $d/$file; done; \
                  ls $d; rm -r $d; echo done; sleep 60";
    let server = Server::start("pipe", &sh(script));
    let mut window = server.window();
    window.see("done");
    let text = window.frame.text();
    assert_eq!(text.matches("unsupported medium").count(), 2, "{text}");
    assert_eq!(text.matches("_Gi=1;OK").count(), 2, "a real one is still read: {text}");
    assert!(!text.contains("tty-graphics-protocol"), "and deleted, when it's said to be temporary: {text}");
}

#[test]
fn a_large_image_comes_from_a_file_in_pieces_and_cmd_k_takes_it_away() {
    // More than the library allows by default, which also applies to the other screen and after a reset.
    let script = "f=$(mktemp); head -c 16000000 /dev/zero | tr '\\0' a > $f; \
                  printf '\\033[?1049h\\033_Ga=T,f=32,s=2000,v=2000,t=f,q=2;%s\\033\\\\' $(printf $f | base64); \
                  read x; printf '\\033c'; echo reset; read x; \
                  printf '\\033_Ga=T,f=32,s=2000,v=2000,t=f,q=2;%s\\033\\\\' $(printf $f | base64); \
                  read x; rm $f; sleep 60";
    let server = Server::start("large-image", &sh(script));
    let mut window = server.window();
    window.until(|frame| picture(frame).is_some(), "an image");
    window.type_in("\r");
    window.see("reset");
    assert!(picture(&window.frame).is_none());
    window.type_in("\r");
    window.until(|frame| picture(frame).is_some(), "an image");
    let found = picture(&window.frame).unwrap();
    assert_eq!((found.size, found.pixels.len()), ([2000, 2000], 16_000_000));
    assert!(found.pixels.iter().all(|byte| *byte == b'a'));
    window.type_in("\r");
    window.ask(&Request::Clear);
    window.until(|frame| frame.placements.is_empty(), "no image");
}

/// The memory of a process, in millions of bytes. On a Mac, `ps` also counts what it has given back and nobody has
/// taken yet.
fn weight(process: u32) -> u64 {
    let process = process.to_string();
    let (program, arguments, unit) = if cfg!(target_os = "macos") {
        ("/usr/bin/footprint", ["-f", "bytes", "-p", &process], 1)
    } else {
        ("ps", ["-o", "rss=", "-p", &process], 1024)
    };
    let said = String::from_utf8(Command::new(program).args(arguments).output().unwrap().stdout).unwrap();
    let after = said.split_once("Footprint: ").map_or(&*said, |(_, after)| after);
    let bytes = after.split_whitespace().next().and_then(|number| number.parse::<u64>().ok());
    bytes.unwrap_or_else(|| panic!("no number: {said}")) * unit / 1_000_000
}

fn weighs(server: &Server, wanted: RangeInclusive<u64>, when: &str) {
    let end = Instant::now() + PATIENCE;
    loop {
        let now = weight(server.process.id());
        if wanted.contains(&now) {
            return;
        }
        assert!(Instant::now() < end, "{now} MB {when}, and not {wanted:?}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Whoever looks at a few images shouldn't have a terminal of 300 MB for the rest of the day. This shows ten of 16 MB,
/// more than once.
#[test]
fn the_memory_of_images_comes_back_when_they_go() {
    let draw = "for i in 1 2 3 4 5 6 7 8 9 10; do \
                printf '\\033[H\\033_Ga=T,i=%s,f=32,s=2000,v=2000,t=f,C=1,q=2;%s\\033\\\\' $i $(printf $HOME/image | base64 | tr -d '\\n'); done";
    let alone = format!("printf '\\033[?1049h'; {draw}; read x");
    let script = format!(
        "head -c 16000000 /dev/zero | tr '\\0' a > $HOME/image; echo first; read x; \
         for time in 1 2; do {draw}; read x; printf '\\033[H\\033[2J\\033[3J'; echo erased; read x; done; \
         sh -c \"$ALONE; printf '\\033[?1049l'\"; echo left; read x; \
         sh -c \"$ALONE; kill -9 \\$\\$\"; printf '\\033[?1049l'; echo killed; read x; sleep 60"
    );
    let server = Server::start_as("weight", &sh(&script), |server| {
        server.env("ALONE", alone).env("MallocLargeCache", "0"); // as the app does
    });
    let mut window = server.window();
    let many = 160..=260;
    window.see("first");
    let few = 0..=weight(server.process.id()) + 40; // an allocator may keep some of it
    for _ in 0..2 {
        window.type_in("\r");
        window.until(|frame| frame.pictures.len() == 10, "ten images");
        weighs(&server, many.clone(), "with ten images");
        window.type_in("\r");
        window.see("erased");
        weighs(&server, few.clone(), "once they were erased");
    }
    for how in ["left", "killed"] {
        window.type_in("\r");
        window.until(|frame| frame.pictures.len() == 10, "ten images");
        weighs(&server, many.clone(), "with ten on the other screen");
        window.type_in("\r");
        window.see(how);
        weighs(&server, few.clone(), how);
    }
}

/// All in one read, as from a quick program.
#[test]
fn what_goes_with_the_other_screen_is_not_of_the_first() {
    let script = "red() { printf '\\033_Ga=T,i=%s,f=24,s=1,v=1,C=1,q=2;/wAA\\033\\\\' $1; }; \
                  all=$(red 1; printf '\\033[1m\\033[4;7Hone\\033[?1049h\\033[2;2H'; red 2; printf '\\033[?1049l two'); \
                  printf %s \"$all\"; sleep 60";
    let server = Server::start("two-screens", &sh(script));
    let mut window = server.window();
    window.see("      one two");
    assert!(window.frame.placements.len() == 1 && picture(&window.frame).is_some());
    let line = window.frame.rows().nth(3).unwrap();
    assert!(line[6..13].iter().all(|cell| cell.look.bold), "its cursor is as it was: {line:?}");
}

#[test]
fn an_image_that_moves_goes_on_by_itself() {
    let script = "printf '\\033_Ga=T,i=1,f=24,s=1,v=1,q=2;/wAA\\033\\\\\\033_Ga=f,i=1,f=24,s=1,v=1,z=40,q=2;AAD/\\033\\\\'; \
                  printf '\\033_Ga=a,i=1,r=1,z=40,s=3,v=1,q=2\\033\\\\'; sleep 60";
    let server = Server::start("moving-image", &sh(script));
    let mut window = server.window();
    for color in [[255, 0, 0, 255], [0, 0, 255, 255], [255, 0, 0, 255]] {
        window.until(|frame| picture(frame).is_some_and(|picture| *picture.pixels == color), "the next picture");
    }
}

/// Programs choose how to draw by this, and tmux what to pass on.
#[test]
fn a_program_that_asks_our_name_gets_it() {
    let server = Server::start("name", &sh("stty raw -echo; printf '\\033[>q'; head -c 30 | tr '\\033' E; sleep 60"));
    server.window().see("EP>|ghostty 1.4.0 (sofya 0");
    let ask = "stty raw -echo; printf '\\033P+q544e\\033\\\\'; head -c 40 | tr '\\033' E; sleep 60";
    Server::start("term", &sh(ask)).window().see("EP1+r544E=787465726D2D323536636F6C6F72"); // in hexadecimal
}

#[test]
fn more_typing_than_the_pty_holds_neither_blocks_nor_gets_lost() {
    let server =
        Server::start("typing", &sh("stty raw -echo; echo ready; sleep 0.3; head -c 200000 | wc -c; sleep 60"));
    let mut window = server.window();
    window.see("ready");
    window.type_in(&"x".repeat(200_000));
    window.see("200000");
}

#[test]
fn what_a_window_said_last_arrives_though_it_left_without_looking() {
    // It waits, or what `yes` was writing when it was killed could come after the words. And the shell of a Mac loses
    // its own output when a child dies.
    let script = "stty raw -echo; yes flood & head -c 20000 >/dev/null; kill $!; wait; printf '\\r\\nall of it'; cat";
    let server = Server::start("last-words", &sh(script));
    let mut window = server.window();
    window.see("flood");
    thread::sleep(Duration::from_secs(1)); // until there's no room for more frames
    window.type_in(&"x".repeat(20_000));
    window.stream.shutdown(Shutdown::Read).unwrap();
    drop(window);
    thread::sleep(Duration::from_millis(500));
    server.window().see("all of it");
}

#[test]
fn a_letter_comes_with_the_first_frame_after_its_key() {
    let server = Server::start("echo", &sh("stty raw -echo; printf ready; sleep 0.1; exec cat"));
    let mut window = server.window();
    window.see("ready");
    thread::sleep(Duration::from_millis(300)); // for `cat`, and so that no frame waits for the last one
    for typed in ["a", "ab", "abc"] {
        window.type_in(&typed[typed.len() - 1..]);
        let Some(Reply::Screen(screen)) = window.hear() else { panic!("no frame") };
        window.frame.apply(*screen);
        assert!(window.frame.text().contains(&format!("ready{typed}")), "{}", window.frame.text());
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn what_scrolled_away_is_still_there() {
    let server = Server::start("scroll", &sh("echo first; seq 5000; sleep 60"));
    let mut window = server.window();
    window.see("5000");
    window.point(0, 0, Act::Wheel(-1_000_000));
    window.see("first");
}

#[test]
fn what_is_printed_leaves_the_view_alone_and_typing_goes_back_to_the_prompt() {
    let script = "echo first; seq 100; read -r word; echo printed; : > said; read -r word; sleep 60";
    let server = Server::start_as("back", &sh(script), at_home);
    let mut window = server.window();
    window.see("100");
    window.type_in("\r");
    window.point(0, 0, Act::Wheel(-1_000_000));
    window.see("first");
    server.until_it_said();
    window.ask(&Request::Copy); // with nothing to copy
    thread::sleep(Duration::from_millis(100));
    assert!(window.frame.text().starts_with("first"), "{}", window.frame.text());
    window.type_in("typed");
    window.see("printed\ntyped");
}

#[test]
fn a_program_can_put_the_colors_back_and_they_are_the_ones_of_the_window() {
    let script = "stty raw -echo; printf '\\033]4;1;#ffffff\\007\\033]104\\007\\033[31mred\\033[0m '; \
                  printf '\\033]10;?\\033\\\\'; head -c 25 | tr '\\033' E; printf '\\033]11;?\\033\\\\'; \
                  head -c 25 | tr '\\033' E; printf ' done'; sleep 60";
    let server = Server::start("colors", &sh(script));
    let mut window = server.window();
    window.see("done");
    assert_eq!(window.frame.cells[0].fg, [4; 3], "the red of the window");
    let answers = window.frame.text().replace('\n', "");
    assert!(answers.contains("]10;rgb:0101/0101/0101"), "{answers}");
    assert!(answers.contains("]11;rgb:0202/0202/0202"), "{answers}");
}

#[test]
fn a_reset_forgets_what_a_program_that_died_had_asked_for() {
    let script = "stty raw -echo; printf '\\033[?1049h\\033[?1000h\\033[?1006h\\033[?2004h\\033[?1004h\\033cready'; \
                  head -c 5 | tr '\\033' E; sleep 60";
    let server = Server::start("reset", &sh(script));
    let mut window = server.window();
    window.see("ready");
    window.ask(&Request::Focus(true));
    window.point(0, 0, Act::Press(Button::Left));
    window.point(0, 0, Act::Release(Button::Left));
    window.ask(&Request::Paste("paste".into()));
    window.see("readypaste");
}

#[test]
fn a_shell_whose_last_command_failed_is_over_like_any_other() {
    let server = Server::start_as("false", &[], plain_shell);
    let mut window = server.window();
    window.see("$");
    window.type_in("false; exit\r");
    while let Some(reply) = window.hear() {
        assert!(matches!(reply, Reply::Screen(_)), "{reply:?}");
    }
}

/// At the end of the PATH, so that nothing of the user's changes.
#[test]
fn a_shell_finds_sofya_beside_its_server() {
    let own = PathBuf::from(env!("CARGO_BIN_EXE_sofya-server")).canonicalize().unwrap();
    let own = own.parent().unwrap().display().to_string();
    let twice = format!("/bin:{own}:/usr/bin");
    for (path, wanted) in [("/bin:/usr/bin", format!("/bin:/usr/bin:{own}")), (&twice, twice.clone())] {
        let server = Server::start_as("path", &sh("echo \"[$PATH]\"; sleep 60"), |server| {
            server.env("PATH", path);
        });
        let mut window = server.window();
        window.wait(|screen| screen.contains(']'), "the end");
        assert_eq!(window.frame.text().replace('\n', "").trim(), format!("[{wanted}]"));
    }
}

#[test]
fn a_shell_from_the_dock_starts_at_home() {
    let server = Server::start_as("dock", &sh("pwd; sleep 60"), |server| {
        server.current_dir("/").env("HOME", "/usr/lib");
    });
    server.window().see("/usr/lib");
}

#[test]
fn a_shell_that_leaves_something_running_ends_all_the_same() {
    let mut server = Server::start("behind", &sh("read -r word; (sleep 20 &); exit"));
    let mut window = server.window();
    window.type_in("\r");
    while window.hear().is_some() {}
    let end = Instant::now() + PATIENCE;
    while server.process.try_wait().unwrap().is_none() {
        assert!(Instant::now() < end, "the window left, and the server didn't");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_question_about_itself_is_answered_and_starts_nothing() {
    for (arguments, code, answer) in [
        (&["--help"][..], 0, "sofya-server [--responsible]"),
        (&["--version"][..], 0, concat!("sofya-server ", env!("CARGO_PKG_VERSION"))),
        (&["--version", "--verbose"][..], 0, "\nlibghostty-vt "),
        (&["--tabs"][..], 1, "sofya-server: unknown argument --tabs;"),
    ] {
        let home = PathBuf::from("/tmp").join(format!("sofya-asked-{}", process::id()));
        fs::create_dir(&home).unwrap();
        let mut server = Command::new(env!("CARGO_BIN_EXE_sofya-server"));
        server.args(arguments).env("SOFYA_STATE_DIR", &home).env("HOME", &home).stdin(Stdio::null());
        let mut process = server.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        let end = Instant::now() + PATIENCE;
        while process.try_wait().unwrap().is_none() && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        let _ = process.kill(); // it took the question for a command, and waits for a window
        let output = process.wait_with_output().unwrap();
        let left = fs::read_dir(&home).unwrap().count();
        fs::remove_dir_all(&home).unwrap();
        assert_eq!(output.status.code(), Some(code), "{arguments:?}");
        let said = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert!(said.contains(answer), "{arguments:?}: {said}");
        assert_eq!(left, 0, "{arguments:?} left something behind");
    }
}

#[test]
fn a_held_frame_waits_for_the_program_to_let_go() {
    let script = ": > begun; printf 'before\\033[?2026h'; sleep 0.3; printf ' half'; sleep 0.3; \
                  printf ' whole\\033[?2026l'; sleep 60";
    let server = Server::start_as("held", &sh(script), at_home);
    let mut window = server.window();
    // After a second it's shown as it is, and on a busy machine the program may take that long.
    let begun = || fs::metadata(server.home.join("begun")).unwrap().modified().unwrap();
    let is_due = || begun().elapsed().unwrap() > Duration::from_secs(1);
    let all = "before half whole";
    let look = |screen: &str| {
        assert!(!screen.contains("half") || screen == all || is_due(), "a half-drawn screen: {screen}");
        screen == all
    };
    window.wait(look, all);
}

#[test]
fn what_is_selected_can_be_copied_and_typing_lets_go_of_it() {
    let server = Server::start("copy", &sh("stty raw -echo; printf 'one two\\033[>31u\r\n'; cat"));
    let mut window = server.window();
    window.see("one two");
    window.point(3, 0, Act::Press(Button::Left));
    window.point(6, 0, Act::Move);
    window.point(6, 0, Act::Release(Button::Left));
    window.ask(&Request::Copy);
    assert_eq!(window.copied(), "two");
    window.until(|frame| frame.selected[0] == Some([4, 6]), "the selection");
    window.press("ShiftLeft", None);
    window.ask(&Request::Copy);
    assert_eq!(window.copied(), "two", "though the program hears of Shift");
    window.type_in("typed");
    window.see("typed");
    window.until(|frame| frame.selected[0].is_none(), "nothing selected");
}

#[test]
fn a_program_can_copy() {
    let server = Server::start("osc52", &sh("printf '\\033]52;c;T2zDoSDwn5GL\\007'; sleep 60"));
    assert_eq!(server.window().copied(), "Olá 👋");
}

#[test]
fn a_paste_is_marked_for_programs_that_ask_and_cannot_pretend_to_end() {
    let script = "stty raw -echo; printf '\\033[?2004hready'; head -c 22 | tr '\\033' E; sleep 60";
    let server = Server::start("paste", &sh(script));
    let mut window = server.window();
    window.see("ready");
    window.ask(&Request::Paste("a\nb\x1b[201~c".into()));
    window.see("E[200~a");
    window.see("b [201~cE[201~");
}

/// Such as `sh`, `cat` and a password prompt.
#[test]
fn a_paste_with_a_line_break_waits_for_an_answer_where_it_would_run() {
    let server = Server::start("risky", &sh("cat"));
    let mut window = server.window();
    window.ask(&Request::Paste("one line".into()));
    window.see("one line");
    window.ask(&Request::Paste("; echo\n".into()));
    let held = loop {
        match window.hear() {
            Some(Reply::Risky(text)) => break text,
            Some(Reply::Screen(screen)) => window.frame.apply(*screen),
            other => panic!("not held back, but {other:?}"),
        }
    };
    assert_eq!((held.as_str(), window.frame.text().as_str()), ("; echo\n", "one line"), "and nothing of it came");
    window.ask(&Request::PasteAnyway(held));
    window.see("one line; echo\none line; echo");
}

/// A file that was printed, or an ssh that ended badly, may leave the code of a program that can tell pastes. The next
/// program in front never said so.
#[test]
fn a_paste_with_a_line_break_waits_where_only_a_program_that_left_could_tell_it_from_typing() {
    let printed = r#"sh -c 'printf "\033[?2004hprinted"; sleep 0.3'"#;
    let server = Server::start("left-on", &sh(&format!("exec 2</dev/tty; set -m; {printed}; printf ' back'; cat")));
    let mut window = server.window();
    window.see("printed back");
    window.ask(&Request::Paste("; echo\n".into()));
    let held = loop {
        match window.hear() {
            Some(Reply::Risky(text)) => break text,
            Some(Reply::Screen(screen)) => window.frame.apply(*screen),
            other => panic!("not held back, but {other:?}"),
        }
        assert!(!window.frame.text().contains("echo"), "it came with no question:\n{}", window.frame.text());
    };
    window.ask(&Request::PasteAnyway(held));
    window.see("; echo");
}

/// zsh, fish and a newer bash turn the code off and on again at each prompt, and the two may be read at once: then it
/// never went off, and only the words say that the shell asked.
#[test]
fn a_shell_that_says_at_its_prompt_that_it_can_tell_pastes_is_asked_nothing_after_a_program_that_left_them_on() {
    let printed = r#"sh -c 'printf "\\033[?2004hprinted"; sleep 0.3'"#;
    let prompt = r#"printf '\033[?2004l\033[?2004h ready'; read -r line; printf ' got %s' "${line#?}""#;
    let server = Server::start("left-on-2", &sh(&format!("exec 2</dev/tty; set -m; {printed}; {prompt}; sleep 60")));
    let mut window = server.window();
    window.see("printed ready");
    window.ask(&Request::Paste("one\ntwo".into()));
    loop {
        match window.hear() {
            Some(Reply::Risky(_)) => panic!("it asked, and the shell had said that it can tell"),
            Some(Reply::Screen(screen)) => window.frame.apply(*screen),
            _ => {}
        }
        if window.frame.text().contains("got [200~one") {
            break;
        }
    }
}

/// A window draws the columns that it has, and `sofya attach` would draw nothing of a screen with others.
///
/// Those columns erase the screen. So the program waits for a key before it asks, and not for some time: a server that
/// got no core for that long would read both at once, and rightly never show what came before.
#[test]
fn a_program_that_asks_for_132_columns_leaves_the_screen_with_those_of_its_window() {
    let script = "printf 'before'; read -r _; printf '\\033[?40h\\033[?3hafter'; sleep 60";
    let server = Server::start("columns", &sh(script));
    let mut window = server.window();
    window.see("before");
    let columns = window.frame.cols;
    window.type_in("\r");
    window.see("after");
    assert_eq!(window.frame.cols, columns);
}

#[test]
fn clearing_leaves_the_line_of_the_cursor_or_asks_the_shell_for_its_prompt() {
    let numbers = "n=0; while [ $n -lt 50 ]; do n=$((n+1)); echo line $n; done; printf 'last '";
    let server = Server::start("clear", &sh(&format!("{numbers}; cat")));
    let mut window = server.window();
    window.see("last");
    window.ask(&Request::Clear);
    window.wait(|screen| screen == "last", "only the last line");
    window.ask(&Request::Scroll(Scroll::Top));
    window.type_in("typed\r");
    window.wait(|screen| screen == "last typed\ntyped", "the cursor where it was, and nothing above it");

    let prompt = r"stty raw -echo; printf 'old\r\n\033]133;A\007$ \033]133;B\007'; head -c1 | od -An -tx1";
    let server = Server::start("clear-prompt", &sh(&format!("{prompt}; sleep 60")));
    let mut window = server.window();
    window.see("$");
    window.ask(&Request::Clear);
    window.see("0c");
    assert!(!window.frame.text().contains("old"));
}

#[test]
fn a_program_that_has_the_whole_screen_keeps_it() {
    let server = Server::start("clear-whole", &sh("printf '\\033[?1049habove\\r\\nbelow'; cat"));
    let mut window = server.window();
    window.see("below");
    window.ask(&Request::Clear);
    window.type_in(" typed");
    window.wait(|screen| screen == "above\nbelow typed", "everything still there");
}

#[test]
fn the_keys_go_through_what_scrolled_away_and_select_it_all() {
    let numbers = "n=0; while [ $n -lt 50 ]; do n=$((n+1)); echo line $n; done; sleep 60";
    let server = Server::start("scroll-keys", &sh(numbers));
    let mut window = server.window();
    window.see("line 50");
    for (scroll, first) in [
        (Scroll::Top, "line 1"),
        (Scroll::PageDown, "line 11"),
        (Scroll::Bottom, "line 42"),
        (Scroll::PageUp, "line 32"),
    ] {
        window.ask(&Request::Scroll(scroll));
        window.wait(|screen| screen.lines().next() == Some(first), first);
    }
    window.ask(&Request::SelectAll);
    window.ask(&Request::Copy);
    let copied = window.copied();
    assert_eq!((copied.lines().next(), copied.lines().last()), (Some("line 1"), Some("line 50")));
}

const LINES: &str = "n=0; while [ $n -lt 500 ]; do n=$((n+1)); echo \"Line $n é日 end\"; done; cat";

fn found(frame: &Frame) -> (u32, Option<u32>) {
    frame.matches.as_ref().map_or((0, None), |matches| (matches.total, matches.current))
}

#[test]
fn what_scrolled_away_is_found_and_shown_with_what_is_around_it() {
    let server = Server::start("search", &sh(LINES));
    let mut window = server.window();
    window.see("Line 500");
    window.ask(&Request::Search("line".into()));
    window.until(|frame| found(frame) == (500, None), "all of them, and none chosen");
    let spans = window.frame.matches.as_ref().unwrap().spans.clone();
    assert_eq!(spans.len(), 9, "those in sight: {spans:?}");
    assert!(spans.contains(&Span { row: 0, cols: [0, 3], current: false }));

    window.ask(&Request::Search("LINE 123 é日".into()));
    window.until(|frame| found(frame) == (1, None), "one, above");
    window.ask(&Request::Seek(Seek::Older));
    window.until(|frame| found(frame) == (1, Some(0)) && frame.text().contains("Line 123"), "it, in sight");
    let Matches { spans, .. } = window.frame.matches.clone().unwrap();
    assert_eq!(spans, [Span { row: 3, cols: [0, 11], current: true }], "both halves of the last letter");
    assert_eq!(window.frame.text().lines().next(), Some("Line 120 é日 end"));

    window.ask(&Request::Search("no such line".into()));
    let is_sure = |frame: &Frame| frame.matches.as_ref().is_some_and(|matches| !matches.looking);
    window.until(|frame| found(frame) == (0, None) && is_sure(frame), "none, and no doubt");
    window.ask(&Request::Search(String::new()));
    window.until(|frame| frame.matches.is_none(), "nothing to look for");
    assert_eq!(window.frame.text().lines().next(), Some("Line 120 é日 end"), "and the view stays");
}

#[test]
fn a_search_that_finds_far_too_much_ends_and_the_next_one_begins() {
    let server =
        Server::start("search-most", &sh("yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | head -n 2000; echo end; cat"));
    let mut window = server.window();
    window.see("end");
    window.ask(&Request::Search("x".into()));
    // The search may end before there's a match to show. So this waits for a frame with this letter.
    window.type_in("k");
    window.until(|frame| frame.too_many && frame.matches.is_none() && frame.text().contains('k'), "it gave up");
    window.ask(&Request::Search("end".into()));
    window.until(|frame| found(frame) == (1, None) && !frame.too_many, "what's there once");
}

#[test]
fn matches_go_from_the_newest_to_the_oldest_and_around() {
    let server = Server::start("search-order", &sh("printf 'hit one\\r\\nhit two\\r\\nhit three\\r\\n'; cat"));
    let mut window = server.window();
    window.see("three");
    window.ask(&Request::Search("hit".into()));
    let rows = |frame: &Frame| {
        let spans = frame.matches.iter().flat_map(|matches| &matches.spans);
        spans.filter(|span| span.current).map(|span| span.row).collect::<Vec<_>>()
    };
    for (seek, current, row) in
        [(Seek::Older, 0, 2), (Seek::Older, 1, 1), (Seek::Older, 2, 0), (Seek::Older, 0, 2), (Seek::Newer, 2, 0)]
    {
        window.ask(&Request::Seek(seek));
        window.until(|frame| found(frame) == (3, Some(current)) && rows(frame) == [row], "the next one");
    }
    window.type_in("hit four");
    window.until(|frame| found(frame) == (4, Some(3)) && rows(frame) == [0], "a new one, and the same one chosen");
}

#[test]
fn a_search_left_open_ends_when_far_too_much_comes_and_the_shell_still_listens() {
    let script = format!("trap : INT; read -r go; yes {}; printf '\\nover'; cat", "e".repeat(79));
    let server = Server::start("search-flood", &sh(&script));
    let mut window = server.window();
    window.ask(&Request::Search("e".into()));
    window.until(|frame| frame.matches.as_ref().is_some_and(|matches| !matches.looking), "it's through");
    window.type_in("go\r");
    let most = Cell::new(0);
    window.until(
        |frame| {
            most.set(most.get().max(found(frame).0));
            frame.matches.is_none()
        },
        "it gave up",
    );
    assert!(most.get() <= 35_000, "it went on until {}", most.get());
    let pressed = Instant::now();
    window.press("KeyC", Some('c'));
    window.see("over");
    assert!(pressed.elapsed() < Duration::from_secs(2), "{:?}", pressed.elapsed());
}

#[test]
fn a_line_above_some_letters_stays_while_other_lines_change() {
    let script = "printf 'a\\033[53mbc\\033[55md\\033[53me\\033[0m\\r\\nready '; read -r go; printf '\\033[1;3Hx'; cat";
    let server = Server::start("overline", &sh(script));
    let mut window = server.window();
    let above = |frame: &Frame| frame.overlines.first().cloned().unwrap_or_default();
    window.until(|frame| frame.text().contains("ready"), "all of it");
    assert_eq!(above(&window.frame), [[1, 2], [4, 4]]);
    window.type_in("go");
    window.see("ready go");
    assert_eq!(above(&window.frame), [[1, 2], [4, 4]], "another line changed");
    window.type_in("\r");
    window.see("abxde");
    assert_eq!(above(&window.frame), [[1, 1], [4, 4]]);
}

#[test]
fn command_and_the_wheel_to_the_sides_reach_a_program_that_asks() {
    let script = "stty raw -echo; printf '\\033[>1u\\033[?1000;1006hready '; head -c 18 | tr '\\033' E; sleep 60";
    let server = Server::start("command", &sh(script));
    let mut window = server.window();
    window.see("ready");
    let (code, plain, text) = ("KeyS".into(), Some('s'), Some("s".into()));
    window.ask(&Request::Command(Key {
        code,
        action: Action::Press,
        shift: false,
        ctrl: false,
        alt: false,
        plain,
        text,
    }));
    window.point(0, 0, Act::Sideways(-1));
    window.see("E[115;9uE[<66;1;1M");
}

#[test]
fn the_view_goes_from_one_command_to_the_one_before() {
    let script = r"for n in 1 2 3; do printf '\033]133;A\007%s$ \033]133;B\007go\r\n\033]133;C\007' $n; seq 20; done
        printf '\033]133;A\007end$ \033]133;B\007'; sleep 60";
    let server = Server::start("prompts", &sh(script));
    let mut window = server.window();
    window.see("end$");
    for (scroll, top) in [(Scroll::PromptUp, "3$ go"), (Scroll::PromptUp, "2$ go"), (Scroll::PromptDown, "3$ go")] {
        window.ask(&Request::Scroll(scroll));
        window.until(|frame| frame.text().starts_with(top), top);
    }
}

#[test]
fn shift_and_an_arrow_are_for_the_selection_while_there_is_one() {
    let server = Server::start("stretch", &sh("stty raw -echo; printf 'one two '; head -c 6 | tr '\\033' E; sleep 60"));
    let mut window = server.window();
    window.see("one two");
    let arrow = Key {
        code: "ArrowRight".into(),
        action: Action::Press,
        shift: true,
        ctrl: false,
        alt: false,
        plain: None,
        text: None,
    };
    window.point(0, 0, Act::Press(Button::Left));
    window.point(4, 0, Act::Move);
    window.point(4, 0, Act::Release(Button::Left));
    window.until(|frame| frame.selected[0].is_some(), "a selection");
    let last = |frame: &Frame| frame.selected[0].map(|[_, last]| last);
    let before = last(&window.frame).unwrap();
    window.ask(&Request::Key(arrow.clone()));
    window.until(|frame| last(frame) == Some(before + 1), "one more");
    window.point(5, 1, Act::Press(Button::Left));
    window.point(5, 1, Act::Release(Button::Left));
    window.until(|frame| frame.selected[0].is_none(), "nothing selected");
    window.ask(&Request::Key(arrow));
    window.see("E[1;2C");
}

/// As tmux, which keeps its own lines.
#[test]
fn in_a_program_that_has_the_whole_screen_only_that_is_searched() {
    let script = format!(
        "{}; printf '\\033[?1049h\\033[Hfirst line\\r\\n\\nlast line'; read x; \
                          printf '\\033[?1049l'; cat",
        LINES.trim_end_matches("; cat")
    );
    let server = Server::start("search-whole", &sh(&script));
    let mut window = server.window();
    window.see("last line");
    window.ask(&Request::Search("line".into()));
    window.until(|frame| found(frame) == (2, None), "what's on the screen, and no more");
    for (current, span) in [
        (0, Span { row: 2, cols: [5, 8], current: true }),
        (1, Span { row: 0, cols: [6, 9], current: true }),
        (0, Span { row: 2, cols: [5, 8], current: true }),
    ] {
        window.ask(&Request::Seek(Seek::Older));
        window.until(|frame| found(frame) == (2, Some(current)), "the next one");
        assert!(window.frame.matches.as_ref().unwrap().spans.contains(&span), "{:?}", window.frame.matches);
        assert!(window.frame.text().starts_with("first line"), "nothing moved");
    }
    window.type_in("\r");
    window.until(|frame| found(frame).0 == 500, "the program is gone, and what was there before is back");
    window.ask(&Request::Seek(Seek::Older));
    window.until(|frame| found(frame).1.is_some(), "one of those");
    window.type_in("typed");
    window.see("typed");
}

#[test]
fn a_size_with_no_cells_is_no_size() {
    let server = Server::start("none", &sh("printf 'one two'; sleep 60"));
    let none = |cols, rows| Size { cols, rows, ..SIZE };
    let mut window = server.stranger();
    window.ask(&Request::Attach { size: none(0, 0), colors: Box::new(colors()) });
    window.ask(&Request::Resize(SIZE));
    window.see("one two");
    window.point(0, 0, Act::Press(Button::Left));
    window.point(2, 0, Act::Move);
    window.point(2, 0, Act::Release(Button::Left));
    let selected = |last: u16| move |frame: &Frame| frame.selected[0] == Some([1, last]); // from the right of the first
    window.until(selected(2), "a selection");
    for [cols, rows] in [[0, 10], [40, 0], [0, 0]] {
        window.ask(&Request::Resize(none(cols, rows)));
        window.ask(&Request::Attach { size: none(cols, rows), colors: Box::new(colors()) });
    }
    let at = [69, 10];
    for act in [Act::Press(Button::Left), Act::Release(Button::Left)] {
        window.ask(&Request::Pointer(Pointer { act, at, shift: true, ctrl: false, alt: false }));
    }
    window.until(selected(6), "more of it");
    assert_eq!((window.frame.cols, window.frame.rows().len()), (40, 10));
}

#[test]
fn a_new_window_looks_for_nothing_and_can_ask_what_is_selected() {
    let server = Server::start("search-new", &sh("echo word; cat"));
    let mut window = server.window();
    window.see("word");
    window.ask(&Request::Search("word".into()));
    window.until(|frame| found(frame).0 == 1, "it's there");
    let mut next = server.window();
    next.see("word");
    assert_eq!(next.frame.matches, None);
    next.ask(&Request::SelectAll);
    next.ask(&Request::Selected);
    let answer = std::iter::from_fn(|| next.hear()).find(|reply| !matches!(reply, Reply::Screen(_)));
    assert_eq!(answer, Some(Reply::Selected("word".into())));
}

fn call(window: &mut Window) -> Reply {
    loop {
        match window.hear().expect("the server is there") {
            Reply::Screen(screen) => window.frame.apply(*screen),
            other => return other,
        }
    }
}

#[test]
fn a_program_can_ring_and_tell_and_says_it_once_however_loud_it_is() {
    let script = r"read -r _; n=0; while [ $n -lt 1000 ]; do n=$((n+1)); printf '\a\033]9;again\033\\'; done
        printf '\033]777;notify;Tests;all pass\033\\'; read -r _; echo quiet; sleep 60";
    let server = Server::start("calls", &sh(script));
    let mut window = server.window();
    window.type_in("\r");
    let last = Notice { title: "Tests".into(), body: "all pass".into() };
    let mut heard = vec![];
    while heard.last() != Some(&Reply::Notice(last.clone())) {
        heard.push(call(&mut window));
    }
    assert_eq!(heard.first(), Some(&Reply::Bell));
    assert!(heard.len() < 200, "each frame tells once, and it told {} times", heard.len());
    window.type_in("\r");
    window.see("quiet"); // or it would panic with what else came
}

#[test]
fn what_rang_with_no_window_is_old_news() {
    let script =
        r"echo ready; until [ -e gone ]; do sleep 0.05; done; printf '\a\033]9;old\033\\later'; : > said; sleep 60";
    let server = Server::start_as("rang", &sh(script), at_home);
    let mut window = server.window();
    window.see("ready");
    drop(window);
    thread::sleep(Duration::from_millis(500));
    fs::write(server.home.join("gone"), "").unwrap();
    server.until_it_said();
    thread::sleep(Duration::from_millis(500));
    let mut next = server.window();
    next.see("later");
    next.type_in("typed");
    next.see("typed");
}

#[test]
fn a_program_shows_how_far_it_is_until_it_takes_it_back() {
    let script = r"for p in '1;40' '3' '2;70' '4;70' '0'; do printf '\033]9;4;%s\033\\' $p; read -r _; done";
    let server = Server::start("progress", &sh(script));
    let mut window = server.window();
    let steps = [(State::Going, Some(40)), (State::Going, None), (State::Failed, Some(70)), (State::Paused, Some(70))];
    for (state, percent) in steps {
        let progress = Some(Progress { state, percent });
        window.until(|frame| frame.progress == progress, &format!("{progress:?}"));
        window.type_in("\r");
    }
    window.until(|frame| frame.progress.is_none(), "nothing in progress");
}

#[test]
#[ignore = "it waits 15 seconds"]
fn progress_that_nobody_repeats_is_forgotten() {
    let server = Server::start("forget-progress", &sh(r"printf '\033]9;4;1;40\033\\'; sleep 60"));
    let mut window = server.window();
    window.until(|frame| frame.progress.is_some(), "some progress");
    window.stream.set_read_timeout(Some(PATIENCE * 2)).unwrap();
    while window.frame.progress.is_some() {
        let Some(Reply::Screen(screen)) = window.hear() else { panic!("only frames come") };
        window.frame.apply(*screen);
    }
}

#[test]
fn a_program_that_asks_knows_when_the_window_has_the_keyboard() {
    let script = "stty raw -echo; printf ready; head -c 1 >/dev/null; printf '\\033[?1004h'; printf on; \
                  head -c 6 | tr '\\033' E; sleep 60";
    let server = Server::start("focus", &sh(script));
    let mut window = server.window();
    window.see("ready");
    window.ask(&Request::Focus(true)); // nobody asked yet
    window.type_in("x");
    window.see("on");
    window.ask(&Request::Focus(false));
    window.ask(&Request::Focus(true));
    window.see("E[OE[I");
}

#[test]
fn the_title_comes_with_the_screen_and_a_new_window_knows_it() {
    let server = Server::start("title", &sh("printf '\\033]2;Olá\\007ready'; sleep 60"));
    server.window().see("ready");
    let mut second = server.window();
    second.see("ready");
    assert_eq!(second.frame.title, "Olá");
}

/// Many shells set none, and would keep that of a tmux that ended.
#[test]
fn a_title_ends_with_the_whole_screen_of_its_program() {
    const ENTER: &str = r"\033[?1049h\033[22;0;0t"; // as in the terminfo of most systems, with the title stack
    const LEAVE: &str = r"\033[?1049l\033[23;0;0t";
    const NEXT: &str = "left'; read -r line; printf '"; // once the server has seen that the one before is gone
    let [before, tmux, after] = ["before", "tmux", "after"].map(|title| format!(r"\033]2;{title}\007"));
    let cases: [(&[&str], &str); 8] = [
        (&[&before, ENTER, &tmux], "tmux"),
        (&[&before, ENTER, &tmux, LEAVE], "before"),
        (&[ENTER, &tmux, LEAVE], ""),
        (&[&before, ENTER, &tmux, LEAVE, &after], "after"), // the shell sets its own again
        (&[&before, ENTER, &tmux, LEAVE, r"\033]2;\007"], ""),
        (&[&before, ENTER, &tmux, LEAVE, NEXT, ENTER], "before"), // the next one hasn't set any yet
        (&[&before, r"\033[?47h", &tmux, r"\033[?47l"], "before"),
        (&[&before, ENTER, &tmux, r"\033c"], ""), // a reset leaves no title
    ];
    for (index, (parts, title)) in cases.into_iter().enumerate() {
        // In one read, and then in one for each part.
        for (way, between) in ["", "'; sleep 0.05; printf '"].into_iter().enumerate() {
            let script = format!("printf '{}ready'; sleep 60", parts.join(between));
            let server = Server::start(&format!("titles-{index}-{way}"), &sh(&script));
            let mut window = server.window();
            if parts.contains(&NEXT) {
                window.see("left");
                window.type_in("\n");
            }
            window.see("ready");
            assert_eq!(window.frame.title, title, "{script}");
        }
    }
}

#[test]
fn an_impossible_request_costs_nothing_but_itself() {
    let server = Server::start("nonsense", &["/bin/cat"]);
    let mut window = server.window();
    window.ask(&Request::Resize(Size { cols: 0, rows: 0, cell: [0, 0] }));
    window.point(-1000, 1000, Act::Press(Button::Left));
    window.ask(&Request::Find([999, 999]));
    window.ask(&Request::Resize(SIZE));
    while window.hear().expect("the server is there") != Reply::Link(None) {}
    window.type_in("still here");
    window.see("still here");
}

/// "Attention" in Portuguese, with every key held. An input method gives an accented letter as text.
#[test]
fn accents_reach_the_program_once_for_each_repeat() {
    let script = "stty raw -echo; printf ready; head -c 27 | od -An -tx1 -v | tr -d ' \\n'; sleep 60";
    let server = Server::start("accents", &sh(script));
    let mut window = server.window();
    window.see("ready");
    for letter in "ATENÇÃO".chars() {
        let composed = letter == 'Ã';
        for action in [Action::Press, Action::Repeat, Action::Repeat, Action::Release] {
            if !composed {
                let (plain, text) = (letter.to_lowercase().next(), Some(letter.into()));
                let code = if letter.is_ascii() { format!("Key{letter}") } else { "Semicolon".into() };
                window.ask(&Request::Key(Key { code, action, shift: true, ctrl: false, alt: false, plain, text }));
            } else if action != Action::Release {
                window.ask(&Request::Text(letter.into()));
            }
        }
    }
    let sent = "AAATTTEEENNNÇÇÇÃÃÃOOO".bytes().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().concat();
    // The screen has 40 columns, so the text wraps.
    window.wait(|screen| screen.replace('\n', "").ends_with(&sent), "each letter three times");
}

/// A Mac repeats a held key every 15 ms at most.
#[test]
fn a_held_key_shows_as_it_repeats_and_stops_when_it_is_let_go() {
    let server = Server::start("held-key", &["/bin/cat"]);
    let mut window = server.window();
    let press = |action| {
        let (plain, text) = (Some('j'), Some("j".into()));
        Request::Key(Key { code: "KeyJ".into(), action, shift: false, ctrl: false, alt: false, plain, text })
    };
    let mut count = 0;
    let mut show = |action| {
        window.ask(&press(action));
        count += 1;
        let asked = Instant::now();
        window.wait(|screen| screen.matches('j').count() == count, "each one, before the next");
        let took = asked.elapsed();
        thread::sleep(Duration::from_millis(15).saturating_sub(took));
        took
    };
    show(Action::Press); // it waits for the program to start
    // On a busy machine a key may wait for a core now and then. What the server holds back would be there each time. So
    // one try of five without a late key is enough.
    let mut slowest = vec![];
    while slowest.last().is_none_or(|took| *took >= Duration::from_millis(100)) {
        assert!(slowest.len() < 5, "a key was late each time: {slowest:?}");
        slowest.extend((0..65).map(|_| show(Action::Repeat)).max());
    }
}

/// The socket needs another umask.
#[test]
fn the_shell_keeps_the_umask_of_the_user() {
    let own = Command::new("/bin/sh").args(["-c", "umask"]).output().unwrap().stdout;
    let own = String::from_utf8(own).unwrap();
    let server = Server::start("umask", &sh("umask; sleep 60"));
    server.window().see(own.trim());
}

/// In full: with only `LC_CTYPE=UTF-8`, ssh would pass on a locale that other machines don't have.
#[test]
#[cfg(target_os = "macos")]
fn programs_have_a_locale_when_nobody_chose_one() {
    let script = "echo \"lang ${LANG-unset}, ctype ${LC_CTYPE-unset}, letters $(printf á | wc -m | tr -d ' ')\"; cat";
    let nothing = |server: &mut Command| {
        for name in ["LANG", "LC_ALL", "LC_CTYPE"] {
            server.env_remove(name);
        }
    };
    let server = Server::start_as("no-lang", &sh(script), nothing);
    server.window().see("lang en_US.UTF-8, ctype unset, letters 1");
    let chosen = |server: &mut Command| {
        nothing(server);
        server.env("LANG", "pt_BR.UTF-8");
    };
    Server::start_as("lang", &sh(script), chosen).window().see("lang pt_BR.UTF-8");
}

/// tmux refuses to start where it finds TMUX, and some programs draw for the terminal that they find named.
#[test]
fn what_the_terminal_around_us_said_of_itself_stays_out() {
    let script = "env | grep -cE '^(TMUX|TMUX_PANE|TERMINFO|TERM_SESSION_ID|KITTY_PID|ZELLIJ|MallocLargeCache)='; \
                  echo \"$TERM_PROGRAM, $TMUX_TMPDIR, $NO_COLOR.\"; cat";
    let around = |server: &mut Command| {
        for name in ["TMUX", "TMUX_PANE", "TERMINFO", "TERM_SESSION_ID", "KITTY_PID", "ZELLIJ", "MallocLargeCache"] {
            server.env(name, "/not/ours");
        }
        server.envs([("TERM_PROGRAM", "other"), ("TMUX_TMPDIR", "mine"), ("NO_COLOR", "1")]);
    };
    let server = Server::start_as("around", &sh(script), around);
    server.window().wait(|screen| screen == "0\nsofya, mine, 1.", "none of them, and what the user chose");
}

/// Ends the tmux server, which would outlive the test.
struct Tmux<'a>(&'a str);

impl Drop for Tmux<'_> {
    fn drop(&mut self) {
        let _ = Command::new("tmux").args(["-L", self.0, "kill-server"]).status();
    }
}

/// Uses the tmux settings of whoever runs it, and repeats `j` as fast as a Mac does.
#[test]
#[ignore = "it needs tmux and vim"]
fn a_held_key_in_vim_inside_tmux_stops_when_it_is_let_go() {
    const LINES: usize = 200;
    let file = PathBuf::from(format!("/tmp/sofya-{}", process::id()));
    fs::write(&file, "line\n".repeat(1000)).unwrap();
    let socket = format!("sofya-vim-{}", process::id());
    let vim = format!("vim -u NONE --cmd 'set shortmess=F' -c 'set laststatus=2 statusline=at-%l-' {}", file.display());
    let tmux = Tmux(&socket);
    let server = Server::start("vim", &["tmux", "-L", tmux.0, "new-session", &vim]);
    let mut window = server.window();
    window.see("at-1-");
    let key = |action| {
        let (plain, text) = (Some('j'), Some("j".into()));
        Request::Key(Key { code: "KeyJ".into(), action, shift: false, ctrl: false, alt: false, plain, text })
    };
    let (started, mut hand) = (Instant::now(), window.stream.try_clone().unwrap());
    let due = move |count: usize| started + Duration::from_millis(15) * u32::try_from(count).unwrap();
    let hand = thread::spawn(move || {
        for count in 0..=LINES {
            thread::sleep(due(count).saturating_duration_since(Instant::now()));
            let action =
                [Action::Press, Action::Repeat, Action::Release][usize::from(count > 0) + usize::from(count == LINES)];
            let mut bytes = vec![];
            pack(&key(action), &mut bytes).unwrap();
            io::Write::write_all(&mut hand, &bytes).unwrap();
        }
    });
    let line = |frame: &Frame| frame.text().split_once("at-")?.1.split_once('-')?.0.parse().ok();
    let late = (0..LINES).map(|count| {
        window.until(|frame| line(frame).is_some_and(|line: usize| line >= count + 2), "the next line");
        due(count).elapsed()
    });
    let mut late: Vec<_> = late.collect();
    hand.join().unwrap();
    fs::remove_file(&file).unwrap();
    // Frames that pile up make each one later than the one before. A busy machine delays only a few.
    let last = &mut late[LINES * 3 / 4..];
    last.sort_unstable();
    println!("the last ones came {:?} after they were due", last[last.len() / 2]);
    assert!(last[last.len() / 2] < Duration::from_millis(100), "{last:?}");
}

/// Its text comes in two reads, after a program whose images go with the whole screen.
#[test]
fn a_link_that_comes_in_two_after_a_program_with_images_is_whole() {
    let image = r"\033[?1049h\033_Ga=T,i=2,f=24,s=1,v=1,C=1,q=2;/wAA\033\\";
    let script = format!(
        r"printf '{image}'; read x; printf '\033[?1049l\033]8;;https://example.com/a\033\\ab'; read x; printf 'cd\033]8;;\033\\\n'; sleep 60"
    );
    let server = Server::start_as("link-in-two", &["/bin/sh", "-c", &format!("stty -echo; {script}")], |_| {});
    let mut window = server.window();
    window.until(|frame| picture(frame).is_some(), "an image");
    window.type_in("\n");
    window.see("ab");
    window.type_in("\n");
    window.see("abcd");
    window.until(|frame| frame.placements.is_empty(), "no image");
    window.ask(&Request::Find([3, 0]));
    let link = loop {
        if let Reply::Link(link) = window.hear().expect("the server is there") {
            break link.expect("a link");
        }
    };
    assert_eq!((link.start, link.cells), ([0, 0], 4));
}

/// The link at this place. What is there may still change, so it asks again until there's one.
fn link_at(window: &mut Window, at: [u16; 2]) -> sofya_wire::Link {
    let end = Instant::now() + PATIENCE;
    loop {
        window.ask(&Request::FindAny(at));
        let link = loop {
            if let Reply::Link(link) = window.hear().expect("the server is there") {
                break link;
            }
        };
        if let Some(link) = link {
            return link;
        }
        assert!(Instant::now() < end, "there's no link at {at:?}:\n{}", window.frame.text());
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_path_is_a_link_from_the_folder_of_the_shell_or_of_the_program_in_front() {
    let script = "mkdir -p in/deep; touch in/deep/a.rs in/b.rs in/x.rs in/deep/x.rs; cd in; exec 2</dev/tty; set -m; \
                  /bin/sh -c 'cd deep; echo a.rs:7 b.rs c.rs x.rs; exec sleep 60'";
    let server = Server::start_as("paths", &sh(script), at_home);
    let mut window = server.window();
    window.see("x.rs");
    let home = server.home.canonicalize().unwrap();
    let file = |path: &str| format!("file://{}/{path}", home.display());
    // The shell waits in `in`, and the program went on to `deep` by itself.
    let link = link_at(&mut window, [9, 0]);
    assert_eq!((link.address, link.start, link.cells), (file("in/b.rs"), [7, 0], 4));
    let link = link_at(&mut window, [1, 0]);
    assert_eq!((link.address, link.start, link.cells), (file("in/deep/a.rs#7"), [0, 0], 6));
    assert_eq!(link_at(&mut window, [18, 0]).address, file("in/deep/x.rs"), "the one of whoever printed it");
    window.ask(&Request::FindAny([13, 0]));
    while window.hear().expect("the server is there") != Reply::Link(None) {}
    // `sofya attach` and an app from before ask this, and can't show a file.
    window.ask(&Request::Find([9, 0]));
    while window.hear().expect("the server is there") != Reply::Link(None) {}
}

/// `ls --hyperlink` writes those, and at the end of an ssh with the name of that machine.
#[test]
fn a_file_that_a_program_links_to_has_to_be_there_and_on_this_machine() {
    let link = |address: &str, text: &str| format!("\\033]8;;file://{address}\\033\\\\{text}\\033]8;;\\033\\\\ ");
    let links = [
        link("$PWD/a%20b#4", "l1"),
        link("$(uname -n)$PWD/a%20b", "l2"),
        link("other-machine$PWD/a%20b", "l3"),
        link("$PWD/gone", "l4"),
        link("/net/host/x", "l5"),
    ];
    let script = format!("touch 'a b'; printf \"{}\"; exec sleep 60", links.concat().replace("%20", "%%20"));
    let server = Server::start_as("own-links", &sh(&script), at_home);
    let mut window = server.window();
    window.see("l5");
    let file = format!("file://{}/a%20b", server.home.canonicalize().unwrap().display());
    assert_eq!(link_at(&mut window, [0, 0]).address, format!("{file}#4"));
    let second = link_at(&mut window, [4, 0]);
    assert_eq!((second.address, second.start, second.cells), (file, [3, 0], 2));
    for col in [6, 9, 12] {
        window.ask(&Request::FindAny([col, 0]));
        while window.hear().expect("the server is there") != Reply::Link(None) {}
    }
}

/// tmux only passes them on to a terminal that it knows by name.
#[test]
#[ignore = "it needs tmux"]
fn links_and_progress_get_through_tmux() {
    let socket = format!("sofya-link-{}", process::id());
    let tmux = Tmux(&socket);
    let script = "sleep 1; printf '\\033]9;4;1;50\\033\\\\\\033]8;;https://example.com/hidden\\033\\\\text\\033]8;;\\033\\\\'; sleep 60";
    let server = Server::start("link", &["tmux", "-f", "/dev/null", "-L", tmux.0, "new-session", script]);
    let mut window = server.window();
    window.see("text");
    window.until(|frame| frame.progress.is_some_and(|progress| progress.percent == Some(50)), "half of it");
    window.ask(&Request::Find([1, 0]));
    let link = loop {
        if let Reply::Link(link) = window.hear().expect("the server is there") {
            break link.expect("a link");
        }
    };
    assert_eq!((link.address.as_str(), link.start, link.cells), ("https://example.com/hidden", [0, 0], 4));
}

/// The picture is sent past tmux, and characters that tmux can move show where it goes.
#[test]
#[ignore = "it needs tmux"]
fn an_image_gets_through_tmux() {
    let socket = format!("sofya-image-{}", process::id());
    let tmux = Tmux(&socket);
    // What passes through tmux before it shows the window is lost.
    let script = "sleep 0.5; printf '\\033Ptmux;\\033\\033_Ga=T,U=1,i=7,c=1,r=1,f=24,s=1,v=1,q=2;/wAA\\033\\033\\\\\\033\\\\'; \
                  printf 'one\\r\\n\\033[38;5;7m\\364\\216\\273\\256\\314\\205\\314\\205\\033[0m'; sleep 60";
    let pass = ["set", "-g", "allow-passthrough", "on", ";"];
    let start = [&["tmux", "-f", "/dev/null", "-L", tmux.0][..], &pass, &["new-session", script]].concat();
    let server = Server::start("tmux-image", &start);
    let mut window = server.window();
    window.until(|frame| picture(frame).is_some_and(|picture| *picture.pixels == [255, 0, 0, 255]), "an image");
    assert!((20..40).contains(&window.frame.placements[0].at[1]), "in the second row");
}

#[test]
#[ignore = "it needs tmux"]
fn tmux_scrolls_with_the_wheel_and_copies_what_is_dragged() {
    let socket = format!("sofya-mouse-{}", process::id());
    let tmux = Tmux(&socket);
    let script = "i=0; while [ $i -lt 50 ]; do i=$((i+1)); echo line-$i-end; done; sleep 60";
    let start = [
        "tmux",
        "-f",
        "/dev/null",
        "-L",
        tmux.0,
        "new-session",
        script,
        ";",
        "set",
        "mouse",
        "on",
        ";",
        "set",
        "set-clipboard",
        "on",
    ];
    let server = Server::start("mouse", &start);
    let mut window = server.window();
    window.see("line-50-end");
    window.point(3, 3, Act::Wheel(-4));
    window.wait(|screen| !screen.contains("line-50-end"), "what was above");
    let screen = window.frame.text();
    // Not the first line, where tmux scrolls while the button is down.
    let line = screen.lines().nth(4).unwrap().trim().to_owned();
    // tmux leaves out the last character, unless its keys are those of vi.
    let last = i32::try_from(line.len()).unwrap();
    window.point(0, 4, Act::Press(Button::Left));
    for col in 1..=last {
        window.point(col, 4, Act::Move);
    }
    window.point(last, 4, Act::Release(Button::Left));
    assert_eq!(window.copied(), line);
}

#[test]
#[ignore = "it measures; run it alone, in release"]
fn how_fast_it_prints() {
    let idle = print_much("print");
    let done = AtomicBool::new(false);
    let busy = thread::scope(|scope| {
        for _ in 0..thread::available_parallelism().unwrap().get() {
            scope.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        let took = print_much("print-busy");
        done.store(true, Ordering::Relaxed);
        took
    });
    println!("and {:.1} times as long with every core taken", busy.as_secs_f64() / idle.as_secs_f64());
}

fn print_much(name: &str) -> Duration {
    const LINES: usize = 1_000_000;
    let file = PathBuf::from(format!("/tmp/sofya-lines-{}", process::id()));
    let line = "a line as long as those that a compiler prints, or a log, with nothing in it that is hard to parse\n";
    fs::write(&file, line.repeat(LINES)).unwrap();
    let server = Server::start(name, &["/bin/cat", file.to_str().unwrap()]);
    let mut window = server.window();
    let (started, mut frames) = (Instant::now(), 0);
    while window.hear().is_some() {
        frames += 1;
    }
    let took = started.elapsed();
    fs::remove_file(&file).unwrap();
    println!("{} MB in {took:.2?}, and {frames} frames", line.len() * LINES / 1_000_000);
    took
}

/// From one end of the socket and back, with the answer of the program on the screen. Measured alone, and in a program
/// that draws all of a large window 30 times a second.
#[test]
#[ignore = "it measures, and wants a release build and python3"]
fn how_long_a_key_takes() {
    const KEYS: usize = 600;
    const LARGE: Size = Size { cols: 145, rows: 48, cell: [8, 16] };
    // The program that draws also answers, or its picture would have the answer in the middle.
    let film = r#"
import os, select, time
cells = "".join(f"\x1b[38;2;{at % 256};90;60;48;2;20;{at // 32};40m+" for at in range(145 * 47))
draw = lambda text: os.write(1, text.encode())
draw("\x1b[48;1Hready")
due = time.monotonic()
while True:
    if select.select([0], [], [], max(0, due - time.monotonic()))[0]:
        draw("\x1b[48;1H\x1b[m" + os.read(0, 1024).decode())
    else:
        draw("\x1b[H" + cells)
        due += 1 / 30
"#;
    let film = ["/bin/sh", "-c", "stty raw -echo; exec python3 -c \"$0\"", film];
    for (name, command) in [("alone", &sh("stty raw -echo; printf ready; exec cat")[..]), ("in a film", &film)] {
        let server = Server::start(&format!("key-{}", name.len()), command);
        let mut window = server.stranger();
        window.ask(&Request::Attach { size: LARGE, colors: Box::new(colors()) });
        window.see("ready");
        let key = |count: usize| {
            thread::sleep(Duration::from_millis(7 + u64::try_from(count % 13).unwrap())); // at any moment of a frame
            let typed = format!("{count:05}");
            let started = Instant::now();
            window.type_in(&format!("\r{typed}"));
            window.see(&typed);
            started.elapsed()
        };
        let mut took: Vec<_> = (0..KEYS).map(key).collect();
        took.sort();
        println!("{name}: {:.2?}, and {:.2?} for the slowest in a hundred", took[KEYS / 2], took[KEYS * 99 / 100]);
    }
}

#[test]
#[ignore = "it measures, and wants a release build"]
fn how_fast_it_finds() {
    let script = "yes 'a line as long as those that a compiler prints' | head -60000; echo over; cat";
    let server = Server::start("find-speed", &sh(script));
    let mut window = server.window();
    window.see("over");
    let started = Instant::now();
    window.ask(&Request::Search("compiler".into()));
    window.until(|frame| found(frame).0 > 14_000, "nearly all of them");
    println!("{} in {:.2?}", found(&window.frame).0, started.elapsed());
}
