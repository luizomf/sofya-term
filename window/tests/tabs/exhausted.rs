//! What the app does when it can open no more files, or only a few. A pane that it can't look at hasn't ended.

use rustix::process::{Resource, getrlimit};

use super::{far::until, *};

impl App {
    /// Opens the app again, with its errors in a file.
    fn open_with_its_words(&mut self) -> PathBuf {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
        let said = self.folder.join("said");
        let mut program = Self::program(&self.folder);
        self.process = sofya_kernel::start(program.stderr(fs::File::create(&said).unwrap())).unwrap();
        said
    }

    /// Waits until the app is open. Its saved tabs don't tell, since they're also there from the time before.
    fn until_it_is_there(&mut self) {
        self.press("18 1", "command");
        self.until_the_shell_answers();
    }

    /// Leaves the app only this many free files during `meanwhile`.
    fn with_room_for(&mut self, files: u32, meanwhile: impl FnOnce(&mut Self)) {
        self.say(&format!("hoard {files}"));
        meanwhile(self);
        self.say("hoard none");
    }
}

/// Four shells that only wait, each in a tab, one pane in another tab where something runs, and one pane without a tab.
fn open(name: &str) -> (App, PathBuf) {
    let mut app = App::open(name);
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    for pane in 2..=5 {
        app.until_the_shell_answers();
        app.open_tab();
        until(
            "another tab",
            || app.panes().contains(&pane) && app.shown() == Some(pane),
            || format!("{:?}", app.panes()),
        );
    }
    app.until_the_shell_answers();
    app.keep_busy();
    app.run_in(Some(1), &["new", "-d", "-s", "garden"]);
    app.until_list("one with no tab", &[1, 2, 3, 4, 5, 6]);
    app.run(&["type", "-t", "%6", "--enter", "--no-wait", "sleep 1000"]); // which wakes it
    let are_awake = |app: &App| app.servers().iter().all(Option::is_some);
    until("all awake", || are_awake(&app), || format!("{:?}", app.servers()));
    let said = app.open_with_its_words();
    app.until_it_is_there();
    (app, said)
}

#[test]
fn no_tab_closes_and_no_shell_ends_because_the_app_has_no_files_left() {
    let (mut app, said) = open("spent");
    let servers = app.servers();
    thread::sleep(Duration::from_secs(3)); // the shells no longer count as new, and could go with their tabs
    for files in (0..=12).chain([0]) {
        app.with_room_for(files, |app| {
            // It has to look at all of them, and then to connect to each.
            app.list.edit(1, |pane| pane.name = format!("with {files}")).unwrap();
            thread::sleep(Duration::from_millis(150));
            app.pin_panel();
            thread::sleep(Duration::from_millis(150));
        });
        let has_left = app.process.try_wait().unwrap();
        let words = fs::read_to_string(&said).unwrap();
        assert!(has_left.is_none(), "with room for {files} it left: {words}");
        assert_eq!(app.panes(), [1, 2, 3, 4, 5], "with room for {files}: {words}");
    }
    thread::sleep(Duration::from_secs(2)); // a shell whose tab closed takes a moment to end
    assert_eq!((app.panes(), app.servers()), (vec![1, 2, 3, 4, 5], servers));
    let words = fs::read_to_string(&said).unwrap();
    assert!(!words.contains("kill") && !words.contains("asleep"), "{words}");
    assert!(words.contains("sofya can't open more now"), "{words}");
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.open_tab();
    app.until_in_list("and it goes on as before", 7);
}

/// The first thing that fails may be only that the app can't save which tab is in front.
#[test]
fn whoever_only_goes_to_another_tab_is_told_too() {
    let (mut app, said) = open("told");
    app.with_room_for(0, |app| {
        app.press("19 2", "command");
        let words = || fs::read_to_string(&said).unwrap();
        until("a word", || words().contains("sofya can't open more now"), words);
    });
    until("it's written down", || app.shown() == Some(2), || format!("{:?}", app.shown()));
}

