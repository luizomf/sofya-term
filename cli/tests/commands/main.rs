//! The commands as they are typed, with servers of their own.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    fs::{self, DirBuilder},
    net::Shutdown,
    os::{
        fd::{AsFd as _, OwnedFd},
        unix::fs::DirBuilderExt,
    },
    path::PathBuf,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(target_os = "linux")]
mod bring;
mod closing;
mod covered;
mod empty;
mod exhausted;
mod far;
mod gone;
mod held;
mod hung;
mod output;
mod owed;
mod report;
mod respawn;
mod round;
mod several;
mod signed;
mod split;

use sofya_panes::{List, Pane};

const PATIENCE: Duration = Duration::from_secs(10);

fn finish(command: &mut Command) -> Output {
    let started = sofya_kernel::start(command.stdout(Stdio::piped()).stderr(Stdio::piped()));
    started.unwrap().wait_with_output().unwrap()
}

/// A list of its own. What still runs in it ends when this is dropped.
struct Home {
    folder: PathBuf,
    list: List,
}

impl Home {
    fn new(name: &str) -> Self {
        // Short, since the path of a socket has at most 104 bytes.
        let folder = PathBuf::from("/tmp").join(format!("sofya-cli-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let list = List::at(&folder).unwrap();
        Self { folder, list }
    }

    /// Runs it as a program in this window would, or outside of any.
    fn type_in(&self, pane: Option<u32>, line: &[&str]) -> Output {
        finish(&mut self.command(pane, line))
    }

    /// Runs it with a terminal as its input, as a person does. Returns the exit code and what it said.
    fn by_hand(&self, pane: Option<u32>, line: &[&str]) -> (i32, String) {
        let (_pty, pts) = sofya_kernel::open_pty().unwrap();
        let typed = pts.as_fd().try_clone_to_owned().unwrap();
        let Output { status, stderr, .. } = finish(self.command(pane, line).stdin(typed));
        (status.code().unwrap(), String::from_utf8(stderr).unwrap().trim_end().to_owned())
    }

    fn command(&self, pane: Option<u32>, line: &[&str]) -> Command {
        let sofya = PathBuf::from(env!("CARGO_BIN_EXE_sofya-cli"));
        assert!(sofya.with_file_name("sofya-server").exists(), "build it first: cargo build -p sofya-server");
        let mut command = Command::new(sofya);
        command.args(line).current_dir(&self.folder);
        command.env("SOFYA_STATE_DIR", &self.folder).env("SHELL", "/bin/sh").env("SECRET", "hunter2");
        // The user's own shell files would change the tests, and a history would be written while the folder is being
        // removed.
        command.env("HOME", &self.folder).env("HISTFILE", "/dev/null");
        command
            .env_remove("TMUX")
            .env_remove("SOFYA_PANE")
            .env_remove("SSH_CONNECTION")
            .env("SOFYA_LIST", &self.folder);
        if let Some(pane) = pane {
            command.env("SOFYA_PANE", format!("%{pane}"));
        }
        command
    }

    /// What it printed, or its exit code and what went wrong.
    fn run_in(&self, pane: Option<u32>, line: &[&str]) -> Result<String, (i32, String)> {
        let Output { status, stdout, stderr } = self.type_in(pane, line);
        let [out, wrong] = [stdout, stderr].map(|said| String::from_utf8(said).unwrap().trim_end().to_owned());
        if status.success() { Ok(out) } else { Err((status.code().unwrap(), wrong)) }
    }

    fn run(&self, line: &[&str]) -> Result<String, (i32, String)> {
        self.run_in(None, line)
    }

    /// The same with zsh in the windows, whose commands are marked. Returns everything that it said.
    fn with_zsh(&self, line: &[&str]) -> (i32, String) {
        let mut command = self.command(None, line);
        let Output { status, stdout, stderr } = finish(command.env("SHELL", "/bin/zsh").env("HOME", &self.folder));
        let said = String::from_utf8([stdout, stderr].concat()).unwrap();
        (status.code().unwrap(), said.trim_end().to_owned())
    }

    /// Goes to these windows in this order. Two within a millisecond would have the same time.
    fn visit(&self, panes: &[u32]) {
        for pane in panes {
            self.list.visit(*pane).unwrap();
            thread::sleep(Duration::from_millis(3));
        }
    }

    fn panes(&self) -> Vec<Pane> {
        self.list.read().unwrap()
    }

    /// Waits until something other than zsh is in front. Empty means that the server didn't have time to answer.
    fn until_a_command_runs(&self, pane: &str) {
        let front = || self.with_zsh(&["display", "-p", "-t", pane, "#{pane_current_command}"]).1;
        self.until("a command that runs", || !matches!(front().as_str(), "" | "zsh"));
    }

    fn until(&self, what: &str, mut done: impl FnMut() -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done() {
            assert!(Instant::now() < end, "it never came to {what}: {:?}", self.panes());
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.folder.join(name)).unwrap_or_default()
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

fn names(panes: &[Pane]) -> Vec<String> {
    panes.iter().map(|pane| format!("{}:{}", pane.session, pane.label())).collect()
}

/// Runs this as a job of the user's systemd, and returns whether it went well. Most containers have none.
#[cfg(target_os = "linux")]
fn as_a_job(kind: &[&str], line: &Command) -> bool {
    let mut run = Command::new("systemd-run");
    run.args(["--user", "--quiet", "--collect"]).args(kind);
    for one in line.get_envs().filter_map(|(name, value)| Some([name, value?])) {
        run.arg("--setenv").arg(one.join("=".as_ref()));
    }
    run.arg(line.get_program()).args(line.get_args());
    sofya_kernel::output(&mut run).is_ok_and(|done| done.status.success())
}

/// As from a timer or a queue: when a service is over, systemd ends whatever it left running.
#[test]
#[cfg(target_os = "linux")]
fn a_window_that_a_service_opens_outlives_it() {
    if !as_a_job(&["--wait"], &Command::new("true")) {
        return;
    }
    let home = Home::new("service");
    assert!(as_a_job(&["--wait"], &home.command(None, &["new", "-d", "-s", "job", "sleep 60"])));
    thread::sleep(Duration::from_millis(500));
    assert_eq!(home.run(&["ls"]), Ok("job: 1 window, 1 awake".into()));
}

/// The server then starts where it is, without a scope of its own.
#[test]
#[cfg(target_os = "linux")]
fn a_service_with_no_way_to_the_bus_opens_a_window_too() {
    if !as_a_job(&["--wait"], &Command::new("true")) {
        return;
    }
    let home = Home::new("no-bus");
    fs::create_dir(home.folder.join("systemd")).unwrap();
    // Somebody listens there, and never answers.
    let _silent =
        ["bus", "systemd/private"].map(|name| std::os::unix::net::UnixListener::bind(home.folder.join(name)).unwrap());
    for (name, runtime) in [("gone", std::path::Path::new("/nowhere")), ("silent", &home.folder)] {
        let mut line = home.command(None, &["new", "-d", "-s", name, "sleep 60"]);
        let bus = format!("unix:path={}/bus", runtime.display());
        line.env("XDG_RUNTIME_DIR", runtime).env("DBUS_SESSION_BUS_ADDRESS", bus);
        // Without a scope the server ends with its service, unless the service lets it live.
        assert!(as_a_job(&["--wait", "-p", "KillMode=process"], &line));
        assert!(home.run(&["ls"]).unwrap().contains(&format!("{name}: 1 window, 1 awake")), "{name}");
    }
}

/// It's the same with an app of the desktop, which shares one scope with all that it starts.
#[test]
#[cfg(target_os = "linux")]
fn a_program_that_takes_all_the_memory_ends_no_shell_but_its_own() {
    if !as_a_job(&["--scope"], &Command::new("true")) {
        return;
    }
    let home = Home::new("memory");
    let sofya = env!("CARGO_BIN_EXE_sofya-cli");
    let mut both = Command::new("/bin/sh");
    both.arg("-c").arg(format!("{sofya} new -d -s greedy 'exec sh' && {sofya} new -d -s other 'exec sh'"));
    for (name, value) in home.command(None, &[]).get_envs().filter_map(|(name, value)| Some((name, value?))) {
        both.env(name, value);
    }
    assert!(as_a_job(&["--scope"], &both));
    let group = |pane: u32| {
        let process = home.list.process(pane).unwrap().unwrap();
        let group = fs::read_to_string(format!("/proc/{process}/cgroup")).unwrap();
        group.trim_end().trim_start_matches("0::").to_owned()
    };
    let (events, greedy) =
        (format!("/sys/fs/cgroup{}/memory.events", group(1)), group(1).rsplit('/').next().unwrap().to_owned());
    assert_ne!(group(1), group(2), "each has its own");
    // Without the limit it would take the memory of the whole machine.
    let limit = ["--user", "set-property", "--runtime", &greedy, "MemoryMax=100M", "MemorySwapMax=0"];
    assert!(sofya_kernel::output(Command::new("systemctl").args(limit)).unwrap().status.success());
    // It looks for the end of a line that has none. Not every `tail` keeps all of it.
    let line = "sleep 1; sed p /dev/zero; echo it is $?";
    home.run(&["type", "-t", "greedy", "--enter", "--no-wait", line]).unwrap();
    // The server has the same limit. If it needs memory before the kernel has all of this back, as for somebody who asks
    // for the screen, the kernel ends it too. So nobody asks it anything until then.
    let end = Instant::now() + PATIENCE;
    while fs::read_to_string(&events).is_ok_and(|events| events.contains("\noom_kill 0\n")) {
        assert!(Instant::now() < end, "nothing was killed");
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(500));
    let screen = home.run(&["capture-pane", "-t", "greedy"]);
    let now = fs::read_to_string(events);
    assert!(screen.as_ref().is_ok_and(|screen| screen.contains("\nit is 137")), "{screen:?} {now:?}");
    thread::sleep(Duration::from_secs(1)); // for systemd to act on it
    assert_eq!(home.run(&["ls"]), Ok("greedy: 1 window, 1 awake\nother: 1 window, 1 awake".into()));
}

#[test]
fn windows_made_with_no_command_only_sleep_in_the_list() {
    let home = Home::new("sleep");
    assert_eq!(home.run(&["ls"]), Ok(String::new()));
    assert_eq!(home.run(&["new-session", "-dP", "-s", "notes", "-c", "/usr"]), Ok("notes:1".into()));
    assert_eq!(home.run(&["neww", "-dP", "-t", "notes", "-n", "two words", "-c", "/"]), Ok("notes:2".into()));
    let elsewhere = finish(home.command(None, &["new", "-dP"]).current_dir("/usr"));
    assert_eq!(String::from_utf8(elsewhere.stdout).unwrap(), "usr:1\n", "by the folder where it's typed");
    assert_eq!(home.run(&["ls"]).unwrap().lines().next(), Some("notes: 2 windows, 0 awake"));
    let windows = home.run(&["list-windows", "-t", "notes"]).unwrap();
    assert_eq!(windows, "notes:1 %1 asleep - /usr\nnotes:2 %2 asleep - / (two words)");
    assert_eq!(home.run(&["lsp", "-a"]).unwrap().lines().count(), 3);
    assert_eq!(home.run(&["lsp", "-t", "notes"]).unwrap().lines().count(), 1);
    assert_eq!(home.run_in(Some(1), &["lsp", "-s"]).unwrap(), windows, "without -t, where it's typed");
    assert!(!home.folder.join("panes/1.lock").exists(), "no server ever started");
}

#[test]
fn a_command_runs_with_nobody_there_and_its_window_goes_with_it() {
    let home = Home::new("command");
    fs::write(home.folder.join("go"), "").unwrap();
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    let script = "stty size > size; env > variables; pwd > folder; printf '%s\\n' \"$SOFYA_PANE\" > pane; \
                  while [ -e go ]; do sleep 0.05; done";
    home.run_in(Some(1), &["neww", "-d", "-e", "MORE=a b", "-n", "it", script]).unwrap();
    home.until("run", || home.file("pane") == "%2\n");
    assert_eq!((home.file("size").trim(), home.file("folder").trim()), ("24 80", home.folder.to_str().unwrap()));
    let variables = home.file("variables");
    let list = format!("SOFYA_LIST={}", home.folder.display());
    assert!(
        variables.contains(&list) && variables.contains("MORE=a b") && !variables.contains("SECRET"),
        "{variables}"
    );
    let line = home.run(&["list-panes", "-t", "a:it"]).unwrap();
    assert!(line.starts_with("a:2 %2 awake ") && line.ends_with("(it): working"), "{line}");
    assert_eq!(home.run(&["ls"]).unwrap(), "a: 2 windows, 1 awake");
    fs::remove_file(home.folder.join("go")).unwrap();
    home.until("end", || names(&home.panes()).len() == 1);
}

#[test]
fn a_window_sleeps_and_ends_and_the_others_stay_as_they_are() {
    let home = Home::new("end");
    for name in ["one", "two", "three"] {
        let line = if name == "one" { ["new", "-d", "-s", "a"] } else { ["neww", "-d", "-t", "a"] };
        home.run(&[&line[..], &["-n", name, "sleep 100"]].concat()).unwrap();
    }
    home.until("all be awake", || home.run(&["ls"]) == Ok("a: 3 windows, 3 awake".into()));
    home.run(&["sleep-window", "-t", "a:two"]).unwrap();
    assert_eq!(home.run(&["ls"]).unwrap(), "a: 3 windows, 2 awake");
    assert_eq!(names(&home.panes()), ["a:one", "a:two", "a:three"]);
    home.run(&["sleep-window", "-t", "a:two"]).unwrap(); // it sleeps already, and that's fine
    home.run(&["kill-window", "-t", "a:1"]).unwrap();
    assert_eq!(names(&home.panes()), ["a:two", "a:three"]);
    home.run(&["kill-session", "-t", "a"]).unwrap();
    assert_eq!(home.panes(), []);
    let left = fs::read_dir(home.list.folder()).unwrap().count();
    assert_eq!(left, 0, "nor is anything left of them");
}

#[test]
fn names_change_and_two_sessions_never_have_the_same() {
    let home = Home::new("names");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    home.run(&["neww", "-d", "-t", "a"]).unwrap();
    home.run(&["new", "-d", "-s", "b", "-n", "x"]).unwrap();
    assert_eq!(home.run(&["rename-session", "-t", "a", "b"]), Err((1, "sofya: there's a session b already".into())));
    assert_eq!(home.run(&["new", "-d", "-s", "b"]), Err((1, "sofya: there's a session b already".into())));
    home.run(&["rename-session", "-t", "a", "my notes"]).unwrap();
    home.run(&["rename-window", "-t", "my notes:2", "y"]).unwrap();
    let folder = home.folder.file_name().unwrap().to_str().unwrap();
    assert_eq!(names(&home.panes()), ["b:x".into(), format!("my notes:{folder}"), "my notes:y".into()]);
    home.run(&["rename-window", "-t", "my notes:y", ""]).unwrap();
    assert_eq!(names(&home.panes())[1..], [format!("my notes:{folder}"), format!("my notes:{folder}")]);
}

#[test]
fn windows_change_places_as_whoever_uses_tmux_types_it() {
    let home = Home::new("swap");
    home.run(&["new", "-d", "-s", "a", "-n", "one"]).unwrap();
    for name in ["two", "three", "four"] {
        home.run(&["neww", "-d", "-t", "a", "-n", name]).unwrap();
    }
    home.run(&["new", "-d", "-s", "b"]).unwrap();
    let row = || {
        let names = names(&home.panes());
        names.iter().filter_map(|name| name.strip_prefix("a:")).collect::<Vec<_>>().join(" ")
    };
    for (line, wanted) in [
        (&["swapw", "-t3"][..], "three two one four"), // typed in the first window
        (&["swapw", "-t3", "-s4", "-d"], "three two four one"),
        (&["swap-window", "-s", "1", "-t", "4", "-d"], "one two four three"),
        (&["swap", "-d", "-t", "a:two"], "two one four three"),
        (&["swapw", "-s:four", "-t%1"], "two four one three"),
        (&["swapw", "-t2"], "two one four three"),
        (&["swapw"], "two one four three"),
        (&["swapw", "-t", "-1"], "one two four three"),
        (&["swapw", "-d", "-t:+1"], "two one four three"),
        (&["swapw", "-s4", "-t+1"], "two one three four"),
        (&["swapw", "-s3", "-t4"], "two one four three"),
    ] {
        assert_eq!(home.run_in(Some(1), line), Ok(String::new()), "{line:?}");
        assert_eq!(row(), wanted, "{line:?}");
    }
    home.run(&["swapw", "-s", "a:1", "-t", "a:4"]).unwrap();
    assert_eq!(row(), "three one four two", "from anywhere");
    for (line, code, why) in [
        (&["swapw", "-t9"][..], 1, "sofya: there's no window 9 in the session a"),
        (&["swapw", "-t+9"], 1, "sofya: a:2 has no window at +9"),
        (&["swapw", "-t", "b"], 1, "sofya: a:2 and b:1 are in two sessions, and a window stays in its own"),
        (&["swapw", "-r", "-t1"], 2, "sofya: swap-window doesn't know -r; "),
    ] {
        let (found, said) = home.run_in(Some(1), line).unwrap_err();
        assert!(found == code && said.starts_with(why), "{line:?}: {found}, {said}");
    }
    assert_eq!(home.run(&["swapw", "-t", "a:3"]).unwrap_err().0, 2, "typed nowhere, which is the other?");
    assert_eq!(row(), "three one four two");
}

/// With no app here, the message says which window it would show.
#[test]
fn attach_alone_goes_to_the_last_session_that_is_not_this_one() {
    let home = Home::new("last");
    let shown = |pane, line: &[&str]| home.by_hand(pane, line);
    assert_eq!(shown(None, &["a"]), (1, "sofya: there's no session yet: new-session begins one".into()));
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    assert_eq!(shown(Some(1), &["a"]), (1, "sofya: a is the only session".into()));
    home.run(&["neww", "-d", "-t", "a"]).unwrap();
    for session in ["b", "c"] {
        home.run(&["new", "-d", "-s", session]).unwrap();
    }
    home.visit(&[4, 3, 2, 1]);
    for (pane, line, wanted) in [
        (None, &["a"][..], 1),
        (Some(1), &["a"], 3),
        (Some(3), &["attach"], 1),
        (Some(1), &["a", "-t", "c"], 4),
        (Some(1), &["a", "-t2"], 2),
        (Some(1), &["switchc", "-t", "a"], 1),
    ] {
        let (code, said) = shown(pane, line);
        assert!(code == 1 && said.starts_with(&format!("sofya: %{wanted} is there")), "{pane:?} {line:?}: {said}");
    }
}

/// A tab that nobody named leaves its session's name to whoever asks for it, and it's no session to attach to while
/// there's another.
#[test]
fn a_new_tab_leaves_its_name_to_whoever_wants_it_and_attach_goes_there_last() {
    let home = Home::new("plain");
    let begin = |name: &str| {
        let pane = Pane { session: name.into(), automatic: Some(name.into()), ..Pane::default() };
        home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number
    };
    let sessions = || home.panes().into_iter().map(|pane| (pane.number, pane.session)).collect::<Vec<_>>();
    let is_there = |target: &str| home.run(&["has-session", "-t", target]).is_ok();
    let [docs, code] = [begin("docs"), begin("code")];
    let goes = |pane| {
        // With no app here, the message says which window it would show.
        home.by_hand(Some(docs), &["a"]).1.contains(&format!("%{pane} "))
    };
    let there = ["docs", "=docs", "docs:", "docs:1", &format!("%{docs}")].map(is_there);
    assert_eq!(there, [false, false, false, true, true], "a script would type in somebody's tab");
    home.list.visit(code).unwrap();
    assert!(goes(code), "there's nothing else");
    home.run_in(Some(docs), &["new", "-d", "-s", "docs"]).unwrap();
    assert!(goes(3), "a session, though nobody was ever there");
    home.run(&["rename-session", "-t", "docs", "code"]).unwrap();
    assert_eq!(sessions(), [(3, "code".into()), (code, "code-2".into()), (docs, "docs-2".into())]);
    home.run(&["rename-session", "-t", "docs-2", "docs-2"]).unwrap();
    let (code, why) = home.run(&["new", "-d", "-s", "docs-2"]).unwrap_err();
    assert_eq!((code, why.contains("already")), (1, true), "somebody wanted that one: {why}");
}

/// A window that the user put to sleep isn't woken just by coming back, and one that others opened out of sight waits
/// until somebody asks for it.
#[test]
fn attach_goes_to_a_window_that_is_awake_and_to_a_session_where_somebody_was() {
    let home = Home::new("awake");
    home.run(&["new", "-d", "-s", "here"]).unwrap();
    home.run(&["new", "-d", "-s", "b", "sleep 60"]).unwrap();
    home.run(&["neww", "-d", "-t", "b", "sleep 60"]).unwrap();
    home.run(&["neww", "-d", "-t", "b"]).unwrap();
    for session in ["z", "0"] {
        home.run(&["new", "-d", "-s", session, "sleep 60"]).unwrap();
    }
    home.visit(&[3, 2, 4, 1]);
    let goes = |line: &[&str], wanted| {
        let (_, said) = home.by_hand(Some(1), line);
        assert!(said.starts_with(&format!("sofya: %{wanted} is there")), "{line:?}: {said}");
    };
    goes(&["a"], 2);
    goes(&["a", "-t", "b"], 2);
    goes(&["a", "-t", "b:3"], 4);
    home.run(&["sleep-window", "-t", "b:1"]).unwrap();
    goes(&["a"], 3);
    home.run(&["sleep-window", "-t", "b:2"]).unwrap();
    goes(&["a"], 4); // all of them sleep
    goes(&["a", "-t", "z"], 5);
}

/// A number alone, or a typo, must not end a window that nobody meant.
#[test]
fn a_number_or_a_slip_ends_no_window_but_the_one_that_it_says() {
    let home = Home::new("slip");
    home.run(&["new", "-d", "-s", "a", "sleep 60"]).unwrap();
    for session in ["2", "z"] {
        home.run(&["new", "-d", "-s", session]).unwrap();
    }
    let refused = |line: &[&str], code, wanted: &str| {
        let (found, why) = home.run_in(Some(1), line).unwrap_err();
        assert!(found == code && why.contains(wanted), "{line:?}: {found}, {why}");
        let left: Vec<_> = home.list.read_all().unwrap().iter().map(|pane| pane.number).collect();
        assert!(left.len() == 3 && home.list.process(1).unwrap().is_some(), "{line:?}: {left:?}");
    };
    refused(&["kill-window", "-t", "2"], 1, "there's no window 2 in the session a; the session 2 is 2:");
    refused(&["killw", "-t", "a:+1"], 1, "there's no window +1");
    let whole = fs::read(home.list.place(3).file).unwrap();
    fs::write(home.list.place(3).file, "half a fi").unwrap();
    for target in ["2", ":2", "a:2"] {
        refused(&["kill-window", "-t", target], 1, "%3 can't be read");
    }
    fs::write(home.list.place(3).file, whole).unwrap();
    for (line, wanted) in [
        (&["sl"][..], "sl may be sleep-window, which ends a shell"),
        (&["sleep-w"], "sleep-window"),
        (&["kill-s"], "kill-session"),
        (&["kill-w"], "kill-window"),
        (&["kill-p"], "kill-pane"),
        (&["respawn-w"], "respawn-window"),
    ] {
        refused(line, 2, wanted);
    }
    home.run_in(Some(1), &["sl", "-t", "a:1"]).unwrap();
    assert_eq!(home.list.process(1).unwrap(), None);
    home.run_in(Some(1), &["kill-w", "-t2:"]).unwrap();
    home.run_in(Some(1), &["killw"]).unwrap();
    assert_eq!(names(&home.panes()).len(), 1);
}

#[test]
fn the_beginning_of_a_command_is_enough_and_an_unclear_one_says_what_it_may_be() {
    let home = Home::new("begins");
    home.run(&["new-s", "-d", "-s", "a"]).unwrap();
    assert_eq!(home.run(&["list-s"]).unwrap(), "a: 1 window, 0 awake");
    let (code, why) = home.run(&["kill", "-t", "a"]).unwrap_err();
    assert!(code == 2 && why.contains("kill may be any of these: kill-session, kill-window, kill-pane"), "{why}");
    assert_eq!(home.panes().len(), 1);
    // A word that `sofya help` knows is no command: `agents` is one of them.
    for (name, near) in [("lss", ", and the nearest is ls"), ("open", ""), ("agents", "")] {
        let why = format!("sofya: there's no command {name}{near}; sofya help commands lists what there is");
        assert_eq!(home.run(&[name]), Err((2, why)));
    }
    assert!(home.run(&["help"]).unwrap().starts_with("Sofya Term: "));
}

#[test]
fn what_makes_no_sense_changes_nothing_and_says_why() {
    let home = Home::new("wrong");
    home.run(&["new", "-d", "-s", "abc"]).unwrap();
    for (line, code, why) in [
        (&["kill-window"][..], 2, "sofya: this isn't typed in a window of Sofya: say which one with -t; "),
        (&["kill-session", "-t", "ab"], 1, "sofya: there's no session ab"),
        (&["kill-window", "-t", "abc:2"], 1, "sofya: there's no window 2 in the session abc"),
        (&["list-windows", "-t", "abc", "-x"], 2, "sofya: list-windows doesn't know -x; "),
        (&["list-windows", "-F", "#{pane_sync}"], 2, "sofya: "),
        (&["swap-pane", "-t", "abc"], 2, "sofya: "),
        (&["split-window", "-t", "abc", "-l", "x"], 2, "sofya: "),
        (&["resize-pane", "-t", "abc", "-L"], 1, "sofya: nothing is beside %1"),
        (&["break-pane", "-s", "abc"], 1, "sofya: %1 is alone in its window"),
        (&["wait-for", "built"], 2, "sofya: there's no wait-for here: wait-window"),
        (&["kill-window", "-t", ""], 2, "sofya: -t takes a window, as %17, and is empty"),
        (&["type", "-t", "--enter", "x"], 2, "sofya: -t takes a window, as %17, and --enter came instead"),
        (&["kill-window", "-t", ":x"], 1, "sofya: :x is for the session where it's typed"),
        (&["wait-window", "-t", "abc", "--quiet", "2"], 2, "sofya: there's no --quiet"),
        (&["display-message", "-t", "abc", "hi"], 2, "sofya: display-message shows nothing in a window"),
        (&["type", "x"], 2, "sofya: "),
        (&["type", "-t", "abc", "--text", "y", "x"], 2, "sofya: --text waits for what comes after an --enter"),
        (&["type", "-t", "abc", "x", "--enter"], 2, "sofya: "),
        (&["wait-window", "-t", "abc"], 1, "sofya: %1 is asleep"),
        (&["kill-session", "abc"], 2, "sofya: kill-session doesn't take abc; "),
        (&["new", "-d", "-s", "a:b"], 1, "sofya: the name of a session can't have a colon"),
        (&["new", "-d", "-c", "/no/such"], 1, "sofya: /no/such isn't a folder"),
        (&["neww", "-d", "-t", "abc", "-e", "A=1"], 2, "sofya: -e is for what starts now"),
        (&["rename-window", "-t", "abc"], 2, "sofya: rename-window takes one name; "),
    ] {
        let Err((found, said)) = home.run(line) else { panic!("{line:?} went well") };
        assert!(found == code && said.starts_with(why), "{line:?}: {found}, {said}");
        assert_eq!(names(&home.panes()).len(), 1, "{line:?}");
    }
}

/// Scripts count the lines, and a terminal would obey the codes in a name.
#[test]
fn a_window_has_one_line_whatever_its_folder_and_its_name_are() {
    let home = Home::new("lines");
    let folder = home.folder.join("odd\u{1b}]0;x\u{7}\nwork:1 %99 awake zsh ~\u{202e}");
    fs::create_dir(&folder).unwrap();
    home.run(&["new", "-d", "-s", "a", "-c", folder.to_str().unwrap()]).unwrap();
    home.run(&["neww", "-d", "-t", "a", "-n", "two\nlines\u{1b}[2J", "-c", "/"]).unwrap();
    let listed = home.run(&["list-windows", "-a"]).unwrap();
    let [first, second] = listed.lines().collect::<Vec<_>>()[..] else { panic!("{listed:?}") };
    assert!(first.ends_with("/odd?]0;x??work:1 %99 awake zsh ~?"), "{first:?}");
    assert_eq!(second, "a:2 %2 asleep - / (two?lines?[2J)");
}

#[test]
fn one_that_cannot_be_read_shows_and_nobody_ends_another_in_its_place() {
    let home = Home::new("damaged");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for _ in 0..2 {
        home.run(&["neww", "-d", "-t", "a"]).unwrap();
    }
    home.run(&["new", "-d", "-s", "b"]).unwrap();
    fs::write(home.list.place(2).file, "half a fi").unwrap();
    for line in [&["list-windows", "-a"][..], &["list-windows", "-t", "b"]] {
        let listed = home.run(line).unwrap();
        assert!(listed.lines().last().unwrap().starts_with("- %2 damaged - "), "{listed}");
        assert!(listed.contains("b:- %4 asleep"), "b:1 is refused too: {listed}");
    }
    let (code, why) = home.run(&["kill-window", "-t", "a:2"]).unwrap_err();
    assert!(code == 1 && why.contains("%2 can't be read, and may have been a:2"), "{why}");
    assert!(home.run(&["rename-window", "-t", "%2", "x"]).unwrap_err().1.contains("%2 can't be read"));
    home.run(&["rename-session", "-t", "b", "c"]).unwrap();
    home.run(&["kill-window", "-t", "%2"]).unwrap();
    assert_eq!(home.panes().iter().map(|pane| pane.number).collect::<Vec<_>>(), [1, 3, 4]);
    home.run(&["kill-window", "-t", "a:2"]).unwrap();
    assert_eq!(home.panes().iter().map(|pane| pane.number).collect::<Vec<_>>(), [1, 4]);
}

/// An error would have the caller run it again.
#[test]
fn a_command_that_ends_at_once_did_well_and_its_window_is_gone_for_everybody() {
    let home = Home::new("quick");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for turn in 0..20 {
        assert_eq!(home.run(&["neww", "-d", "-t", "a", "echo >> ran"]), Ok(String::new()), "{turn}");
    }
    home.until("run", || home.file("ran").lines().count() == 20);
    // It's out of the list before its file is removed.
    let started = Instant::now();
    home.until("be out of the list", || home.run(&["ls"]) == Ok("a: 1 window, 0 awake".into()));
    assert_eq!(home.run(&["lsw", "-a"]).unwrap().lines().count(), 1);
    assert!(home.run(&["kill-window", "-t", "a:2"]).is_err() && home.run(&["kill-window", "-t", "%21"]).is_err());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    home.until("leave nothing", || fs::read_dir(home.list.folder()).unwrap().count() == 1);
}

/// Another copy of Sofya has a list of its own, with the same numbers.
#[test]
fn a_window_of_another_list_is_not_the_one_where_it_was_typed() {
    let home = Home::new("lists");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for other in [Some("/tmp"), Some("/no/such"), None] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya-cli"));
        command.arg("kill-window").env("SOFYA_STATE_DIR", &home.folder).env("SOFYA_PANE", "%1");
        command.env_remove("TMUX").env_remove("SOFYA_LIST").envs(other.map(|other| ("SOFYA_LIST", other)));
        let output = finish(&mut command);
        assert_eq!((output.status.code(), home.panes().len()), (Some(2), 1), "{other:?}");
    }
    home.run_in(Some(1), &["kill-window"]).unwrap();
    assert_eq!(home.panes(), []);
}

/// tmux gives its windows the variables of whoever started its server, and that window may be another one by now.
#[test]
fn inside_tmux_nobody_knows_where_it_was_typed() {
    let home = Home::new("tmux");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_sofya-cli"));
    command.arg("kill-window").env("SOFYA_STATE_DIR", &home.folder);
    let output = finish(command.env("SOFYA_PANE", "%1").env("TMUX", "/tmp/tmux,1,0"));
    assert_eq!((output.status.code(), home.panes().len()), (Some(2), 1));
}

/// All that an agent does with another window, with a shell set up as people have it.
#[test]
fn an_agent_uses_another_window() {
    let home = Home::new("agent");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    let mine = |line: &[&str]| {
        let mut command = home.command(Some(1), line);
        let Output { status, stdout, stderr } = finish(command.env("SHELL", "/bin/zsh").env("HOME", &home.folder));
        let said = String::from_utf8([stdout, stderr].concat()).unwrap();
        (status.code().unwrap(), said.trim_end().to_owned())
    };
    let good = |said: &str| (0, said.to_owned());
    assert_eq!(mine(&["new", "-dP", "-s", "own", "-F", "#{pane_id}"]), good("%1"));
    assert_eq!(mine(&["new-window", "-P", "-F", "#S:#I #{pane_id}"]), good("own:2 %2"), "and it shows none");
    assert_eq!(mine(&["type", "-t", "%2", "--enter", "echo hello; false"]), (1, "ended 1".into()));
    assert_eq!(mine(&["capture-pane", "-t", "%2", "--output"]), good("hello"));
    assert_eq!(mine(&["display", "-p", "-t", "%2", "#{pane_status}"]), good("ended 1"));
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
    let printed: u64 = mine(&["display", "-p", "-t", "%2", "#{window_activity}"]).1.parse().unwrap();
    assert!((now - 20..=now).contains(&printed), "{printed}, and now it's {now}");

    assert_eq!(mine(&["type", "-t", "%2", "--no-wait", "cat > "]), good(""), "which is what it does anyway");
    assert_eq!(mine(&["type", "-t", "%2", "--enter", "--no-wait", "got"]), good(""));
    let (code, said) = mine(&["wait-window", "-t", "%2", "--timeout", "0.2"]);
    assert_eq!(code, 124, "{said}");
    assert_eq!(mine(&["send-keys", "-t", "%2", "one two", "Enter", "C-d"]), good(""));
    assert_eq!(mine(&["wait-window", "-t", "%2"]), good("ended 0"));
    assert_eq!(home.file("got"), "one two\n");
    // Ended by a key, since between two commands of one line the shell may report nothing.
    let found = ["type", "-t", "%2", "--enter", "--text", "ready", r#"sh -c 'echo rea""dy; sleep 5'"#];
    assert_eq!(mine(&found), good("found"));
    assert_eq!(mine(&["send-keys", "-t", "%2", "C-c"]), good(""));
    assert_eq!(mine(&["wait-window", "-t", "%2"]), (1, "ended 130".into()));
    assert_eq!(mine(&["type", "-t", "%2", "--enter", "--text", "never", "true"]).0, 1);

    for (line, why) in [
        (&["wait-window", "-t", "%1"][..], "for one's own to stop"),
        (&["type", "-t", "%1", "--enter", "x"], "the same"),
        (&["attach", "-t", "%2"], "nobody asked to see it"),
    ] {
        assert_ne!(mine(line).0, 0, "{line:?}: {why}");
    }
}

#[test]
fn a_command_says_how_it_is_used_and_does_nothing() {
    let home = Home::new("help");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for help in ["--help", "-h"] {
        let said = home.run_in(Some(1), &["kill-window", help]).unwrap();
        assert!(said.starts_with("sofya kill-window [-t WINDOW]") && !said.contains("rename"), "{said}");
    }
    home.run(&["sl", "--help"]).unwrap(); // asking for help ends no shell
    // After other options too, as somebody adds it to a line that they have already typed.
    for (line, page) in [
        (&["kill-window", "-t", "%1", "--help"][..], &["kill-window", "--help"][..]),
        (&["kill-w", "-t", "%1", "--help"], &["kill-window", "--help"]),
        (&["type", "-t", "%1", "--enter", "--help", "exit"], &["type", "--help"]),
        (&["split-window", "-h", "--help"], &["split-window", "--help"]), // where -h is a side
        (&["--host", "box", "--help"], &["--help"]),
    ] {
        let said = home.run(line).unwrap();
        assert!(said.len() > 100 && said == home.run(page).unwrap(), "{line:?}: {said}");
    }
    assert!(home.run(&["type", "-t", "%1", "--no-wait", "--enter", "echo", "--help"]).is_ok(), "that's of the text");
    assert_eq!(home.panes().len(), 1);
    let (code, why) = home.run(&["killw", "-x"]).unwrap_err();
    assert_eq!((code, &*why), (2, "sofya: kill-window doesn't know -x; sofya kill-window --help says how"));
    let (code, why) = home.run(&["list-keys"]).unwrap_err();
    assert!(code == 1 && why.contains("there's none here"), "this one has no window: {why}");
    let (code, why) = home.run(&["list-keys", "split"]).unwrap_err();
    assert!(code == 1 && why.contains("there's none here"), "a word is for the app too: {why}");
    assert_eq!(home.run(&["list-keys", "-x"]).unwrap_err().0, 2);
}

#[test]
fn the_status_line_is_the_only_option() {
    let home = Home::new("option");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for line in [&["set", "-g", "status", "off"][..], &["set-option", "-t", "a", "status", "on"]] {
        let (code, why) = home.run(line).unwrap_err();
        assert!(code == 1 && why.contains("there's none here"), "this one has no window: {why}");
    }
    for line in [&["set", "status"][..], &["set", "-g", "status", "2"], &["set", "-g", "mouse", "on"], &["set"]] {
        let (code, why) = home.run(line).unwrap_err();
        assert!(code == 2 && why.contains("status"), "{line:?}: {why}");
    }
    let (_, why) = home.run(&["set", "status", "off"]).unwrap_err();
    assert!(why.contains("say which one with -t"), "typed outside of any window: {why}");
}

/// The name that `ps` shows for a process, to find its window.
#[test]
fn a_window_says_which_terminal_it_is() {
    let home = Home::new("tty");
    home.run(&["new", "-d", "-s", "a", "echo $(tty) > tty; sleep 60"]).unwrap();
    home.run(&["new", "-d", "-s", "b"]).unwrap();
    home.until("its terminal", || home.file("tty").ends_with('\n'));
    let tty = home.file("tty");
    assert!(tty.starts_with("/dev/"), "{tty}");
    let all = home.run(&["list-windows", "-a", "-F", "#{pane_id} #{pane_tty}."]).unwrap();
    assert_eq!(all, format!("%1 {}.\n%2 .", tty.trim_end()), "and one that sleeps has none");
}

#[test]
fn a_window_that_is_gone_still_says_how_it_ended() {
    let home = Home::new("gone");
    let pane = home.run(&["new", "-dP", "-s", "a", "-F", "#{pane_id}", "sleep 0.2"]).unwrap();
    assert_eq!(home.run(&["wait-window", "-t", &pane]).unwrap(), "ended 0");
    home.until("its end", || home.panes().is_empty());
    assert_eq!(home.run(&["wait-window", "-t", &pane]).unwrap(), "ended 0");
    assert_eq!(home.run(&["wait-window", "-t", "%77"]).unwrap_err().0, 1);
}

#[test]
fn a_command_that_only_tmux_has_is_said_to_be_missing_with_what_there_is() {
    let home = Home::new("tmux");
    let refused = |line: &[&str]| home.run(line).unwrap_err();
    let (code, why) = refused(&["bind-key", "x", "kill-window"]);
    assert_eq!((code, &*why), (2, "sofya: there's no bind-key here; sofya help commands lists what there is"));
    let (code, why) = refused(&["move-window", "-t", "3"]);
    assert!(
        code == 2 && why.starts_with("sofya: there's no move-window here: ") && why.contains("swap-window"),
        "{why}"
    );
}

/// As in a container, where nobody logged in and `SHELL` isn't set.
#[test]
fn a_window_runs_the_shell_of_the_account_where_nothing_says_which() {
    let home = Home::new("no-shell");
    let shell = sofya_kernel::account_shell().unwrap().into_string().unwrap();
    let line = "echo $SHELL > shell; ps -o command= -p $$ >> shell; true";
    let mut command = home.command(None, &["new", "-dP", "-F", "#{pane_id}", line]);
    let pane = String::from_utf8(finish(command.env_remove("SHELL")).stdout).unwrap();
    assert_eq!(home.run(&["wait-window", "-t", pane.trim_end()]).unwrap(), "ended 0");
    let said = home.file("shell");
    let [name, runs] = said.lines().collect::<Vec<_>>()[..] else { panic!("{said}") };
    assert!(name == shell && runs.trim_start_matches('-').starts_with(&shell), "{said}");
}

/// The message has to say whether anything was typed, and what to do instead.
#[test]
fn what_a_window_cannot_tell_is_said_with_the_way_out() {
    let home = Home::new("way-out");
    // Sets a hook of its own, so that Sofya leaves this bash alone, whatever its version.
    fs::write(home.folder.join(".bash_profile"), "export PROMPT_COMMAND=true\n").unwrap();
    let mut command = home.command(None, &["new", "-dP", "-F", "#{pane_id}", "-s", "bash"]);
    finish(command.env("SHELL", "/bin/bash"));
    let mut wake = home.command(None, &["type", "-t", "bash", "--enter", "--no-wait", "echo it-$((6 * 7))"]);
    finish(wake.env("SHELL", "/bin/bash"));
    assert_eq!(home.run(&["wait-window", "-t", "bash", "--text", "it-42"]).unwrap(), "found");
    let refused = |line: &[&str]| home.run(line).unwrap_err().1;
    let why = refused(&["type", "-t", "bash", "--enter", "echo no-$((6 * 7))"]);
    assert!(why.starts_with("sofya: nothing was typed: that bash ") && why.contains("~/.bashrc"), "{why}");
    let why = refused(&["capture-pane", "-t", "bash", "--output"]);
    assert!(why.contains("~/.bashrc"), "{why}");
    assert!(!home.run(&["capture-pane", "-t", "bash"]).unwrap().contains("no-"));
    home.run(&["new", "-d", "-s", "serves", "echo ready; sleep 60"]).unwrap();
    home.run(&["wait-window", "-t", "serves", "--text", "ready"]).unwrap();
    let why = refused(&["capture-pane", "-t", "serves", "--output"]);
    assert!(why.contains("capture-pane -S -"), "{why}");
}

/// Or `sofya type … 'just test' && git push` would push what is broken.
#[test]
fn a_wait_fails_when_what_it_waited_for_did_not_end_well() {
    let home = Home::new("failed");
    for (program, how) in [
        ("exit 0", (0, "ended 0")),
        ("exit 7", (1, "ended 7")),
        ("exit 124", (1, "ended 124")), // not the 124 that means a timeout
        (r"printf '\033]7501;state=done:app=agent\a'; sleep 60", (0, "done")),
        (r"printf '\033]7501;state=error:app=agent\a'; sleep 60", (1, "error")),
        (r"printf '\033]7501;state=blocked:app=agent\a'; sleep 60", (1, "blocked")),
    ] {
        let pane = home.run(&["new", "-dP", "-F", "#{pane_id}", program]).unwrap();
        let wait = ["wait-window", "-t", &pane, "--timeout", "20"];
        let (code, said) = home.with_zsh(&wait);
        assert_eq!((code, said.as_str()), how, "{program}");
        // The way that the docs show for scripts with `set -e`.
        let script = r#"set -e; code=0; how=$("$@") || code=$?; echo "$how, $code""#;
        let sofya = home.command(None, &wait);
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", script, "sh"]).arg(sofya.get_program()).args(wait);
        shell.envs(sofya.get_envs().filter_map(|(name, value)| Some((name, value?))));
        let said = String::from_utf8(finish(&mut shell).stdout).unwrap();
        assert_eq!(said.trim_end(), format!("{}, {}", how.1, how.0), "{program}");
    }
}

/// In each of these the end of one command could be taken for the end of another.
#[test]
fn a_wait_never_says_that_it_went_well_when_it_does_not_know() {
    for (name, slow) in
        [("hook", "precmd_functions+=(slow); slow() { sleep 1.5 }"), ("prompt", "PS1='$(sleep 1.5)%% '")]
    {
        let home = Home::new(name);
        let rc = format!("PS1='%% '\nunset HISTFILE\nsetopt PROMPT_SUBST\n{slow}\n");
        fs::write(home.folder.join(".zshrc"), rc).unwrap();
        let mine = |line: &[&str]| home.with_zsh(line);
        mine(&["new", "-dP", "-s", "a"]);
        assert_eq!(mine(&["type", "-t", "%1", "--enter", "--no-wait", "sleep 0.5; (exit 7)"]).0, 0);
        assert_eq!(mine(&["type", "-t", "%1", "--enter", "--no-wait", "sleep 2; (exit 9)"]).0, 0);
        assert_eq!(mine(&["wait-window", "-t", "%1"]), (1, "ended 9".into()), "{name}");
    }
}

#[test]
fn an_exclamation_mark_is_only_that_and_a_line_with_no_end_is_a_failure() {
    let home = Home::new("bang");
    for verify in ["", "setopt HIST_VERIFY\n"] {
        let rc = format!("PS1='%% '\nunset HISTFILE\nsetopt INTERACTIVE_COMMENTS\n{verify}");
        fs::write(home.folder.join(".zshrc"), rc).unwrap();
        let pane = home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]).1;
        let mine = |line: &str| home.with_zsh(&["type", "-t", &pane, "--timeout", "10", "--enter", line]);
        let output = || home.with_zsh(&["capture-pane", "-t", &pane, "--output"]).1;
        for (line, printed) in [
            ("echo wow!!", "wow!!"),
            ("echo \"Build done!\"", "Build done!"),
            ("echo 'a!b' \"c!!\"; echo !e", "a!b c!!\n!e"),
            ("for i in 1 2; do\necho \"$i!!\"\ndone", "1!!\n2!!"),
            ("cat <<X\n#!/bin/sh\nX", "#!/bin/sh"),
        ] {
            assert_eq!(mine(line), (0, "ended 0".into()), "{line}");
            assert_eq!(output(), printed, "{line}");
        }
        // Typed as keys, the shell expands it as it does for a person.
        home.with_zsh(&["send-keys", "-t", &pane, "echo wow!!", "Enter"]);
        let (code, said) = home.with_zsh(&["wait-window", "-t", &pane, "--timeout", "10"]);
        assert_eq!(code, i32::from(!verify.is_empty()), "{said}");
        home.with_zsh(&["send-keys", "-t", &pane, "C-c"]);
        // On a busy machine the shell may not be back at its prompt yet, and the next text would join this line.
        home.until("a prompt again", || mine("echo next") == (0, "ended 0".into()));

        for line in ["echo \"never closed", "echo first\necho 'second"] {
            let (code, said) = mine(line);
            assert!(code == 1 && said.contains("rest of a line"), "{line}: {code} {said}");
            assert!(mine("echo next").1.contains("rest of a line"), "it would be a part of that");
            home.with_zsh(&["send-keys", "-t", &pane, "C-c"]);
            home.until("a prompt again", || mine("echo next") == (0, "ended 0".into()));
            assert_eq!(output(), "next");
        }
        // A line that isn't finished can still be typed key by key.
        home.with_zsh(&["send-keys", "-t", &pane, "for i in 1 2; do", "Enter"]);
        home.until("a prompt for the rest", || home.with_zsh(&["capture-pane", "-t", &pane]).1.ends_with("for>"));
        assert_eq!(mine("true").0, 1, "it would be a part of that");
        home.with_zsh(&["send-keys", "-t", &pane, "echo $i", "Enter", "done", "Enter"]);
        assert_eq!(home.with_zsh(&["wait-window", "-t", &pane]), (0, "ended 0".into()));
        assert_eq!(output(), "1\n2");
        assert_eq!(mine("# nothing to run").0, 1);
        assert_eq!(mine("").1, "idle");
    }
    // A program in front gets the text as it is, with no checks for the shell.
    let pane = home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]).1;
    for line in ["cat > ~/got", "wow!", "^a"] {
        home.with_zsh(&["type", "-t", &pane, "--enter", "--no-wait", line]);
        home.until_a_command_runs(&pane);
    }
    home.with_zsh(&["send-keys", "-t", &pane, "C-d"]);
    assert_eq!(home.with_zsh(&["wait-window", "-t", &pane, "--timeout", "10"]), (0, "ended 0".into()));
    assert_eq!(fs::read_to_string(home.folder.join("got")).unwrap(), "wow!\n^a\n");

    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\nunsetopt BANG_HIST\n").unwrap();
    let pane = home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]).1;
    assert_eq!(home.with_zsh(&["type", "-t", &pane, "--enter", "echo wow!!"]).1, "ended 0");
    assert_eq!(home.with_zsh(&["capture-pane", "-t", &pane, "--output"]).1, "wow!!");

    let rc = "PS1='%% '\nHISTFILE=~/history\nSAVEHIST=9\nsetopt HIST_IGNORE_SPACE INC_APPEND_HISTORY\n";
    fs::write(home.folder.join(".zshrc"), rc).unwrap();
    let pane = home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]).1;
    for line in [" echo secret!", "echo told!"] {
        assert_eq!(home.with_zsh(&["type", "-t", &pane, "--enter", line]).1, "ended 0");
    }
    let history = fs::read_to_string(home.folder.join("history")).unwrap();
    assert!(history.contains("told") && !history.contains("secret"), "{history}");
}

