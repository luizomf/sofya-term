//! When the shell of a closed tab ends by itself, and when it stays: on a slow machine, with typed text that nobody has
//! read yet, without a connection to its machine, and with a tab in the app of another.

use super::{
    far::{Machine, until},
    *,
};

/// Makes new shells take this long before their first prompt.
fn start_slowly(app: &App, tenths: u32) {
    let profile = format!("n=0; while [ $n -lt {tenths} ]; do sleep 0.1; n=$((n+1)); done\n");
    fs::write(app.folder.join("home/.profile"), profile).unwrap();
}

fn signal(name: &str, process: u32) {
    assert!(sofya_kernel::output(Command::new("kill").args([name, &process.to_string()])).unwrap().status.success());
}

fn open(name: &str) -> (App, String) {
    let mut app = App::open(name);
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    (app, first)
}

fn what_it_does(app: &App) -> String {
    let mut sample = Command::new("/usr/bin/sample");
    sample.arg(app.process.id().to_string()).args(["1", "-mayDie", "-file", "/dev/stdout"]);
    String::from_utf8_lossy(&sofya_kernel::output(&mut sample).unwrap().stdout).into_owned()
}

/// Closes a tab whose shell is still starting, and quits. The shell counts as new for all that time, or an app that waits
/// for it would leave as soon as it doesn't, which is no later than one that waits for nothing on a slow machine. This
/// way it leaves ten seconds after the tab was closed.
fn quit_while_one_starts(name: &str, leave: bool) -> App {
    const WAITS: Duration = Duration::from_secs(7);
    let (mut app, first) = open(name);
    start_slowly(&app, 200);
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.close_tab();
    app.until_panes("closed", &[1]);
    if leave {
        fs::write(app.folder.join("leave"), "").unwrap();
    }
    let socket = app.list.place(2).socket;
    let start = Instant::now();
    app.say("quit");
    while app.process.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < WAITS, "it's still there: {}", what_it_does(&app));
        // The socket is gone once the shell has ended.
        sofya_kernel::output(Command::new("/usr/bin/touch").arg("-c").arg(&socket)).unwrap();
        thread::sleep(Duration::from_millis(100));
    }
    let asked = fs::read_to_string(app.folder.join("asked")).unwrap();
    assert_eq!(asked, "Quit Sofya with 2 shells open?", "it's asked about, as any that has no tab");
    app
}

#[test]
fn quitting_waits_for_no_shell_that_is_still_starting() {
    let app = quit_while_one_starts("hurry", false);
    // It sleeps as the others do, or it's gone if the app quit before anybody saw its shell. Which one it is depends on
    // a few milliseconds, and nothing is lost.
    assert!(app.list().contains(&1) && app.servers().iter().all(Option::is_none), "{:?}", app.servers());
}

#[test]
fn quitting_leaves_a_shell_that_is_still_starting_if_its_user_says_so() {
    let app = quit_while_one_starts("hurry-left", true);
    assert!(app.list() == [1, 2] && app.servers().iter().all(Option::is_some), "{:?}", app.servers());
}

#[test]
fn an_app_that_leaves_with_its_last_tab_waits_for_a_shell_that_is_still_starting() {
    let (mut app, first) = open("last");
    let go = app.folder.join("go");
    let profile = format!("until [ -e '{}' ]; do sleep 0.1; done\n", go.display());
    fs::write(app.folder.join("home/.profile"), profile).unwrap();
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.press("18 1", "command");
    app.close_tab();
    app.close_tab();
    // Not for long: after three seconds it no longer counts as one that is starting.
    thread::sleep(Duration::from_millis(500));
    assert!(app.process.try_wait().unwrap().is_none(), "it waits");
    fs::write(go, "").unwrap();
    app.until_it_left();
    assert_eq!(app.list(), [0; 0], "both went, the one that had yet to get to its prompt too");
}

/// Its server takes a while to say that the window has left, as on a machine with every core busy.
#[test]
fn a_tab_whose_server_is_slow_to_say_that_nobody_shows_it_goes_once_it_does() {
    let (mut app, first) = open("late");
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(3)); // by then it no longer counts as new
    let server = app.list.process(2).unwrap().unwrap();
    signal("-STOP", server);
    app.close_tab();
    app.until_panes("closed", &[1]);
    thread::sleep(Duration::from_millis(2500));
    signal("-CONT", server);
    app.until_list("it's gone", &[1]);
}

/// If it was busy when its tab closed nobody looks at it again, however long its server takes to answer.
#[test]
fn a_command_that_ran_when_its_tab_closed_keeps_its_window_though_its_server_is_slow() {
    let (mut app, first) = open("ran");
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(3)); // by then it no longer counts as new
    app.keep_busy_for("3");
    let server = app.list.process(2).unwrap().unwrap();
    signal("-STOP", server);
    app.close_tab();
    app.until_panes("closed", &[1]);
    thread::sleep(Duration::from_millis(4500));
    signal("-CONT", server);
    thread::sleep(Duration::from_secs(3)); // longer than it takes to go
    assert_eq!(app.list(), [1, 2], "it ended meanwhile, and what it said is there to read");
}

