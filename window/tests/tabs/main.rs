//! Tests of the app itself: which session each tab shows, what commands typed in a tab do to it, what keys do, and
//! where the panel goes. Its windows stay hidden: see hide.m.
#![cfg(target_os = "macos")]
#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

mod again;
mod attach;
mod between;
mod bring;
mod calls;
mod closing;
mod come;
mod conversations;
mod copied;
mod crashed;
mod ended;
mod ends;
mod exhausted;
mod far;
mod fence;
mod files;
mod going;
mod kit;
mod late;
mod leaves;
mod leaving;
mod left;
mod logins;
mod matrix;
mod menus;
mod output;
mod pages;
mod passing;
mod recent;
mod refused;
mod respawn;
mod rings;
mod said;
mod sizes;
mod slow;
mod split;
mod splitting;
mod trust;
mod unread;
mod waits;
mod walk;

use std::{
    env,
    fs::{self, DirBuilder},
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};
use sofya_panes::{List, Pane};

const SOFYA: &str = env!("CARGO_BIN_EXE_sofya");
/// An app needs less than half a second of a processor until its window is there. But with a hundred of them on a few
/// slow cores that took fifty seconds.
const PATIENCE: Duration = Duration::from_secs(60);
/// A number for each app, since two tests may choose the same name and run at the same time.
static OPENED: AtomicU32 = AtomicU32::new(0);

/// Compiles a source beside these tests into a file with this name. It's kept for as long as the source doesn't change,
/// since macOS checks each new program before it first runs, one at a time for the whole machine, and other copies of
/// the tests would wait for that.
fn made(source: &str, name: &str, options: &[&str]) -> PathBuf {
    static TURN: Mutex<()> = Mutex::new(());
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(source);
    let mut what = DefaultHasher::new();
    (fs::read(&path).unwrap(), options).hash(&mut what);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{source}-{:x}", what.finish()));
    let made = folder.join(name);
    if made.exists() {
        return made;
    }
    fs::create_dir_all(&folder).unwrap();
    let draft = folder.join(format!("{name}.{}", std::process::id())); // another copy may be making it
    assert!(
        sofya_kernel::output(Command::new("clang").args(options).arg("-o").arg(&draft).arg(path))
            .unwrap()
            .status
            .success()
    );
    fs::rename(draft, &made).unwrap();
    made
}

fn hide() -> PathBuf {
    let options = ["-dynamiclib", "-fobjc-arc", "-framework", "Cocoa", "-framework", "UserNotifications"];
    made("hide.m", "hide.dylib", &options)
}

/// Releases the clipboards that hide.m made for the app with this folder, however that ended. Each time any app ends,
/// macOS goes through all that were never released.
fn let_go_of_clipboards(state: &Path) {
    let mut let_go = Command::new(made("let-go.m", "let-go", &["-fobjc-arc", "-framework", "Cocoa"]));
    let_go.args(["copied", "dragged"].map(|name| format!("sofya-{name}-{}", state.display())));
    let _ = sofya_kernel::output(&mut let_go); // it's only untidy
}

/// Each ends with the app, however that ended. If not, it would stay for as long as the machine that it went to.
fn until_its_ssh_are_over(state: &Path) {
    let theirs = format!("ControlPath={}/", state.display());
    let left = || sofya_kernel::output(Command::new("pgrep").args(["-lf", &theirs])).unwrap().stdout;
    far::until("an ssh stays", || left().is_empty(), || String::from_utf8_lossy(&left()).into_owned());
}

/// Where the app is in its folder, for a test that needs an installed one: only that shows boxes.
const INSTALLED: &str = "Sofya.app/Contents/MacOS/sofya";

fn install_app(folder: &Path) {
    let programs = folder.join(INSTALLED).with_file_name("");
    fs::create_dir_all(&programs).unwrap();
    let turn = sofya_kernel::alone();
    for program in ["sofya", "sofya-server"] {
        fs::copy(PathBuf::from(SOFYA).with_file_name(program), programs.join(program)).unwrap();
    }
    drop(turn);
}

struct App {
    folder: PathBuf,
    list: List,
    process: Child,
}

impl App {
    fn open(name: &str) -> Self {
        Self::open_with(name, |_| ())
    }

    /// As somebody who never had a window of it: the first one says how Sofya works, and has its title bar on a Mac.
    fn open_first(name: &str, prepare: impl FnOnce(&Path)) -> Self {
        Self::open_with(name, |folder| {
            fs::remove_file(folder.join("windows.json")).unwrap();
            prepare(folder);
        })
    }