#[test]
fn an_enter_of_somebody_else_is_not_taken_for_the_answer() {
    let home = Home::new("stray");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    home.with_zsh(&["new", "-dP"]);
    assert_eq!(home.with_zsh(&["type", "-t", "%1", "--enter", "true"]).1, "ended 0"); // waits for the shell to start
    let while_it_runs = |line: &str, keys: &[&str]| {
        thread::scope(|scope| {
            let wait = scope.spawn(|| home.with_zsh(&["type", "-t", "%1", "--enter", line]));
            home.until_a_command_runs("%1");
            home.with_zsh(&[&["send-keys", "-t", "%1"], keys].concat());
            fs::write(home.folder.join("go"), "").unwrap();
            wait.join().unwrap()
        })
    };
    let (code, said) = while_it_runs("sh -c 'until [ -e ~/go ]; do sleep 0.05; done'", &["Enter"]);
    assert!(code == 1 && said.contains("somebody else"), "{code} {said}");
    // The keys may be for the command that runs, and nothing can tell.
    let (code, said) = while_it_runs("head -n 1; (exit 5)", &["yes", "Enter"]);
    assert!(code == 1 && said.contains("ended 5") && said.contains("somebody else"), "{code} {said}");
    // The same goes for a command that an agent types while another runs.
    home.with_zsh(&["type", "-t", "%1", "--enter", "--no-wait", "sleep 60"]);
    let (code, said) = home.with_zsh(&["type", "-t", "%1", "--enter", "true"]);
    assert!(code == 1 && said.contains("still runs") && said.contains("wait-window"), "{code} {said}");
}