#[test]
fn a_tab_that_there_are_no_files_for_ends_no_other() {
    let (mut app, said) = open("no-tab");
    let servers = app.servers();
    thread::sleep(Duration::from_secs(3)); // the shells no longer count as new
    for files in 0..=8 {
        app.with_room_for(files, |app| {
            app.open_tab();
            thread::sleep(Duration::from_millis(300));
        });
        let words = fs::read_to_string(&said).unwrap();
        assert!(app.process.try_wait().unwrap().is_none(), "with room for {files} it left: {words}");
        let panes = app.panes();
        assert!((1..=5).all(|pane| panes.contains(&pane)), "with room for {files}: {panes:?}, {words}");
    }
    thread::sleep(Duration::from_secs(2));
    assert!(app.servers().starts_with(&servers), "{:?}, and before {servers:?}", app.servers());
    let words = fs::read_to_string(&said).unwrap();
    assert!(!words.contains("kill"), "{words}");
}

#[test]
fn whoever_quits_with_no_files_left_is_asked_and_what_runs_goes_on() {
    let (mut app, _) = open("spent-quit");
    let servers = app.servers();
    fs::write(app.folder.join("leave"), "").unwrap(); // or the answer is to end them
    for files in 0..=6 {
        app.say(&format!("hoard {files}"));
        app.quit();
        let asked = fs::read_to_string(app.folder.join("asked")).unwrap();
        assert!(asked.starts_with("Quit Sofya with 6 shells open?"), "{asked}");
        fs::remove_file(app.folder.join("asked")).unwrap();
        assert_eq!(app.servers(), servers, "with room for {files}");
        app.open_again();
        app.until_it_is_there();
        assert_eq!(app.panes(), [1, 2, 3, 4, 5], "with room for {files}");
    }
}

#[test]
fn a_tab_of_another_machine_stays_too() {
    let (mut app, machines) = App::with_machines("spent-far", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let tabs = [here.as_str(), &App::there(1, "home")];
    app.until_tabs("a tab there", &tabs);
    assert_eq!(app.place(), there.home());
    let server = there.list.process(1).unwrap();
    for files in (0..=8).chain([0]) {
        app.with_room_for(files, |app| {
            there.list.edit(1, |pane| pane.name = format!("with {files}")).unwrap();
            app.list.edit(1, |pane| pane.name = format!("with {files}")).unwrap();
            thread::sleep(Duration::from_millis(150));
            app.press("18 1", "command");
            app.press("19 2", "command");
            app.pin_panel();
            thread::sleep(Duration::from_millis(150));
        });
        assert_eq!(app.tabs(), tabs, "with room for {files}");
    }
    // The connection is lost, and for a while there are no files for another.
    there.cut();
    app.with_room_for(0, |_| {
        there.mend();
        thread::sleep(Duration::from_secs(3));
    });
    app.press("19 2", "command");
    assert_eq!(app.place(), there.home());
    assert_eq!((app.tabs(), there.list.process(1).unwrap()), (tabs.map(Into::into).to_vec(), server));
}

#[test]
fn the_app_has_room_for_many_windows_and_a_shell_in_it_what_it_would_have_elsewhere() {
    let mut app = App::open("room");
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    let own = getrlimit(Resource::Nofile);
    let told = |file: PathBuf| {
        let read = || fs::read_to_string(&file).unwrap_or_default().trim().to_owned();
        until("a number", || !read().is_empty(), String::new);
        read()
    };
    app.say("limit");
    let least = own.maximum.map_or(10240, |maximum| maximum.min(10240));
    assert!(told(app.folder.join("limit")).parse::<u64>().unwrap() >= least);
    let shell = app.folder.join("shell");
    app.say(&format!("text ulimit -Sn > {}", shell.display()));
    assert_eq!(told(shell), own.current.map_or_else(|| "unlimited".into(), |files| files.to_string()));
}