    /// `prepare` may put something in its folder before it begins. These tests count the rows of a window with no
    /// title bar, and click in them, so the app begins as for somebody whose last window had none.
    fn open_with(name: &str, prepare: impl FnOnce(&Path)) -> Self {
        assert!(PathBuf::from(SOFYA).with_file_name("sofya-server").exists(), "cargo build -p sofya-server first");
        // Short, since the path of a socket has at most 104 bytes.
        let number = OPENED.fetch_add(1, Ordering::Relaxed);
        let folder = PathBuf::from("/tmp").join(format!("sofya-{name}-{number}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        fs::create_dir(folder.join("home")).unwrap();
        fs::write(folder.join("windows.json"), r#"{"last":{}}"#).unwrap();
        prepare(&folder);
        let process = Self::start(&folder);
        let list = List::at(&folder).unwrap();
        Self { folder, list, process }
    }

    fn start(folder: &Path) -> Child {
        sofya_kernel::start(&mut Self::program(folder)).unwrap()
    }

    fn program(folder: &Path) -> Command {
        let installed = folder.join(INSTALLED);
        Self::prepared(if installed.exists() { &installed } else { Path::new(SOFYA) }, folder)
    }

    fn prepared(program: &Path, folder: &Path) -> Command {
        let mut sofya = Command::new(program);
        sofya.current_dir(folder).env("SOFYA_STATE_DIR", folder).env("SHELL", "/bin/sh");
        sofya.env("HOME", folder.join("home")); // or the shells would run the startup files of whoever runs this
        let far = folder.join("far");
        let path =
            env::join_paths(std::iter::once(far.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())));
        sofya.env("FAR", far).env("PATH", path.unwrap()).env("SOFYA_KITS", folder.join("kits"));
        sofya.env_remove("TMUX").env_remove("SOFYA_PANE").env_remove("SOFYA_LIST").env_remove("SSH_CONNECTION");
        // Whoever runs this may have a real editor, and a test gives it files with hostile names.
        sofya.env_remove("VISUAL").env_remove("EDITOR");
        sofya.env("DYLD_INSERT_LIBRARIES", hide()).stdin(Stdio::piped());
        sofya
    }

    /// The app of another machine, which knows this one as `box`.
    fn beside(&self, name: &str) -> Self {
        Self::open_with(name, |folder| {
            fs::create_dir_all(folder.join("far/bin")).unwrap();
            symlink(made("machines.c", "ssh", &[]), folder.join("far/bin/ssh")).unwrap();
            symlink(self.folder.join("far/here"), folder.join("far/box")).unwrap();
        })
    }

    /// Kills the app, and opens it again with what it had saved. A change may show a moment before it's saved, so this
    /// lets an app that still runs finish what it does.
    fn open_again(&mut self) {
        if self.process.try_wait().unwrap().is_none() {
            self.rest();
        }
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        self.process = Self::start(&self.folder);
    }

    /// Collects what the windows say from now on, in their titles or over the terminal: see hide.m.
    /// Waits until the app has done all that it was told so far, and has nothing more to do.
    fn rest(&mut self) {
        let rested = self.folder.join("rested");
        self.say("rested");
        far::until("it has done all", || rested.exists(), String::new);
        fs::remove_file(rested).unwrap();
    }

    fn hear_labels(&self) {
        fs::write(self.folder.join("labels"), "").unwrap();
    }

    fn until_it_says(&self, words: &str) {
        let said = || fs::read_to_string(self.folder.join("labels")).unwrap_or_default();
        far::until(words, || said().contains(words), said);
    }

    /// Quits it as its user does, and ends what it asks about.
    fn quit(&mut self) {
        self.say("quit");
        self.until_it_left();
    }

    fn until_it_left(&mut self) {
        let end = Instant::now() + PATIENCE;
        while self.process.try_wait().unwrap().is_none() {
            assert!(Instant::now() < end, "it's still there");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn list(&self) -> Vec<u32> {
        let mut panes: Vec<_> = self.list.read().unwrap().iter().map(|pane| pane.number).collect();
        panes.sort_unstable();
        panes
    }

    fn until_list(&self, what: &str, wanted: &[u32]) {
        let end = Instant::now() + PATIENCE;
        while self.list() != wanted {
            assert!(Instant::now() < end, "{what}: {:?}", self.list());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Which pane each tab shows, as saved.
    fn panes(&self) -> Vec<u64> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let tabs = saved["windows"][0]["tabs"].as_array().cloned().unwrap_or_default();
        tabs.iter().map(|tab| tab["pane"].as_u64().unwrap()).collect()
    }

    fn until_panes(&self, what: &str, wanted: &[u64]) {
        let end = Instant::now() + PATIENCE;
        while self.panes() != wanted {
            assert!(Instant::now() < end, "{what}: {:?}, and the list {:?}", self.panes(), self.list());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until the shell of this pane is in this folder.
    fn until_folder(&self, pane: u32, folder: &Path) {
        let end = Instant::now() + PATIENCE;
        let now = || {
            self.list
                .process(pane)
                .unwrap()
                .and_then(|server| sofya_kernel::child(server).unwrap())
                .and_then(sofya_kernel::cwd)
        };
        while now().as_deref() != Some(folder) {
            assert!(Instant::now() < end, "%{pane} is in {:?}", now());
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn close_tab(&mut self) {
        self.press("13 w", "command");
    }

    fn open_tab(&mut self) {
        self.press("17 t", "command");
    }

    fn reopen_tab(&mut self) {
        self.press("17 t", "shift+command");
    }

    fn until_in_list(&self, what: &str, pane: u32) {
        let end = Instant::now() + PATIENCE;
        while !self.list().contains(&pane) {
            assert!(Instant::now() < end, "{what}: {:?}", self.list());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Runs something in the tab in front, until it's ended. The program itself tells that it has begun, since for an
    /// instant its shell doesn't know yet.
    fn keep_busy(&mut self) {
        self.keep_busy_for("1000");
    }

    fn keep_busy_for(&mut self, seconds: &str) {
        let busy = self.folder.join("busy");
        self.say(&format!("text sh -c ': > {}; sleep {seconds}'", busy.display()));
        let end = Instant::now() + PATIENCE;
        while !busy.exists() {
            assert!(Instant::now() < end, "no shell");
            thread::sleep(Duration::from_millis(20));
        }
        fs::remove_file(busy).unwrap();
    }

    fn say(&mut self, line: &str) {
        writeln!(self.process.stdin.as_mut().unwrap(), "{line}").unwrap();
    }

    fn type_in(&mut self, command: &str) {
        self.say(&format!("text {SOFYA} {command}"));
    }

    /// The session of each tab, as saved.
    fn tabs(&self) -> Vec<String> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let tabs = saved["windows"][0]["tabs"].as_array().cloned().unwrap_or_default();
        tabs.iter().map(|tab| tab["session"].as_str().unwrap().to_owned()).collect()
    }

    /// Whether each window that is open has no status line, as saved.
    fn without_status(&self) -> Vec<bool> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().cloned().unwrap_or_default();
        windows.iter().map(|window| window["no_status"] == true).collect()
    }

    /// Whether each window that is open has a title bar, as saved: a Mac's has none until its user asks.
    fn with_bar(&self) -> Vec<bool> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().cloned().unwrap_or_default();
        windows.iter().map(|window| window["other_bar"] == true).collect()
    }

    /// The pane that the tab in front shows, as saved.
    fn shown(&self) -> Option<u64> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let window = &saved["windows"][0];
        window["tabs"][usize::try_from(window["front"].as_u64()?).unwrap()]["pane"].as_u64()
    }

    /// What tells why a wait for this pane was for nothing.
    fn state(&self, pane: u32) -> String {
        let log = fs::read_to_string(self.list.place(pane).log).unwrap_or_default();
        let status = self.list.status(pane);
        let [tabs, shown, runs] =
            [format!("{:?}", self.tabs()), format!("{:?}", self.shown()), self.runs().to_string()];
        format!("{tabs}, {shown} shows, app runs: {runs}, log: {log:?}, {status:?}")
    }

    fn runs(&self) -> bool {
        let process = Pid::from_raw(self.process.id().try_into().unwrap()).unwrap();
        let how = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
        waitid(WaitId::Pid(process), how).is_ok_and(|ended| ended.is_none())
    }

    /// Waits until these are the tabs, and somebody is in this pane, which is awake. When the shell of another pane
    /// ends, the list knows that before the app does, and until then what is typed goes to the one that ended.
    fn until(&self, what: &str, tabs: &[&str], pane: u32) {
        let end = Instant::now() + PATIENCE;
        loop {
            let last = self.list.read().unwrap().into_iter().max_by_key(|pane| pane.visited).map(|pane| pane.number);
            let is_here = last == Some(pane) && self.shown() == Some(pane.into());
            let is_awake = self.list.process(pane).unwrap().is_some();
            if self.tabs() == tabs && is_here && is_awake {
                return;
            }
            assert!(Instant::now() < end, "{what}: in {last:?}, awake: {is_awake}, {}", self.state(pane));
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// A shell that is only starting may lose what is typed. It also looks like a program that runs, so putting it to
    /// sleep would ask first.
    fn until_the_shell_answers(&mut self) {
        let answer = self.folder.join("answer");
        self.say(&format!("text : > {}", answer.display()));
        let end = Instant::now() + PATIENCE;
        while !answer.exists() {
            let shown = || self.shown().and_then(|pane| pane.try_into().ok()).unwrap_or(1);
            assert!(Instant::now() < end, "no shell: {}", self.state(shown()));
            thread::sleep(Duration::from_millis(20));
        }
        fs::remove_file(answer).unwrap();
    }
}

impl App {
    fn run(&self, arguments: &[&str]) {
        self.run_in(None, arguments);
    }

    /// The same, from a script in this pane. It's hidden too, since it becomes an app if it finds none.
    fn run_in(&self, pane: Option<u32>, arguments: &[&str]) {
        let mut sofya = Command::new(SOFYA);
        sofya.args(arguments).env("SOFYA_STATE_DIR", &self.folder).env("SOFYA_LIST", &self.folder);
        sofya.env("SHELL", "/bin/sh").env_remove("TMUX").env_remove("SOFYA_PANE").env_remove("SSH_CONNECTION");
        sofya.env("HOME", self.folder.join("home")); // a shell that it opens or wakes writes what is typed there
        if let Some(pane) = pane {
            sofya.env("SOFYA_PANE", format!("%{pane}"));
        }
        let mut sofya = sofya_kernel::start(sofya.env("DYLD_INSERT_LIBRARIES", hide()).stdin(Stdio::null())).unwrap();
        let end = Instant::now() + PATIENCE;
        while sofya.try_wait().unwrap().is_none() && Instant::now() < end {
            thread::sleep(Duration::from_millis(5));
        }
        let _ = sofya.kill(); // for one that never ends
        assert!(sofya.wait().unwrap().success(), "{arguments:?}");
    }

    /// Presses a key once, while these others are down.
    fn press(&mut self, key: &str, held: &str) {
        self.say(&format!("down {key} {held}"));
        self.say(&format!("up {key} {held}"));
    }

    fn call_panel(&mut self) {
        self.press("35 p", "command");
    }

    fn pin_panel(&mut self) {
        self.press("1 s", "shift+command");
    }

    fn columns(&mut self) -> u32 {
        self.size()[1]
    }

    /// Waits until the terminal has this many lines. It's one less while there's a row for the panes of the session.
    fn until_lines(&mut self, what: &str, lines: u32) {
        let end = Instant::now() + PATIENCE;
        while self.size()[0] != lines {
            assert!(Instant::now() < end, "{what}: {:?}", self.size());
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn size(&mut self) -> [u32; 2] {
        let size = self.folder.join("size");
        self.say(&format!("text stty size > {}", size.display()));
        let end = Instant::now() + PATIENCE;
        loop {
            let text = fs::read_to_string(&size).unwrap_or_default();
            if text.ends_with('\n') {
                fs::remove_file(size).unwrap();
                let mut numbers = text.split_whitespace().map(|number| number.parse().unwrap());
                return [numbers.next().unwrap(), numbers.next().unwrap()];
            }
            assert!(Instant::now() < end, "no shell has the keyboard, in {:?}", self.tabs());
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Goes to what the cursor of the panel is on.
    fn enter(&mut self) {
        self.press("36 enter", "");
    }

    /// Presses Enter in the panel until it has led here. The panel follows by itself what others do, and nothing tells
    /// when it has.
    fn enter_until(&mut self, tabs: &[&str]) {
        let end = Instant::now() + PATIENCE;
        while self.tabs() != tabs {
            assert!(Instant::now() < end, "the panel knows nothing of it: {:?}", self.tabs());
            self.enter();
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until this is saved.
    fn until_pinned(&self, pinned: bool) {
        let end = Instant::now() + PATIENCE;
        let is_so = || {
            let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
            let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
            saved["windows"][0]["pinned"].as_bool().unwrap_or_default() == pinned
        };
        loop {
            // It may be so for a moment only.
            if is_so() {
                thread::sleep(Duration::from_millis(300));
                if is_so() {
                    return;
                }
            }
            assert!(Instant::now() < end, "it never was {pinned}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The server of each pane, in order. None for one that sleeps.
    fn servers(&self) -> Vec<Option<u32>> {
        let mut panes: Vec<_> = self.list.read().unwrap().iter().map(|pane| pane.number).collect();
        panes.sort_unstable();
        panes.into_iter().map(|pane| self.list.process(pane).unwrap()).collect()
    }

    /// Has the pane in front write down what it gets.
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

    /// Does this until the pane in front has got it, so that later one that goes astray can be seen. Returns all that
    /// the pane got by then.
    fn until_heard(&mut self, file: &PathBuf, lines: &[&str], part: &str) -> String {
        let end = Instant::now() + PATIENCE;
        while !fs::read_to_string(file).unwrap().contains(part) {
            assert!(Instant::now() < end, "it never hears of {lines:?}");
            for line in lines {
                self.say(line);
            }
            self.say("text ");
            thread::sleep(Duration::from_millis(20));
        }
        self.say("text start");
        loop {
            let text = fs::read_to_string(file).unwrap();
            if text.ends_with("start\n") {
                return text;
            }
            assert!(Instant::now() < end, "{text:?}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Waits until an accent waits for its letter, or until none does.
    fn until_composing(&mut self, wanted: &str, after: &str) {
        let end = Instant::now() + PATIENCE;
        while fs::read_to_string(self.folder.join("composing")).unwrap_or_default() != wanted {
            assert!(Instant::now() < end, "after {after:?} it's not {wanted:?}");
            self.say("composing");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn until_written(&mut self, file: &PathBuf, wanted: &str) {
        self.say("text end");
        let end = Instant::now() + PATIENCE;
        loop {
            let text = fs::read_to_string(file).unwrap_or_default(); // what makes it may be only starting
            if text == wanted {
                return;
            }
            assert!(Instant::now() < end, "{text:?} and not {wanted:?}, in {:?}", self.tabs());
            thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let_go_of_clipboards(&self.folder);
        for pane in self.list.read().unwrap_or_default() {
            let _ = self.list.sleep(pane.number);
        }
        let _ = fs::remove_dir_all(&self.folder);
        if !thread::panicking() {
            until_its_ssh_are_over(&self.folder); // last, so that all else has ended even if this fails
        }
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

    app.run_in(Some(2), &["new", "-s", "b"]);
    thread::sleep(Duration::from_millis(300));
    app.until("a program in a window shows none", &["a"], 2);
    app.run(&["attach", "-t", "b"]);
    app.until("from elsewhere, it changes none", &["a", "b"], 3);
    app.until_the_shell_answers();
    app.type_in(&format!("a -t {first}"));
    app.until("nor does another tab", &["a", first], 1);
    app.type_in("a -t b");
    app.until("and back", &["a", "b"], 3);
    app.type_in("a -t a");
    app.until("a session with a tab is there", &["a", "b"], 2);

    app.say("text exit");
    app.until(
        "a session that ends leaves its tab to the one before, and its user goes to where they were",
        &[first, "b"],
        3,
    );
    app.press("18 1", "command");
    app.until("in that tab again", &[first, "b"], 1);
    app.until_the_shell_answers();
    app.type_in("new -s c");
    app.until("one to put to sleep", &["c", "b"], 4);
    app.until_the_shell_answers();
    app.say("prefix 7 x");
    app.until("the last that is awake, in the same tab", &[first, "b"], 1);
    assert!(app.list.process(4).unwrap().is_none() && app.list.has(4).unwrap());
    app.say("prefix 37 L");
    app.until("the one before that is awake, in its own tab", &[first, "b"], 3);
    assert!(app.list.process(4).unwrap().is_none(), "and that one sleeps on");

    // Somebody who types fast doesn't wait for the tab to change.
    app.until_the_shell_answers();
    app.type_in("a -t c");
    app.until("to go there wakes it", &[first, "c"], 4);
    app.until_the_shell_answers();
    app.say("prefix 7 x");
    app.say("prefix 37 L");
    app.until("to the one before, and from there to the one before that", &[first, "b"], 1);
    assert!(app.list.process(4).unwrap().is_none());
}

/// A tmux on the other side needs it, and nobody does while an ssh only shows a prompt, or an agent.
#[test]
fn control_b_goes_through_an_ssh_only_to_what_has_the_whole_screen() {
    let mut app = App::open("ssh");
    let ssh = made("ssh.c", "ssh", &[]);
    let session = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&session], 1);
    let far = app.folder.join("far");
    app.say(&format!("text {} > {}", ssh.display(), far.display()));
    let end = Instant::now() + PATIENCE;
    while app.list.status(1).unwrap().is_none_or(|status| status.programs != ["ssh"]) {
        assert!(Instant::now() < end, "no ssh");
        thread::sleep(Duration::from_millis(20));
    }
    app.say("prefix 8 c");
    app.until("at a prompt it opens a window here", &[&session], 2);
    app.say("prefix 18 1");
    app.until("back at the ssh", &[&session], 1);

    app.say("text <");
    let control_b = ["down 11 b control", "up 11 b control"];
    let heard = app.until_heard(&far, &control_b, "\u{2}");
    assert!(heard.starts_with("<\n"), "nothing before that: {heard:?}");
    app.say("text >");
    // The window may hear of the end a moment later, and until then what goes there does nothing.
    let last = |app: &App| app.list.read().unwrap().into_iter().max_by_key(|pane| pane.visited).map(|pane| pane.number);
    while last(&app) != Some(2) {
        assert!(Instant::now() < end + PATIENCE, "it still goes to the other side");
        writeln!(app.process.stdin.as_ref().unwrap(), "prefix 19 2").unwrap();
        thread::sleep(Duration::from_millis(100));
    }

    app.say("prefix 18 1");
    app.until("back at the ssh again", &[&session], 1);
    app.say("text *");
    while last(&app) != Some(2) {
        assert!(Instant::now() < end + 2 * PATIENCE, "an agent on the whole screen has the key");
        thread::sleep(Duration::from_millis(100));
        writeln!(app.process.stdin.as_ref().unwrap(), "prefix 19 2").unwrap();
        thread::sleep(Duration::from_millis(100));
    }
}

/// Somebody who types fast, or holds a key a little long, still gets to the pane that they meant, and no shell gets a
/// key.
#[test]
fn the_panel_goes_where_it_is_told_and_touches_nothing_else() {
    let mut app = App::open("panel");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    for session in ["garden", "barn", "shed"] {
        app.run(&["new", "-d", "-s", session]);
    }
    let there = app.write_down("first");

    // It stays open while its key is held, and that key types nothing.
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
    app.until_written(&garden, "end\n");

    app.call_panel();
    app.enter();
    app.until("with nothing typed, back to the last one", &[first.as_str()], 1);
    app.until_written(&there, "end\n");

    // Command W and the key after Control B go to the panel, or to nobody.
    app.call_panel();
    app.say("prefix 8 c");
    app.press("13 w", "command");
    app.until_written(&there, "end\nend\n");
    assert_eq!(app.servers(), servers, "nothing else woke, or ended");
}

/// If a shell comes to the front while somebody types a name, it doesn't get the rest of that.
#[test]
fn the_panel_keeps_the_keyboard_whatever_comes_to_the_front() {
    let mut app = App::open("stays");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    for session in ["garden", "barn"] {
        app.run(&["new", "-d", "-s", session]);
    }
    app.call_panel();
    app.say("keys barn");
    app.enter_until(&["barn"]);
    let barn = app.write_down("barn");
    app.call_panel();
    app.enter();
    app.until("back", &[first], 1);
    let there = app.write_down("first");

    app.call_panel();
    app.say("keys ga");
    app.run(&["attach", "-t", "barn"]);
    app.until("another one asks for it", &[first, "barn"], 3);
    app.say("keys r");
    app.enter();
    app.until("and the panel went on", &[first, "garden"], 2);

    app.call_panel();
    app.say("keys bar");
    let thief = app.folder.join("thief");
    app.run(&["new", "-s", "thief", &format!("cat > {}", thief.display())]);
    app.until("a new one", &[first, "garden", "thief"], 4);
    app.say("keys n");
    app.enter();
    app.until("the same", &[first, "garden", "barn"], 3);
    app.until_written(&barn, "end\n");
    app.call_panel();
    app.say("keys thief");
    app.enter();
    app.until("where it was", &[first, "garden", "thief"], 4);
    app.until_written(&thief, "end\n");

    // Only a key of its user that goes to a tab closes it.
    app.call_panel();
    app.say("keys ga");
    app.press("18 1", "command");
    app.until("Command 1", &[first, "garden", "thief"], 1);
    app.until_written(&there, "end\n");
}

#[test]
fn the_mouse_the_clipboard_and_an_input_method_reach_the_panel_and_no_shell() {
    let mut app = App::open("mouse");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    for session in ["garden", "barn"] {
        app.run(&["new", "-d", "-s", session]);
    }
    app.call_panel();
    app.say("text garden"); // as an input method gives it, and then Enter
    app.until("from an input method", &["garden"], 2);
    let garden = app.write_down("garden");
    app.say("copy barn");
    app.call_panel();
    app.press("9 v", "command");
    app.enter();
    app.until("pasted", &["barn"], 3);
    let barn = app.write_down("barn");
    app.until_written(&barn, "end\n");

    app.call_panel();
    app.say(&format!("text {first}"));
    app.until("back", &[first], 1);
    app.say(r"text printf '\033[?1000h\033[?1006h'");
    let there = app.write_down("first");
    let mut heard = app.until_heard(&there, &["click 100 300"], "[<0;");
    // A click beside the panel closes it, and drops the Control B that waited for another key.
    app.call_panel();
    app.press("11 b", "control");
    app.say("click 100 300");
    app.say("keys c");
    heard += "cend\n";
    app.until_written(&there, &heard);

    // A click on the only row, in its middle, goes there in this tab.
    app.call_panel();
    app.say("keys gar");
    app.press("11 b", "control");
    app.say("click 700 71");
    app.until("a click", &["garden"], 2);
    app.say("keys c");
    app.until_written(&garden, "cend\n");
    assert_eq!(app.servers().len(), 3, "no other window");
}

#[test]
fn a_panel_opened_pinned_has_the_keyboard_and_the_same_key_closes_it() {
    let mut app = App::open("pin");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    let wide = app.columns();
    app.run(&["new", "-d", "-s", "garden"]);
    app.pin_panel();
    app.say("keys garden");
    app.enter_until(&["garden"]);
    app.until("what was typed was for the panel", &["garden"], 2);
    app.until_the_shell_answers();
    app.until_pinned(true);
    let narrow = app.columns();
    assert!(narrow < wide, "it stays beside the terminal: {narrow} of {wide}");
    app.pin_panel();
    assert_eq!(app.columns(), wide, "closed from the terminal");
    app.until_pinned(false);
    app.pin_panel();
    app.pin_panel();
    assert_eq!(app.columns(), wide, "closed from the panel");
    app.until_pinned(false);

    app.call_panel();
    app.say(&format!("keys {}", &first[..5]));
    app.pin_panel();
    app.enter();
    app.until("one that is open is pinned with what was typed", &[first], 1);
    app.until_pinned(true);

    app.open_again();
    app.until("it's back", &[first], 1);
    app.until_the_shell_answers();
    assert_eq!(app.columns(), narrow, "and the panel, but nobody asked for it now");

    // Without room for both it's hidden, so the key shows it.
    app.say("size 700 640");
    app.pin_panel();
    app.say("keys garden");
    app.enter();
    app.until("the panel had the keyboard", &["garden"], 2);
    app.until_pinned(true);
    app.pin_panel();
    app.pin_panel();
    app.until_pinned(false);
    app.until_the_shell_answers();
}

/// Somebody who sees nothing move presses Tab again and again, and would find them all at the prompt.
#[test]
fn tab_in_a_panel_just_opened_pinned_moves_in_it_and_never_reaches_the_shell() {
    let mut app = App::open("tab");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    for (session, pane) in [("garden", 2), ("barn", 3), (first, 1)] {
        if session != first {
            app.run(&["new", "-d", "-s", session]);
        }
        app.call_panel();
        app.say(&format!("keys {}", &session[..4]));
        app.enter_until(&[session]);
        app.until("to have a window before this one, and another before that", &[session], pane);
    }
    let there = app.write_down("first");
    app.pin_panel();
    app.press("48 \t", "");
    app.enter();
    app.until("one before the last", &["garden"], 2);
    app.call_panel();
    app.enter();
    app.until("back", &[first], 1);
    app.pin_panel(); // closes it
    app.pin_panel();
    for _ in 0..3 {
        app.press("48 \t", "");
    }
    app.say("down 53 \u{1b}");
    app.say("up 53 \u{1b}");
    app.until_written(&there, "end\n");
    app.until_pinned(true);
}

/// A program that also gets releases would hear of a key that went down here and up there.
#[test]
fn what_the_panel_has_no_use_for_reaches_no_shell() {
    let mut app = App::open("odd");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    app.until_the_shell_answers();
    app.say(r"text printf '\033[>3u'");
    let there = app.write_down("first");
    let heard = app.until_heard(&there, &["down 34 i command", "up 34 i command"], "[105;9");
    let keys = [
        "48 \t", // Tab
        "48 \u{19} shift",
        "123 \u{f702}", // the arrows
        "124 \u{f703}",
        "125 \u{f701}",
        "126 \u{f700}",
        "123 \u{f702} option",
        "124 \u{f703} command",
        "125 \u{f701} shift",
        "116 \u{f72c}", // Page Up and Page Down
        "121 \u{f72d}",
        "115 \u{f729}", // Home and End
        "119 \u{f72b}",
        "117 \u{f728}", // Delete, forward and back
        "51 \u{7f}",
        "51 \u{7f} command",
        "122 \u{f704}", // F1, F5 and F12
        "96 \u{f708}",
        "111 \u{f70f}",
        "0 a control",
        "2 d control",
        "6 z control",
        "11 b option",
        "3 f option",
        "36 enter control",
        "40 k command",
        "34 i command",
        "9 v command",
    ];
    app.say("copy pasted");
    app.pin_panel();
    // With rows to walk along, and with none.
    for typed in ["", "zzz"] {
        app.say(&format!("keys {typed}"));
        for key in keys {
            app.say(&format!("down {key}"));
            app.say(&format!("again {key}"));
            app.say(&format!("up {key}"));
        }
    }
    app.say("compose \u{b4}");
    app.say("click 100 300");
    app.say("keys e");
    app.until_written(&there, &format!("{heard}e\u{1b}[101;1:3uend\n"));
    app.until_pinned(true);
}

#[test]
fn the_key_that_pins_the_panel_is_told_to_no_program() {
    let mut app = App::open("pinned");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    app.until_pinned(false);
    app.until_the_shell_answers();
    app.say(r"text printf '\033[>3u'"); // it gets the keys with Command that nobody else takes, held ones too
    let there = app.write_down("first");
    let heard = app.until_heard(&there, &["down 34 i command", "up 34 i command"], "[105;9");
    app.say("down 35 p shift+command");
    app.say("again 35 p shift+command"); // held a little long
    app.say("up 35 p shift+command");
    app.until_pinned(true);
    app.say("down 35 p shift+command");
    app.say("again 35 p shift+command");
    app.say("up 35 p shift+command");
    app.until_pinned(false);
    app.pin_panel();
    app.until_pinned(true);
    app.say("down 53 \u{1b}");
    app.say("up 53 \u{1b}");
    app.until_written(&there, &format!("{heard}end\n"));
}

/// If a pane has no tab in this app, only its server knows the program that runs there, which is its name.
#[test]
fn an_open_panel_finds_what_others_have_just_done() {
    let mut app = App::open("news");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    // It starts another program when somebody writes to the pipe, and prints, as most do. A server only looks when
    // something is printed or typed, and for half a second after that.
    let go = app.folder.join("go");
    assert!(sofya_kernel::output(Command::new("mkfifo").arg(&go)).unwrap().status.success());
    fs::write(app.folder.join("news"), "news\n").unwrap();
    let line = "read x < go; exec tail -f news";
    app.run(&["new", "-d", "-s", "garden", "-c", app.folder.to_str().unwrap(), line]);
    app.call_panel();
    app.say("keys tail");
    fs::write(go, "\n").unwrap();
    app.enter_until(&["garden"]);
    app.until("by what runs there", &["garden"], 2);

    app.call_panel();
    app.say("keys orchard");
    app.run(&["new", "-d", "-s", "orchard"]);
    app.enter_until(&["orchard"]);
}

/// A new tab is a plain terminal, until somebody makes a session of it.
#[test]
fn the_row_comes_with_a_second_window_or_with_a_name_and_goes_with_them() {
    let mut app = App::open("plain");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    let whole = app.size()[0];
    app.say("prefix 8 c");
    app.until("a second window", &[first], 2);
    app.until_lines("which has a row", whole - 1);
    app.say("text exit");
    app.until("it ended", &[first], 1);
    app.until_lines("and the row with it", whole);

    app.say("prefix 43 ,");
    app.say("text logs"); // and Enter
    app.until_lines("a window with a name", whole - 1);
    app.run(&["rename-window", "-t", "%1", ""]);
    app.until_lines("and without", whole);
    app.press("11 b", "control");
    app.press("21 $", "shift");
    app.say("text work");
    app.until("the session's", &["work"], 1);
    app.until_lines("is one too", whole - 1);
    app.press("11 b", "control");
    app.press("21 $", "shift");
    app.press("51 \u{7f}", "command");
    app.enter();
    app.until("without one it's called as before", &[first], 1);
    app.until_lines("which nobody has to see", whole);

    app.press("17 t", "command");
    app.until("another", &[first, &format!("{first}-2")], 3);
    app.until_the_shell_answers();
    let below_the_tabs = app.size()[0];
    app.type_in("new -s garden");
    app.until("typed there", &[first, "garden"], 4);
    app.until_the_shell_answers();
    app.until_lines("one that is made with a name", below_the_tabs - 1);
}

#[test]
fn a_closed_tab_leaves_nothing_in_the_list_unless_something_runs_or_has_a_name() {
    let mut app = App::open("close");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    let second = format!("{first}-2");
    app.open_tab();
    app.until("another", &[first, &second], 2);
    app.until_the_shell_answers();
    app.close_tab();
    app.until_list("it's gone", &[1]);

    app.open_tab();
    app.until("another", &[first, &second], 3);
    app.keep_busy();
    app.close_tab();
    app.until("something runs in the last one", &[first], 1);

    app.open_tab();
    app.until("another", &[first, &format!("{first}-3")], 4);
    app.say("prefix 8 c");
    app.until("with two windows", &[first, &format!("{first}-3")], 5);
    app.until_the_shell_answers();
    app.close_tab();
    app.until("back", &[first], 1);

    for (pane, name) in [(6, "rename-window"), (7, "rename-session")] {
        app.open_tab();
        app.until_list("another", &(1..=pane).filter(|pane| *pane != 2).collect::<Vec<_>>());
        app.until_the_shell_answers();
        app.run(&[name, "-t", &format!("%{pane}"), name]);
        app.close_tab();
        app.until("back", &[first], 1);
    }
    thread::sleep(Duration::from_millis(1500)); // longer than it takes to go
    assert_eq!(app.list(), [1, 3, 4, 5, 6, 7]);
    assert!(app.servers().iter().all(Option::is_some), "and they all go on");
}

/// The first tab, and two more in folders of their own.
fn three_tabs(app: &mut App) -> [PathBuf; 2] {
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    let folders = ["b", "c"].map(|name| app.folder.join(name));
    for (pane, folder) in (2..).zip(&folders) {
        fs::create_dir(folder).unwrap();
        app.open_tab();
        app.until_list("another", &(1..=pane).collect::<Vec<_>>());
        app.until_the_shell_answers();
        app.say(&format!("text cd {}", folder.display()));
        app.until_folder(pane, folder);
    }
    folders
}

#[test]
fn a_closed_tab_comes_back_in_its_place_with_a_new_shell_in_its_folder() {
    let mut app = App::open("reopen");
    let [b, c] = three_tabs(&mut app);
    app.close_tab();
    app.until_list("the third", &[1, 2]);
    app.close_tab();
    app.until_list("the second", &[1]);
    // It may take the name that one of them had.
    app.open_tab();
    app.until_list("another", &[1, 4]);
    app.until_the_shell_answers();

    app.reopen_tab();
    app.until_panes("the last that was closed", &[1, 5, 4]);
    app.until_folder(5, &b);
    app.reopen_tab();
    app.until_panes("the one before", &[1, 5, 6, 4]);
    app.until_folder(6, &c);
    app.until_the_shell_answers();
    app.close_tab();
    app.until_list("closed again", &[1, 4, 5]);
    app.open_again();
    app.until_the_shell_answers();
    app.reopen_tab();
    app.until_panes("and it was written down", &[1, 5, 7, 4]);
    app.until_folder(7, &c);

    // Too fast for it to have ended.
    app.until_the_shell_answers();
    app.close_tab();
    app.reopen_tab();
    app.until_the_shell_answers();
    app.keep_busy();
    app.close_tab();
    app.until_panes("something runs in it", &[1, 5, 4]);
    let back = app.list().into_iter().find(|pane| *pane > 5).unwrap(); // the same as before, or a new one
    app.reopen_tab();
    app.until_panes("the same one", &[1, 5, u64::from(back), 4]);
}

/// As when the disk is full or too many files are open. The first try that failed once made the app forget the tab.
#[test]
fn a_closed_tab_whose_shell_cannot_begin_now_comes_back_later() {
    let mut app = App::open("full");
    let folders = three_tabs(&mut app);
    app.close_tab();
    app.until_list("the third", &[1, 2]);
    app.close_tab();
    app.until_list("the second", &[1]);
    let list = app.list.place(1).file.parent().unwrap().to_owned();
    let allow = |mode| fs::set_permissions(&list, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    app.reopen_tab();
    app.until_the_shell_answers();
    app.until_panes("there's no place for it", &[1]);
    allow(0o700);
    // The tab before it comes back first, or nobody could get to that while something is wrong with this one.
    for (count, folder) in (2..).zip(folders.iter().rev()) {
        app.reopen_tab();
        far::until("there is now", || app.list().len() == count, || format!("{:?}", app.list()));
        app.until_folder(*app.list().last().unwrap(), folder);
    }
}

/// Closes a new tab while something runs in it that ends a little later.
fn close_one_that_ends_later(app: &mut App, pane: u32) {
    app.open_tab();
    app.until_in_list("another", pane);
    app.until_the_shell_answers();
    app.keep_busy_for("5");
    app.close_tab();
    let end = Instant::now() + PATIENCE;
    while !app.list.is_idle_plain(pane) {
        assert!(app.list.has(pane).unwrap() && Instant::now() < end, "something ran there");
        thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn quitting_keeps_the_tabs_with_what_is_behind_them_and_what_runs_and_nothing_else_that_nobody_named() {
    let mut app = App::open("quit");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.open_tab();
    app.until_list("another", &[1, 2]);
    app.until_the_shell_answers();
    app.type_in("new -s garden");
    app.until("with a plain one behind it", &[first, "garden"], 3);
    app.until_the_shell_answers();
    close_one_that_ends_later(&mut app, 4);
    app.quit();
    assert!(!app.folder.join("asked").exists(), "nobody would miss it");
    assert_eq!((app.list(), app.servers()), (vec![1, 2, 3], vec![None; 3]));

    app.open_again();
    app.until("they're back", &[first, "garden"], 3);
    app.until_the_shell_answers();
    app.say("prefix 2 d");
    app.until_panes("the terminal where it was typed", &[1, 2]);
    app.until_the_shell_answers();
    app.say("prefix 37 L");
    app.until_panes("the session again", &[1, 3]);
    app.until_the_shell_answers();
    app.open_tab();
    app.until_list("another", &[1, 2, 3, 5]);
    app.keep_busy();
    app.close_tab();
    app.until("closed", &[first, "garden"], 3);
    app.run(&["new", "-d", "-s", "barn"]);
    app.quit();
    let asked = fs::read_to_string(app.folder.join("asked")).unwrap();
    assert!(asked.contains("Quit Sofya with 3 shells open?"), "the first tab sleeps, and one has no tab: {asked}");
    assert_eq!((app.list(), app.servers()), (vec![1, 2, 3, 5, 6], vec![None; 5]), "something ran there");
}

#[test]
fn whoever_quits_and_leaves_what_runs_leaves_everything() {
    let mut app = App::open("leaves");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    close_one_that_ends_later(&mut app, 2);
    app.open_tab();
    app.until_list("another", &[1, 2, 3]);
    app.until_the_shell_answers();
    app.type_in("new -s garden");
    app.until("with a plain one behind it", &[&first, "garden"], 4);
    app.until_the_shell_answers();
    app.keep_busy();
    let before = (app.list(), app.servers());
    fs::write(app.folder.join("leave"), "").unwrap();
    app.quit();
    assert!(app.folder.join("asked").exists());
    thread::sleep(Duration::from_millis(500));
    assert_eq!((app.list(), app.servers()), before);
    assert_eq!(app.list(), [1, 2, 3, 4]);
    assert!(before.1.iter().all(Option::is_some));
}

/// It goes from its terminal to another, and from there to a session.
#[test]
fn what_a_tab_was_ends_with_the_tab_and_not_before() {
    let mut app = App::open("hops");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.run(&["new", "-d", "-s", "garden"]);
    app.open_tab();
    app.until_list("another", &[1, 2, 3]);
    app.until_the_shell_answers();
    app.keep_busy_for("5");
    app.close_tab();
    app.until("something runs there", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("attach -t %3");
    app.until_panes("the other terminal", &[3]);
    app.until_the_shell_answers();
    app.type_in("attach -t garden");
    app.until_panes("the session", &[2]);
    app.until_the_shell_answers();
    thread::sleep(Duration::from_millis(1500)); // longer than it takes to go
    assert_eq!(app.list(), [1, 2, 3]);
    assert!(app.servers().iter().all(Option::is_some));

    app.open_tab();
    app.until_list("one to stay", &[1, 2, 3, 4]);
    app.until_the_shell_answers();
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.close_tab();
    app.until_list("both of them, and not the session", &[2, 4]);
}

/// Its shell runs whatever its user has it run first, and nobody typed any of that.
#[test]
fn a_tab_that_is_closed_as_it_opens_goes_too() {
    let mut app = App::open("starts");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    fs::write(app.folder.join("home/.profile"), "for each in 1 2 3 4 5; do sleep 0.2; done\n").unwrap();
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.close_tab();
    app.until_list("it's gone", &[1]);

    app.open_tab();
    app.until_list("another", &[1, 3]);
    app.close_tab();
    let start = Instant::now();
    app.reopen_tab();
    app.until_panes("whoever wants it back doesn't wait for that", &[1, 3]);
    assert!(start.elapsed() < Duration::from_millis(700), "{:?}", start.elapsed());
    app.until_the_shell_answers();
    app.press("18 1", "command");
    thread::sleep(Duration::from_millis(3000));
    assert_eq!(app.list(), [1, 3], "it has a tab");
}

#[test]
fn tabs_that_nobody_went_to_since_the_app_opened_go_when_they_are_closed() {
    let mut app = App::open("asleep");
    three_tabs(&mut app);
    app.quit();
    assert_eq!((app.list(), app.servers()), (vec![1, 2, 3], vec![None; 3]));
    app.open_again();
    app.until_the_shell_answers();
    app.close_tab();
    app.until_list("the one in front", &[1, 2]);
    app.close_tab();
    app.until_list("one that sleeps", &[1]);
    app.close_tab();
    app.until_list("the app leaves with the last one, and not before that is gone", &[]);
}

/// On a busy machine, the app hears of both before it has a moment for itself.
#[test]
fn a_tab_that_opens_and_closes_in_one_breath_leaves_nothing() {
    let mut app = App::open("breath");
    app.until_the_shell_answers();
    app.say("down 17 t command then down 13 w command");
    app.open_tab();
    app.until_list("the one after it, and not that one", &[1, 3]);
}

#[test]
fn a_server_that_ended_is_gone_though_the_app_goes_on() {
    let mut app = App::open("gone");
    app.until_the_shell_answers();
    let server = app.servers()[0].unwrap().to_string();
    let is_there = || sofya_kernel::output(Command::new("ps").args(["-p", &server])).unwrap().status.success();
    assert!(is_there());
    app.run(&["sleep-window", "-t", "%1"]);
    far::until("nothing is left of it", || !is_there(), String::new);
    assert!(app.process.try_wait().unwrap().is_none());
}

/// As in tmux.
#[test]
fn whoever_leaves_a_session_is_back_at_the_prompt_of_their_tab() {
    let mut app = App::open("leave");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    app.run(&["new", "-d", "-s", "garden"]);
    let own = app.servers()[0];
    app.say("text here=1");
    app.type_in("a");
    app.until("the last session, or the only one", &["garden"], 2);
    app.until_the_shell_answers();
    app.type_in("new -s barn");
    app.until("and another", &["barn"], 3);
    app.until_the_shell_answers();
    app.say("prefix 2 d");
    app.until("out of both", &[first], 1);
    let answer = app.folder.join("same");
    app.say(&format!("text echo $here > {}", answer.display()));
    let end = Instant::now() + PATIENCE;
    while fs::read_to_string(&answer).unwrap_or_default() != "1\n" {
        assert!(Instant::now() < end, "it's another shell");
        thread::sleep(Duration::from_millis(20));
    }
    app.say("prefix 2 d");
    app.say("prefix 37 L");
    app.until("a terminal is left by no key, and it's where it was", &["barn"], 3);
    assert_eq!((app.list(), app.servers()[0]), (vec![1, 2, 3], own));

    // A tab that never was a terminal becomes one.
    app.run(&["new", "-s", "shed", "-c", "/usr"]);
    app.until("in a tab of its own", &["barn", "shed"], 4);
    app.until_the_shell_answers();
    app.say("prefix 2 d");
    app.until_panes("a new one", &[3, 5]);
    app.until_folder(5, Path::new("/usr"));
    assert_eq!(app.list(), [1, 2, 3, 4, 5], "and nothing ended");
    app.until_the_shell_answers();
    app.say("prefix 37 L");
    app.until("back", &["barn", "shed"], 4);
    app.say("prefix 2 d");
    app.until_panes("the same one now", &[3, 5]);
}

#[test]
fn a_session_may_have_the_name_of_the_folder_where_a_tab_begins() {
    let mut app = App::open("names");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    app.type_in(&format!("new -s {first}"));
    app.until("typed in a tab that has it for commands", &[first], 2);
    app.until_the_shell_answers();
    app.open_tab();
    app.until_list("another", &[1, 2, 3]);
    app.until_the_shell_answers();
    app.press("11 b", "control");
    app.press("21 $", "shift");
    app.say(&format!("text {first}-2"));
    app.until("the hidden name of the first", &[first, &format!("{first}-2")], 3);
    app.close_tab();
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(app.list(), [1, 2, 3]);
}

/// The saved tabs may be older than the real ones, and the server of a tab in the background says that nobody shows it.
#[test]
fn quitting_ends_no_tab_however_new_it_is_or_whoever_took_its_name() {
    let mut app = App::open("fast");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    for round in 0..4 {
        let mut wanted: Vec<_> = app.panes();
        let next = wanted.iter().max().unwrap() + 1;
        for _ in 0..3 {
            app.open_tab();
        }
        app.say("quit");
        app.until_it_left();
        wanted.extend(next..next + 3);
        assert_eq!(app.list().into_iter().map(u64::from).collect::<Vec<_>>(), wanted, "round {round}");
        assert_eq!(app.servers(), vec![None; wanted.len()], "round {round}");
        assert_eq!(app.panes().len(), wanted.len(), "round {round}");
        app.open_again();
        app.until_the_shell_answers();
    }

    let highest = *app.list().iter().max().unwrap();
    for pane in highest + 1..=highest + 2 {
        app.open_tab();
        app.until_list("another", &(1..=pane).collect::<Vec<_>>());
        app.until_the_shell_answers();
    }
    let list = app.list();
    fs::write(app.folder.join("windows.json"), "{}").unwrap();
    app.quit();
    assert_eq!(app.list(), list, "nothing was written down");
}

#[test]
fn a_tab_that_gives_its_name_up_goes_on_whether_it_is_in_front_or_not() {
    let mut app = App::open("taken");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    let second = format!("{first}-2");
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    app.open_tab();
    app.until("another", &[first, &second], 2);
    app.until_the_shell_answers();
    app.run(&["new", "-d", "-s", first]);
    app.run(&["new", "-d", "-s", &second]);
    let servers = app.servers();
    thread::sleep(Duration::from_millis(1500)); // longer than it takes to go
    assert_eq!((app.list(), app.panes()), (vec![1, 2, 3, 4], vec![1, 2]));
    assert_eq!(app.servers(), servers);
    assert!(servers[0].is_some() && servers[1].is_some());
    app.until_the_shell_answers();
    app.quit();
    assert_eq!((app.list(), app.panes()), (vec![1, 2, 3, 4], vec![1, 2]));
    app.open_again();
    app.until_the_shell_answers();
    assert_eq!(app.panes(), [1, 2]);
}

#[test]
fn a_closed_window_of_the_app_comes_back_with_its_tabs_each_in_its_folder() {
    let mut app = App::open("window");
    let [b, c] = three_tabs(&mut app);
    app.press("13 w", "option+command");
    app.until_it_left();
    assert_eq!(app.list(), [0; 0], "nothing ran there");
    app.open_again();
    app.until_list("one to begin with", &[4]);
    app.until_the_shell_answers();
    app.reopen_tab();
    app.until_list("beside it", &[4, 5, 6, 7]);
    app.until_folder(7, &c); // in front, as it was
    let mut panes = app.list.read().unwrap();
    panes.sort_unstable_by_key(|pane| pane.number);
    let folders: Vec<_> = panes.into_iter().skip(1).map(|pane| pane.folder).collect();
    assert_eq!(folders, [Some(app.folder.clone()), Some(b), Some(c)]);
}

/// `docs/permissions.md` says that what is typed at a prompt is never written down, and an ssh is typed there.
#[test]
fn the_host_of_an_ssh_is_said_and_never_written_down() {
    const HOST: &str = "anvil-that-nobody-else-has";
    let mut app = App::open("typed");
    let ssh = made("ssh.c", "ssh", &[]);
    app.open_tab();
    app.until_list("with a row of tabs", &[1, 2]);
    app.until_the_shell_answers();
    app.hear_labels();
    app.say(&format!("text {} me@{HOST}", ssh.display()));
    app.until_it_says(&format!("ssh {HOST}"));
    app.pin_panel();
    app.until_pinned(true);
    let is_in = |folder: &Path| -> Vec<PathBuf> {
        let mut folders = vec![folder.to_owned()];
        let mut found = vec![];
        while let Some(folder) = folders.pop() {
            for file in fs::read_dir(folder).unwrap().flatten() {
                let kind = file.file_type().unwrap();
                if kind.is_dir() {
                    folders.push(file.path());
                } else if file.file_name() != "labels" {
                    let written = fs::read(file.path()).unwrap_or_default();
                    found.extend(written.windows(HOST.len()).any(|part| part == HOST.as_bytes()).then(|| file.path()));
                }
            }
        }
        found
    };
    let written = is_in(&app.folder);
    assert!(written.is_empty(), "while it runs: {written:?}");
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    let written = is_in(&app.folder);
    assert!(written.is_empty(), "once the app is gone: {written:?}");
}

#[test]
fn a_new_window_of_the_app_lists_what_sleeps_if_the_last_one_did() {
    let mut app = App::open("unfolded");
    app.until_the_shell_answers();
    app.run(&["new-session", "-d", "-s", "garden"]);
    app.until_list("one that sleeps", &[1, 2]);
    let unfolded = |app: &App| -> Vec<bool> {
        let saved = fs::read(app.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().cloned().unwrap_or_default();
        windows.iter().map(|window| window["unfolded"].as_bool().unwrap_or_default()).collect()
    };
    app.pin_panel();
    app.until_pinned(true);
    app.press("119 end", "");
    app.enter();
    far::until("it's open", || unfolded(&app) == [true], || format!("{:?}", unfolded(&app)));
    app.press("45 n", "command");
    far::until("in the new one too", || unfolded(&app) == [true, true], || format!("{:?}", unfolded(&app)));
}

#[test]
fn a_window_opens_with_the_title_bar_that_its_user_asked_for_in_the_last_one() {
    let mut app = App::open_with("bar", |folder| fs::write(folder.join("stays"), "").unwrap());
    app.until_the_shell_answers();
    let lines = app.size()[0];
    app.press("17 t", "option+command");
    let end = Instant::now() + PATIENCE;
    let fewer = loop {
        let now = app.size()[0];
        if now < lines {
            break now;
        }
        assert!(Instant::now() < end, "the bar takes no room");
    };
    app.open_again();
    app.until_the_shell_answers();
    app.until_lines("the next time", fewer);
    // Without a window nobody hears that the key is up.
    for (what, ends) in [("one that was closed", "down 13 w command"), ("one whose shell ended", "text exit")] {
        app.say(ends);
        app.say("without-window dock");
        app.until_the_shell_answers();
        app.until_lines(what, fewer);
    }
    app.press("17 t", "option+command");
    app.until_lines("it goes", lines);
    app.open_again();
    app.until_the_shell_answers();
    app.until_lines("and stays so", lines);
}

#[test]
fn the_status_line_shows_or_hides_and_its_user_finds_it_so_the_next_time() {
    let mut app = App::open("status");
    app.until_the_shell_answers();
    let plain = app.size()[0];
    app.press("44 /", "option+command"); // there's none to hide, so nothing changes
    app.type_in("new -s a");
    app.until("a session", &["a"], 2);
    app.until_the_shell_answers();
    app.until_lines("it has the line", plain - 1);
    app.type_in("neww");
    app.until("its second window", &["a"], 3);
    app.until_the_shell_answers();
    let first = "click 20 624"; // the first window in the line, where the terminal has its last line without it
    app.say(first);
    app.until("a click on the line", &["a"], 2);
    app.press("44 /", "option+command");
    app.until_lines("hidden", plain);
    app.run(&["attach", "-t", "%3"]);
    app.until("the other one", &["a"], 3);
    app.until_the_shell_answers();
    app.say(first);
    app.until_lines("in every window of the session", plain);
    app.until("nothing is there to click", &["a"], 3);
    app.open_again();
    app.until_the_shell_answers();
    app.until_lines("the next time", plain);
    app.run_in(Some(3), &["set", "status", "on"]);
    app.until_lines("by the command", plain - 1);
    app.run(&["set", "-g", "status", "off"]);
    app.until_lines("in all of them", plain);
    app.press("45 n", "command");
    far::until(
        "a new one is as the last",
        || app.without_status() == [true, true],
        || format!("{:?}", app.without_status()),
    );
    app.run(&["set", "-t", "a", "status", "on"]);
    far::until("that one alone", || app.without_status() == [false, true], || format!("{:?}", app.without_status()));
    app.say("focus"); // the first one
    app.until_lines("there", plain - 1);
}

#[test]
fn the_status_line_can_be_hidden_while_the_app_has_no_window() {
    for starts in [false, true] {
        let mut app = App::open_with("status-none", |folder| fs::write(folder.join("stays"), "").unwrap());
        app.until_the_shell_answers();
        app.say("down 13 w command"); // without a window nobody hears that the key is up
        far::until("no window", || app.tabs().is_empty(), || format!("{:?}", app.tabs()));
        app.until_list("its shell ends, or the same window would come back", &[]);
        app.run(&["set", "-g", "status", "off"]);
        if starts {
            app.open_again();
        } else {
            app.say("without-window dock");
        }
        app.until_the_shell_answers();
        far::until(
            "the next one has none",
            || app.without_status() == [true],
            || format!("{:?}", app.without_status()),
        );
    }
}

/// The next window may be in an app that starts later, and one that was closed may come back.
#[test]
fn a_window_that_opens_later_has_the_status_line_as_it_was_set_for_all() {
    let mut app = App::open("status-later");
    app.until_the_shell_answers();
    app.run(&["set", "-g", "status", "off"]);
    app.say("text exit"); // so no closed tab tells how the window was
    far::until("the app ends with its last window", || app.process.try_wait().unwrap().is_some(), String::new);
    app.open_again();
    app.until_the_shell_answers();
    far::until("the next one has none", || app.without_status() == [true], || format!("{:?}", app.without_status()));

    app.press("45 n", "command");
    far::until("another one", || app.without_status() == [true, true], || format!("{:?}", app.without_status()));
    app.press("13 w", "command");
    far::until("it's closed", || app.without_status() == [true], || format!("{:?}", app.without_status()));
    app.run(&["set", "-g", "status", "on"]);
    app.press("17 t", "shift+command");
    far::until(
        "it comes back with the line",
        || app.without_status() == [false, false],
        || format!("{:?}", app.without_status()),
    );
}

#[test]
fn the_bar_that_looks_for_something_has_the_keyboard_until_its_user_leaves_it() {
    let mut app = App::open("search");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    let there = app.write_down("first");
    let escape = |app: &mut App| app.press("53 \u{1b}", "");
    app.press("3 f", "command");
    app.say("keys gar");
    app.say("text den"); // from an input method, and then Enter
    app.say("copy pasted");
    app.press("9 v", "command");
    app.press("36 enter", "shift");
    app.press("5 g", "command");
    app.press("124 \u{f703}", "command"); // to the end of the line, in a shell
    escape(&mut app);
    app.until_written(&there, "end\n");

    // A click beside it gives the keyboard back, and one on it takes it again.
    app.press("3 f", "command");
    app.say("keys a");
    app.say("click 100 300");
    app.say("keys b");
    app.say("click 850 20");
    app.say("keys c");
    app.press("3 f", "shift+command");
    app.say("keys d");
    app.until_written(&there, "end\nbdend\n");

    // The bar for a name takes the place and the keyboard of the search.
    app.press("3 f", "command");
    app.say("click 100 300");
    app.say("prefix 43 ,");
    app.say("keys a");
    app.press("3 f", "command");
    app.say("keys b");
    escape(&mut app);
    app.until_written(&there, "end\nbdend\nend\n");
    assert!(app.list.read().unwrap().iter().all(|pane| pane.name.is_empty()), "nobody pressed Enter");
}

#[test]
fn a_name_that_cannot_be_is_corrected_where_it_was_typed() {
    let mut app = App::open("names");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    app.run(&["new", "-d", "-s", "garden"]);
    let there = app.write_down("first");
    let name_session = |app: &mut App| {
        app.press("11 b", "control");
        app.press("21 $", "shift");
    };
    name_session(&mut app);
    for refused in ["garden", "a:b"] {
        app.say(&format!("text {refused}"));
        app.press("51 \u{7f}", "command");
    }
    app.say("copy work");
    app.press("9 v", "command");
    app.enter();
    app.until("the third one can be", &["work"], 1);

    // Escape and a click change nothing.
    for leave in ["down 53 \u{1b}", "click 100 300"] {
        name_session(&mut app);
        app.say("keys other");
        app.say(leave);
        app.say("up 53 \u{1b}");
    }
    app.until_written(&there, "end\n");
    assert_eq!(app.tabs(), ["work"]);
}

#[test]
fn the_mouse_finds_in_the_panel_what_is_out_of_sight_and_its_search() {
    let mut app = App::open("wheel");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    let there = app.write_down("first");
    for number in 10..40 {
        let session = format!("s{number}");
        app.list.add(|_| Ok::<_, std::io::Error>(Pane { session, ..Pane::default() })).unwrap();
    }
    app.pin_panel();
    app.press("53 \u{1b}", "");
    app.say("click 750 30");
    app.say("keys s39");
    app.enter_until(&["s39"]);
    app.until("typed after a click on the search", &["s39"], 31);

    // Beside the terminal, the panes that sleep are behind a line at the bottom.
    app.call_panel();
    app.say("click 690 581");
    app.say("wheel 700 200 -99");
    app.say("click 810 554");
    app.until("the last row, which nobody saw before", &["s38"], 30);
    app.run(&["attach", "-t", "%1"]);
    app.until("back", &["s38", first.as_str()], 1);
    app.until_written(&there, "end\n");
}

#[test]
fn a_session_begins_in_a_folder_of_the_panel() {
    let mut app = App::open("folders");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    let [garden, orchard] = ["garden", "orchard"].map(|name| app.folder.join("projects").join(name));
    for folder in [&garden, &orchard] {
        fs::create_dir_all(folder.join(".git")).unwrap();
    }
    app.run(&["new", "-d", "-s", "garden", "-c", garden.to_str().unwrap()]);
    app.call_panel();
    app.say("keys orchard");
    app.enter_until(&["orchard"]);
    app.until("in this tab", &["orchard"], 3);
    app.until_folder(3, &orchard);
}

/// A name that nothing has may be a typo, so Enter alone begins nothing.
#[test]
fn a_session_begins_with_the_name_that_was_searched_for_and_not_found() {
    let mut app = App::open("wanted");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    let garden = app.folder.join("projects/garden");
    fs::create_dir_all(&garden).unwrap();
    app.run(&["new", "-d", "-s", "garden", "-c", garden.to_str().unwrap()]);
    app.call_panel();
    app.say("keys garden");
    app.enter_until(&["garden"]);
    app.until_folder(2, &garden);
    app.call_panel();
    app.say("keys compost");
    app.enter();
    app.press("36 enter", "command");
    app.until("in this tab", &["compost"], 3);
    app.until_folder(3, &garden);
    let panes = app.list.read().unwrap();
    assert!(panes.iter().all(|pane| pane.number != 3 || pane.automatic.is_none()), "its user named it: {panes:?}");
}

/// If its user searched before, that bar is still open under the one for the name.
#[test]
fn all_of_a_name_is_selected_and_not_the_search_under_it() {
    let mut app = App::open("all");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    let there = app.write_down("first");
    app.press("3 f", "command");
    app.say("keys q");
    app.say("click 100 300");
    let mut wanted = String::new();
    for (select, letter) in [("0 a", "c"), ("click", "d")] {
        app.say("prefix 43 ,");
        app.say("keys ab");
        if select == "click" {
            app.say("click 850 20"); // on the bar, as in a search
        } else {
            app.press(select, "command");
        }
        app.say(&format!("text {letter}"));
        wanted += "end\n";
        app.until_written(&there, &wanted);
        assert_eq!(app.list.read().unwrap()[0].name, letter);
    }
}

/// Otherwise it shows in the terminal, and the input method may take the next key for its letter.
#[test]
fn an_accent_begun_in_the_bar_ends_when_its_user_leaves_it() {
    let mut app = App::open("accent");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[first.as_str()], 1);
    app.open_tab();
    app.until_list("another", &[1, 2]);
    app.until_the_shell_answers();
    let there = app.write_down("second");
    let mut wanted = String::new();
    let search = "down 3 f command";
    let name = "prefix 43 ,";
    let leaves = [
        (search, "down 53 \u{1b}"),
        (name, "down 53 \u{1b}"),
        (search, "click 100 300"),
        (name, "click 100 300"),
        (search, "down 3 f shift+command"),
        (name, "down 18 1 command"), // the other tab
    ];
    for (begin, leave) in leaves {
        app.say(begin);
        app.say("keys a");
        app.say("compose \u{b4}");
        app.until_composing("yes", begin);
        app.say(leave);
        app.until_composing("no", leave);
        app.press("19 2", "command");
        app.say("keys e");
        wanted += "eend\n";
        app.until_written(&there, &wanted);
    }
}

impl App {
    /// Three tabs, with the button down on the first of them since before the second ended and a closed one came
    /// back. The row showed neither until then, as the mouse had just moved, and then both at once: as many tabs as
    /// before, so nothing tells it that they changed. Returns their names, with the one that came back in front.
    fn with_a_tab_held(name: &str) -> (Self, Vec<String>) {
        let mut app = Self::open(name);
        app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
        app.until_the_shell_answers();
        for tabs in [2, 3, 4] {
            app.open_tab();
            far::until("another tab", || app.tabs().len() == tabs, || format!("{:?}", app.tabs()));
            app.until_the_shell_answers();
        }
        app.close_tab();
        far::until("the last is closed", || app.tabs().len() == 3, || format!("{:?}", app.tabs()));
        let before = app.tabs();
        app.say("point 159 15"); // for two seconds from now, the row keeps its places: see `still.rs`
        app.say("grab 160 15");
        far::until("the first, which was pressed", || app.shown() == Some(1), || format!("{:?}", app.shown()));
        app.run(&["kill-window", "-t", "%2"]);
        far::until("the second ended", || app.tabs() == [&*before[0], &before[2]], || format!("{:?}", app.tabs()));
        app.reopen_tab();
        far::until("the closed one is back", || app.shown() == Some(5), || format!("{:?}", app.shown()));
        let tabs = app.tabs();
        assert_eq!(tabs[..2], [&*before[0], &before[2]], "after the two that were there");
        (app, tabs)
    }

    /// Waits for what must not come, and checks that it didn't.
    fn keeps_its_tabs(&self, tabs: &[String], shown: u64) {
        thread::sleep(Duration::from_millis(500));
        assert_eq!((self.tabs(), self.shown()), (tabs.to_vec(), Some(shown)), "each tab stays where it was");
    }
}

/// The row keeps its places while the mouse is on its way to a tab, so the one under it may have ended already. A
/// press there shows nothing else, and the row stays as it was. But a press was the start of a drag, and winit tells
/// the place of the mouse once more with the release: that took the tab in front to where the mouse was.
#[test]
fn a_click_where_a_tab_that_ended_is_still_painted_moves_none() {
    let mut app = App::open("tab-gone");
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    for tabs in [2, 3, 4] {
        app.open_tab();
        far::until("another tab", || app.tabs().len() == tabs, || format!("{:?}", app.tabs()));
        app.until_the_shell_answers();
    }
    let before = app.tabs();
    let left = [before[0].clone(), before[2].clone(), before[3].clone()];
    app.say("point 359 15"); // for two seconds from now, the row keeps its places: see `still.rs`
    app.run(&["kill-window", "-t", "%2"]);
    far::until("the second ended", || app.tabs() == left, || format!("{:?}", app.tabs()));
    app.say("grab 360 15");
    app.say("release 360 15");
    thread::sleep(Duration::from_millis(500)); // for what must not come
    assert_eq!(app.tabs(), left, "each tab stays where it was");
    // On a machine so slow that the row was drawn anew before the click, that is on the tab which is there by now.
    assert!([Some(3), Some(4)].contains(&app.shown()), "{:?}", app.shown());
}

/// The tab in front may also be another one by the time of the release, with the tab that was pressed still there.
#[test]
fn a_click_on_a_tab_moves_none_though_the_tabs_changed_while_the_button_was_down() {
    let (mut app, tabs) = App::with_a_tab_held("tab-held");
    app.say("release 160 15");
    app.keeps_its_tabs(&tabs, 5);
}

/// No hand is still, and the tab under it is not the one in front any more.
#[test]
fn a_hand_that_moves_a_little_on_a_tab_takes_no_other_along() {
    let (mut app, tabs) = App::with_a_tab_held("tab-let-go");
    app.say("drag 161 15");
    app.keeps_its_tabs(&tabs, 5);
    app.say("drag 700 15");
    app.keeps_its_tabs(&tabs, 5);
    app.say("drag 400 15"); // from over the tab in front, which the hand let go of
    app.keeps_its_tabs(&tabs, 5);
    app.say("release 400 15");
    app.keeps_its_tabs(&tabs, 5);
}

/// The hold begins where the tab was pressed, and not where the mouse is by then.
#[test]
fn a_tab_goes_along_its_row_with_the_mouse_even_in_one_far_move() {
    let mut app = App::open("tab-far");
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.open_tab();
    far::until("another tab", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    app.until_the_shell_answers();
    let other = app.tabs()[1].clone();
    app.say("grab 240 15");
    far::until("the first, which was pressed", || app.shown() == Some(1), || format!("{:?}", app.shown()));
    app.say("drag 720 15");
    app.until_tabs("it went there", &[&other, &here]);
    app.say("release 720 15");
    app.keeps_its_tabs(&[other, here], 1);
}
