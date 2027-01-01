//! A tab or a question that comes late, when its user already does something else, doesn't take the line that they're
//! typing. `text` types a line and Enter, and `keys` only the beginning of a line.

use rustix::process::{Pid, Signal, kill_process};

use super::{
    come::begin,
    far::{Machine, below, far, until},
    *,
};

/// The two halves of a line that writes down in which pane it ran, in the folder of its shell.
const LINE: [&str; 2] = ["echo $SOFYA_", "PANE >> ran"];

/// The connections for orders to the machines, which are silent until this goes.
pub struct Held(Vec<Pid>);

/// The connections of the app to other machines: those for orders, or those of its tabs.
pub fn links(app: &App, for_orders: bool) -> Vec<Pid> {
    let is_one = |process: &u32| {
        let words = sofya_kernel::arguments(*process).unwrap_or_default();
        words.first().is_some_and(|word| word.to_string_lossy().ends_with("sofya"))
            && words.contains(&"--orders".into()) == for_orders
    };
    let found = below(app.process.id()).into_iter().filter(is_one);
    found.filter_map(|process| Pid::from_raw(process.try_into().unwrap())).collect()
}

impl Held {
    pub(super) fn new(app: &App) -> Self {
        let held = links(app, true);
        assert!(!held.is_empty(), "no machine is followed");
        for process in &held {
            kill_process(*process, Signal::STOP).unwrap();
        }
        Self(held)
    }

    /// Whether the ssh processes of these connections have ended.
    fn is_cut_off(&self, app: &App) -> bool {
        let below = below(app.process.id());
        self.0.iter().all(|process| !below.contains(&process.as_raw_nonzero().get().cast_unsigned()))
    }

    pub(super) fn end(self) {
        for process in &self.0 {
            kill_process(*process, Signal::KILL).unwrap();
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        for process in &self.0 {
            let _ = kill_process(*process, Signal::CONT); // it may be gone
        }
    }
}

/// What makes a shell wait for this file. It also stops when the folder is gone, or it would wait for as long as the
/// machine is on.
pub fn until_there_is(file: &Path) -> String {
    let folder = file.parent().unwrap().display();
    format!("until [ -e {} ]; do [ -d {folder} ] || exit; sleep 0.05; done", file.display())
}

/// Makes each `sofya` that a machine begins from now on wait until this goes.
pub struct Gate([PathBuf; 2]);

impl Gate {
    /// Only for those with this word among their arguments.
    pub(super) fn new(app: &App, there: &Machine, word: &str) -> Self {
        let files = ["asked-for", "go"].map(|name| app.folder.join(name));
        let asked = files[0].display();
        there.take_over(&format!(
            "case \"$*\" in *{word}*) : > {asked}; {};; esac; exec $REAL \"$@\"",
            until_there_is(&files[1])
        ));
        Self(files)
    }

    fn until_asked(&self) {
        until("the machine is asked", || self.0[0].exists(), String::new);
    }

    pub(super) fn open(self) {
        fs::write(&self.0[1], "").unwrap();
    }
}

/// A tab of this machine, and one of another, which is in front.
fn open(name: &str) -> (App, Machine, [String; 2]) {
    let (mut app, mut machines, here, _) = begin(name, &["box"]);
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    assert_eq!(app.place(), machines[0].home());
    (app, machines.remove(0), [here, home])
}

impl App {
    fn ran(&self) -> String {
        fs::read_to_string(self.folder.join("ran")).unwrap_or_default()
    }

    /// Types the rest of the line, and checks that all of it ran in this pane, and nothing on the other machine.
    fn ends_the_line_in(&mut self, pane: u32, there: &Machine) {
        self.say(&format!("text {}", LINE[1]));
        let elsewhere = there.home().join("ran");
        let is_done = || self.ran().ends_with('\n') || elsewhere.exists() || self.folder.join("home/ran").exists();
        until("the line ran somewhere", is_done, String::new);
        assert_eq!((self.ran(), elsewhere.exists()), (format!("%{pane}\n"), false), "in {:?}", self.shown());
    }

    /// Waits until the app did all that was typed so far, which may take long on a busy machine.
    fn until_it_did_all(&mut self) {
        let _ = fs::remove_file(self.folder.join("composing")); // what it said before, if it did
        self.until_composing("no", "all that");
    }

    /// Lets the machines answer, but not before the app has asked.
    fn let_go(&mut self, held: Held) {
        self.until_it_did_all();
        drop(held);
    }

