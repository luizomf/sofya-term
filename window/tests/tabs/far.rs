//! Tabs of other machines. Here a machine is a folder, and a program stands for ssh: see machines.c. `just test-far` has
//! real ones.

use std::os::unix::fs::symlink;

use super::*;

/// The windows of a machine come after this in the list of the app.
const SHIFT: u64 = 20;

pub const fn far(slot: u64, pane: u64) -> u64 {
    slot << SHIFT | pane
}

/// Another machine, as the one who is there sees it.
pub struct Machine {
    folder: PathBuf,
    pub(super) list: List,
}

impl App {
    /// With machines of these names, and one that is this one: `here`.
    pub(super) fn with_machines(name: &str, machines: &[&str]) -> (Self, Vec<Machine>) {
        let mut found = vec![];
        let app = Self::open_with(name, |folder| {
            let bin = folder.join("far/bin");
            fs::create_dir_all(&bin).unwrap();
            let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/machines.c");
            assert!(Command::new("clang").arg("-o").arg(bin.join("ssh")).arg(source).status().unwrap().success());
            found = machines.iter().map(|name| Machine::new(&folder.join("far").join(name))).collect();
            let here = folder.join("far/here");
            fs::create_dir(&here).unwrap();
            symlink(folder.join("home"), here.join("home")).unwrap();
            symlink(folder, here.join("state")).unwrap();
            install(&folder.join("home"));
        });
        (app, found)
    }

    /// Of the machine `slot`, by its session there.
    pub(super) fn there(slot: u32, session: &str) -> String {
        format!("{session}\u{1f}{slot}")
    }

    pub(super) fn until_tabs(&self, what: &str, wanted: &[&str]) {
        until(what, || self.tabs() == wanted, || format!("{:?}", self.tabs()));
    }

    /// Where the shell that has the keyboard is. What's typed while there's no way to it is lost, so it's typed again.
    pub(super) fn place(&mut self) -> PathBuf {
        let place = self.folder.join("place");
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

/// Sofya, for whoever has this home.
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

    pub(super) fn numbers(&self) -> Vec<u32> {
        let mut panes: Vec<_> = self.list.read().unwrap().iter().map(|pane| pane.number).collect();
        panes.sort_unstable();
        panes
    }

    pub(super) fn until_awake(&self, what: &str, wanted: &[u32]) {
        let awake = || self.numbers().into_iter().filter(|pane| self.list.process(*pane).is_some()).collect::<Vec<_>>();
        until(what, || awake() == wanted, || format!("{:?} of {:?}", awake(), self.numbers()));
    }

    pub(super) fn until_numbers(&self, what: &str, wanted: &[u32]) {
        until(what, || self.numbers() == wanted, || format!("{:?}", self.numbers()));
    }

    pub(super) fn home(&self) -> PathBuf {
        self.folder.join("home").canonicalize().unwrap()
    }

    pub(super) fn cut(&self) {
        fs::write(self.folder.join("cut"), "").unwrap();
    }

    pub(super) fn mend(&self) {
        fs::remove_file(self.folder.join("cut")).unwrap();
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        for pane in self.numbers() {
            let _ = self.list.kill(pane);
        }
    }
}

/// The first window of each has the same number and the same name of session, and nothing done to one reaches the other.
#[test]
fn a_tab_of_another_machine_has_its_windows_and_stays_its_own() {
    let (mut app, machines) = App::with_machines("far", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in(&format!("rename-session -t {here} home"));
    app.until_tabs("the name that the other one will have", &["home"]);
    let mine = app.list.process(1);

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
    assert_eq!(app.list.process(1), mine, "nothing happened to the one of here");
    app.quit();
    assert_eq!((there.numbers(), app.list()), (vec![1, 2], vec![1]));
    assert!(there.list.process(2).is_some(), "what runs there goes on");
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
    app.until_panes("and the one that sleeps shows", &[1, far(1, 2)]);
    app.enter();
    there.until_awake("until somebody wakes it", &[2]);
    assert_eq!(app.place(), there.home());
    app.say("text exit");
    there.until_numbers("the last", &[]);
    app.until_tabs("and its tab goes", &[&here]);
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
    let server = there.list.process(1);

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
    assert_eq!(there.list.process(1), server, "nothing ended there");

    // What ends there meanwhile takes its tab with it.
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
    // Each goes beside the tab in front.
    for (index, tabs) in [vec![&*near, &home], vec![&*near, &cave, &home]].iter().enumerate() {
        app.press("18 1", "command");
        app.until_the_shell_answers();
        app.type_in(&format!("--host {}", ["box", "cave"][index]));
        app.until_tabs("a tab there", tabs);
        assert_eq!(app.place(), machines[index].home());
        // Another, with the same name in both.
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

    machines[1].cut();
    app.call_panel();
    app.say("text garden cave");
    let known = app.folder.join("state/machines.json");
    let known = if known.exists() { known } else { app.folder.join("machines.json") };
    until(
        "it knows what was there",
        || app.tabs() == [&*near, &two, &one],
        || format!("{:?} {}", app.tabs(), fs::read_to_string(&known).unwrap_or_default()),
    );
    machines[1].mend();
    assert_eq!(app.place(), machines[1].home(), "and it's there once there's a way");
}
