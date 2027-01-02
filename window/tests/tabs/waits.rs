//! What happens between bringing back a closed tab of another machine and the answer of that machine: with no window
//! open, and when the app quits meanwhile. And what becomes of a tab that was written down, closed or in a window of
//! the last time, while no tab shows its machine.

use super::{
    far::{Machine, until},
    late::until_there_is,
    *,
};

fn open(name: &str) -> (App, Machine, [String; 2]) {
    let (mut app, mut machines) = App::with_machines(name, &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    // As when it's opened from the Dock: then it goes on with no window.
    fs::write(app.folder.join("stays"), "").unwrap();
    app.open_again();
    app.until_the_shell_answers();
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    assert_eq!(app.place(), machines[0].home());
    (app, machines.remove(0), [here, home])
}

impl App {
    /// The sessions of the tabs in each window but the first, as saved.
    fn beyond(&self) -> Vec<String> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().into_iter().flatten().skip(1);
        let tabs = windows.flat_map(|window| window["tabs"].as_array().into_iter().flatten());
        tabs.map(|tab| tab["session"].as_str().unwrap().to_owned()).collect()
    }

    /// Brings back the tab of this machine, and then the other, beside it. The other one comes second, since its last
    /// try failed.
    fn reopen_both(&mut self, last: &str) {
        self.reopen_tab();
        until("the one before it", || self.beyond().len() == 1, || format!("{:?}", self.beyond()));
        assert!(!self.beyond()[0].contains('\u{1f}'), "{:?}", self.beyond());
        self.reopen_tab();
        until("and this one", || self.beyond().iter().any(|tab| tab == last), || format!("{:?}", self.beyond()));
    }
}

/// Closes the tab of this machine, and then the other.
fn close_both(app: &mut App, there: &Machine, [here, home]: &[String; 2]) {
    app.press("18 1", "command");
    app.until("in the one of here", &[here, home], 1);
    app.close_tab();
    app.until_tabs("the other", &[home]);
    app.say("down 13 w command"); // with no window nobody hears that the key is up
    app.until_list("nothing is left here", &[]);
    there.until_numbers("nor there", &[]);
}

/// A window with a new shell of this machine once came with it.
#[test]
fn a_far_tab_brought_back_with_no_window_comes_alone() {
    let (mut app, there, tabs) = open("alone");
    close_both(&mut app, &there, &tabs);
    app.say("without-window t shift+command");
    app.until_tabs("back", &[&tabs[1]]);
    assert_eq!(app.place(), there.home());
    assert_eq!(app.list(), [0; 0], "no shell of here began");
}

/// The first try that failed once made the app forget what was closed. And with no window, the error would end the app.
#[test]
fn whoever_wants_a_far_tab_back_with_no_window_and_no_way_has_a_window_of_here() {
    let (mut app, there, tabs) = open("noway");
    close_both(&mut app, &there, &tabs);
    there.cut();
    app.say("without-window t shift+command");
    app.until_tabs("one of here", &[&tabs[0]]);
    app.until_the_shell_answers();
    there.mend();
    app.reopen_both(&tabs[1]);
}

/// While it was on its way it was in no file, neither as a tab nor as a closed one.
#[test]
fn a_far_tab_on_its_way_back_when_the_app_quits_can_still_be_brought_back() {
    let (mut app, there, [here, home]) = open("quits");
    app.keep_busy();
    let server = there.list.process(1).unwrap();
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    app.open_again(); // and nobody goes to that machine
    app.until_the_shell_answers();
    let [asked, go] = ["asked-for", "go"].map(|name| app.folder.join(name));
    there.take_over(&format!(": > {}; {}; exec $REAL \"$@\"", asked.display(), until_there_is(&go)));
    app.reopen_tab();
    until("the machine is asked", || asked.exists(), String::new);
    app.quit();
    fs::write(go, "").unwrap();
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    assert_eq!(app.tabs(), [&*here]);
    app.reopen_tab();
    app.until_tabs("back", &[&here, &home]);
    assert_eq!((there.numbers(), there.list.process(1).unwrap()), (vec![1], server), "with what ran in it");
}

