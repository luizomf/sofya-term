//! Closing the tab of a plain session ends its pane only if its shell waits at the prompt and nobody has another use
//! for it. With real shells, since the system has to tell them apart.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    ffi::OsString,
    fs::{self, DirBuilder},
    io::{Error, Write},
    os::unix::{fs::DirBuilderExt, net::UnixStream},
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, Instant, SystemTime},
};

use sofya_panes::{List, Pane, Side, Spot, Start, last};
use sofya_wire::{Action, Colors, Key, Request, Rgb, Size, TOUCHED, VERSIONS, pack};

const PATIENCE: Duration = Duration::from_secs(10);

struct Home {
    path: PathBuf,
    list: List,
}

impl Home {
    fn new(name: &str) -> Self {
        // Short: a socket's path has at most 104 bytes.
        let path = PathBuf::from("/tmp").join(format!("sofya-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&path).unwrap();
        let list = List::at(&path).unwrap();
        Self { path, list }
    }

    fn begin(&self, session: &str) -> u32 {
        self.begin_with(session, &[])
    }

    fn begin_with(&self, session: &str, command: &[&str]) -> u32 {
        self.begin_in(session, command, "/bin/bash") // in some places sh is a program that Sofya doesn't know
    }

    fn begin_in(&self, session: &str, command: &[&str], shell: &str) -> u32 {
        let command: Vec<OsString> = command.iter().map(OsString::from).collect();
        let pane = Pane {
            session: session.into(),
            automatic: Some(session.into()),
            folder: Some(self.path.clone()),
            command: command.clone(),
            ..Pane::default()
        };
        let pane = self.list.add(|_| Ok::<_, Error>(pane)).unwrap();
        self.start(&pane, &command, shell);
        if command.is_empty() {
            // Of an Enter from before the first prompt, the server isn't sure for a second whether it was read.
            self.until_it_waits(pane.number);
            self.run(pane.number, "echo ready > ready", "ready");
            self.until_it_waits(pane.number);
        }
        pane.number
    }

    fn start(&self, pane: &Pane, command: &[OsString], shell: &str) {
        let variables = [("SOFYA_STATE_DIR", self.path.as_path()), ("HOME", &self.path)]
            .map(|(name, value)| (name.into(), value.as_os_str().to_owned()));
        let others = [("SHELL", shell), ("PATH", "/bin:/usr/bin")].map(|(name, value)| (name.into(), value.into()));
        let environment = [variables, others].concat();
        let how = Start { command, environment: Some(&environment), size: Some([80, 24]), ..Start::default() };
        self.list.start_with(Path::new(env!("CARGO_BIN_EXE_sofya-server")), pane, how).unwrap();
    }

    /// One whose startup files run until `let_go_after`.
    fn begin_slowly(&self, session: &str) -> (u32, UnixStream) {
        let (automatic, folder) = (Some(session.into()), Some(self.path.clone()));
        let pane = Pane { session: session.into(), automatic, folder, ..Pane::default() };
        self.start_slowly(&self.list.add(|_| Ok::<_, Error>(pane)).unwrap())
    }

    /// The same beside this one.
    fn begin_slowly_beside(&self, of: u32) -> (u32, UnixStream) {
        let spot = Spot { of, whole: false, with: None, side: Side::Right, share: 0.5 };
        let new = Pane { folder: Some(self.path.clone()), ..Pane::default() };
        self.start_slowly(&self.list.split(spot, |_| new).unwrap().unwrap())
    }

    fn start_slowly(&self, pane: &Pane) -> (u32, UnixStream) {
        let began = self.path.join("began");
        fs::write(self.path.join(".profile"), "touch began; until [ -e go ]; do sleep 0.1; done\n").unwrap();
        self.start(pane, &[], "/bin/bash");
        let window = self.show(pane.number);
        until(|| began.exists());
        fs::remove_file(began).unwrap();
        (pane.number, window)
    }

    /// Lets one that began slowly get to its prompt, after so many seconds. After three it's no new shell any more by its
    /// age, and whoever closes it, for ten at most, looks again each second.
    fn let_go_after(&self, seconds: u64) {
        thread::sleep(Duration::from_secs(seconds));
        fs::write(self.path.join("go"), "").unwrap();
    }

    fn show(&self, pane: u32) -> UnixStream {
        let stream = self.list.knock(pane).unwrap().unwrap();
        let color = Rgb::default();
        let colors = Colors { foreground: color, background: color, cursor: color, palette: [color; 16] };
        say(&stream, &Request::Hello(*VERSIONS.end()));
        say(&stream, &Request::Attach { size: Size { cols: 80, rows: 24, cell: [10, 20] }, colors: Box::new(colors) });
        until(|| self.list.status(pane).unwrap().is_some_and(|status| status.shown));
        stream
    }

    /// Types this there, waits for the file that it leaves, and deletes it.
    fn run(&self, pane: u32, line: &str, file: &str) {
        let window = self.show(pane);
        say(&window, &Request::Text(format!("{line}\r")));
        until(|| self.path.join(file).exists());
        fs::remove_file(self.path.join(file)).unwrap();
        leave(window);
        // What `line` ran may still be ending.
        thread::sleep(Duration::from_millis(100));
    }

    fn until_it_waits(&self, pane: u32) {
        until(|| {
            self.list
                .process(pane)
                .unwrap()
                .and_then(|server| sofya_kernel::child(server).unwrap())
                .is_some_and(sofya_kernel::takes_keys)
        });
    }

    /// A program with the name of ssh, which runs until the file `over` exists. As an ssh that somebody logged in by,
    /// it takes each key of its terminal as it comes, if it has one to read.
    fn ssh(&self, over: &str) -> String {
        const WAITS: &str = "#include <termios.h>\n#include <unistd.h>\nint main(int n, char **over) {\n\
            struct termios before, keys;\n\
            int reads = !tcgetattr(0, &before);\n\
            if (reads) { keys = before; cfmakeraw(&keys); tcsetattr(0, TCSANOW, &keys); }\n\
            while (access(over[n - 1], F_OK)) usleep(10000);\n\
            if (reads) tcsetattr(0, TCSANOW, &before);\n}";
        let (source, ssh) = (self.path.join("ssh.c"), self.path.join("ssh"));
        if !ssh.exists() {
            fs::write(&source, WAITS).unwrap();
            assert!(sofya_kernel::output(Command::new("cc").arg("-o").arg(&ssh).arg(source)).unwrap().status.success());
        }
        format!("./ssh {over}")
    }

    /// Sends this signal to its server.
    fn signal(&self, pane: u32, name: &str) {
        let server = self.list.process(pane).unwrap().unwrap().to_string();
        assert!(Command::new("kill").args([name, &server]).status().unwrap().success());
    }

    /// Has its server say that it's from before one could ask whether somebody typed there.
    fn make_older(&self, pane: u32) {
        let server = self.list.process(pane).unwrap().unwrap();
        fs::write(self.list.place(pane).lock, format!("{server} {} {}", VERSIONS.start(), TOUCHED - 1)).unwrap();
    }

    fn is_awake(&self, pane: u32) -> bool {
        self.list.status(pane).unwrap().is_some()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for pane in self.list.read_all().unwrap_or_default() {
            let _ = self.list.kill(pane.number);
        }
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// As an app does when a tab is closed. The server may notice a moment later.
fn leave(window: UnixStream) {
    say(&window, &Request::Detach);
    drop(window);
}

fn say(mut stream: &UnixStream, request: &Request) {
    let mut bytes = vec![];
    pack(request, &mut bytes).unwrap();
    stream.write_all(&bytes).unwrap();
}

fn until(done: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < end, "it never came");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_plain_session_whose_shell_waits_ends_and_leaves_nothing() {
    let home = Home::new("idle");
    let pane = home.begin("docs");
    let other = home.begin("other");
    leave(home.show(pane));
    assert!(home.list.end_plain(pane).unwrap());
    assert!(!home.list.has(pane).unwrap() && home.list.process(pane).unwrap().is_none());
    let left = fs::read_dir(home.list.folder()).unwrap();
    let of_it = |name: &str| name.split('.').next() == Some(&pane.to_string());
    assert_eq!(left.filter(|file| of_it(&file.as_ref().unwrap().file_name().to_string_lossy())).count(), 0);
    assert!(home.is_awake(other), "and nothing happens to the others");
}

#[test]
fn whatever_runs_there_goes_on_and_stays_in_the_list() {
    let home = Home::new("runs");
    for (turn, line) in [
        "touch it; sleep 100",
        "sleep 100 & touch it",
        "sleep 100 | cat & touch it",
        "(trap '' HUP; touch it; sleep 100) &",
        "/bin/sh -c 'touch it; /bin/sh'",
        "touch it; exec sleep 100",
        "touch it; exec /bin/sh -c 'read line; read line'",
        "touch it; exec /bin/cat",
        "sleep 100 & touch it; exec /bin/sh",
        "touch it; while :; do sleep 0.01; done",
        "(sleep 100 &); touch it",
        "touch it; read answer",
        "touch it; while :; do :; done",
        "touch it; read -n1 answer",
    ]
    .into_iter()
    .enumerate()
    {
        let pane = home.begin(&format!("s{turn}"));
        home.run(pane, line, "it");
        for _ in 0..3 {
            assert!(!home.list.end_plain(pane).unwrap(), "{line}");
            assert!(!home.list.sleep_at_rest(pane).unwrap(), "nor does it sleep: {line}");
        }
        assert!(home.is_awake(pane) && home.list.has(pane).unwrap(), "{line}");
    }
}

#[test]
fn a_command_that_it_was_opened_with_stays() {
    let home = Home::new("command");
    let pane = home.begin_with("top", &["/bin/sh"]);
    thread::sleep(Duration::from_millis(300));
    assert!(!home.list.end_plain(pane).unwrap() && home.is_awake(pane), "even if it's a shell");
}

/// Only root may ask much about `top`, though everybody may run it.
#[cfg(target_os = "macos")]
#[test]
fn what_runs_there_as_another_user_keeps_it_too() {
    let home = Home::new("root");
    let pane = home.begin("docs");
    home.run(pane, "/usr/bin/top -l 0 > /dev/null & touch it", "it");
    assert!(!home.list.end_plain(pane).unwrap() && home.is_awake(pane));
}

/// Between the Enter and the command, a shell has work of its own, and the system shows no program for it.
#[test]
fn a_command_that_a_shell_is_about_to_run_keeps_it() {
    if !Path::new("/bin/zsh").exists() {
        return;
    }
    let home = Home::new("hook");
    // Each command waits for the file, however long this takes to ask.
    let rc = "zmodload zsh/zselect\npreexec() { until [[ -e go ]] { zselect -t 1 } }\n";
    fs::write(home.path.join(".zshrc"), rc).unwrap();
    let go = home.path.join("go");
    fs::write(&go, "").unwrap();
    let pane = home.begin_in("docs", &[], "/bin/zsh");
    for delay in [40, 80, 120] {
        fs::remove_file(&go).unwrap();
        let window = home.show(pane);
        say(&window, &Request::Text("touch it\r".into()));
        thread::sleep(Duration::from_millis(delay));
        leave(window);
        assert!(!home.list.end_plain(pane).unwrap(), "{delay} ms later");
        assert!(!home.list.sleep_at_rest(pane).unwrap(), "{delay} ms later");
        assert!(!home.path.join("it").exists());
        fs::write(&go, "").unwrap();
        until(|| home.path.join("it").exists());
        fs::remove_file(home.path.join("it")).unwrap();
        thread::sleep(Duration::from_millis(100));
    }
    until(|| home.list.end_plain(pane).unwrap());
}

/// Each of these reads key by key, as the prompt does, so only the marks of the shell tell them from it.
#[test]
fn a_shell_that_marks_its_commands_says_when_it_waits() {
    if !Path::new("/bin/zsh").exists() {
        return;
    }
    let home = Home::new("marks");
    fs::write(home.path.join(".zshrc"), "unset HISTFILE\n").unwrap();
    let pane = home.begin_in("docs", &[], "/bin/zsh");
    let details = || home.list.details(pane).unwrap().unwrap();
    for (line, keys) in [("vared -c answer", "\r"), ("read -sk1 answer", "x")] {
        let window = home.show(pane);
        say(&window, &Request::Text(format!("touch it; {line}; touch over\r")));
        until(|| home.path.join("it").exists());
        fs::remove_file(home.path.join("it")).unwrap();
        // Until the system shows it.
        thread::sleep(Duration::from_millis(200));
        assert_eq!(details().at_prompt, Some(false), "{line}");
        leave(window);
        assert!(!home.list.end_plain(pane).unwrap() && home.is_awake(pane), "{line}");
        home.run(pane, keys, "over");
        until(|| details().at_prompt == Some(true));
    }
    home.run(pane, "sleep 100 & touch it", "it");
    until(|| details().at_prompt == Some(true));
    assert!(!home.list.end_plain(pane).unwrap() && home.is_awake(pane), "its marks say nothing of what is behind");
    home.run(pane, "kill %1; touch it", "it");
    let window = home.show(pane);
    say(&window, &Request::Text("\r".into()));
    thread::sleep(Duration::from_millis(200)); // for the shell to read it
    until(|| details().at_prompt == Some(true));
    leave(window);
    assert!(home.list.end_plain(pane).unwrap() && !home.list.has(pane).unwrap());
}

/// A shell runs a command for a key that its user chose, or for an Enter that Sofya took for a line break. So no Enter
/// doesn't mean that nobody gave it something to do.
#[test]
fn a_shell_that_works_with_no_enter_stays() {
    let key = |code: &str, letter: char, ctrl: bool| {
        let (action, text) = (Action::Press, (!ctrl).then(|| letter.to_string()));
        Request::Key(Key { code: code.into(), action, shift: false, ctrl, alt: false, plain: Some(letter), text })
    };
    let enter = Key {
        code: "Enter".into(),
        action: Action::Press,
        shift: false,
        ctrl: false,
        alt: false,
        plain: None,
        text: None,
    };
    let a_key = vec![key("KeyG", 'g', true)];
    let line = "touch began; sleep 2; echo ";
    let mut after_a_backslash: Vec<Request> = line.chars().map(|letter| Request::Text(letter.into())).collect();
    after_a_backslash.extend([key("Backslash", '\\', false), key("Backslash", '\\', false), Request::Key(enter)]);
    for (name, typed) in [("key", a_key), ("backslash", after_a_backslash)] {
        let home = Home::new(name);
        fs::write(home.path.join(".profile"), "bind -x '\"\\C-g\": \"touch began; sleep 2\"'\n").unwrap();
        let (automatic, folder) = (Some("docs".into()), Some(home.path.clone()));
        let pane = Pane { session: "docs".into(), automatic, folder, ..Pane::default() };
        let pane = home.list.add(|_| Ok::<_, Error>(pane)).unwrap();
        home.start(&pane, &[], "/bin/bash");
        let window = home.show(pane.number);
        home.until_it_waits(pane.number);
        thread::sleep(Duration::from_secs(4)); // by now it's no new shell
        for request in &typed {
            say(&window, request);
        }
        until(|| home.path.join("began").exists());
        leave(window);
        assert!(!home.list.close(pane.number, true, || false).unwrap() && home.is_awake(pane.number), "{name}");
    }
}

/// On a busy machine, what a shell runs before its first prompt may take longer than anybody would guess.
#[test]
fn a_shell_that_takes_long_to_start_goes_with_its_tab_if_nobody_touched_it() {
    let home = Home::new("slow");
    let (pane, window) = home.begin_slowly("docs");
    leave(window);
    thread::scope(|scope| {
        scope.spawn(|| home.let_go_after(4));
        assert!(home.list.close(pane, true, || false).unwrap() && !home.list.has(pane).unwrap());
    });
}

/// What it does once it has started may be what somebody typed meanwhile, with an Enter or without one.
#[test]
fn a_shell_that_takes_long_to_start_stays_if_somebody_typed_in_it() {
    let home = Home::new("early");
    for (name, typed) in [("line", "echo hello\r"), ("key", "\x07")] {
        let (pane, window) = home.begin_slowly(name);
        say(&window, &Request::Text(typed.into()));
        leave(window);
        assert!(!home.list.close(pane, true, || false).unwrap() && home.is_awake(pane), "{name}");
    }
}

/// Its keys may come after the order to close it, as from another machine.
#[test]
fn a_slow_shell_stays_with_what_was_typed_while_its_tab_was_closing() {
    let home = Home::new("late");
    let (pane, window) = home.begin_slowly("docs");
    let list = home.list.clone();
    let closing = thread::spawn(move || list.close(pane, true, || false).unwrap());
    home.let_go_after(6);
    home.until_it_waits(pane);
    say(&window, &Request::Text("touch said\r".into()));
    until(|| home.path.join("said").exists());
    thread::sleep(Duration::from_millis(300)); // by now it waits at its prompt again
    leave(window);
    assert!(!closing.join().unwrap() && home.is_awake(pane));
}

/// That says nothing of what its shell does.
#[test]
fn a_slow_shell_goes_though_its_server_takes_long_to_answer() {
    let home = Home::new("stuck");
    let (pane, window) = home.begin_slowly("docs");
    leave(window);
    let list = home.list.clone();
    let closing = thread::spawn(move || list.close(pane, true, || false).unwrap());
    thread::sleep(Duration::from_millis(3300)); // it's no new shell any more
    home.signal(pane, "-STOP");
    thread::sleep(Duration::from_secs(3)); // longer than anybody waits for one answer
    home.signal(pane, "-CONT");
    home.let_go_after(0);
    assert!(closing.join().unwrap() && !home.list.has(pane).unwrap());
}

/// A server lives as long as its shell, so the app is often newer.
#[test]
fn a_server_that_cannot_say_whether_somebody_typed_there_keeps_a_slow_shell() {
    let home = Home::new("older");
    let (pane, window) = home.begin_slowly("docs");
    home.make_older(pane);
    leave(window);
    assert!(!home.list.close(pane, true, || false).unwrap() && home.is_awake(pane));
    home.let_go_after(0);
    home.until_it_waits(pane);
    assert!(home.list.close(pane, true, || false).unwrap(), "once it waits, nothing would be lost");
}

type Happens = fn(&Home, u32, &UnixStream);

/// Closes the tab of a window with a shell that waits and a slow one, or with `alone` only the slow one. True if what was
/// closed is gone. `before` that, and `meanwhile`, something happens to the slow one.
fn close_slow_split(name: &str, alone: bool, [before, meanwhile]: [Happens; 2]) -> bool {
    let home = Home::new(name);
    let one = home.begin("docs");
    let (slow, window) = home.begin_slowly_beside(one);
    before(&home, slow, &window);
    let list = home.list.clone();
    let closing = thread::spawn(move || {
        let close = if alone { list.close_split(slow, "a1", || false) } else { list.close_window(one, true, || false) };
        close.unwrap()
    });
    meanwhile(&home, slow, &window);
    leave(window);
    let went = closing.join().unwrap();
    assert_eq!([one, slow].map(|pane| home.list.has(pane).unwrap()), [alone || !went, !went], "{name}");
    assert!(went || home.is_awake(slow), "{name}");
    let beside = if went {
        vec![]
    } else if alone {
        vec![slow]
    } else {
        vec![one, slow]
    };
    assert_eq!(home.list.shells_beside(slow).unwrap(), beside, "{name}: all of a window stay together");
    went
}

/// As when it has the window for itself.
#[test]
fn a_slow_shell_beside_another_goes_unless_somebody_typed_in_it() {
    const NOTHING: Happens = |_, _, _| {};
    let goes_on: Happens = |home, _, _| home.let_go_after(4);
    let early: Happens = |_, _, window| say(window, &Request::Text("echo hello\r".into()));
    let late: Happens = |home, slow, window| {
        home.let_go_after(6);
        home.until_it_waits(slow);
        say(window, &Request::Text("touch said\r".into()));
        until(|| home.path.join("said").exists());
        thread::sleep(Duration::from_millis(300)); // by now it waits at its prompt again
    };
    // Its server takes longer to answer than anybody waits, which says nothing of what its shell does.
    let stuck: Happens = |home, slow, _| {
        thread::sleep(Duration::from_millis(3300)); // it's no new shell any more
        home.signal(slow, "-STOP");
        thread::sleep(Duration::from_secs(3));
        home.signal(slow, "-CONT");
        home.let_go_after(0);
    };
    // A server lives as long as its shell, and an older one can't say whether somebody typed there.
    let older: Happens = |home, slow, _| home.make_older(slow);
    thread::scope(|scope| {
        for (name, happens, goes) in [
            ("slow", [NOTHING, goes_on], true),
            ("early", [early, NOTHING], false),
            ("late", [NOTHING, late], false),
            ("stuck", [NOTHING, stuck], true),
            ("older", [older, NOTHING], false),
        ] {
            for (what, alone) in [("split", true), ("tab", false)] {
                let name = format!("{what}-{name}");
                scope.spawn(move || assert_eq!(close_slow_split(&name, alone, happens), goes, "{name}"));
            }
        }
    });
}

/// The helpers of some prompts run like this.
#[test]
fn what_has_no_terminal_keeps_nothing() {
    let home = Home::new("helper");
    let pane = home.begin("docs");
    // A Mac has no `setsid`, and not every Linux has Perl.
    let helper = if cfg!(target_os = "linux") {
        "set +m; setsid /bin/sh -c 'touch it; sleep 5' &"
    } else {
        "set +m; perl -e 'use POSIX; setsid(); open(F, \">it\"); close(F); sleep 5' &"
    };
    home.run(pane, helper, "it");
    home.until_it_waits(pane);
    assert!(home.list.end_plain(pane).unwrap() && !home.list.has(pane).unwrap());
}

#[test]
fn whatever_has_a_name_or_a_second_window_stays_awake() {
    let home = Home::new("named");
    let numbers = ["one", "two", "three"].map(|name| home.begin(name));
    let [session, window, beside] = numbers;
    home.list.rename_session("one", "work").unwrap().unwrap();
    home.list.edit(window, |pane| pane.name = "logs".into()).unwrap();
    let second = home.list.add(|_| Ok::<_, Error>(Pane { session: "three".into(), ..Pane::default() })).unwrap();
    for pane in numbers {
        assert!(!home.list.end_plain(pane).unwrap() && home.is_awake(pane));
    }
    let damaged = home.list.place(second.number).file;
    fs::write(&damaged, "half a fi").unwrap();
    assert!(!home.list.end_plain(beside).unwrap() && home.is_awake(beside), "nobody can tell where that one is");
    fs::remove_file(damaged).unwrap();
    assert!(home.list.end_plain(beside).unwrap());
    assert!(home.list.has(session).unwrap() && home.list.has(window).unwrap());
}

/// Its user ends it by hand, so a name, a second window or a tab don't keep it as they do in `end_plain`.
#[test]
fn a_shell_that_waits_sleeps_when_its_user_says_so_with_all_that_it_was() {
    let home = Home::new("rest");
    let pane = home.begin("docs");
    home.list.rename_session("docs", "work").unwrap().unwrap();
    home.list.edit(pane, |pane| pane.name = "logs".into()).unwrap();
    let beside = home.list.add(|_| Ok::<_, Error>(Pane { session: "work".into(), ..Pane::default() })).unwrap();
    fs::create_dir(home.path.join("in")).unwrap();
    home.run(pane, "cd in; touch ../it", "it");
    home.until_it_waits(pane);
    let window = home.show(pane);
    let is = || home.list.read().unwrap().into_iter().find(|one| one.number == pane).unwrap();
    let before = is();
    assert!(home.list.sleep_at_rest(pane).unwrap() && home.list.process(pane).unwrap().is_none());
    drop(window);
    let after = is();
    assert_eq!((after.session.as_str(), after.name.as_str(), after.order), ("work", "logs", before.order));
    assert_eq!(after.folder.unwrap().file_name(), Some("in".as_ref()), "the next shell begins there");
    assert!(home.list.sleep_at_rest(pane).unwrap(), "it does already");
    assert!(home.list.has(beside.number).unwrap());
}

/// The panel says that it sleeps. By now somebody may be in it, or on their way.
#[test]
fn only_what_still_sleeps_leaves_the_list_and_no_shell_ends_for_it() {
    let home = Home::new("asleep");
    let [woken, asleep] = ["docs", "code"].map(|name| home.begin(name));
    assert!(
        !home.list.remove_asleep(woken, home.list.last_server(woken).unwrap()).unwrap() && home.is_awake(woken),
        "even if its shell only waits"
    );
    home.list.sleep(asleep).unwrap();
    let last = home.list.last_server(asleep).unwrap();
    let starting = fs::File::options().write(true).open(home.list.place(asleep).lock).unwrap();
    starting.lock().unwrap();
    assert!(
        !home.list.remove_asleep(asleep, last).unwrap() && home.list.has(asleep).unwrap(),
        "a server is starting there"
    );
    starting.unlock().unwrap();
    assert!(home.list.remove_asleep(asleep, last).unwrap() && !home.list.has(asleep).unwrap());
    assert!(home.list.remove_asleep(asleep, last).unwrap(), "nothing is left to do");
    assert!(home.is_awake(woken));
}

/// Whoever had it meanwhile left another folder there, or a conversation.
#[test]
fn one_that_woke_and_sleeps_again_is_not_the_one_that_was_ended() {
    let home = Home::new("again");
    let pane = home.begin("docs");
    let last = home.list.last_server(pane).unwrap();
    assert!(last.is_some() && home.list.sleep_at_rest(pane).unwrap());
    home.start(&Pane { number: pane, ..Pane::default() }, &[], "/bin/bash");
    until(|| home.list.process(pane).unwrap().is_some());
    home.list.sleep(pane).unwrap();
    assert!(!home.list.remove_asleep(pane, last).unwrap() && home.list.has(pane).unwrap());
    let last = home.list.last_server(pane).unwrap();
    assert!(home.list.remove_asleep(pane, last).unwrap() && !home.list.has(pane).unwrap());
}

/// Its server waits for the first window, which says how large the shell has to be.
#[test]
fn one_that_somebody_is_just_waking_is_not_put_to_sleep() {
    let home = Home::new("waking");
    let pane = home.begin("docs");
    home.list.sleep(pane).unwrap();
    let environment = [("SOFYA_STATE_DIR".into(), home.path.clone().into())];
    let how = Start { environment: Some(&environment), ..Start::default() };
    let sleeping = Pane { number: pane, ..Pane::default() };
    home.list.start_with(Path::new(env!("CARGO_BIN_EXE_sofya-server")), &sleeping, how).unwrap();
    let server = home.list.process(pane).unwrap();
    assert!(server.is_some_and(|server| sofya_kernel::child(server).unwrap().is_none()), "it has no shell yet");
    assert!(!home.list.sleep_at_rest(pane).unwrap() && home.list.process(pane).unwrap() == server);
    leave(home.show(pane));
}

#[test]
fn whoever_wakes_one_as_it_leaves_the_list_has_it_or_is_told_that_it_went() {
    let home = Home::new("wakes");
    let mut stayed = 0;
    for turn in 0..40_u32 {
        let pane = home.begin("docs");
        home.list.sleep(pane).unwrap();
        let last = home.list.last_server(pane).unwrap();
        let went = thread::scope(|scope| {
            let end = scope.spawn(|| {
                thread::sleep(Duration::from_millis(u64::from(turn % 10)));
                // A server that is slow to answer is an error, and then the pane stays too.
                home.list.remove_asleep(pane, last).unwrap_or(false)
            });
            let sleeping = Pane { number: pane, ..Pane::default() };
            let environment = [("SOFYA_STATE_DIR".into(), home.path.clone().into())];
            let how = Start { environment: Some(&environment), size: Some([80, 24]), ..Start::default() };
            let _ = home.list.start_with(Path::new(env!("CARGO_BIN_EXE_sofya-server")), &sleeping, how);
            end.join().unwrap()
        });
        assert_eq!(home.list.has(pane).unwrap(), !went, "turn {turn}");
        assert!(!went || home.list.process(pane).unwrap().is_none(), "turn {turn}: no shell is on no list");
        if !went {
            until(|| home.list.status(pane).is_ok_and(|status| status.is_some())); // whoever woke it has the shell
        }
        stayed += u32::from(!went);
        home.list.kill(pane).unwrap();
    }
    assert!((1..40).contains(&stayed), "{stayed} stayed: they always came too early, or too late");
}

#[test]
fn one_that_an_app_shows_stays() {
    let home = Home::new("shown");
    let pane = home.begin("docs");
    let window = home.show(pane);
    assert!(!home.list.end_plain(pane).unwrap() && home.is_awake(pane));
    leave(window);
    assert!(home.list.end_plain(pane).unwrap());
}

#[test]
fn whoever_comes_while_it_goes_finds_it_or_is_told_that_it_went() {
    let home = Home::new("races");
    let mut stayed = 0;
    for turn in 0..48_u32 {
        let pane = home.begin("docs");
        let went = thread::scope(|scope| {
            let end = scope.spawn(|| home.list.end_plain(pane));
            thread::sleep(Duration::from_millis(u64::from(turn / 3) * 5));
            let found = match turn % 3 {
                0 => home.list.edit(pane, |pane| pane.name = "mine".into()).unwrap(),
                1 => home.list.rename_session("docs", "work").unwrap().is_ok() && home.list.has(pane).unwrap(),
                _ => {
                    let program = Path::new(env!("CARGO_BIN_EXE_sofya-server"));
                    let sleeping = Pane { number: pane, ..Pane::default() };
                    let environment = [("SOFYA_STATE_DIR".into(), home.path.clone().into())];
                    let how = Start { environment: Some(&environment), size: Some([80, 24]), ..Start::default() };
                    let _ = home.list.start_with(program, &sleeping, how);
                    false
                }
            };
            let ended = end.join().unwrap();
            // One that is starting again may not answer yet, which is an error, and then the pane stays too.
            let went = if turn % 3 == 2 { ended.unwrap_or(false) } else { ended.unwrap() };
            assert!(!(found && went), "turn {turn}: it had a name");
            assert!(!found || home.is_awake(pane), "turn {turn}: it had a name, and lost its shell");
            went
        });
        assert_eq!(home.list.has(pane).unwrap(), !went, "turn {turn}");
        assert!(!went || home.list.process(pane).unwrap().is_none(), "turn {turn}: no shell is on no list");
        stayed += u32::from(!went);
        home.list.kill(pane).unwrap();
    }
    assert!((1..48).contains(&stayed), "{stayed} stayed: they always came too early, or too late");
}

#[test]
fn one_that_an_ssh_went_from_ends_with_its_tab_until_somebody_is_in_it() {
    let home = Home::new("way");
    let begin = |name: &str| {
        let pane = home.begin(name);
        home.run(pane, &format!("touch it; {}", home.ssh("never")), "it");
        assert!(home.list.cover(pane, true).unwrap());
        thread::sleep(Duration::from_millis(10));
        pane
    };
    let is_covered = |pane| home.list.read().unwrap().iter().any(|one| one.number == pane && one.covered);
    let way = begin("way");
    assert!(is_covered(way));
    assert!(home.list.close(way, true, || false).unwrap(), "it goes with its tab, though that runs");

    let visited = begin("visited");
    home.list.visit(visited).unwrap();
    let typed_in = begin("typed-in");
    home.list.keep(&home.list.read().unwrap().into_iter().find(|pane| pane.number == typed_in).unwrap()).unwrap();
    for pane in [visited, typed_in] {
        assert!(!is_covered(pane), "it's in the lists again");
        assert!(!home.list.close(pane, true, || false).unwrap() && home.is_awake(pane), "and what runs there goes on");
    }

    // Its tab is in an app that is gone.
    let lost = begin("lost");
    home.list.note_tabs("a1", &[lost].into()).unwrap();
    assert!(!home.list.close(lost, true, || false).unwrap() && is_covered(lost), "its user may be back");
    home.list.let_show(lost).unwrap();
    assert!(!is_covered(lost) && home.is_awake(lost));
}

/// What somebody did there meanwhile isn't for the first tab to end.
#[test]
fn one_that_somebody_found_while_its_tab_was_away_is_not_taken_back() {
    let home = Home::new("found");
    let begin = |name: &str| {
        let pane = home.begin(name);
        home.run(pane, &format!("touch it; {}", home.ssh("never")), "it");
        assert!(home.list.cover(pane, true).unwrap());
        home.list.let_show(pane).unwrap();
        pane
    };
    let read = |number| home.list.read().unwrap().into_iter().find(|pane| pane.number == number).unwrap();
    let is_theirs = |pane, how: &str| {
        assert!(!home.list.cover_again(pane).unwrap() && !read(pane).covered && !read(pane).way, "{how}");
        assert!(
            !home.list.close(pane, true, || false).unwrap() && home.is_awake(pane),
            "{how}: what runs there goes on"
        );
    };

    let nobodys = begin("nobodys");
    home.list.change(|panes| panes.iter_mut().for_each(|pane| pane.visited = 7)).unwrap();
    assert!(read(nobodys).way && last(&home.list.read().unwrap()).is_none(), "nobody is led there unasked");
    assert!(home.list.cover_again(nobodys).unwrap() && read(nobodys).covered, "the app is back");
    assert!(home.list.close(nobodys, true, || false).unwrap());

    let visited = begin("visited");
    home.list.visit(visited).unwrap();
    is_theirs(visited, "somebody went to it");

    // The app that had it was killed, and the clock went back since, so that is still to come.
    let early = begin("early");
    let mut gone = sofya_kernel::start(&mut Command::new("true")).unwrap();
    gone.wait().unwrap();
    let file = home.list.place(early).file;
    let said = fs::read_to_string(&file).unwrap();
    let holder = format!(r#"{{"holder":{{"process":{},"since":{}}},"#, gone.id(), u64::MAX / 4);
    fs::write(&file, said.replacen('{', &holder, 1)).unwrap();
    assert!(!read(early).covered && read(early).way);
    home.list.note_visits(&[(early, SystemTime::now())]).unwrap();
    is_theirs(early, "somebody went to it, though the clock says that it was before");

    let typed_in = begin("typed-in");
    home.list.edit(typed_in, |pane| pane.kept = true).unwrap();
    is_theirs(typed_in, "a command of a build from before used it");

    let again = begin("again");
    home.list.sleep(again).unwrap();
    home.start(&read(again), &[], "/bin/bash");
    home.run(again, "touch anew; sleep 100", "anew");
    is_theirs(again, "it's another shell, as after a restart of the machine");
}

#[test]
fn one_that_an_ssh_went_from_stays_with_what_else_its_user_runs_there() {
    let home = Home::new("jobs");
    let cover = |name: &str, line: &str| {
        let pane = home.begin(name);
        home.run(pane, line, "it");
        assert!(home.list.cover(pane, true).unwrap());
        pane
    };
    let is_covered = |pane| home.list.read().unwrap().iter().any(|one| one.number == pane && one.covered);
    let ssh = home.ssh("never");
    for (turn, line) in [
        format!("sleep 100 & touch it; {ssh}"),
        "sleep 100 & touch it".into(),
        "touch it; sleep 100".into(),
        "touch it; exec sleep 100".into(),
    ]
    .iter()
    .enumerate()
    {
        let pane = cover(&format!("s{turn}"), line);
        assert!(!home.list.close(pane, true, || false).unwrap() && home.is_awake(pane), "{line}");
        assert!(!is_covered(pane), "nobody goes back to it: {line}");
    }
    let whole = cover("whole", &format!("touch it; {ssh} | cat"));
    assert!(home.list.close(whole, true, || false).unwrap(), "that's all of the same line");

    let over = home.ssh("over");
    let busy = cover("busy", &format!("sleep 100 & touch it; {over}"));
    let next = cover("next", &format!("touch it; {over}; sleep 100"));
    let only = cover("only", &format!("touch it; {over}"));
    let ends = [busy, next, only].map(|pane| {
        let list = home.list.clone();
        thread::spawn(move || list.end_after_ssh(pane).unwrap())
    });
    fs::write(home.path.join("over"), "").unwrap();
    until(|| !home.list.has(only).unwrap());
    thread::sleep(Duration::from_secs(3)); // longer than the looks at the others took
    assert!(home.is_awake(busy) && home.is_awake(next));
    for pane in [busy, next] {
        home.list.cover(pane, false).unwrap();
    }
    for one in ends {
        one.join().unwrap();
    }
}

/// Only an ssh that its user logged in by is nothing to lose. A window with any other once ended with the tab that came
/// through it, and so did the job that the ssh was a part of.
#[test]
fn one_that_was_covered_stays_with_a_job_that_has_an_ssh_in_it() {
    let home = Home::new("job");
    let ssh = home.ssh("never");
    fs::write(home.path.join("job"), format!("{ssh}\n: > after\n")).unwrap();
    for (turn, line) in [
        "touch it; /bin/sh job".to_owned(),
        format!("touch it; /bin/sh -c '{ssh}; : > after'"),
        "touch it; ./ssh box never".into(),
        "touch it; ./ssh -N never".into(),
        "touch it; ./ssh -o RemoteCommand=make never".into(),
        format!("touch it; {ssh} < /dev/null"),
    ]
    .iter()
    .enumerate()
    {
        let pane = home.begin(&format!("j{turn}"));
        home.run(pane, line, "it");
        assert!(home.list.cover(pane, true).unwrap());
        assert!(!home.list.close(pane, true, || false).unwrap() && home.is_awake(pane), "{line}");
        let is_covered = home.list.read().unwrap().iter().any(|one| one.number == pane && one.covered);
        assert!(!is_covered && !home.path.join("after").exists(), "it goes on, where its user finds it: {line}");
    }
}

#[test]
fn one_that_got_a_name_or_a_second_window_while_its_tab_was_away_stays_in_the_lists() {
    let home = Home::new("wanted");
    for name in ["named", "called", "joined"] {
        let pane = home.begin(name);
        home.run(pane, &format!("touch it; {}", home.ssh("never")), "it");
        assert!(home.list.cover(pane, true).unwrap());
        home.list.let_show(pane).unwrap();
        match name {
            "named" => home.list.rename_session(name, "garden").unwrap().unwrap(),
            "called" => drop(home.list.edit(pane, |pane| pane.name = "logs".into()).unwrap()),
            _ => drop(home.list.add(|_| Ok::<_, Error>(Pane { session: name.into(), ..Pane::default() })).unwrap()),
        }
        assert!(!home.list.cover_again(pane).unwrap(), "{name}");
        let read = home.list.read().unwrap().into_iter().find(|one| one.number == pane).unwrap();
        assert!(!read.covered && !read.way, "{name}");
        assert!(!home.list.close(pane, true, || false).unwrap() && home.is_awake(pane), "{name}");
    }
}
