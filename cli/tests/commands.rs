//! The commands as somebody types them, with servers of their own.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    fs::{self, DirBuilder},
    os::{fd::AsFd as _, unix::fs::DirBuilderExt},
    path::PathBuf,
    process::{Command, Output},
    thread,
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane};

const PATIENCE: Duration = Duration::from_secs(10);

/// A list of its own. What it leaves running ends with it.
struct Home {
    folder: PathBuf,
    list: List,
}

impl Home {
    fn new(name: &str) -> Self {
        // Short: a socket's path has at most 104 bytes.
        let folder = PathBuf::from("/tmp").join(format!("sofya-cli-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let list = List::at(&folder).unwrap();
        Self { folder, list }
    }

    /// Run by a program in the window with this number, or in none.
    fn type_in(&self, pane: Option<u32>, line: &[&str]) -> Output {
        self.command(pane, line).output().unwrap()
    }

    /// What it said to a person, who has a terminal to type in, and with which code.
    fn by_hand(&self, pane: Option<u32>, line: &[&str]) -> (i32, String) {
        let (_pty, pts) = pty_process::blocking::open().unwrap();
        let typed = pts.as_fd().try_clone_to_owned().unwrap();
        let Output { status, stderr, .. } = self.command(pane, line).stdin(typed).output().unwrap();
        (status.code().unwrap(), String::from_utf8(stderr).unwrap().trim_end().to_owned())
    }

    fn command(&self, pane: Option<u32>, line: &[&str]) -> Command {
        let sofya = PathBuf::from(env!("CARGO_BIN_EXE_sofya-cli"));
        assert!(sofya.with_file_name("sofya-server").exists(), "build it first: cargo build -p sofya-server");
        let mut command = Command::new(sofya);
        command.args(line).current_dir(&self.folder);
        command.env("SOFYA_STATE_DIR", &self.folder).env("SHELL", "/bin/sh").env("SECRET", "hunter2");
        command.env_remove("TMUX").env_remove("SOFYA_PANE").env("SOFYA_LIST", &self.folder);
        if let Some(pane) = pane {
            command.env("SOFYA_PANE", format!("%{pane}"));
        }
        command
    }

    /// What it printed, or what went wrong with its code.
    fn run_in(&self, pane: Option<u32>, line: &[&str]) -> Result<String, (i32, String)> {
        let Output { status, stdout, stderr } = self.type_in(pane, line);
        let [out, wrong] = [stdout, stderr].map(|said| String::from_utf8(said).unwrap().trim_end().to_owned());
        if status.success() { Ok(out) } else { Err((status.code().unwrap(), wrong)) }
    }

    fn run(&self, line: &[&str]) -> Result<String, (i32, String)> {
        self.run_in(None, line)
    }

    fn panes(&self) -> Vec<Pane> {
        self.list.read().unwrap()
    }

    fn until(&self, what: &str, done: impl Fn() -> bool) {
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

#[test]
fn windows_made_with_no_command_only_sleep_in_the_list() {
    let home = Home::new("sleep");
    assert_eq!(home.run(&["ls"]), Ok(String::new()));
    assert_eq!(home.run(&["new-session", "-dP", "-s", "notes", "-c", "/usr"]), Ok("notes:1".into()));
    assert_eq!(home.run(&["neww", "-dP", "-t", "notes", "-n", "two words", "-c", "/"]), Ok("notes:2".into()));
    assert_eq!(home.run(&["new", "-dP"]).unwrap().split_once('-').unwrap().0, "sofya", "by its folder");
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
    assert!(line.starts_with("a:2 %2 awake ") && line.ends_with("(it)"), "{line}");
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
    home.run(&["sleep-window", "-t", "a:two"]).unwrap(); // it does already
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
        (&["swapw", "-t3"][..], "three two one four"), // typed in the first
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

/// What it shows is said where there's no app.
#[test]
fn attach_alone_goes_to_the_last_session_that_is_not_this_one() {
    let home = Home::new("last");
    let shown = |pane, line: &[&str]| home.by_hand(pane, line);
    assert_eq!(shown(None, &["a"]), (1, "sofya: there are no sessions".into()));
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    assert_eq!(shown(Some(1), &["a"]), (1, "sofya: a is the only session".into()));
    home.run(&["neww", "-d", "-t", "a"]).unwrap();
    for session in ["b", "c"] {
        home.run(&["new", "-d", "-s", session]).unwrap();
    }
    for pane in [4, 3, 2, 1] {
        home.list.visit(pane).unwrap();
    }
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

/// Which nobody sees, so that it's taken would make no sense.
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
        // There's no app here to show it, and it says which one that would be.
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

/// Whoever put a window to sleep and left doesn't wake it by coming back, and what others opened out of sight waits
/// for whoever asks for it.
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
    for pane in [3, 2, 4, 1] {
        home.list.visit(pane).unwrap();
    }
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
    goes(&["a"], 4); // they all sleep
    goes(&["a", "-t", "z"], 5);
}

/// Each of these ended a window that nobody asked for.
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
        assert!(left.len() == 3 && home.list.process(1).is_some(), "{line:?}: {left:?}");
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
    ] {
        refused(line, 2, wanted);
    }
    home.run_in(Some(1), &["sl", "-t", "a:1"]).unwrap();
    assert_eq!(home.list.process(1), None);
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
    assert!(home.run(&["lss"]).unwrap_err().1.starts_with("Commands for sessions"));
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
        (&["split-window", "-t", "abc"], 2, "sofya: "),
        (&["type", "x"], 2, "sofya: "),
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

/// Whoever reads the list counts its lines, and a terminal obeys what is printed.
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

/// Whoever hears that it failed runs it again.
#[test]
fn a_command_that_ends_at_once_did_well_and_its_window_is_gone_for_everybody() {
    let home = Home::new("quick");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for turn in 0..20 {
        assert_eq!(home.run(&["neww", "-d", "-t", "a", "echo >> ran"]), Ok(String::new()), "{turn}");
    }
    home.until("run", || home.file("ran").lines().count() == 20);
    // Long before its file is.
    let started = Instant::now();
    home.until("be out of the list", || home.run(&["ls"]) == Ok("a: 1 window, 0 awake".into()));
    assert_eq!(home.run(&["lsw", "-a"]).unwrap().lines().count(), 1);
    assert!(home.run(&["kill-window", "-t", "a:2"]).is_err() && home.run(&["kill-window", "-t", "%21"]).is_err());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    home.until("leave nothing", || fs::read_dir(home.list.folder()).unwrap().count() == 1);
}

/// Each copy of Sofya has a list, and the same numbers in it.
#[test]
fn a_window_of_another_list_is_not_the_one_where_it_was_typed() {
    let home = Home::new("lists");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    for other in [Some("/tmp"), Some("/no/such"), None] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya-cli"));
        command.arg("kill-window").env("SOFYA_STATE_DIR", &home.folder).env("SOFYA_PANE", "%1");
        command.env_remove("TMUX").env_remove("SOFYA_LIST").envs(other.map(|other| ("SOFYA_LIST", other)));
        let output = command.output().unwrap();
        assert_eq!((output.status.code(), home.panes().len()), (Some(2), 1), "{other:?}");
    }
    home.run_in(Some(1), &["kill-window"]).unwrap();
    assert_eq!(home.panes(), []);
}

/// tmux passes on the variables of whoever started its server, whose window may be another one's by now.
#[test]
fn inside_tmux_nobody_knows_where_it_was_typed() {
    let home = Home::new("tmux");
    home.run(&["new", "-d", "-s", "a"]).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_sofya-cli"));
    command.arg("kill-window").env("SOFYA_STATE_DIR", &home.folder);
    let output = command.env("SOFYA_PANE", "%1").env("TMUX", "/tmp/tmux,1,0").output().unwrap();
    assert_eq!((output.status.code(), home.panes().len()), (Some(2), 1));
}

/// The whole of what an agent does with another window, with a shell that reads as people have it.
#[test]
fn an_agent_uses_another_window() {
    let home = Home::new("agent");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    let mine = |line: &[&str]| {
        let mut command = home.command(Some(1), line);
        let Output { status, stdout, stderr } =
            command.env("SHELL", "/bin/zsh").env("HOME", &home.folder).output().unwrap();
        let said = String::from_utf8([stdout, stderr].concat()).unwrap();
        (status.code().unwrap(), said.trim_end().to_owned())
    };
    let good = |said: &str| (0, said.to_owned());
    assert_eq!(mine(&["new", "-dP", "-s", "own", "-F", "#{pane_id}"]), good("%1"));
    assert_eq!(mine(&["new-window", "-P", "-F", "#S:#I #{pane_id}"]), good("own:2 %2"), "and it shows none");
    assert_eq!(mine(&["type", "-t", "%2", "--enter", "echo hello; false"]), good("ended 1"));
    assert_eq!(mine(&["capture-pane", "-t", "%2", "--output"]), good("hello"));
    assert_eq!(mine(&["display", "-p", "-t", "%2", "#{pane_status}"]), good("ended 1"));

    assert_eq!(mine(&["type", "-t", "%2", "--enter", "--no-wait", "cat > got"]), good(""));
    let (code, said) = mine(&["wait-window", "-t", "%2", "--timeout", "0.2"]);
    assert_eq!(code, 124, "{said}");
    assert_eq!(mine(&["send-keys", "-t", "%2", "one two", "Enter", "C-d"]), good(""));
    assert_eq!(mine(&["wait-window", "-t", "%2"]), good("ended 0"));
    assert_eq!(home.file("got"), "one two\n");
    let found = ["type", "-t", "%2", "--enter", "--text", "ready", "echo rea''dy; sleep 5"];
    assert_eq!(mine(&found), good("found"));
    assert_eq!(mine(&["send-keys", "-t", "%2", "C-c"]), good(""));
    assert_eq!(mine(&["wait-window", "-t", "%2"]), good("ended 130"));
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
fn a_window_that_is_gone_still_says_how_it_ended() {
    let home = Home::new("gone");
    let pane = home.run(&["new", "-dP", "-s", "a", "-F", "#{pane_id}", "sleep 0.2"]).unwrap();
    assert_eq!(home.run(&["wait-window", "-t", &pane]).unwrap(), "ended 0");
    home.until("its end", || home.panes().is_empty());
    assert_eq!(home.run(&["wait-window", "-t", &pane]).unwrap(), "ended 0");
    assert_eq!(home.run(&["wait-window", "-t", "%77"]).unwrap_err().0, 1);
}

/// Which a closed tab takes away when its shell only waits. What came of it may not have been read yet.
#[test]
fn a_tab_that_only_waits_stays_once_a_command_used_it() {
    let home = Home::new("used");
    let begin = |name: &str| {
        let pane = Pane { session: name.into(), automatic: Some(name.into()), ..Pane::default() };
        home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number
    };
    let [typed, pressed, waited, alone] = ["typed", "pressed", "waited", "alone"].map(begin);
    let at = |pane: u32| format!("%{pane}");
    // It sleeps, and this wakes it.
    home.run(&["type", "-t", &at(typed), "echo"]).unwrap();
    home.run(&["send-keys", "-t", &at(pressed), "Enter"]).unwrap();
    home.run(&["wait-window", "-t", &at(waited)]).unwrap_err();
    home.run(&["send-keys", "-t", &at(waited), "Enter"]).unwrap();
    home.list.edit(waited, |pane| pane.kept = false).unwrap();
    home.run(&["wait-window", "-t", &at(waited), "--quiet", "0.1"]).unwrap();
    // The one where it was opened may go first.
    let beside = home.run(&["new-window", "-dP", "-t", "alone", "-F", "#{pane_id}"]).unwrap();
    home.run(&["kill-window", "-t", &at(alone)]).unwrap();
    let beside = beside.trim_start_matches('%').parse().unwrap();
    for pane in [typed, pressed, waited, beside] {
        assert!(!home.list.close_plain(pane).unwrap() && home.list.has(pane), "%{pane}");
    }
    assert_eq!(home.run(&["list-windows", "-t", "alone", "-F", "#W"]).unwrap(), "sh", "as its row says");
    home.run(&["has-session", "-t", "typed"]).unwrap();
    home.run(&["new", "-d", "-s", "typed"]).unwrap_err();
}

/// 1 MB with all that a shell or a terminal could take for something else.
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
    let done = home.command(None, &["type", "-t", &pane]).stdin(from).output().unwrap();
    assert!(done.status.success(), "{done:?}");
    home.run(&["send-keys", "-t", &pane, "C-d"]).unwrap();
    assert_eq!(home.run(&["wait-window", "-t", &pane, "--text", "over"]).unwrap(), "found");
    assert!(home.file("got") == text, "{} bytes of {}", home.file("got").len(), text.len());
    assert!(!home.folder.join("never").exists());
}

#[test]
fn whoever_waits_for_a_name_goes_on_when_somebody_says_it() {
    let home = Home::new("name");
    assert_eq!(home.run(&["wait-for", "--timeout", "0.1", "built"]).unwrap_err().0, 124);
    thread::scope(|scope| {
        let waits = [(); 2].map(|()| scope.spawn(|| home.run(&["wait-for", "--timeout", "10", "built"])));
        thread::sleep(Duration::from_millis(300));
        home.run(&["wait-for", "-S", "built"]).unwrap();
        for wait in waits {
            assert_eq!(wait.join().unwrap(), Ok(String::new()));
        }
    });
    home.run(&["wait-for", "-S", "first"]).unwrap();
    assert_eq!(home.run(&["wait-for", "--timeout", "10", "first"]), Ok(String::new()), "said before it's waited for");
    assert_eq!(home.run(&["wait-for", "--timeout", "0.1", "first"]).unwrap_err().0, 124, "and only once");
}
