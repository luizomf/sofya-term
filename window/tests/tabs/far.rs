//! Tabs of other machines. Here each machine is a folder, and a program takes the place of ssh: see machines.c. `just
//! test-far` uses real ones.

use rustix::process::{Signal, kill_process};

use super::{
    late::{Gate, Held, links},
    *,
};

/// The number of a machine is above these bits in the number of a pane.
const SHIFT: u64 = 20;

pub const fn far(slot: u64, pane: u64) -> u64 {
    slot << SHIFT | pane
}

/// Another machine, as somebody there sees it.
pub struct Machine {
    folder: PathBuf,
    pub(super) list: List,
}

impl App {
    /// With machines of these names, and `here`, which is this one.
    pub(super) fn with_machines(name: &str, machines: &[&str]) -> (Self, Vec<Machine>) {
        let mut found = vec![];
        let app = Self::open_with(name, |folder| {
            let bin = folder.join("far/bin");
            fs::create_dir_all(&bin).unwrap();
            symlink(made("machines.c", "ssh", &[]), bin.join("ssh")).unwrap();
            found = machines.iter().map(|name| Machine::new(&folder.join("far").join(name))).collect();
            let here = folder.join("far/here");
            fs::create_dir(&here).unwrap();
            symlink(folder.join("home"), here.join("home")).unwrap();
            symlink(folder, here.join("state")).unwrap();
            install(&folder.join("home"));
        });
        (app, found)
    }

    /// The name that a session of the machine `slot` has in the app.
    pub(super) fn there(slot: u32, session: &str) -> String {
        format!("{session}\u{1f}{slot}")
    }

    pub(super) fn until_tabs(&self, what: &str, wanted: &[&str]) {
        until(what, || self.tabs() == wanted, || format!("{:?}", self.tabs()));
    }

