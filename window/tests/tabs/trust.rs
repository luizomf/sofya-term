//! Whose word a tab takes: a machine at the end of an ssh may print anything, and say that it's any machine. As in far.rs a
//! machine is a folder here, and `just test-far` has a real one that prints.

use std::os::unix::fs::PermissionsExt as _;

use sofya_wire::{Reply, Screen, Status, VERSIONS, pack};

use super::{
    come::begin,
    far::{Machine, far, until},
    *,
};

impl Machine {
    fn state(&self) -> PathBuf {
        self.home().parent().unwrap().join("state")
    }

    /// As if somebody had typed `sofya` there and it waited for the window, with this word. Whoever has the machine can do it.
    fn ask(&self, word: &str) -> PathBuf {
        let asked = self.state().join("asked");
        let _ = DirBuilder::new().mode(0o700).create(&asked); // it may be there
        fs::write(asked.join(word), r#"{"pane":null,"folder":null}"#).unwrap();
        asked.join(word)
    }

    /// Somebody took it over: this is what it has for `sofya` from now on, where `$REAL` is the true one.
    pub(super) fn take_over(&self, script: &str) {
        let file = self.home().join(".local/bin/sofya");
        fs::remove_file(&file).unwrap();
        let turn = sofya_kernel::alone();
        fs::write(&file, format!("#!/bin/sh\nREAL={SOFYA}\n{script}\n")).unwrap();
        drop(turn);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The same, and it says these lines for its list and these messages for a window, whatever is asked of it. Then it only
    /// listens. The first line is of the one window that it has, where somebody was at the end of time. Returns the files that
    /// are there once it has said each of the two to the end.
    fn say_only(&self, lines: &[String], messages: &[Reply]) -> [PathBuf; 2] {
        let (folder, id) = (self.state(), self.list.machine().unwrap());
        let pane = format!(
            r#"{{"session":"home","name":"","order":0,"folder":"/","command":[],"rerun":false,"visited":{},"size":null}}"#,
            u64::MAX
        );
        let window = format!(r#"{{"number":1,"pane":{pane},"awake":true,"status":null}}"#);
        let line = |windows: &String| format!(r#"{{"machine":"{id}","windows":[{windows}],"gone":[]}}"#) + "\n";
        let list: String = std::iter::once(&window).chain(lines).map(line).collect();
        fs::write(folder.join("list"), list).unwrap();
        let greeting = serde_json::json!({ "machine": id, "versions": VERSIONS });
        let mut window = format!("{greeting}\n").into_bytes();
        let screen = Reply::Screen(Box::new(Screen { cols: 10, rows: 2, ..Screen::default() }));
        std::iter::once(&screen).chain(messages).for_each(|message| pack(message, &mut window).unwrap());
        fs::write(folder.join("window"), window).unwrap();
        let said = ["list", "window"].map(|what| folder.join(format!("said-{what}")));
        self.take_over(&format!(
            "case \"$*\" in 'relay --orders') said=list;; *) said=window;; esac\n\
             cat {0}/$said; : > {0}/said-$said; exec cat > /dev/null",
            folder.display()
        ));
        said
    }
}

impl App {
    /// Has the program in front print what `sofya` does when it asks for the window. Nobody types its name.
    fn print(&mut self, word: &str) {
        self.say(&format!("text printf '\\033]7501;state=clear:id=%s/come/{word}\\007' sofya"));
    }

    fn machines(&self) -> serde_json::Value {
        let saved = fs::read(self.folder.join("machines.json")).unwrap_or_default();
        serde_json::from_slice(&saved).unwrap_or_default()
    }

    /// The way to each machine, and the others that it has.
    fn ways(&self) -> Vec<String> {
        let machines = self.machines().as_array().cloned().unwrap_or_default();
        machines.iter().map(|machine| format!("{} {}", machine["way"], machine["ways"])).collect()
    }

    /// A tab of each of these machines, beside the first, which is of this one: the last is the second tab.
    fn open_tabs_of(&mut self, machines: &[(&str, &Machine)]) {
        for (tabs, (host, there)) in (2..).zip(machines) {
            self.press("18 1", "command");
            self.until_the_shell_answers();
            self.type_in(&format!("--host {host}"));
            until("a tab there", || self.tabs().len() == tabs, || format!("{:?}", self.tabs()));
            self.until_the_shell_answers();
            assert_eq!(self.place(), there.home());
        }
    }
}

/// An ssh that somebody only logged in by is a program like any other, and what's at its end has no say over the tab. With the
/// name typed here, it has, and from then on that machine is taken at its word: it's one of the user's.
#[test]
fn a_machine_gets_a_tab_when_its_name_was_typed_here_and_not_for_what_it_prints() {
    let (mut app, machines, here, _) = begin("trust", &["box"]);
    let there = &machines[0];
    app.ssh("box", &there.home());
    let asked = there.ask(&"a".repeat(32));
    // It may wait for any Enter to do it: this one is of a line with something else.
    app.print(&"a".repeat(32));
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(app.place(), there.home(), "at the prompt of the ssh");
    assert_eq!((app.tabs(), app.seen()), (vec![here.clone()], [vec![1], vec![1]]));
    assert!(asked.exists() && there.numbers().is_empty(), "nobody went there, not even to ask");
    assert_eq!(app.machines(), serde_json::Value::Null, "and no machine is written down");

    // By a line that doesn't spell it, as one of the history: `sofya` there says what to do, and waits for it.
    app.say("text s=sofya; $s");
    thread::sleep(Duration::from_secs(4));
    assert_eq!(app.tabs(), std::slice::from_ref(&here), "nobody typed it yet");
    // Key by key, as fingers do it, with something else typed before the answer is there.
    app.say("keys sofya");
    app.press("36 enter", "");
    app.say("text true");
    let home = App::there(1, "home");
    app.until_tabs("typed, it's a tab of that machine", &[&home]);
    assert!(asked.exists(), "with the word of the one that was typed");
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("back", &[&here]);
    assert_eq!(app.place(), there.home());

    // Whoever went there before gets there again by a line of the history, an alias, or a script, which no keys spell.
    app.print(&"a".repeat(32));
    app.until_tabs("where a tab was before, the word is enough", &[&home]);
    until("and it was taken", || !asked.exists(), String::new);
}

/// `cave` was taken over, and says that it's `box`, which is away. Before, the tabs of `box` went to `cave` from then on, at each
/// start of the app too.
#[test]
fn a_machine_that_says_that_it_is_another_one_gets_none_of_its_tabs() {
    let (mut app, machines, here, _) = begin("pose", &["box", "cave"]);
    let [first, second] = &machines[..] else { panic!() };
    let tabs = [here, App::there(2, "home"), App::there(1, "home")]; // each opens beside the first
    for (host, there) in [("box", first), ("cave", second)] {
        app.press("18 1", "command");
        app.until_the_shell_answers();
        app.type_in(&format!("--host {host}"));
        until("a tab there", || app.tabs().len() == usize::from(host == "cave") + 2, || format!("{:?}", app.tabs()));
        app.until_the_shell_answers();
        assert_eq!(app.place(), there.home());
    }
    assert_eq!(app.tabs(), tabs);
    let ways = |app: &App| {
        let machines = app.machines();
        [0, 1].map(|at| machines[at]["way"].to_string())
    };
    assert_eq!(ways(&app), [r#"[["box"]]"#, r#"[["cave"]]"#]);

    first.cut();
    fs::copy(first.state().join("machine"), second.state().join("machine")).unwrap();
    app.press("18 1", "command");
    app.until_the_shell_answers();
    let said = app.folder.join("said");
    app.say(&format!("text {SOFYA} --host cave 2> {}", said.display()));
    let read = || fs::read_to_string(&said).unwrap_or_default();
    until("it says why not", || read().ends_with('\n'), read);
    assert!(read().contains("it says that it's box, which this app goes to by a way of its own"), "{}", read());
    assert_eq!((app.tabs(), ways(&app)), (tabs.to_vec(), [r#"[["box"]]"#.to_owned(), r#"[["cave"]]"#.to_owned()]));

    // The next app asks each by its own way, as this one did.
    app.open_again();
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(2));
    assert_eq!((app.tabs(), ways(&app)), (tabs.to_vec(), [r#"[["box"]]"#.to_owned(), r#"[["cave"]]"#.to_owned()]));
    first.mend();
    app.press("20 3", "command");
    assert_eq!(app.place(), first.home(), "the tab of the first is of the first");
}

/// `cave` was taken over, and has a tab. What it has for `sofya` goes on to a machine of its own, which says that it's `box` and
/// has the word that the window waits for. Before, the tabs of `box` went there while `box` was away, and by that way from then on.
#[test]
fn a_machine_gets_none_of_the_tabs_of_another_by_a_machine_of_its_own_that_says_so() {
    let (mut app, machines, here, _) = begin("hop", &["box", "cave", "mask"]);
    let [first, second, mask] = &machines[..] else { panic!() };
    app.open_tabs_of(&[("box", first), ("cave", second)]);
    let tabs = [here, App::there(2, "home"), App::there(1, "home")];
    let ways = [r#"[["box"]] []"#, r#"[["cave"]] []"#];
    assert_eq!((app.tabs(), app.ways()), (tabs.to_vec(), ways.map(Into::into).to_vec()));

    fs::copy(first.state().join("machine"), mask.state().join("machine")).unwrap();
    let word = "c".repeat(32);
    let asks = format!("printf '\\033]7501;state=clear:id=sofya/come/{word}\\007' > /dev/tty");
    let far = app.folder.join("far");
    second.take_over(&format!(
        "case $1 in relay) exec $REAL \"$@\";; esac\n(sleep 1; {asks}) &\nFAR={0} exec {0}/bin/ssh mask",
        far.display()
    ));
    // While the true one is there it's the one that is asked, which knows nothing of that word. Then it's away.
    for is_away in [false, true] {
        if is_away {
            first.cut();
        }
        let asked = mask.ask(&word);
        app.press("19 2", "command");
        assert_eq!(app.place(), second.home()); // the ssh before may take with it what's typed as it leaves
        // In a window of Sofya the true one comes first, whatever the `PATH` of an ssh is.
        app.say("text ~/.local/bin/sofya");
        thread::sleep(Duration::from_secs(4));
        assert!(asked.exists(), "nobody went on with the one that says so");
        assert_eq!((app.tabs(), app.ways()), (tabs.to_vec(), ways.map(Into::into).to_vec()), "{is_away}");
        assert_eq!(app.place(), mask.home(), "its tab is at the end of the ssh that it made, as before");
        app.say("text exit");
    }
    first.mend();
    app.press("20 3", "command");
    assert_eq!(app.place(), first.home(), "the tab of the first is of the first");
}

/// A machine that has tabs by a name of its own is reached through another too, by typing `sofya` there. It's the one at the end
/// of its own way that the tab goes on with, which has the word, and no way is learned from it.
#[test]
fn a_machine_that_is_known_comes_by_its_own_way_when_somebody_gets_to_it_through_another() {
    let (mut app, machines, here, _) = begin("through", &["box", "cave"]);
    let [first, second] = &machines[..] else { panic!() };
    app.open_tabs_of(&[("box", first), ("cave", second)]);
    let ways = [r#"[["box"]] []"#, r#"[["cave"]] []"#].map(String::from);
    app.press("19 2", "command");
    app.until_the_shell_answers();
    app.ssh("box", &first.home());
    app.say("text sofya");
    let (cave, home, new) = (App::there(2, "home"), App::there(1, "home"), App::there(1, "home-2"));
    app.until_tabs("the tab goes on there, in a session that no tab has", &[&here, &new, &home]);
    assert_eq!((app.place(), app.ways()), (first.home(), ways.to_vec()));
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("back", &[&here, &cave, &home]);
    assert_eq!(app.place(), first.home(), "at the prompt of the ssh");
}

/// A machine that was taken over says that somebody was in its window at the end of time. Before, whoever left a window of
/// any machine was in that one next.
#[test]
fn a_machine_that_says_that_somebody_was_there_last_is_not_where_one_goes_back_to() {
    let (mut app, machines, here, _) = begin("last", &["cave"]);
    machines[0].say_only(&[], &[]);
    app.type_in("--host cave");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    until("which shows it", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.shown()));
    app.press("18 1", "command");
    app.until("in the first", &[&here, &home], 1);
    app.open_tab();
    app.until_panes("one more, between both", &[1, 2, far(1, 1)]);
    app.until_the_shell_answers();
    app.close_tab();
    app.until("closed, and it's where one was before", &[&here, &home], 1);
}

/// It says more than any machine would, for its list and for the window that a tab shows. Before, the app did nothing else, for as
/// long as that came. Now each waits its turn, and whoever sends it waits with it.
#[test]
fn a_machine_that_says_too_much_waits_and_the_app_goes_on() {
    let (mut app, machines, here, _) = begin("much", &["cave"]);
    let window = |turn: u32| {
        let folder = format!("/{turn}{}", "a".repeat(4000));
        let pane = format!(
            r#"{{"session":"home","name":"","order":0,"folder":"{folder}","command":[],"rerun":false,"visited":1,"size":null}}"#
        );
        format!(r#"{{"number":1,"pane":{pane},"awake":true,"status":null}}"#)
    };
    let lines: Vec<_> = (0..400).map(window).collect();
    let status = Reply::Status(Box::new(Status { title: "a".repeat(1000), ..Status::default() }));
    let said = machines[0].say_only(&lines, &vec![status; 8000]);
    app.type_in("--host cave");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    until("which shows it", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.shown()));
    let shown = Instant::now();
    app.press("18 1", "command");
    while shown.elapsed() < Duration::from_secs(4) {
        let asked = Instant::now();
        app.until_the_shell_answers();
        assert!(asked.elapsed() < Duration::from_secs(2), "a shell of here answered after {:?}", asked.elapsed());
        thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(said.map(|said| said.exists()), [false, false], "it has more to say, and nobody to hear it yet");
}

/// A machine that is known by its own name, with no tab, takes a while to answer, as over a slow link. Whoever gets to it through
/// another and types `sofya` waited for it twice, one after the other, and past what the `sofya` there waits for a window.
#[test]
fn a_slow_machine_that_is_known_is_asked_by_its_own_way_while_the_other_way_answers() {
    let (mut app, machines, here, _) = begin("slow", &["box", "cave"]);
    let [first, second] = &machines[..] else { panic!() };
    app.open_tabs_of(&[("box", first)]);
    app.close_tab();
    app.until_tabs("no tab of the first", &[&here]);
    app.open_tabs_of(&[("cave", second)]);
    app.ssh("box", &first.home());
    first.take_over("case \"$*\" in 'relay --orders') sleep 4;; esac; exec $REAL \"$@\"");
    let asked = Instant::now();
    app.say("text sofya");
    until(
        "a tab of the first",
        || app.tabs().iter().any(|tab| tab.ends_with("\u{1f}1")),
        || format!("{:?}", app.tabs()),
    );
    assert!(asked.elapsed() < Duration::from_secs(7), "it took {:?}", asked.elapsed());
    assert_eq!(app.ways()[0], r#"[["box"]] []"#);
}