    fn until_there_are(&self, tabs: usize) {
        until("another tab", || self.tabs().len() == tabs, || format!("{:?}", self.tabs()));
        thread::sleep(Duration::from_millis(300)); // for whatever else comes with it
    }
}

#[test]
fn a_far_tab_that_comes_late_leaves_the_keyboard_where_its_user_went() {
    let (mut app, there, [here, home]) = open("late");
    let held = Held::new(&app);
    app.open_tab();
    app.press("18 1", "command");
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    app.until_there_are(3);
    assert_eq!(app.shown(), Some(1), "nobody went to the new one");
    app.ends_the_line_in(1, &there);
    let new = App::there(1, "home-2");
    assert_eq!(app.tabs(), [&*here, &home, &new], "beside the one where it was asked for");
    app.press("20 3", "command");
    app.say("text echo $SOFYA_PANE > new");
    let said = || fs::read_to_string(there.home().join("new")).unwrap_or_default();
    until("it's as any other", || said() == "%2\n", said);
}

/// Its user may have given up on it, or run the same elsewhere by then.
#[test]
fn a_command_typed_for_a_far_tab_that_comes_long_after_waits_for_an_enter() {
    let (mut app, there, _) = open("stale");
    let held = Held::new(&app);
    app.open_tab();
    app.say("text echo $SOFYA_PANE >> stale");
    app.press("18 1", "command");
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(11));
    app.let_go(held);
    let called = || fs::read_to_string(app.folder.join("called")).unwrap_or_default();
    until("it says so", || called().contains("ran nothing"), called);
    app.until_there_are(3);
    assert_eq!(app.shown(), Some(1));
    thread::sleep(Duration::from_secs(1));
    let said = || fs::read_to_string(there.home().join("stale")).unwrap_or_default();
    assert_eq!(said(), "", "it ran by itself");
    app.press("20 3", "command");
    app.say("text ");
    until("it's there, whole, for who goes there", || said() == "%2\n", said);
}

/// Also in a window of the app, and for tabs that were asked for one after the other.
#[test]
fn what_was_typed_for_a_far_tab_gets_there_though_its_user_left_and_what_comes_after_does_not() {
    let (mut app, there, [here, home]) = open("typed");
    let held = Held::new(&app);
    app.open_tab();
    app.say("text echo $SOFYA_PANE > one");
    app.open_tab();
    app.say("text echo $SOFYA_PANE > two");
    app.press("18 1", "command");
    app.press("19 2", "command");
    app.say("text echo $SOFYA_PANE > back");
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    app.until_there_are(4);
    assert_eq!(app.shown(), Some(far(1, 1)));
    app.say(&format!("text {}", LINE[1]));
    let said = |name: &str| fs::read_to_string(there.home().join(name)).unwrap_or_default();
    let all = || ["one", "two", "back", "ran"].map(said);
    until("each where it was typed", || all() == ["%2\n", "%3\n", "%1\n", "%1\n"], || format!("{:?}", all()));
    let sorted = |mut tabs: Vec<String>| {
        tabs.sort_unstable();
        tabs
    };
    let tabs = vec![here, home, App::there(1, "home-2"), App::there(1, "home-3")];
    assert_eq!(sorted(app.tabs()), sorted(tabs));
}

#[test]
fn a_far_window_that_comes_late_shows_when_its_user_goes_back_to_its_tab() {
    let (mut app, there, [here, home]) = open("window");
    let held = Held::new(&app);
    app.say("prefix 8 c");
    app.press("18 1", "command");
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    there.until_awake("it began", &[1, 2]);
    until("the tab has it", || app.panes() == [1, far(1, 2)], || format!("{:?}", app.panes()));
    app.ends_the_line_in(1, &there);
    assert_eq!((app.tabs(), app.shown()), (vec![here, home], Some(1)));
}

#[test]
fn a_far_session_that_comes_late_is_in_the_tab_where_it_was_asked_for() {
    let (mut app, there, [here, _]) = open("name");
    let held = Held::new(&app);
    app.call_panel();
    app.say("keys compost");
    app.press("36 enter", "command");
    app.press("18 1", "command");
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    there.until_awake("it began", &[1, 2]);
    until("the tab has it", || app.panes() == [1, far(1, 2)], || format!("{:?}", app.panes()));
    app.ends_the_line_in(1, &there);
    assert_eq!((app.tabs(), app.shown()), (vec![here, App::there(1, "compost")], Some(1)));
}

