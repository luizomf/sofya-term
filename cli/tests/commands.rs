//! The commands as somebody types them, with servers of their own.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    fs::{self, DirBuilder},
    os::unix::fs::DirBuilderExt,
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

    /// Typed in the window with this number, or in none.
    fn type_in(&self, pane: Option<u32>, line: &[&str]) -> Output {
        let sofya = PathBuf::from(env!("CARGO_BIN_EXE_sofya-cli"));
        assert!(sofya.with_file_name("sofya-server").exists(), "build it first: cargo build -p sofya-server");
        let mut command = Command::new(sofya);
        command.args(line).current_dir(&self.folder);
        command.env("SOFYA_STATE_DIR", &self.folder).env("SHELL", "/bin/sh").env("SECRET", "hunter2");
        command.env_remove("TMUX").env_remove("SOFYA_PANE").env("SOFYA_LIST", &self.folder);
        if let Some(pane) = pane {
            command.env("SOFYA_PANE", format!("%{pane}"));
        }
        command.output().unwrap()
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
fn what_makes_no_sense_changes_nothing_and_says_why() {
    let home = Home::new("wrong");
    home.run(&["new", "-d", "-s", "abc"]).unwrap();
    for (line, code, why) in [
        (&["kill-window"][..], 2, "sofya: this isn't typed in a window of Sofya: say which one with -t; "),
        (&["kill-session", "-t", "ab"], 1, "sofya: there's no session ab"),
        (&["kill-window", "-t", "abc:2"], 1, "sofya: there's no window 2 in the session abc"),
        (&["list-windows", "-t", "abc", "-F", "x"], 2, "sofya: list-windows doesn't know -F; "),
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