#[test]
fn a_window_that_somebody_dismissed_ended_as_its_command_did() {
    let home = Home::new("dismissed");
    let pane = home.run(&["new", "-dP", "-F", "#{pane_id}", "exit 3"]).unwrap();
    assert_eq!(home.with_zsh(&["wait-window", "-t", &pane]), (1, "ended 3".into()));
    home.run(&["send-keys", "-t", &pane, "C-d"]).unwrap();
    home.until("the end of it", || home.panes().is_empty());
    assert_eq!(home.with_zsh(&["wait-window", "-t", &pane]), (1, "ended 3".into()));
}

#[test]
fn a_text_goes_as_it_is_or_not_at_all() {
    let home = Home::new("bytes");
    let pane = home.run(&["new", "-dP", "-F", "#{pane_id}", "stty -echo; echo ready; cat > got"]).unwrap();
    home.run(&["wait-window", "-t", &pane, "--text", "ready"]).unwrap();
    for key in ["\u{1b}[A", "\u{3}", "\u{4}", "\u{7f}", "a\rb", "\u{9b}"] {
        let (code, why) = home.run(&["type", "-t", &pane, &format!("before{key}")]).unwrap_err();
        assert!(code == 1 && why.contains("send-keys -l"), "{key:?}: {why}");
    }
    home.run(&["type", "-t", &pane, "one\r\n\ttwo\r\n"]).unwrap();
    home.run(&["send-keys", "-t", &pane, "C-d"]).unwrap();
    home.until("what was typed", || home.file("got").contains("two\n"));
    assert_eq!(home.file("got"), "one\n\ttwo\n");
}