/// It would open in front of the one where they type.
#[test]
fn a_far_window_of_the_app_that_comes_late_is_a_tab() {
    let (mut app, there, [here, home]) = open("beside");
    let held = Held::new(&app);
    app.press("45 n", "command");
    app.press("18 1", "command");
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    app.until_there_are(3);
    app.ends_the_line_in(1, &there);
    assert_eq!((app.tabs(), app.shown()), (vec![here, home, App::there(1, "home-2")], Some(1)));
}

#[test]
fn a_closed_far_tab_that_comes_back_late_leaves_the_keyboard_where_it_is() {
    let (mut app, there, [here, _]) = open("closed");
    let held = Held::new(&app);
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    app.reopen_tab();
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    app.until_there_are(2);
    assert_eq!(app.shown(), Some(1));
    app.ends_the_line_in(1, &there);
}

/// It would open over the one where they type.
#[test]
fn a_closed_far_window_of_the_app_that_comes_back_late_is_a_tab() {
    let (mut app, there, [_, home]) = open("closed-window");
    app.press("18 1", "command");
    app.press("45 n", "command");
    app.until_in_list("another window of the app", 2);
    app.close_tab();
    app.until_tabs("the far one is alone", &[&home]);
    let held = Held::new(&app);
    app.close_tab();
    app.until_panes("the other window is the only one", &[2]);
    app.reopen_tab();
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    app.until_there_are(2);
    assert_eq!((app.panes(), app.shown()), (vec![2, far(1, 1)], Some(2)));
    app.ends_the_line_in(2, &there);
}

#[test]
fn a_far_window_that_sleeps_late_takes_nobody_away_in_the_middle_of_a_line() {
    let (mut app, there, _) = open("sleeps");
    let held = Held::new(&app);
    app.say("prefix 7 x");
    app.say(&format!("keys {}", LINE[0]));
    app.let_go(held);
    there.until_awake("it sleeps", &[]);
    thread::sleep(Duration::from_millis(500));
    app.say(&format!("text {}", LINE[1]));
    thread::sleep(Duration::from_millis(500));
    assert_eq!((app.shown(), app.ran()), (Some(far(1, 1)), String::new()), "half of a line ran here");
}

/// `sofya --host box` waits for the machine in one tab, while its user types in another.
#[test]
fn a_machine_that_comes_late_leaves_the_keyboard_where_it_is() {
    let (mut app, machines, here, _) = begin("visit", &["box"]);
    let gate = Gate::new(&app, &machines[0], "relay");
    app.type_in("--host box");
    gate.until_asked();
    app.open_tab();
    app.until_panes("a tab of here", &[1, 2]);
    app.until_the_shell_answers();
    app.say(&format!("keys {}", LINE[0]));
    gate.open();
    app.until_there_are(3);
    assert_eq!(app.shown(), Some(2));
    app.ends_the_line_in(2, &machines[0]);
    assert!(app.tabs().contains(&here));
}

#[test]
fn an_ssh_that_goes_on_as_a_tab_late_does_it_where_it_was_typed() {
    let (mut app, machines, here, _) = begin("gesture", &["box"]);
    let there = &machines[0];
    app.open_tab();
    app.until_panes("a tab of here", &[1, 2]);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    let gate = Gate::new(&app, there, "relay");
    app.say("text sofya");
    gate.until_asked();
    app.press("18 1", "command");
    app.say(&format!("keys {}", LINE[0]));
    gate.open();
    app.until_tabs("the tab of the ssh", &[&here, &App::there(1, "home")]);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(app.shown(), Some(1));
    app.ends_the_line_in(1, there);
}

/// It has a terminal, so it's taken for a person.
#[test]
fn a_script_that_shows_a_session_waits_for_the_end_of_a_line() {
    let (mut app, machines, here, _) = begin("script", &["box"]);
    let go = |name: &str| app.folder.join(name);
    let [first, second, third] = ["first", "second", "third"].map(go);
    let later = |go: &Path, session: &str| {
        format!("text (until [ -e {} ]; do sleep 0.05; done; {SOFYA} new -s {session}) &", go.display())
    };
    app.say(&later(&first, "garden"));
    app.until_the_shell_answers();
    app.say(&format!("keys {}", LINE[0]));
    fs::write(first, "").unwrap();
    app.until_tabs("beside it", &[&here, "garden"]);
    thread::sleep(Duration::from_millis(300));
    app.ends_the_line_in(1, &machines[0]);

    // From a tab that isn't in front, even if its user does nothing in theirs.
    app.say(&later(&second, "barn"));
    app.until_the_shell_answers();
    app.press("19 2", "command");
    app.until_the_shell_answers();
    fs::write(second, "").unwrap();
    app.until_tabs("in the tab of the script", &["barn", "garden"]);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(app.shown(), Some(2));

    // Whoever waits for it goes there.
    app.say(&later(&third, "shed"));
    app.until_the_shell_answers();
    fs::write(third, "").unwrap();
    app.until("where it was typed", &["barn", "shed"], 4);
}

