//! What a tab believes: a machine at the end of an ssh can print anything, and claim to be any machine. As in far.rs,
//! each machine is a folder. `just test-far` has a real one that prints.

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

    /// Does what `sofya` does there when it waits for the window, with this word. Whoever controls the machine can do
    /// that.
    pub(super) fn ask(&self, word: &str) -> PathBuf {
        let asked = self.state().join("asked");
        let _ = DirBuilder::new().mode(0o700).create(&asked); // it may be there
        fs::write(asked.join(word), r#"{"pane":null,"folder":null}"#).unwrap();
        asked.join(word)
    }

    /// Somebody took the machine over: from now on this script is its `sofya`, with the real one in `$REAL`.
    pub(super) fn take_over(&self, script: &str) {
        let file = self.home().join(".local/bin/sofya");
        fs::remove_file(&file).unwrap();
        let turn = sofya_kernel::alone();
        fs::write(&file, format!("#!/bin/sh\nREAL={SOFYA}\n{script}\n")).unwrap();
        drop(turn);
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// The same, but it always sends these lines as its list and these messages for a pane, and then only listens. The
    /// first line is about its only pane, with a visit at the end of time. Returns a file for each of the two, which
    /// exists once all of it was sent.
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
    /// Has the program in front print what `sofya` prints when it asks for the window. Nobody types that name.
    pub(super) fn print(&mut self, word: &str) {
        self.print_after(word, 0);
    }

    /// The same, some seconds later.
    pub(super) fn print_after(&mut self, word: &str, seconds: u32) {
        let prints = format!("printf '\\033]7501;state=clear:id=%s/come/{word}\\007' sofya");
        self.say(&format!("text sleep {seconds}; {prints}"));
    }

    fn machines(&self) -> serde_json::Value {
        let saved = fs::read(self.folder.join("machines.json")).unwrap_or_default();
        serde_json::from_slice(&saved).unwrap_or_default()
    }

    /// The way to each machine, and its other ways.
    fn ways(&self) -> Vec<String> {
        let machines = self.machines().as_array().cloned().unwrap_or_default();
        machines.iter().map(|machine| format!("{} {}", machine["way"], machine["ways"])).collect()
    }

    /// Opens a tab for each of these machines, beside the first tab, which is of this one. The last one opened is the
    /// second tab.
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

/// Its user copied there once, with nothing selected. The machine keeps its answer until they're in another tab, where
/// they may have copied a command to paste.
#[test]
fn a_machine_that_kept_its_answer_to_a_copy_puts_nothing_in_the_clipboard_of_a_tab_that_does_not_show() {
    let (mut app, machines, here, _) = begin("kept-copy", &["cave"]);
    let there = &machines[0];
    there.say_only(&[], &[]);
    let state = there.state();
    for (file, reply) in [("no-link", Reply::Link(None)), ("copy", Reply::Clipboard("theirs".into()))] {
        let mut message = vec![];
        pack(&reply, &mut message).unwrap();
        fs::write(state.join(file), message).unwrap();
    }
    // It ends each wait of the window by saying that no link is there, and copies once the file `go` is there.
    there.take_over(&format!(
        "case \"$*\" in 'relay --orders') cat {0}/list; exec cat > /dev/null;; esac\ncat {0}/window\n\
         while if [ -e {0}/go ]; then cat {0}/copy && : > {0}/sent; else cat {0}/no-link; fi; do sleep 0.3; done",
        state.display()
    ));
    app.say("copy mine");
    app.type_in("--host cave");
    until("a tab there", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    until("which shows it", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.shown()));
    thread::sleep(Duration::from_secs(1));
    app.press("8 c", "command");
    thread::sleep(Duration::from_secs(1));
    assert_eq!(app.copied(), "mine", "nothing was selected there, and nothing came");
    app.press("18 1", "command");
    app.until("the tab of here", &[&here, &App::there(1, "home")], 1);
    app.until_the_shell_answers();
    fs::write(state.join("go"), "").unwrap();
    until("it sent its copy", || state.join("sent").exists(), String::new);
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.copied(), "mine", "its user is in a tab of this machine");
}

/// A shell of that machine that shows beside the one with the keyboard is no more where its user copies than a tab
/// behind. What a program copies there comes once they're in it.
#[test]
fn nor_in_the_clipboard_from_a_shell_that_shows_beside_the_one_with_the_keyboard() {
    let (mut app, machines, ..) = begin("copy-beside", &["cave"]);
    let there = &machines[0];
    there.say_only(&[], &[]);
    let state = there.state();
    // Its window has a second shell, at the right of the one where its user is.
    let one = fs::read_to_string(state.join("list")).unwrap();
    let two = one.replace(r#""number":1"#, r#""number":2"#).replace(&u64::MAX.to_string(), "1");
    let shapes = r#","splits":{"windows":[{"shape":{"across":0.5,"first":1,"second":2}}]}}"#;
    fs::write(state.join("list"), format!("{one}{}{shapes}\n", two.trim_end().strip_suffix('}').unwrap())).unwrap();
    let mut copy = vec![];
    pack(&Reply::Clipboard("theirs".into()), &mut copy).unwrap();
    fs::write(state.join("copy"), copy).unwrap();
    // The shell beside copies when the file `go` is there, and once more with `again`.
    there.take_over(&format!(
        "case \"$*\" in 'relay --orders') cat {0}/list; exec cat > /dev/null;; esac\ncat {0}/window\n\
         case \"$*\" in 'relay %2') for when in go again; do\n\
         until [ -e {0}/$when ]; do sleep 0.1; done; cat {0}/copy; : > {0}/sent-$when; done;; esac\n\
         exec cat > /dev/null",
        state.display()
    ));
    app.say("copy mine");
    app.type_in("--host cave");
    until("a tab there", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    until("which shows it", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.shown()));
    fs::write(state.join("go"), "").unwrap();
    until("the shell beside copied", || state.join("sent-go").exists(), String::new);
    thread::sleep(Duration::from_secs(2));
    assert_eq!(app.copied(), "mine", "its user is in the shell at the left");
    app.say(&format!("prefix {}", split::RIGHT));
    until("they go to the one beside", || app.shown() == Some(far(1, 2)), || format!("{:?}", app.shown()));
    fs::write(state.join("again"), "").unwrap();
    app.until_clipboard_has("theirs");
}

/// An ssh that was only used to log in is a program like any other, and the machine at its end has no say over the tab.
/// It does once its user types the name here, and from then on that machine is trusted.
#[test]
fn a_machine_gets_a_tab_when_its_name_was_typed_here_and_not_for_what_it_prints() {
    let (mut app, machines, here, _) = begin("trust", &["box"]);
    let there = &machines[0];
    app.ssh("box", &there.home());
    let asked = there.ask(&"a".repeat(32));
    // It may wait for any Enter to do it. This one sends a line with something else.
    app.print(&"a".repeat(32));
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(app.place(), there.home(), "at the prompt of the ssh");
    assert_eq!((app.tabs(), app.seen()), (vec![here.clone()], [vec![1], vec![1]]));
    assert!(asked.exists() && there.numbers().is_empty(), "nobody went there, not even to ask");
    assert_eq!(app.machines(), serde_json::Value::Null, "and no machine is written down");

    // By a line that doesn't spell the name, as one from the history. `sofya` there says what to do, and waits.
    app.say("text s=sofya; $s");
    thread::sleep(Duration::from_secs(4));
    assert_eq!(app.tabs(), std::slice::from_ref(&here), "nobody typed it yet");
    // Key by key, with something else typed before the answer comes.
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

    // Whoever went there before can do it again by the history, an alias or a script, where the name isn't typed.
    app.print(&"a".repeat(32));
    app.until_tabs("where a tab was before, the word is enough", &[&home]);
    until("and it was taken", || !asked.exists(), String::new);
}

/// `cave` was taken over, and claims to be `box`, which is away. The tabs of `box` once went to `cave` from then on,
/// even after the app started again.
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

    // The next app also asks each machine by its own way.
    app.open_again();
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(2));
    assert_eq!((app.tabs(), ways(&app)), (tabs.to_vec(), [r#"[["box"]]"#.to_owned(), r#"[["cave"]]"#.to_owned()]));
    first.mend();
    app.press("20 3", "command");
    assert_eq!(app.place(), first.home(), "the tab of the first is of the first");
}

/// `cave` was taken over, and has a tab. Its `sofya` leads on to another machine, which claims to be `box` and has the
/// word that the window waits for. The tabs of `box` once went there while `box` was away, and by that way from then
/// on.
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
    // While the real one is there it's asked, and doesn't know that word. Then it's away.
    for is_away in [false, true] {
        if is_away {
            first.cut();
        }
        let asked = mask.ask(&word);
        app.press("19 2", "command");
        assert_eq!(app.place(), second.home()); // the ssh before may swallow what is typed as it ends
        // In a pane of Sofya the real program comes first, whatever the `PATH` of an ssh is.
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

/// A machine that has tabs under its own name can also be reached through another, by typing `sofya` there. The tab
/// goes on by the machine's own way, where the word is found, and the app learns no new way from this.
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

/// A machine that was taken over claims a visit at the end of time. Whoever left a pane of any machine once landed in
/// that one.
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

/// It sends more than any machine would, both for its list and for a pane. The app once did nothing else while that
/// came. Now each has to wait for its turn, and so does whoever sends that much.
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

/// The machine is known by its own name, has no tab, and answers slowly. Its two ways were once tried one after the
/// other, which took longer than the `sofya` there waits for a window.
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

/// `box` had a tab once, and somebody took it over. The next ssh that its user logs in by can become its tab, as
/// permissions.md says. But a job with an ssh in it is no login, whatever that machine prints: its window once turned
/// into a tab of `box`, in no list of this machine, and the job ended when that tab was closed.
#[test]
fn a_job_with_an_ssh_in_it_stays_in_its_tab_and_goes_on_when_that_is_closed() {
    let (mut app, machines, here, _) = begin("job", &["box"]);
    let there = &machines[0];
    app.ssh("box", &there.home());
    app.say("keys sofya");
    app.press("36 enter", "");
    let home = App::there(1, "home");
    app.until_tabs("typed, it's a tab of that machine", &[&home]);
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("back", &[&here]);
    app.say("text exit");
    thread::sleep(Duration::from_secs(1));
    assert_ne!(app.place(), there.home(), "the ssh is over, and this is the shell of here");
    let far = app.folder.join("far");
    let stays = |app: &App, asked: &Path, how: &str| {
        thread::sleep(Duration::from_secs(3));
        assert_eq!((app.tabs(), app.seen()), (vec![here.clone()], [vec![1], vec![1]]), "{how}");
        assert!(asked.exists(), "nobody went there, not even to ask: {how}");
    };

    // An ssh with a command, as the one of an `rsync` or of a `pg_dump`.
    let asked = there.ask(&"b".repeat(32));
    let asks = format!(r#"printf "\033]7501;state=clear:id=sofya/come/{}\007"; sleep 4"#, "b".repeat(32));
    app.say(&format!("text FAR={0} {0}/bin/ssh box '{asks}'", far.display()));
    stays(&app, &asked, "it runs a command there");
    thread::sleep(Duration::from_secs(2));
    assert_ne!(app.place(), there.home(), "it's over");

    // One that a script logs in by, with more to do after it.
    let after = app.folder.join("after");
    let job = format!("FAR={0} {0}/bin/ssh box\n: > {1}\n", far.display(), after.display());
    fs::write(app.folder.join("job"), job).unwrap();
    app.say(&format!("text /bin/sh {}", app.folder.join("job").display()));
    assert_eq!(app.place(), there.home());
    let asked = there.ask(&"c".repeat(32));
    app.print(&"c".repeat(32));
    stays(&app, &asked, "a script began it");

    app.open_tab(); // or the app would have no window left
    until("a second tab", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    app.press("18 1", "command");
    thread::sleep(Duration::from_secs(1));
    app.close_tab();
    until("closed", || app.tabs().len() == 1, || format!("{:?}", app.tabs()));
    thread::sleep(Duration::from_secs(15)); // longer than a closed tab waits
    assert!(app.list.process(1).unwrap().is_some(), "the job ended with its tab");
    assert!(!after.exists() && app.seen()[0].contains(&1), "and it's in the lists: {:?}", app.seen());
}