/// The machine says that it began a pane, but not which. The closed tab stays for another try.
#[test]
fn a_far_tab_whose_machine_says_nothing_of_the_new_window_can_be_brought_back_later() {
    let (mut app, there, tabs) = open("mute");
    close_both(&mut app, &there, &tabs);
    // In an answer `pane` is a number. Where the machine describes a pane it's more than that, and stays.
    there.take_over(r#"$REAL "$@" | sed -l "s/\"pane\":[0-9][0-9]*/\"pane\":null/g""#);
    app.say("without-window t shift+command");
    app.until_tabs("one of here", &[&tabs[0]]);
    app.until_the_shell_answers();
    there.take_over("exec $REAL \"$@\"");
    app.reopen_both(&App::there(1, "home-2")); // the first of them is still there
}

/// Somebody who sees nothing come clicks on the app in the Dock. That reads what was saved, and the tab was there too.
#[test]
fn a_far_tab_on_its_way_back_is_there_once_though_a_window_opens_meanwhile() {
    let (mut app, there, tabs) = open("dock");
    close_both(&mut app, &there, &tabs);
    let [asked, go] = ["asked-for", "go"].map(|name| app.folder.join(name));
    there.take_over(&format!(": > {}; {}; exec $REAL \"$@\"", asked.display(), until_there_is(&go)));
    app.say("without-window t shift+command");
    until("the machine is asked", || asked.exists(), String::new);
    app.say("without-window dock");
    app.until_tabs("one of here", &[&tabs[0]]);
    app.until_the_shell_answers();
    let closed = || {
        let saved = fs::read(app.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let closed = saved["closed"].as_array().cloned().unwrap_or_default();
        closed.iter().filter(|closed| closed["window"]["tabs"][0]["session"] == *tabs[1]).count()
    };
    assert_eq!(closed(), 1, "it has yet to come");
    fs::write(go, "").unwrap();
    until("it came", || closed() == 0, || closed().to_string());
}

/// The sessions of the tabs that can still be brought back, as saved.
fn closed(app: &App) -> Vec<String> {
    let saved = fs::read(app.folder.join("windows.json")).unwrap_or_default();
    let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
    let tabs =
        saved["closed"].as_array().into_iter().flatten().filter_map(|closed| closed["window"]["tabs"].as_array());
    tabs.flatten().map(|tab| tab["session"].as_str().unwrap().to_owned()).collect()
}

/// Leaves no window, after a tab of a session with a name on the other machine was the last to close. That session
/// goes on there, so its tab has no folder to begin in again: it comes back only if its pane is found.
fn close_a_named_one(name: &str) -> (App, Machine, [String; 2]) {
    let (mut app, there, [here, _]) = open(name);
    app.type_in("new -s garden");
    let garden = App::there(1, "garden");
    app.until_tabs("a session there", &[&here, &garden]);
    app.press("18 1", "command");
    app.until("in the one of here", &[&here, &garden], 1);
    app.close_tab();
    app.until_tabs("the other", &[&garden]);
    app.say("down 13 w command"); // with no window nobody hears that the key is up
    app.until_list("nothing is left here", &[]);
    until("both can come back", || closed(&app) == [here.clone(), garden.clone()], || format!("{:?}", closed(&app)));
    there.until_numbers("the one with no name ends there, and the other goes on", &[2]);
    (app, there, [here, garden])
}

#[test]
fn a_closed_far_tab_of_a_session_with_a_name_comes_back_with_no_window() {
    let (mut app, there, [_, garden]) = close_a_named_one("named-alone");
    app.say("without-window t shift+command");
    app.until_tabs("back", &[&garden]);
    assert_eq!(there.numbers(), [2], "and nothing began there");
}

/// A click on the Dock reads again what was saved. The list no longer had the panes of that machine, since no tab
/// showed it, and the tab was dropped as one whose session ended.
#[test]
fn a_closed_far_tab_of_a_session_with_a_name_comes_back_though_a_window_opened_meanwhile() {
    let (mut app, there, [here, garden]) = close_a_named_one("named");
    app.say("without-window dock");
    app.until_tabs("one of here", &[&here]);
    app.until_the_shell_answers();
    assert_eq!(closed(&app), [here, garden.clone()], "it can still come back");
    app.reopen_tab();
    let shown = || [app.tabs(), app.beyond()].concat();
    until("and does", || shown().contains(&garden), || format!("{:?}", shown()));
    assert_eq!(there.numbers(), [2], "and nothing began there");
}

/// An app that something else started, with a window of its own: the one of the last time, with a tab of here and one
/// of a session on the other machine, wasn't opened. No tab shows that machine, so the list has none of its panes.
fn begin_with_another(name: &str) -> (App, Machine, [String; 2]) {
    let (mut app, there, [here, _]) = open(name);
    app.type_in("new -s garden");
    let garden = App::there(1, "garden");
    app.until_tabs("a session there", &[&here, &garden]);
    app.quit();
    let mut program = App::program(&app.folder);
    app.process = sofya_kernel::start(program.args(["-e", "/bin/cat"])).unwrap();
    // The one that wasn't opened is written down first.
    until("a window of its own", || app.beyond().len() == 1, || format!("{:?} {:?}", app.tabs(), app.beyond()));
    assert_eq!(app.tabs(), [here.clone(), garden.clone()], "the one of the last time waits");
    assert_eq!(there.numbers(), [1, 2], "nothing ended there");
    (app, there, [here, garden])
}

/// Its tab of the other machine was left out, and nothing could bring that one back.
#[test]
fn a_window_of_the_last_time_that_was_not_opened_comes_back_with_its_tab_of_another_machine() {
    let (mut app, there, tabs) = begin_with_another("unopened");
    app.reopen_tab();
    // The one that is open is then the first that is written down.
    until("the one before", || app.tabs().len() == 1, || format!("{:?} {:?}", app.tabs(), app.beyond()));
    assert_eq!(app.beyond(), tabs, "whole");
    assert_eq!(there.numbers(), [1, 2], "and nothing began there");
}

/// The same, when a click on the Dock opens it.
#[test]
fn so_does_one_that_opens_from_the_dock() {
    let (mut app, there, tabs) = begin_with_another("unopened-dock");
    app.say("down 13 w command"); // with no window nobody hears that the key is up
    until("no window is left", || app.beyond().is_empty(), || format!("{:?}", app.beyond()));
    app.say("without-window dock");
    // The one that was closed comes too, since something runs in it, and both are written down at once.
    until("they open", || app.beyond().len() == 1, || format!("{:?} {:?}", app.tabs(), app.beyond()));
    assert_eq!(app.tabs(), tabs, "whole");
    assert_eq!(there.numbers(), [1, 2], "and nothing began there");
}

/// Nothing of it is left to open. It's written down that it's gone, which is also when the list is for the tabs again.
#[test]
fn a_window_of_the_last_time_with_nothing_left_of_it_is_forgotten_once_it_is_asked_for() {
    let mut app = App::open("nothing-left");
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.quit();
    let mut program = App::program(&app.folder);
    app.process = sofya_kernel::start(program.args(["-e", "/bin/cat"])).unwrap();
    until("a window of its own", || app.beyond().len() == 1, || format!("{:?} {:?}", app.tabs(), app.beyond()));
    assert_eq!(app.tabs(), std::slice::from_ref(&here), "the one of the last time waits");
    app.run(&["kill-window", "-t", "%1"]);
    app.until_list("its only shell ends", &[2]);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(app.tabs(), std::slice::from_ref(&here), "and nobody asked for it yet");
    app.reopen_tab();
    let written = || [app.tabs(), app.beyond()].concat();
    until("forgotten", || written().len() == 1 && written()[0] != here, || format!("{:?}", written()));
}

/// A closed tab of a session with a name has no folder to begin in again. Its session then ended there, so nothing of
/// it is left to come back. The machine was expected for it all the same. Nothing told while another tab showed that
/// machine, but after the last one closed it was still listed and followed, until the app quit.
#[test]
fn a_machine_is_followed_no_longer_after_a_closed_tab_of_it_had_nothing_left_to_come_back() {
    let (mut app, there, [here, home]) = open("nothing-back");
    app.open_tab();
    app.until_tabs("another tab there", &[&here, &home, &App::there(1, "home-2")]);
    app.until_the_shell_answers();
    app.type_in("new -s shed");
    let shed = App::there(1, "shed");
    app.until_tabs("a session with a name", &[&here, &home, &shed]);
    app.until_the_shell_answers();
    let file = app.folder.join("machines.json");
    let known = || fs::read_to_string(&file).unwrap_or_default();
    until("the app knows of it", || known().contains("shed"), known);
    app.close_tab();
    app.until_tabs("its tab is closed", &[&here, &home]);
    until("and can come back", || closed(&app) == [shed.clone()], || format!("{:?}", closed(&app)));
    there.until_numbers("its session goes on there", &[1, 3]);
    there.run(&["kill-window", "-t", "%3"]);
    there.until_numbers("until somebody ends it", &[1]);
    until("and the app hears", || !known().contains("shed"), known);

    app.reopen_tab();
    app.close_tab();
    app.until_tabs("nothing came, and the last tab of that machine is closed", &[&here]);
    until("nobody follows it", || late::links(&app, true).is_empty(), String::new);
    assert_eq!(closed(&app), [home], "and what had nothing left is written down no more");
}