/// The last key was no letter, and still something comes after it.
#[test]
fn a_script_that_shows_a_session_takes_nobody_who_is_in_the_middle_of_something() {
    let (mut app, machines, _, _) = begin("middle", &["box"]);
    let show = |app: &mut App, name: &str, first: &str, begin: &[&str]| {
        let go = app.folder.join(name);
        app.say(&format!("text (until [ -e {} ]; do sleep 0.05; done; {first} {SOFYA} new -s {name}) &", go.display()));
        app.until_the_shell_answers();
        for line in begin {
            app.say(line);
        }
        app.until_composing(if begin.iter().any(|line| line.starts_with("compose")) { "yes" } else { "no" }, name);
        fs::write(go, "").unwrap();
        until("beside it", || app.tabs().contains(&name.to_owned()), || format!("{:?}", app.tabs()));
        thread::sleep(Duration::from_millis(300));
        assert_eq!(app.shown(), Some(1), "after {begin:?}");
    };
    let line = format!("keys {}", LINE[0]);
    show(&mut app, "moves", "", &[&line, "down 0 a control", "up 0 a control", "down 14 e control", "up 14 e control"]);
    app.ends_the_line_in(1, &machines[0]);
    fs::remove_file(app.folder.join("ran")).unwrap();

    // An accent with nothing before it.
    show(&mut app, "accent", "", &["compose \u{b4}"]);
    app.say("keys e");
    app.say("text ");
    app.until_the_shell_answers();

    // An editor, after an Enter in it. This script doesn't say in which pane it is.
    let editor = "text printf '\\033[?1049h'; cat > written";
    show(&mut app, "editor", "env -u SOFYA_PANE", &["focus", editor, "text one"]);
    app.say("text two");
    let written = || fs::read_to_string(app.folder.join("written")).unwrap_or_default();
    until("all of it is there", || written() == "one\ntwo\n", written);
}

/// The new tab is in front when they come back, and nothing takes them out of the other app. A closed tab that came
/// back only gets a mark, since they didn't type for it.
#[test]
fn whoever_went_to_another_app_finds_a_far_tab_where_it_was_asked_for() {
    let (mut app, there, [here, home]) = open("browser");
    let held = Held::new(&app);
    app.open_tab();
    app.say("text echo $SOFYA_PANE > one");
    app.say("blur");
    app.let_go(held);
    app.until_there_are(3);
    assert_eq!(app.shown(), Some(far(1, 2)), "nobody types here");
    app.say("focus");
    let said = || fs::read_to_string(there.home().join("one")).unwrap_or_default();
    until("what was typed for it is there", || said() == "%2\n", said);
    assert_eq!(app.tabs(), [&*here, &home, &App::there(1, "home-2")]);

    let held = Held::new(&app);
    app.close_tab();
    app.until_tabs("closed", &[&here, &home]);
    app.reopen_tab();
    app.until_composing("no", "that");
    let raised = app.folder.join("raised");
    let _ = fs::remove_file(&raised); // there may be none
    app.say("blur");
    app.let_go(held);
    app.until_there_are(3);
    assert_eq!(app.shown(), Some(far(1, 1)));
    assert!(!raised.exists(), "they are in another app");
}

/// Otherwise what they type after that Enter would stay in the window that they came from.
#[test]
fn a_session_that_another_window_of_the_app_shows_gets_the_keyboard() {
    let (mut app, ..) = begin("windows", &[]);
    app.press("45 n", "command");
    app.until_list("another window", &[1, 2]);
    app.say("focus"); // the first one
    app.until_the_shell_answers();
    let raised = app.folder.join("raised");
    let _ = fs::remove_file(&raised); // there may be none
    app.say(&format!("text {SOFYA} attach -t %2"));
    let which = || fs::read_to_string(&raised).unwrap_or_default();
    until("it's in front", || which() == "another", which);
}