    /// The folder of the shell in front. What is typed while there's no connection is lost, so this types it again. A
    /// slow shell then answers twice, so each question has its own file.
    pub(super) fn place(&mut self) -> PathBuf {
        static ASKED: AtomicU32 = AtomicU32::new(0);
        let place = self.folder.join(format!("place-{}", ASKED.fetch_add(1, Ordering::Relaxed)));
        let end = Instant::now() + PATIENCE;
        loop {
            assert!(Instant::now() < end, "no shell has the keyboard, in {:?}", self.tabs());
            self.say(&format!("text pwd -P > {}", place.display()));
            for _ in 0..50 {
                let said = fs::read_to_string(&place).unwrap_or_default();
                if said.ends_with('\n') {
                    fs::remove_file(place).unwrap();
                    return said.trim_end().into();
                }
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

/// Puts Sofya into this home.
pub fn install(home: &Path) {
    let bin = home.join(".local/bin");
    fs::create_dir_all(&bin).unwrap();
    symlink(SOFYA, bin.join("sofya")).unwrap();
    symlink(PathBuf::from(SOFYA).with_file_name("sofya-server"), bin.join("sofya-server")).unwrap();
}

pub fn until(what: &str, mut done: impl FnMut() -> bool, now: impl Fn() -> String) {
    let end = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < end, "{what}: {}", now());
        thread::sleep(Duration::from_millis(20));
    }
}

impl Machine {
    fn new(folder: &Path) -> Self {
        fs::create_dir_all(folder).unwrap();
        install(&folder.join("home"));
        let state = folder.join("state");
        DirBuilder::new().mode(0o700).create(&state).unwrap();
        Self { folder: folder.into(), list: List::at(&state).unwrap() }
    }

    /// Opens the app of this machine, hidden. It ends when this is dropped.
    pub(super) fn open_app(&self) -> Beside {
        let mut sofya = Command::new(SOFYA);
        let (home, far) = (self.folder.join("home"), self.folder.parent().unwrap().to_owned());
        let path =
            env::join_paths(std::iter::once(far.join("bin")).chain(env::split_paths(&env::var_os("PATH").unwrap())));
        sofya.current_dir(&home).env("SOFYA_STATE_DIR", self.folder.join("state")).env("SHELL", "/bin/sh");
        sofya.env("HOME", &home).env("FAR", far).env("PATH", path.unwrap());
        sofya.env_remove("TMUX").env_remove("SOFYA_PANE").env_remove("SOFYA_LIST").env_remove("SSH_CONNECTION");
        let sofya = sofya_kernel::start(sofya.env("DYLD_INSERT_LIBRARIES", hide()).stdin(Stdio::piped()));
        Beside(sofya.unwrap(), self.folder.join("state"))
    }

    pub(super) fn numbers(&self) -> Vec<u32> {
        let mut panes: Vec<_> = self.list.read().unwrap().iter().map(|pane| pane.number).collect();
        panes.sort_unstable();
        panes
    }

    pub(super) fn until_awake(&self, what: &str, wanted: &[u32]) {
        let awake = || {
            self.numbers().into_iter().filter(|pane| self.list.process(*pane).unwrap().is_some()).collect::<Vec<_>>()
        };
        until(what, || awake() == wanted, || format!("{:?} of {:?}", awake(), self.numbers()));
    }

    pub(super) fn until_numbers(&self, what: &str, wanted: &[u32]) {
        until(what, || self.numbers() == wanted, || format!("{:?}", self.numbers()));
    }

    pub(super) fn home(&self) -> PathBuf {
        self.folder.join("home").canonicalize().unwrap()
    }

    /// The files that were sent there, complete or not.
    pub(super) fn files(&self) -> Vec<PathBuf> {
        let within = |folder: &Path| fs::read_dir(folder).into_iter().flatten().map(|file| file.unwrap().path());
        within(&self.folder.join("state/files").canonicalize().unwrap_or_default())
            .flat_map(|one| within(&one))
            .collect()
    }

    /// Stops the files on their way there, or lets them go on.
    pub(super) fn be_slow(&self, slow: bool) {
        let file = self.folder.join("slow");
        if slow { fs::write(file, "").unwrap() } else { fs::remove_file(file).unwrap() }
    }

    /// Refuses all logins, or allows them again. Open connections end, as they do once a key is removed.
    pub(super) fn deny(&self, denies: bool) {
        let file = self.folder.join("denied");
        if denies { fs::write(file, "").unwrap() } else { fs::remove_file(file).unwrap() }
    }

    /// How many logins it refused.
    pub(super) fn asked(&self) -> usize {
        fs::read(self.folder.join("asked")).map_or(0, |asked| asked.len())
    }

    pub(super) fn cut(&self) {
        fs::write(self.folder.join("cut"), "").unwrap();
    }

    pub(super) fn mend(&self) {
        fs::remove_file(self.folder.join("cut")).unwrap();
    }
}

/// The app of a machine that has no folder of its own here.
pub struct Beside(Child, PathBuf);

impl Beside {
    /// Quits it as its user does, and ends what it asks about.
    pub(super) fn quit(&mut self) {
        writeln!(self.0.stdin.as_mut().unwrap(), "quit").unwrap();
        until("it left", || self.0.try_wait().unwrap().is_some(), String::new);
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let_go_of_clipboards(&self.1);
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        for pane in self.numbers() {
            let _ = self.list.kill(pane);
        }
    }
}

/// Two Macs have the app, and a pane of one has a tab in each. It ends with the last of the two tabs, whichever shows
/// it.
#[test]
#[ignore = "fails 3 times in 20 since a machine stays, and why isn't known"]
fn a_window_with_a_tab_in_two_apps_ends_with_the_last_of_them() {
    let (mut near, _machines) = App::with_machines("two", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    let mut other = near.beside("too");
    let own = sofya_panes::name_after(Some(&other.folder));
    other.until("the other opens", &[&own], 1);
    other.until_the_shell_answers();

    for (pane, closes_there) in [(2, true), (3, false)] {
        near.open_tab();
        near.until_panes("a second tab", &[1, pane.into()]);
        near.until("where somebody is", &near.tabs().iter().map(String::as_str).collect::<Vec<_>>(), pane);
        near.until_the_shell_answers();
        let server = near.list.process(pane).unwrap();
        other.type_in("--host box");
        other.until_panes("it's the last where somebody was", &[1, far(1, pane.into())]);
        assert_eq!(other.place(), near.folder);
        // Neither shows it, and one of them has only just opened again.
        near.press("18 1", "command");
        near.until_the_shell_answers();
        near.open_again();
        near.until_the_shell_answers();
        other.press("18 1", "command");
        other.until_the_shell_answers();
        let closes = if closes_there { &mut other } else { &mut near };
        closes.press("19 2", "command");
        closes.place();
        closes.close_tab();
        closes.until_panes("one of them closed it", &[1]);
        thread::sleep(Duration::from_millis(1500));
        assert_eq!(near.list.process(pane).unwrap(), server, "it has a tab in the other: {closes_there}");
        let last = if closes_there { &mut near } else { &mut other };
        last.press("19 2", "command");
        last.place();
        last.close_tab();
        near.until_list("and so did the other", &[1]);
    }
}

/// The machine waits for the first prompt of a shell before it ends it.
#[test]
fn a_far_tab_that_comes_back_at_once_has_the_same_shell() {
    let (mut app, machines) = App::with_machines("undo", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    app.keep_busy_for("2");
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    let server = there.list.process(1).unwrap();
    app.reopen_tab();
    app.until_tabs("back", &[&here, &home]);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(4));
    assert_eq!((there.numbers(), there.list.process(1).unwrap()), (vec![1], server), "out of sight, and with a tab");
}

#[test]
fn a_machine_hears_of_a_tab_that_closed_while_there_was_no_way_to_it() {
    let (mut app, machines) = App::with_machines("late", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    assert_eq!(app.place(), there.home());
    app.open_tab();
    app.until_tabs("two", &[&here, &home, &App::there(1, "home-2")]);
    let has = |pane| there.list.has_tab(pane).unwrap();
    until("it knows of both", || has(1) && has(2), String::new);
    there.cut();
    thread::sleep(Duration::from_millis(300));
    app.close_tab();
    app.until_tabs("one", &[&here, &home]);
    there.mend();
    until("it's one there too", || has(1) && !has(2), String::new);
}

#[test]
fn a_far_window_put_to_sleep_stays_though_its_tab_went_on_and_closed() {
    let (mut app, machines) = App::with_machines("nap", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    app.type_in("new -s garden");
    app.until_tabs("a session in it", &[&here, &App::there(1, "garden")]);
    assert_eq!(app.place(), there.home());
    app.type_in("sleep-window -t %1");
    there.until_awake("it sleeps", &[2]);
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(there.numbers(), [1, 2], "its user may want it later");
}

#[test]
fn what_is_typed_before_another_machine_answers_is_for_the_new_window() {
    let (mut app, machines) = App::with_machines("fast", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    assert_eq!(app.place(), there.home());
    let first = app.write_down("first");
    app.open_tab();
    app.say("text echo $SOFYA_PANE > tab");
    let said = |name: &str| fs::read_to_string(there.home().join(name)).unwrap_or_default();
    until("in the new tab", || said("tab") == "%2\n", || fs::read_to_string(&first).unwrap());
    app.say("prefix 8 c");
    app.say("text echo $SOFYA_PANE > one");
    app.say("prefix 8 c");
    app.say("text echo $SOFYA_PANE > two");
    until("in each new window", || said("one") == "%3\n" && said("two") == "%4\n", || said("one") + &said("two"));
    assert_eq!(fs::read_to_string(first).unwrap(), "", "and not in the one before");
}

/// The order to the machine is lost with the connection, and so is its answer.
#[test]
fn an_app_leaves_with_its_last_window_though_a_machine_never_answered() {
    let (mut app, machines) = App::with_machines("lost", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    let relay = below(app.process.id()).into_iter().find(|process| {
        let words = sofya_kernel::arguments(*process).unwrap_or_default();
        words.first().is_some_and(|word| word.to_string_lossy().ends_with("sofya"))
            && words.contains(&"--orders".into())
    });
    let relay = relay.unwrap().to_string();
    let signal =
        |name: &str| assert!(sofya_kernel::output(Command::new("kill").args([name, &relay])).unwrap().status.success());
    signal("-STOP");
    app.open_tab();
    app.close_tab();
    app.until_tabs("one closed", &[&here]);
    app.close_tab();
    thread::sleep(Duration::from_millis(500));
    assert!(app.process.try_wait().unwrap().is_none(), "a window may be about to come");
    there.cut();
    thread::sleep(Duration::from_millis(500));
    signal("-KILL"); // here it also holds the errors of its ssh, which would wait for it
    app.until_it_left();
}

/// All processes that this one started, and those that they started.
pub fn below(process: u32) -> Vec<u32> {
    let found = sofya_kernel::output(Command::new("pgrep").arg("-P").arg(process.to_string())).unwrap().stdout;
    let children = String::from_utf8(found).unwrap().lines().map(|line| line.parse().unwrap()).collect::<Vec<u32>>();
    children.into_iter().flat_map(|child| std::iter::once(child).chain(below(child))).collect()
}

/// Nothing else changes there, since that would also save it.
#[test]
fn another_name_of_a_machine_is_written_down_at_once() {
    let (mut app, _machines) = App::with_machines("names", &["box"]);
    symlink("box", app.folder.join("far/cave")).unwrap();
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    thread::sleep(Duration::from_secs(2)); // until that machine has no more to say
    app.run(&["--host", "cave"]);
    let known = || fs::read_to_string(app.folder.join("machines.json")).unwrap_or_default();
    until("it's known by both", || known().contains(r#""ways":[[["cave"]]]"#), known);
}

/// The first pane of each machine has the same number and the same session name, and what is done to one doesn't reach
/// the other.
#[test]
fn a_tab_of_another_machine_has_its_windows_and_stays_its_own() {
    let (mut app, machines) = App::with_machines("far", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in(&format!("rename-session -t {here} home"));
    app.until_tabs("the name that the other one will have", &["home"]);
    let mine = app.list.process(1).unwrap();

    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("it opens a tab there", &["home", &home]);
    there.until_awake("a new session, as it had none", &[1]);
    assert_eq!(app.place(), there.home());

    app.say("text mkdir -p deep && cd deep");
    assert_eq!(app.place(), there.home().join("deep"));
    app.say("prefix 8 c");
    there.until_awake("a new window is there", &[1, 2]);
    app.until_panes("which the tab goes to", &[1, far(1, 2)]);
    assert_eq!(app.place(), there.home().join("deep"), "in the same folder");
    app.open_tab();
    there.until_awake("and so is a new tab", &[1, 2, 3]);
    let deep = App::there(1, "deep");
    app.until_tabs("of a session of its own", &["home", &home, &deep]);
    assert_eq!(app.place(), there.home().join("deep"));

    app.close_tab();
    there.until_numbers("it goes as one of here would", &[1, 2]);
    app.until_tabs("the tab before", &["home", &home]);

    app.open_again();
    app.until_tabs("the tab is still of that machine", &["home", &home]);
    assert_eq!(app.place(), there.home().join("deep"));
    assert_eq!(app.panes(), [1, far(1, 2)]);
    assert_eq!(app.list.process(1).unwrap(), mine, "nothing happened to the one of here");
    app.quit();
    assert_eq!((there.numbers(), app.list()), (vec![1, 2], vec![1]));
    assert!(there.list.process(2).unwrap().is_some(), "what runs there goes on");
}

#[test]
fn a_window_there_is_named_put_to_sleep_ended_and_found_again_from_here() {
    let (mut app, machines) = App::with_machines("ends", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());

    app.say("prefix 43 ,");
    app.say("text was");
    let names = || there.list.read().unwrap().into_iter().map(|pane| pane.name).collect::<Vec<_>>();
    until("a name for the window", || names() == ["was"], || format!("{:?}", names()));
    app.press("11 b", "control");
    app.press("21 $", "shift");
    app.say("text bed");
    app.until_tabs("and one for the session", &[&here, &App::there(1, "bed")]);
    until("there too", || there.list.read().unwrap()[0].session == "bed", String::new);

    app.say("prefix 8 c");
    there.until_awake("another", &[1, 2]);
    app.until_panes("which shows", &[1, far(1, 2)]);
    assert_eq!(app.place(), there.home());
    app.say("prefix 7 x");
    there.until_awake("it sleeps", &[1]);
    assert_eq!(there.numbers(), [1, 2]);
    app.until_panes("and the one that is awake shows", &[1, far(1, 1)]);

    app.say("text exit");
    there.until_numbers("a shell that ends takes its window with it", &[2]);
    app.until_panes("and its tab has the one that sleeps", &[1, far(1, 2)]);
    until("while its user is where they were before", || app.shown() == Some(1), || format!("{:?}", app.shown()));
    app.press("19 2", "command");
    there.until_awake("to go there wakes it", &[2]);
    assert_eq!(app.place(), there.home());
    app.say("text exit");
    there.until_numbers("the last", &[]);
    app.until_tabs("and its tab goes", &[&here]);
}

#[test]
fn the_session_before_may_be_in_the_tab_of_another_machine_by_the_same_name() {
    let (mut app, machines) = App::with_machines("before", &["box"]);
    let there = &machines[0];
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in(&format!("rename-session -t {first} home"));
    app.until_tabs("the name that the other one will have", &["home"]);
    let here = app.place();
    app.type_in("--host box");
    let tabs = ["home", &App::there(1, "home")];
    app.until_tabs("a tab there", &tabs);
    assert_eq!(app.place(), there.home());

    app.say("prefix 37 L");
    until("back here", || app.shown() == Some(1), || format!("{:?}", app.shown()));
    assert_eq!(app.place(), here);
    app.say("prefix 37 L");
    until("and there again", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.shown()));
    assert_eq!(app.place(), there.home());
    app.until_tabs("each in its own tab", &tabs);

    app.say("prefix 7 x");
    there.until_awake("it sleeps", &[]);
    until("where one was before it", || app.shown() == Some(1), || format!("{:?}", app.shown()));
    assert_eq!(app.place(), here);
    app.until_tabs("and its tab stays", &tabs);
    app.hear_labels();
    for (key, words) in [("L", "no other session that you were in is awake"), ("l", "no other window that you were in")]
    {
        app.say(&format!("prefix 37 {key}"));
        app.until_it_says(words);
    }
    assert_eq!((app.place(), app.shown()), (here, Some(1)));
    there.until_awake("to go back wakes nothing", &[]);
}

#[test]
fn a_closed_tab_of_another_machine_comes_back_in_its_folder() {
    let (mut app, machines) = App::with_machines("back", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    app.say("text mkdir -p deep && cd deep");
    let deep = there.home().join("deep");
    let known = || there.list.read().unwrap()[0].folder.clone();
    until("its folder is known", || known().as_ref() == Some(&deep), || format!("{:?}", known()));
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    there.until_numbers("and ended", &[]);
    app.reopen_tab();
    app.until_tabs("another", &[&here, &App::there(1, "deep")]);
    assert_eq!(app.place(), there.home().join("deep"));

    app.keep_busy();
    let busy = there.numbers();
    app.close_tab();
    app.until_tabs("closed with something in it", &[&here]);
    app.reopen_tab();
    app.until_tabs("the same", &[&here, &App::there(1, "deep")]);
    assert_eq!(there.numbers(), busy);
}

#[test]
fn whoever_goes_to_the_machine_where_they_are_goes_nowhere_and_no_way_is_an_error() {
    let (mut app, _machines) = App::with_machines("self", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("new -s garden");
    app.until("another session", &["garden"], 2);
    app.until_the_shell_answers();
    let said = app.folder.join("said");
    app.say(&format!("text {SOFYA} --host nowhere 2> {0}; echo $? >> {0}", said.display()));
    let read = || fs::read_to_string(&said).unwrap_or_default();
    until("no way there", || read().ends_with("1\n"), read);
    assert_eq!(read(), "sofya: Could not resolve hostname nowhere\n1\n");
    app.open_tab();
    app.until_panes("a tab in front of it", &[2, 3]);
    let tabs = app.tabs();
    app.until("where somebody is", &[&tabs[0], &tabs[1]], 3); // this is saved a moment later
    app.until_the_shell_answers();
    let said = app.folder.join("same");
    app.say(&format!("text {SOFYA} --host here && : > {}", said.display()));
    until("it's this machine", || said.exists(), String::new);
    app.until_the_shell_answers();
    assert_eq!((app.tabs(), app.panes()), (tabs, vec![2, 3]), "whoever is here stays where they are");

    app.type_in("--host box");
    app.until_tabs("another machine", &[&app.tabs()[0].clone(), &app.tabs()[1].clone(), &App::there(1, "home")]);
    app.run(&["--host", "here"]);
    app.until("back in the last tab of this one", &["garden", &app.tabs()[1].clone(), &App::there(1, "home")], 3);
}

#[test]
fn a_tab_whose_link_is_cut_comes_back_by_itself_with_what_ran_there() {
    let (mut app, machines) = App::with_machines("cut", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let tabs = [here.as_str(), &App::there(1, "home")];
    app.until_tabs("a tab there", &tabs);
    app.say("text cat > typed");
    let typed = there.home().join("typed");
    until("a program there", || typed.exists(), String::new);
    let server = there.list.process(1).unwrap();

    for round in ["one", "two"] {
        there.cut();
        thread::sleep(Duration::from_millis(300));
        app.say("text lost");
        thread::sleep(Duration::from_millis(1200));
        assert_eq!(app.tabs(), tabs, "it waits");
        there.mend();
        let end = Instant::now() + PATIENCE;
        while !fs::read_to_string(&typed).unwrap().contains(round) {
            assert!(Instant::now() < end, "it never came back");
            app.say(&format!("text {round}"));
            thread::sleep(Duration::from_millis(100));
        }
    }
    let typed = fs::read_to_string(typed).unwrap();
    assert!(typed.starts_with("one\n") && !typed.contains("lost"), "{typed:?}");
    assert_eq!(there.list.process(1).unwrap(), server, "nothing ended there");

    // A pane that ends there meanwhile takes its tab with it.
    there.cut();
    thread::sleep(Duration::from_millis(100));
    there.list.kill(1).unwrap();
    assert_eq!(app.tabs(), tabs);
    there.mend();
    app.until_tabs("it's gone", &[&here]);
}

#[test]
fn the_panel_finds_the_windows_of_a_machine_by_its_name_and_with_no_way_there_too() {
    let (mut app, machines) = App::with_machines("find", &["box", "cave"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    let [near, home, cave] = [here, App::there(1, "home"), App::there(2, "home")];
    for (index, tabs) in [vec![&*near, &home], vec![&*near, &cave, &home]].iter().enumerate() {
        app.press("18 1", "command");
        app.until_the_shell_answers();
        app.type_in(&format!("--host {}", ["box", "cave"][index]));
        app.until_tabs("a tab there", tabs);
        assert_eq!(app.place(), machines[index].home());
        // Another session, with the same name on both machines.
        app.type_in("new -d -s garden");
        until("it's there", || machines[index].numbers() == [1, 2], || format!("{:?}", machines[index].numbers()));
    }
    app.press("18 1", "command");
    app.until_the_shell_answers();
    let [one, two] = [1, 2].map(|slot| App::there(slot, "garden"));
    app.call_panel();
    app.say("text garden box");
    app.until_tabs("it goes to the tab of its machine", &[&near, &cave, &one]);
    assert_eq!(app.place(), machines[0].home());

    app.call_panel();
    app.say("keys compost");
    app.press("36 enter", "command");
    let compost = App::there(1, "compost");
    app.until_tabs("a session begins on the machine of the window that shows", &[&near, &cave, &compost]);
    app.call_panel();
    app.say("text garden box");
    app.until_tabs("and back", &[&near, &cave, &one]);

    // It can't know what it hadn't heard yet when the connection was lost.
    let known = app.folder.join("machines.json");
    let read = || fs::read_to_string(&known).unwrap_or_default();
    until("it heard of both", || read().matches(r#""session":"garden""#).count() == 2, read);
    machines[1].cut();
    app.call_panel();
    app.say("text garden cave");
    until(
        "it knows what was there",
        || app.tabs() == [&*near, &two, &one],
        || format!("{:?} {}", app.tabs(), fs::read_to_string(&known).unwrap_or_default()),
    );
    machines[1].mend();
    assert_eq!(app.place(), machines[1].home(), "and it's there once there's a way");
}

/// The machine closes no connection, as a Mac that sleeps, and a tab that nobody looked at since the app opened has
/// nothing to show.
#[test]
fn a_tab_that_was_never_seen_says_that_its_machine_does_not_answer() {
    let (mut app, machines) = App::with_machines("hangs", &["box"]);
    app.until_panes("it opens", &[1]);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_panes("a tab there", &[1, far(1, 1)]);
    app.place();
    fs::write(app.folder.join("leave"), "").unwrap();
    app.press("18 1", "command");
    app.place();
    app.quit();
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    until("the machine is there", || !below(app.process.id()).is_empty(), String::new);
    thread::sleep(Duration::from_secs(2));

    let held = Held::new(&app);
    let gate = Gate::new(&app, &machines[0], "");
    app.hear_labels();
    app.press("19 2", "command");
    app.until_it_says("waiting for box");
    held.end(); // as an ssh does by itself after a while
    app.until_it_says("reconnecting to box");
    gate.open();
    assert_eq!(app.place(), machines[0].home(), "it's back by itself");

    // A tab that was seen, and whose machine answers, shows what is new when somebody comes back.
    app.press("18 1", "command");
    app.place();
    app.hear_labels();
    app.press("19 2", "command");
    thread::sleep(Duration::from_secs(3));
    let said = fs::read_to_string(app.folder.join("labels")).unwrap();
    assert!(!said.contains("waiting for"), "{said}");
}

/// Only its own connection ends, as when somebody kills that ssh. The machine is asked whether it's there, and says so.
#[test]
fn a_tab_whose_link_was_cut_is_back_once_its_machine_has_answered() {
    let (mut app, machines) = App::with_machines("own-link", &["box"]);
    app.until_panes("it opens", &[1]);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_panes("a tab there", &[1, far(1, 1)]);
    app.place();
    let (orders, tabs) = (links(&app, true), links(&app, false));
    assert!(!orders.is_empty() && !tabs.is_empty(), "{orders:?} {tabs:?}");
    for link in &tabs {
        kill_process(*link, Signal::KILL).unwrap();
    }
    until("it has another", || links(&app, false).iter().any(|link| !tabs.contains(link)), String::new);
    assert_eq!(app.place(), machines[0].home());
    assert_eq!(links(&app, true), orders, "the machine was there all the time");
}

/// It may never come back, and then nothing of it is left to see, in a panel that is always open too.
#[test]
#[ignore = "it expects the old rule, and changes with this one"]
fn a_machine_that_is_off_is_out_of_sight_once_its_last_tab_is_closed() {
    let (mut app, machines) = App::with_machines("off", &["cave"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.pin_panel();
    app.until_pinned(true);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.type_in("--host cave");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    let known = |app: &App| fs::read_to_string(app.folder.join("machines.json")).unwrap_or_default();
    until("its window is written down", || known(&app).contains("home"), || known(&app));
    let heard = |app: &App| fs::read_to_string(app.folder.join("labels")).unwrap_or_default();
    app.hear_labels();
    app.open_again();
    until("it has a heading in the panel", || heard(&app).lines().any(|line| line == "cave"), || heard(&app));
    app.place();

    app.hear_labels();
    machines[0].deny(true);
    app.until_it_says("reconnecting to cave");
    until("it looks again", || machines[0].asked() > 0, String::new);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.call_panel();
    app.say("keys cave");
    app.press("13 w", "shift+command");
    app.until_it_says("there's no way to cave now: end it from its tab later");
    app.press("53 \u{1b}", "");
    app.press("53 \u{1b}", "");
    app.press("19 2", "command");
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    app.until_the_shell_answers();
    app.hear_labels();
    app.call_panel();
    app.say("keys cave");
    app.until_it_says("Nothing is called");
    app.press("53 \u{1b}", "");
    app.press("53 \u{1b}", "");
    app.quit();
    let asked = machines[0].asked();
    app.hear_labels();
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    app.open_tab();
    app.until_the_shell_answers();
    app.until_pinned(true);
    assert!(known(&app).contains("home"), "a tab may come back");
    assert!(!heard(&app).contains("cave"), "{}", heard(&app));
    assert_eq!((machines[0].asked(), links(&app, true).len()), (asked, 0), "nobody goes there again");
}

/// The window that stays has a name, so nobody left it behind with the tab.
#[test]
fn a_machine_with_a_window_of_its_user_stays_once_its_last_tab_is_closed() {
    let (mut app, machines) = App::with_machines("stays", &["cave"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.pin_panel();
    app.until_pinned(true);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.type_in("--host cave");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    app.type_in("new -d -s garden");
    machines[0].until_numbers("another one there", &[1, 2]);
    let known = |app: &App| fs::read_to_string(app.folder.join("machines.json")).unwrap_or_default();
    until("it's written down", || known(&app).contains("garden"), || known(&app));
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    machines[0].until_numbers("only the idle shell ended", &[2]);

    machines[0].cut();
    app.hear_labels();
    app.open_again();
    app.until_the_shell_answers();
    app.until_it_says("1 window asleep, in 1 session");
    machines[0].mend();
    app.call_panel();
    app.say("text garden");
    app.until_tabs("there again", &[&App::there(1, "garden")]);
    assert_eq!(app.place(), machines[0].home());
}