#[test]
fn an_output_has_its_lines_whole_and_says_when_its_beginning_is_lost() {
    let home = Home::new("output");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    home.with_zsh(&["new", "-dP"]);
    home.with_zsh(&["type", "-t", "%1", "--enter", "printf 'x%.0s' {1..200}; echo"]);
    assert_eq!(home.with_zsh(&["capture-pane", "-t", "%1", "--output"]).1, "x".repeat(200));
    home.with_zsh(&["type", "-t", "%1", "--enter", "seq 1 40000"]);
    let (code, said) = home.with_zsh(&["capture-pane", "-t", "%1", "--output"]);
    assert!(code == 0 && said.contains("40000") && said.contains("the beginning is lost"), "{code}");
    // `--text` looks for output, and must not match the command itself.
    let typed = ["type", "-t", "%1", "--enter", "--text", "ready", "sleep 0.5; false && echo ready"];
    assert_eq!(home.with_zsh(&typed).0, 1);
}

/// A tab that only waits ends when it's closed. After a command used it, it stays, since its output may not have been
/// read yet.
#[test]
fn a_tab_that_only_waits_stays_once_a_command_used_it() {
    let home = Home::new("used");
    let begin = |name: &str| {
        let pane = Pane { session: name.into(), automatic: Some(name.into()), ..Pane::default() };
        home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number
    };
    let [typed, pressed, waited, alone] = ["typed", "pressed", "waited", "alone"].map(begin);
    let at = |pane: u32| format!("%{pane}");
    // It sleeps, and `type` wakes it.
    home.run(&["type", "-t", &at(typed), "echo"]).unwrap();
    home.run(&["send-keys", "-t", &at(pressed), "Enter"]).unwrap();
    home.run(&["wait-window", "-t", &at(waited)]).unwrap_err();
    home.run(&["send-keys", "-t", &at(waited), "Enter"]).unwrap();
    home.list.edit(waited, |pane| pane.kept = false).unwrap();
    home.run(&["wait-window", "-t", &at(waited), "--timeout", "0.1"]).unwrap_err(); // sh doesn't mark its commands
    // The window where the other was opened may end first.
    let beside = home.run(&["new-window", "-dP", "-t", "alone", "-F", "#{pane_id}"]).unwrap();
    home.run(&["kill-window", "-t", &at(alone)]).unwrap();
    let beside = beside.trim_start_matches('%').parse().unwrap();
    for pane in [typed, pressed, waited, beside] {
        assert!(!home.list.close_plain(pane).unwrap() && home.list.has(pane).unwrap(), "%{pane}");
    }
    assert_eq!(home.run(&["list-windows", "-t", "alone", "-F", "#W"]).unwrap(), "sh", "as its row says");
    home.run(&["has-session", "-t", "typed"]).unwrap();
    home.run(&["new", "-d", "-s", "typed"]).unwrap_err();
}

