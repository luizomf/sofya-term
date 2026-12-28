//! Which session each tab shows, in the app itself: what commands typed in a tab do to it, what keys do, and where
//! the panel goes. Nobody sees its windows, by hide.m.
#![cfg(target_os = "macos")]
#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    fs::{self, DirBuilder},
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use sofya_panes::List;

const SOFYA: &str = env!("CARGO_BIN_EXE_sofya");
const PATIENCE: Duration = Duration::from_secs(20);

struct App {
    folder: PathBuf,
    list: List,
    process: Child,
}

impl App {
    fn open(name: &str) -> Self {
        assert!(PathBuf::from(SOFYA).with_file_name("sofya-server").exists(), "cargo build -p sofya-server first");
        // Short: a socket's path has at most 104 bytes.
        let folder = PathBuf::from("/tmp").join(format!("sofya-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let hide = folder.join("hide.dylib");
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/hide.m");
        let mut clang = Command::new("clang");
        clang.args(["-dynamiclib", "-fobjc-arc", "-framework", "Cocoa", "-o"]).arg(&hide).arg(source);
        assert!(clang.status().unwrap().success());
        let mut sofya = Command::new(SOFYA);
        sofya.current_dir(&folder).env("SOFYA_STATE_DIR", &folder).env("SHELL", "/bin/sh");
        sofya.env_remove("TMUX").env_remove("SOFYA_PANE").env_remove("SOFYA_LIST");
        let process = sofya.env("DYLD_INSERT_LIBRARIES", hide).stdin(Stdio::piped()).spawn().unwrap();
        let list = List::at(&folder).unwrap();
        Self { folder, list, process }
    }

    /// See hide.m.
    fn say(&mut self, line: &str) {
        writeln!(self.process.stdin.as_mut().unwrap(), "{line}").unwrap();
    }

    /// A command of Sofya, typed in the tab that shows.
    fn type_in(&mut self, command: &str) {
        self.say(&format!("text {SOFYA} {command}"));
    }

    /// The session of each tab, as it was written down for the next time.
    fn tabs(&self) -> Vec<String> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let tabs = saved["windows"][0]["tabs"].as_array().cloned().unwrap_or_default();
        tabs.iter().map(|tab| tab["session"].as_str().unwrap().to_owned()).collect()
    }

    /// Waits until these are the tabs, and somebody is in this window, which is awake.
    fn until(&self, what: &str, tabs: &[&str], pane: u32) {
        let end = Instant::now() + PATIENCE;
        loop {
            let last = self.list.read().unwrap().into_iter().max_by_key(|pane| pane.visited).map(|pane| pane.number);
            if self.tabs() == tabs && last == Some(pane) && self.list.process(pane).is_some() {
                return;
            }
            assert!(Instant::now() < end, "{what}: {:?}, in {last:?}", self.tabs());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// One that is only starting may lose what's typed, and looks like a program that runs: to put it to sleep
    /// would ask first.
    fn until_the_shell_answers(&mut self) {
        let answer = self.folder.join("answer");
        self.say(&format!("text : > {}", answer.display()));
        let end = Instant::now() + PATIENCE;
        while !answer.exists() {
            assert!(Instant::now() < end, "no shell in {:?}", self.tabs());
            thread::sleep(Duration::from_millis(20));
        }
        fs::remove_file(answer).unwrap();
    }
}

impl App {
    /// A command of Sofya, from outside.
    fn run(&self, arguments: &[&str]) {
        let mut sofya = Command::new(SOFYA);
        sofya.args(arguments).env("SOFYA_STATE_DIR", &self.folder).env_remove("TMUX").env_remove("SOFYA_PANE");
        assert!(sofya.stdin(Stdio::null()).status().unwrap().success(), "{arguments:?}");
    }

    /// The server of each window from the first on. None for one that sleeps.
    fn servers(&self) -> Vec<Option<u32>> {
        let mut panes: Vec<_> = self.list.read().unwrap().iter().map(|pane| pane.number).collect();
        panes.sort_unstable();
        panes.into_iter().map(|pane| self.list.process(pane)).collect()
    }

    /// Has the window that shows write down what it's told.
    fn write_down(&mut self, name: &str) -> PathBuf {
        let file = self.folder.join(name);
        self.say(&format!("text cat > {}", file.display()));
        let end = Instant::now() + PATIENCE;
        while !file.exists() {
            assert!(Instant::now() < end, "no shell");
            thread::sleep(Duration::from_millis(20));
        }
        file
    }

    /// Waits until a line is there, and returns all of it.
    fn written(&self, file: &PathBuf) -> String {
        let end = Instant::now() + PATIENCE;
        loop {
            let text = fs::read_to_string(file).unwrap();
            if text.ends_with("end\n") {
                return text;
            }
            assert!(Instant::now() < end, "{text:?}, and {:?}", self.tabs());
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        for pane in self.list.read().unwrap_or_default() {
            let _ = self.list.sleep(pane.number);
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

#[test]
fn a_tab_goes_from_one_session_to_another_and_back() {
    let mut app = App::open("app");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    app.type_in("new -s a");
    app.until("typed in a tab, it changes that one", &["a"], 2);

    let mut script = Command::new(SOFYA);
    script.args(["new", "-s", "b"]).env("SOFYA_STATE_DIR", &app.folder).env_remove("TMUX");
    script.env("SOFYA_PANE", "%2").env("SOFYA_LIST", &app.folder).env("SHELL", "/bin/sh").stdin(Stdio::null());
    assert!(script.status().unwrap().success());
    app.until("a script changes none", &["a", "b"], 3);
    app.until_the_shell_answers();
    app.type_in(&format!("a -t {first}"));
    app.until("nor does another tab", &["a", first], 1);
    app.type_in("a -t b");
    app.until("and back", &["a", "b"], 3);
    app.type_in("a -t a");
    app.until("a session with a tab is there", &["a", "b"], 2);

    app.say("text exit");
    app.until("a session that ends leaves its tab to the one before", &[first, "b"], 1);
    app.type_in("new -s c");
    app.until("one to put to sleep", &["c", "b"], 4);
    app.until_the_shell_answers();
    app.say("prefix 7 x");
    app.until("the last that is awake, in the same tab", &[first, "b"], 1);
    assert!(app.list.process(4).is_none() && app.list.has(4));
    app.say("prefix 37 L");
    app.until("where it was, which wakes since all of it sleeps", &["c", "b"], 4);

    // Whoever types fast doesn't wait for the tab to change.
    app.until_the_shell_answers();
    let before = app.list.process(4);
    app.say("prefix 7 x");
    app.say("prefix 37 L");
    let end = Instant::now() + PATIENCE;
    while app.list.process(4).is_none_or(|now| Some(now) == before) {
        assert!(Instant::now() < end, "the second is lost: {:?}", app.tabs());
        thread::sleep(Duration::from_millis(20));
    }
    app.until("there and back", &["c", "b"], 4);
}

/// Whoever types fast, or holds a key a little long, gets to the window that they meant, and no shell hears of it.
#[test]
fn the_panel_goes_where_it_is_told_and_touches_nothing_else() {
    let mut app = App::open("panel");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    for session in ["garden", "barn", "shed"] {
        app.run(&["new", "-d", "-s", session]);
    }
    let there = app.write_down("first");

    // It stays open with its key held, and that key writes nothing.
    app.say("down 35 p command");
    for _ in 0..3 {
        app.say("again 35 p command");
    }
    app.say("again 35 p");
    app.say("up 35 p");
    app.say("keys gar");
    app.say("down 36 enter");
    for _ in 0..5 {
        app.say("again 36 enter");
    }
    app.until("all at once", &["garden"], 2);
    let servers = app.servers();
    assert!(matches!(servers[..], [Some(_), Some(_), None, None]), "only that one woke: {servers:?}");
    for _ in 0..5 {
        app.say("again 36 enter");
    }
    app.say("up 36 enter");
    let garden = app.write_down("garden");
    app.say("text end");
    assert_eq!(app.written(&garden), "end\n");

    app.say("down 35 p command");
    app.say("up 35 p command");
    app.say("down 36 enter");
    app.say("up 36 enter");
    app.until("with nothing typed, back to the last one", &[first.as_str()], 1);
    app.say("text end");
    assert_eq!(app.written(&there), "end\n", "it heard nothing of the panel");

    // Command W and what comes after Control B are for the panel, or for nobody.
    app.say("down 35 p command");
    app.say("up 35 p command");
    app.say("prefix 8 c");
    app.say("down 13 w command");
    app.say("up 13 w command");
    app.say("text end");
    let end = Instant::now() + PATIENCE;
    while fs::read_to_string(&there).unwrap() != "end\nend\n" {
        assert!(Instant::now() < end, "{:?}", app.tabs());
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(app.servers(), servers, "nothing else woke, or ended");
}