/// A tab that came to the front would be between the question and its user, whose Enter would go to a shell.
#[test]
fn what_comes_while_the_app_asks_whether_to_quit_leaves_the_keyboard_to_the_question() {
    let (mut app, there, [here, home]) = open("asking");
    app.press("18 1", "command");
    app.keep_busy();
    app.press("19 2", "command");
    assert_eq!(app.place(), there.home());
    let held = Held::new(&app);
    app.say("focus");
    app.press("45 n", "command");
    app.say("keys echo");
    app.press("18 1", "command");
    app.press("19 2", "command");
    app.open_tab();
    app.until_composing("no", "all that"); // the app did all of it
    let [keeps, asked, raised] = ["keeps", "asked", "raised"].map(|name| app.folder.join(name));
    fs::write(&keeps, "").unwrap();
    let _ = fs::remove_file(&raised); // there may be none
    app.say("quit");
    until("it asks", || asked.exists(), String::new);
    drop(held);
    there.until_awake("they began", &[1, 2, 3]);
    app.run(&["attach", "-t", "%1"]); // from another terminal
    thread::sleep(Duration::from_millis(500));
    assert!(!raised.exists(), "a window took the keyboard");
    fs::remove_file(&keeps).unwrap();
    app.until_there_are(4);
    assert_eq!(app.shown(), Some(far(1, 1)), "where they were");
    assert!(app.tabs().starts_with(&[here, home]));
}

/// The question would take the rest of the line, and its Enter is a yes.
#[test]
fn a_question_about_a_paste_that_comes_late_is_not_asked() {
    let (mut app, there, _) = open("paste");
    let asked = app.folder.join("asked");
    app.say("copy one\\ntwo\\n");
    app.press("9 v", "command");
    until("a shell that can't tell a paste is asked about", || asked.exists(), String::new);
    fs::remove_file(&asked).unwrap();
    let server = Pid::from_raw(there.list.process(1).unwrap().unwrap().try_into().unwrap()).unwrap();
    kill_process(server, Signal::STOP).unwrap();
    app.press("9 v", "command");
    app.say(&format!("keys {}", LINE[0]));
    app.until_composing("no", "all that"); // the app did all of it
    kill_process(server, Signal::CONT).unwrap();
    let called = || fs::read_to_string(app.folder.join("called")).unwrap_or_default();
    until("it says so elsewhere", || called().contains("Nothing was pasted"), called);
    assert!(!asked.exists());
    app.say(&format!("text {}", LINE[1]));
    let said = || fs::read_to_string(there.home().join("ran")).unwrap_or_default();
    until("the line is whole", || said() == "%1\n", said);
}

#[test]
fn a_far_tab_that_never_comes_says_so_without_the_keyboard() {
    let (mut app, there, [here, home]) = open("never");
    let held = Held::new(&app);
    app.open_tab();
    app.say("keys lost");
    app.press("18 1", "command");
    app.say(&format!("keys {}", LINE[0]));
    app.until_it_did_all(); // or it couldn't ask at all
    there.cut();
    until("its ssh is over", || held.is_cut_off(&app), String::new); // or it could still answer
    drop(held);
    let called = || fs::read_to_string(app.folder.join("called")).unwrap_or_default();
    let says = "was cut before it answered, and what you typed for the new window is gone";
    until("it says so", || called().contains(says), called);
    there.mend();
    app.ends_the_line_in(1, &there);
    assert_eq!(app.tabs(), [here, home]);
}

/// These know where to go before any machine has answered.
#[test]
fn what_is_known_of_a_far_window_shows_at_once() {
    let (mut app, there, [here, _]) = open("known");
    app.type_in("new -d -s garden");
    there.until_numbers("a session there", &[1, 2]);
    assert_eq!(app.place(), there.home());
    app.press("18 1", "command");
    app.until_the_shell_answers();
    let held = Held::new(&app);
    app.call_panel();
    app.say("text garden box");
    until("in the tab of its machine", || app.shown() == Some(far(1, 2)), || format!("{:?}", app.shown()));
    assert_eq!(app.tabs(), [here, App::there(1, "garden")]);
    app.press("18 1", "command");
    app.until_the_shell_answers();
    app.let_go(held);

    let gate = Gate::new(&app, &there, "relay");
    app.open_again();
    app.until_the_shell_answers();
    gate.until_asked();
    app.say(&format!("keys {}", LINE[0]));
    gate.open();
    app.press("19 2", "command");
    assert_eq!(app.place(), there.home(), "it has answered");
    app.press("18 1", "command");
    app.ends_the_line_in(1, &there);
}