/// As when the ssh that ran it here is gone.
#[test]
fn a_wait_that_nobody_would_hear_the_end_of_ends() {
    let home = Home::new("unheard");
    home.run(&["new", "-d", "-s", "a", "sleep 100"]).unwrap();
    for line in [&["wait-window", "-t", "a"][..], &["relay"]] {
        let mut waits =
            sofya_kernel::start(home.command(None, line).stdin(Stdio::null()).stdout(Stdio::piped())).unwrap();
        thread::sleep(Duration::from_millis(300));
        assert_eq!(waits.try_wait().unwrap(), None, "{line:?}");
        drop(waits.stdout.take());
        home.until("an end", || waits.try_wait().unwrap().is_some());
    }
}

/// Some of these outputs look, on one system or another, as if nobody read them.
#[test]
fn a_wait_lasts_while_somebody_may_read_what_comes_of_it() {
    let home = Home::new("outputs");
    home.run(&["new", "-d", "-s", "a", "sleep 100"]).unwrap();
    let (_pty, pts) = sofya_kernel::open_pty().unwrap();
    let (other, socket) = sofya_kernel::pair().unwrap();
    other.shutdown(Shutdown::Write).unwrap(); // as Bun does to the output of what it runs
    let (_other, whole) = sofya_kernel::pair().unwrap();
    let file = fs::File::create(home.folder.join("output")).unwrap();
    let outputs = [
        ("a terminal", Stdio::from(pts.as_fd().try_clone_to_owned().unwrap())),
        ("a socket that nobody writes to", OwnedFd::from(socket).into()),
        ("a socket", OwnedFd::from(whole).into()),
        ("a file", file.into()),
        ("nothing", Stdio::null()),
    ];
    for (output, stdout) in outputs {
        let mut waits = home.command(None, &["wait-window", "-t", "a", "--timeout", "0.5"]);
        let mut waits = sofya_kernel::start(waits.stdin(Stdio::null()).stdout(stdout).stderr(Stdio::null())).unwrap();
        assert_eq!(waits.wait().unwrap().code(), Some(124), "{output}");
    }
}