/// Until the shell has read the line, it looks like one that only waits.
#[test]
fn a_line_typed_into_a_shell_that_has_yet_to_read_it_runs_though_its_tab_closed() {
    let (mut app, first) = open("typed");
    app.open_tab();
    app.until("another", &[&first, &format!("{first}-2")], 2);
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(3)); // by then it no longer counts as new
    let shell = app.list.process(2).unwrap().and_then(|server| sofya_kernel::child(server).unwrap()).unwrap();
    let ran = app.folder.join("ran");
    signal("-STOP", shell);
    app.say(&format!("text : > {}", ran.display()));
    thread::sleep(Duration::from_millis(300));
    app.close_tab();
    app.until_panes("closed", &[1]);
    thread::sleep(Duration::from_millis(2500)); // longer than it takes to go
    let _ = sofya_kernel::output(Command::new("kill").args(["-CONT", &shell.to_string()])); // it may be gone
    until("it ran", || ran.exists(), || format!("{:?}", app.list()));
    thread::sleep(Duration::from_millis(1500)); // longer than it takes to go
    assert_eq!(app.list(), [1, 2], "and what it said is there to read");
}

fn at_box(name: &str) -> (App, Vec<Machine>, String) {
    let (mut app, machines) = App::with_machines(name, &["box", "cave"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    (app, machines, here)
}

#[test]
fn a_far_tab_that_closed_while_there_was_no_way_ends_there_once_there_is_one() {
    let (mut app, machines, here) = at_box("owed");
    let there = &machines[0];
    app.open_tab();
    app.until_tabs("two", &[&here, &App::there(1, "home"), &App::there(1, "home-2")]);
    assert_eq!(app.place(), there.home());
    there.cut();
    thread::sleep(Duration::from_millis(300));
    app.close_tab();
    app.until_tabs("one", &[&here, &App::there(1, "home")]);
    there.mend();
    there.until_numbers("the one that closed ended, though the machine heard of it late", &[1]);
    assert_eq!(app.place(), there.home(), "and the other goes on");

    // The last tab of that machine, so the app has no other reason to connect to it again.
    there.cut();
    thread::sleep(Duration::from_millis(300));
    app.close_tab();
    app.until_tabs("none", &[&here]);
    thread::sleep(Duration::from_millis(500));
    there.mend();
    there.until_numbers("the app went there once more to say so", &[]);
    until("and no file says that it has a tab", || !there.list.has_tab(1).unwrap(), String::new);
}

/// The machine once looked at it for ten seconds after its tab closed, and ended it with everything that it had
/// printed.
#[test]
fn a_command_typed_as_a_far_tab_opens_keeps_its_window_once_it_ends() {
    let (mut app, machines, here) = at_box("early");
    let there = &machines[0];
    app.open_tab();
    app.until_tabs("two", &[&here, &App::there(1, "home"), &App::there(1, "home-2")]);
    app.keep_busy_for("4");
    app.close_tab();
    app.until_tabs("one", &[&here, &App::there(1, "home")]);
    thread::sleep(Duration::from_secs(7));
    assert_eq!(there.numbers(), [1, 2], "something ran there, and what it said is there to read");
}

/// The first goes to the third through a pane of the second. Then the second opens its own app.
#[test]
fn a_window_on_the_way_to_a_third_machine_stays_when_the_app_of_the_second_opens() {
    let (mut app, machines) = App::with_machines("between", &["box", "cave"]);
    let [there, third] = &machines[..] else { panic!() };
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("the second", &[&App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    app.ssh("cave", &third.home());
    app.say("text sofya");
    app.until_tabs("the third", &[&App::there(2, "home")]);
    assert_eq!(app.place(), third.home());
    let covered = || there.list.read().unwrap().iter().map(|pane| (pane.number, pane.covered)).collect::<Vec<_>>();
    until("the one on the way is out of sight there", || covered() == [(1, true)], || format!("{:?}", covered()));
    until("and that machine knows that it has a tab", || there.list.has_tab(1).unwrap(), String::new);
    let way = there.list.process(1).unwrap();
    assert!(way.is_some());

    let mut other = there.open_app();
    until("the app of the second is there", || there.numbers().len() > 1, || format!("{:?}", there.numbers()));
    thread::sleep(Duration::from_secs(2)); // longer than it takes to go
    assert_eq!(
        (there.list.process(1).unwrap(), covered()[0]),
        (way, (1, true)),
        "its ssh goes on, and its tab is elsewhere"
    );
    // Whoever quits there is asked about it, as about anything that runs, and leaves it running. If there were nothing
    // to ask, it would sleep.
    fs::write(there.home().parent().unwrap().join("state/leave"), "").unwrap();
    other.quit();
    assert_eq!((there.list.process(1).unwrap(), covered()[0]), (way, (1, true)), "and it goes on");

    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("one step back", &[&App::there(1, "home")]);
    assert_eq!(app.place(), third.home(), "at the prompt of the ssh there");
}

/// The app had no time to end it, and what it last said of its tabs is outdated.
#[test]
fn a_window_that_a_tab_came_by_ends_when_the_app_is_back_and_no_tab_has_it() {
    let (mut app, machines) = App::with_machines("swept", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("the tab is of that machine", &[&App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    let covered = || app.list.read().unwrap().iter().map(|pane| (pane.number, pane.covered)).collect::<Vec<_>>();
    until("the one with the ssh is out of sight", || covered() == [(1, true)], || format!("{:?}", covered()));
    until("and it has a tab", || app.list.has_tab(1).unwrap(), String::new);
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    fs::write(app.folder.join("windows.json"), "{}").unwrap();
    app.process = App::start(&app.folder);
    until(
        "it's gone, and nothing is left that no list shows",
        || !app.list().contains(&1),
        || format!("{:?}", covered()),
    );
}
