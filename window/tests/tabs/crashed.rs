//! The app crashed while one of its tabs was on another machine, reached through a pane of this one. As in far.rs, each
//! machine is a folder.

use super::{far::until, *};

/// Until then nobody goes back to the pane, but it's in the list for whoever is there.
#[test]
fn a_window_that_a_tab_came_by_is_out_of_sight_again_when_the_app_that_crashed_is_back() {
    let (mut app, machines) = App::with_machines("crashed", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("the tab is of that machine", &[&App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    let list = app.list.clone();
    let covered = || list.read().unwrap().iter().map(|pane| (pane.number, pane.covered)).collect::<Vec<_>>();
    until("the one with the ssh is out of sight", || covered() == [(1, true)], || format!("{:?}", covered()));
    let server = list.process(1).unwrap();
    app.process.kill().unwrap();
    app.process.wait().unwrap();
    assert_eq!(covered(), [(1, false)], "nobody is left who goes back to it");
    app.process = App::start(&app.folder);
    app.until_tabs("the tab is back", &[&App::there(1, "home")]);
    until("and so is its way", || covered() == [(1, true)], || format!("{:?}", covered()));
    assert_eq!(app.place(), there.home());
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("one step back", &[&here]);
    until("where it shows", || list.read().unwrap().iter().all(|pane| !pane.covered), || format!("{:?}", covered()));
    assert_eq!((app.place(), list.process(1).unwrap()), (there.home(), server), "at the prompt of the ssh");
}