/// 1 MB, with every character that a shell or a terminal could treat as its own.
#[test]
fn a_long_text_arrives_as_it_was() {
    let home = Home::new("long");
    let line = "\t\"it's\" $(touch never) `touch never` \\ $HOME é \u{1f980} #{pane_id} % !!\n";
    let text = line.repeat(1_000_000 / line.len() + 1);
    fs::write(home.folder.join("text"), &text).unwrap();
    let wants = "stty -echo; echo ready; cat > got; echo over; sleep 60";
    let pane = home.run(&["new", "-dP", "-s", "a", "-F", "#{pane_id}", wants]).unwrap();
    assert_eq!(home.run(&["wait-window", "-t", &pane, "--text", "ready"]).unwrap(), "found");
    let from = fs::File::open(home.folder.join("text")).unwrap();
    let done = finish(home.command(None, &["type", "-t", &pane]).stdin(from));
    assert!(done.status.success(), "{done:?}");
    home.run(&["send-keys", "-t", &pane, "C-d"]).unwrap();
    assert_eq!(home.run(&["wait-window", "-t", &pane, "--text", "over"]).unwrap(), "found");
    assert!(home.file("got") == text, "{} bytes of {}", home.file("got").len(), text.len());
    assert!(!home.folder.join("never").exists());
}
